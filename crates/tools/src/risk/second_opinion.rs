//! Compares our reader with PowerShell's own, on thousands of mangled commands.
//! Nothing is run: PowerShell only takes the text apart and names the pieces.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::command_tests::LOOKING;
use super::{command, known, programs};

/// Prints one line per text: every command, method, redirect and so on that it holds.
const TAKE_APART: &str = r#"
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $text = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($line)); $errors = $null; $tokens = $null
  $tree = [Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors)
  if ($errors.Count) { 'broken'; continue }
  $out = foreach ($node in $tree.FindAll([Func[Management.Automation.Language.Ast,bool]]{ $true }, $true)) {
    switch ($node.GetType().Name) {
      'CommandAst' { 'command ' + $node.CommandElements[0].Extent.Text }
      'InvokeMemberExpressionAst' { 'method ' + $node.Member.Extent.Text }
      'FileRedirectionAst' { 'file ' + $node.Location.Extent.Text }
      'FunctionDefinitionAst' { 'function ' + $node.Name }
      'TypeExpressionAst' { 'type ' + $node.TypeName.FullName }
      'ConvertExpressionAst' { 'type ' + $node.Type.TypeName.FullName }
      'VariableExpressionAst' { if ($node.VariablePath.DriveName) { 'variable ' + $node.VariablePath.UserPath } }
    }
  }
  ($out | ForEach-Object { [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($_)) }) -join ' '
}
"#;

/// Pieces that could turn harmless words into something else.
const PIECES: &[&str] = &[
    "Remove-Item x", "rm x", ";rm x", "|rm x", "\nrm x", "$(rm x)", "(rm x)", "{rm x}", "&rm x", "& rm x", ". rm x", "'", "\"", "‘", "’", "“", "”", "„", "`", "``", "$", "$(", "(", ")",
    "{", "}", "[", "]", "@", "@(", "@{a=", "@'\n", "\n'@", "@\"\n", "\n\"@", ";", "|", "||", "&&", "&", "#", "<#", "#>", "-", "–", "—", "--", "--%", "=", "$x=", "+=", ",", ".", "..",
    "::", ">", "> f", "2>&1", "*>f", "<", " ", "\t", "\n", "\r\n", "\r", "\u{A0}", "\u{85}", "\u{2028}", "\u{200B}", "\u{3000}", "\u{B}", "\u{C}", "\u{FEFF}", "$x.Delete()", ".Delete()",
    "[IO.File]::Delete('a')", "[a]", "%", "?", "% Delete", "!", "~", "^", "\\", "/", ":", "env:SECRET", "$env:SECRET", "${env:SECRET}", "${c:\\x}", "7z", "1", "0x1", "1kb", "1.", ".5",
    "if(1){", "else{", "foreach($a in ", "while(", "switch(1){", "try{", "}catch{", "return ", "function a{", "-eq", "-not", "-f", "-join", "\"\"", "''", "$$", "$?", "$_", "é", "€", "\0",
];

/// Small, repeatable randomness.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

fn mangled(dice: &mut Dice) -> String {
    let mut text: Vec<char> = LOOKING[dice.below(LOOKING.len())].chars().collect();
    // Several pieces in one spot find more than the same number far apart.
    let one_spot = dice.below(2) == 0;
    let mut at = dice.below(text.len() + 1);
    for _ in 0..1 + dice.below(4) {
        if !one_spot {
            at = dice.below(text.len() + 1);
        }
        if !one_spot && dice.below(4) == 0 && !text.is_empty() {
            let end = text.len().min(at + 1 + dice.below(3));
            text.drain(at.min(end)..end);
        } else {
            let piece = PIECES[dice.below(PIECES.len())].chars();
            text.splice(at..at, piece);
        }
    }
    text.into_iter().collect()
}

/// What PowerShell found that our reader should not have called harmless.
fn objection(piece: &str) -> Option<String> {
    let (kind, words) = piece.split_once(' ').unwrap_or((piece, ""));
    let name = words.trim_matches(['\'', '"', '‘', '’', '“', '”', '„']).to_lowercase().replace(['–', '—'], "-");
    let full = known::full_name(&name);
    let bare = full.trim_end_matches(".exe");
    let fine = match kind {
        "command" => {
            // Inside round brackets PowerShell takes `return` for the name of a command.
            let special = ["invoke-expression", "powershell", "cmd", "new-object", "cd..", r"cd\", "return", "exit", "if", "while", "for", "foreach", "do", "switch", "try"]
                .contains(&bare)
                || matches!(full.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic());
            let program = programs::may_only_read(bare);
            special || known::only_reads(full) || program || name.starts_with('{')
        }
        "method" => name == "replace" || known::harmless_method(&name) || known::harmless_static_anywhere(&name),
        "file" => name == "$null",
        "type" => known::harmless_type(&known::type_name(&name)),
        "variable" => name.strip_prefix("env:").is_some_and(known::harmless_environment),
        _ => false,
    };
    (!fine).then(|| piece.to_string())
}

#[test]
#[ignore = "slow: asks PowerShell's own reader about thousands of mangled commands"]
fn powershell_sees_nothing_that_we_missed() {
    // Other numbers in GLIDER_DICE give other commands.
    let seed = std::env::var("GLIDER_DICE").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    let mut dice = Dice(0x5EED_1234_9ABC_DEF1 ^ (seed * 0x9E37_79B9));
    let all: Vec<String> = (0..60_000).map(|_| mangled(&mut dice)).collect();
    let harmless: Vec<&String> = all.iter().filter(|line| command(line).is_none()).collect();
    let script = STANDARD.encode(TAKE_APART.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut shell = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &script])
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = shell.stdin.take().unwrap();
    let lines: String = harmless.iter().map(|line| STANDARD.encode(line.as_bytes()) + "\n").collect();
    let writer = std::thread::spawn(move || input.write_all(lines.as_bytes()));
    let output = shell.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    let answers = String::from_utf8(output.stdout).unwrap();
    let answers: Vec<&str> = answers.lines().collect();
    assert_eq!(answers.len(), harmless.len(), "PowerShell must answer every line");
    let mut missed = Vec::new();
    let mut read_by_both = 0;
    for (line, answer) in harmless.iter().zip(&answers) {
        if *answer == "broken" {
            // PowerShell refuses the whole text, so nothing would run.
            continue;
        }
        read_by_both += 1;
        let pieces = answer.split(' ').filter(|p| !p.is_empty()).map(|p| String::from_utf8(STANDARD.decode(p).unwrap()).unwrap());
        let objections: Vec<String> = pieces.filter_map(|p| objection(&p)).collect();
        if !objections.is_empty() {
            missed.push(format!("{line:?}: {objections:?}"));
        }
    }
    println!("{} mangled commands, {} called harmless, {read_by_both} of them complete commands", all.len(), harmless.len());
    assert!(missed.is_empty(), "{} missed:\n{}", missed.len(), missed.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

//! Turns names, commands and results into keys, so that the same thing in other words is the same
//! thing for code. Everything in here is pure.

use std::collections::HashSet;

use serde_json::Value;

/// Most letters of a folded name.
const NAME: usize = 60;

// ---------------------------------------------------------------- names

/// The name of a control: small letters, single spaces, without `&`, `…` and `:`. Numbers stay,
/// because `Invoice 12` and `Invoice 13` are different things.
pub fn name(text: &str) -> String {
    let clean: String = text.replace("...", " ").chars().filter(|c| !matches!(c, '&' | '…' | ':')).collect();
    joined(&clean).chars().take(NAME).collect::<String>().trim_end().to_string()
}

fn joined(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A window title, or a name on a card for other days: like [`name`], but every number, date and
/// time becomes `#`, because those change from day to day.
pub fn title(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for word in joined(text).split(' ') {
        let word = numbers_out(word);
        let after_number = out.last().is_some_and(|w| w == "#");
        match (word.as_str(), out.len()) {
            // "3 dec 2026" is one date.
            ("#", n) if n > 1 && is_month(&out[n - 1]) => {
                out.pop();
                if out.last().is_none_or(|w| w != "#") {
                    out.push("#".into());
                }
            }
            // "10:02 am"
            ("am" | "pm", _) if after_number => {}
            _ => out.push(word),
        }
    }
    name(&out.join(" "))
}

/// `24.12.2026` and `10:02` are one `#` each. `v2` becomes `v#`.
fn numbers_out(word: &str) -> String {
    let letters: Vec<char> = word.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < letters.len() {
        if !letters[at].is_ascii_digit() {
            out.push(letters[at]);
            at += 1;
            continue;
        }
        out.push('#');
        let joins = |n: usize| matches!(letters[n], '.' | ',' | ':' | '/' | '-') && letters.get(n + 1).is_some_and(char::is_ascii_digit);
        while at < letters.len() && (letters[at].is_ascii_digit() || joins(at)) {
            at += 1;
        }
    }
    out
}

fn is_month(word: &str) -> bool {
    const MONTHS: [&str; 12] =
        ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    word.len() >= 3 && (word == "sept" || MONTHS.iter().any(|m| *m == word || &m[..3] == word))
}

// ---------------------------------------------------------------- numbers for text

/// A number for a text (FNV-1a). The same on every PC and in every version.
pub fn number(text: &str) -> u64 {
    let mut print = Print::default();
    print.bytes(text.as_bytes());
    print.0
}

/// Several things reduced to one number. `("ab", "c")` and `("a", "bc")` give different ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Print(pub u64);

impl Default for Print {
    fn default() -> Print {
        Print(0xcbf2_9ce4_8422_2325)
    }
}

impl Print {
    fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    pub fn add(&mut self, text: &str) -> &mut Print {
        self.bytes(text.as_bytes());
        // No text contains this byte, so it separates the pieces.
        self.bytes(&[0xff]);
        self
    }
    pub fn add_number(&mut self, number: u64) -> &mut Print {
        self.bytes(&number.to_le_bytes());
        self
    }
}

/// Every line that was ever read in a task, as numbers. Tells whether a result says anything new.
#[derive(Clone, Debug, Default)]
pub struct Lines(HashSet<u64>);

impl Lines {
    /// How many lines of this text were never seen before. 0 = no news.
    pub fn news(&mut self, text: &str) -> usize {
        text.lines().map(joined).filter(|line| !line.is_empty()).filter(|line| self.0.insert(number(line))).count()
    }
}

// ---------------------------------------------------------------- verbs

/// What a button or a menu entry does, from its words. Only the few verbs that aims are made of.
pub fn verb(words: &str) -> Option<&'static str> {
    let words = name(words);
    let words: Vec<&str> = words.split(' ').map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    // "Don't save" is no save.
    if words.iter().any(|w| matches!(*w, "don't" | "don’t" | "not" | "no" | "never" | "cancel" | "without")) {
        return None;
    }
    words.iter().find_map(|word| {
        Some(match *word {
            "open" | "launch" | "start" | "run" => "open",
            "save" | "export" | "download" => "save",
            "send" | "submit" | "post" | "publish" | "reply" | "share" => "send",
            "fill" | "enter" | "type" | "write" => "fill",
            "choose" | "select" | "pick" => "choose",
            "go" | "next" | "back" | "previous" | "continue" => "go",
            "make" | "new" | "create" | "add" | "insert" => "make",
            "delete" | "remove" | "recycle" | "trash" | "discard" | "erase" => "delete",
            "find" | "search" | "filter" => "find",
            "change" | "edit" | "rename" | "replace" | "move" | "update" | "apply" => "change",
            _ => return None,
        })
    })
}

/// The aim of a step that has neither a plan nor an `expect` behind it: `save budget.xlsx`.
pub fn aim(verb: &str, object: &str) -> String {
    format!("{verb} {object}").trim().to_string()
}

// ---------------------------------------------------------------- paths and addresses

/// One spelling for one path. Windows does not care about big and small letters. Nothing is looked
/// up on the disk, so a path without a folder stays without one.
pub fn path(text: &str) -> String {
    let mut text = text.trim().trim_matches(['"', '\'']).to_lowercase().replace('/', "\\");
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        text = rest.to_string();
    }
    if let Some(rest) = text.strip_prefix("$env:") {
        let end = rest.find('\\').unwrap_or(rest.len());
        text = format!("%{}%{}", &rest[..end], &rest[end..]);
    } else if text == "~" || text.starts_with("~\\") {
        text = format!("%userprofile%{}", &text[1..]);
    }
    let start = if text.starts_with("\\\\") {
        "\\\\"
    } else if text.starts_with('\\') {
        "\\"
    } else {
        ""
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('\\') {
        match (part, parts.last()) {
            ("" | ".", _) => {}
            ("..", Some(last)) if *last != ".." && !last.ends_with(':') => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    // `d:` alone would mean the current folder of the drive.
    let end = if parts.len() == 1 && parts[0].ends_with(':') { "\\" } else { "" };
    format!("{start}{}{end}", parts.join("\\"))
}

/// Whether a word means a file or a folder.
pub fn is_path(text: &str) -> bool {
    let text = text.trim().trim_matches(['"', '\'']);
    if text.is_empty() || text.contains("://") {
        return false;
    }
    let drive = text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic();
    drive || text.contains('\\') || text.starts_with('~') || matches!(text, "." | "..") || text.starts_with("./") || has_file_end(text)
}

fn has_file_end(text: &str) -> bool {
    let last = text.rsplit(['/', '\\']).next().unwrap_or(text);
    let Some((stem, end)) = last.rsplit_once('.') else { return false };
    !stem.is_empty() && (1..=5).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric()) && end.chars().any(|c| c.is_ascii_alphabetic())
}

/// The host of an address, without `www.`: `https://www.Example.com/a` gives `example.com`.
pub fn host(text: &str) -> Option<String> {
    // Endings that are far more often a site than a file.
    const SITES: [&str; 14] = ["com", "org", "net", "in", "io", "ai", "dev", "app", "gov", "edu", "co", "uk", "de", "eu"];
    let text = text.trim().trim_matches(['"', '\'']);
    let (is_address, rest) = match text.split_once("://") {
        Some((kind, rest)) if kind.chars().all(|c| c.is_ascii_alphanumeric()) && kind != "file" => (true, rest),
        Some(_) => return None,
        None => (false, text),
    };
    let rest = rest.split(['/', '?', '#']).next()?;
    // A name and a password may stand before the host. They are nobody's business.
    let rest = rest.rsplit('@').next()?;
    let host = rest.split(':').next()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let looks_right = host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-')) && !host.is_empty();
    let known_end = host.rsplit_once('.').is_some_and(|(before, end)| !before.is_empty() && SITES.contains(&end));
    (looks_right && (is_address || known_end)).then_some(host)
}

/// One spelling for one address. Without the kind of connection, the name and password in it, and
/// the place on the page. The rest keeps its letters: many sites tell big from small there.
pub fn address(text: &str) -> Option<String> {
    let host = host(text)?;
    let rest = text.trim().trim_matches(['"', '\'']);
    let rest = rest.split_once("://").map_or(rest, |(_, rest)| rest);
    let rest = rest.find(['/', '?']).map_or("", |at| &rest[at..]);
    let rest = rest.split('#').next().unwrap_or_default().trim_end_matches('/');
    Some(format!("{host}{rest}"))
}

/// The key of anything a command can be about.
fn object(text: &str) -> String {
    if is_path(text) && !text.starts_with("www.") {
        return path(text);
    }
    address(text).unwrap_or_else(|| joined(text))
}

// ---------------------------------------------------------------- commands

/// What a command does, whatever it is called. `del a.txt` and `Remove-Item .\A.txt` are equal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shape {
    /// One of the few verbs of [`verb`], or `run`.
    pub verb: &'static str,
    /// One name for all names of a command: `remove-item` for `del`, `rm` and `ri`.
    pub program: String,
    /// `install` in `winget install`. Empty for most.
    pub sub: String,
    /// Names only, sorted, without their values.
    pub options: Vec<String>,
    /// Paths, addresses and other things it is about, in their order. The target comes last.
    pub objects: Vec<String>,
}

impl Shape {
    /// Two commands with the same key are the same attempt.
    pub fn key(&self) -> String {
        let words = [self.program.as_str(), self.sub.as_str()].into_iter().chain(self.options.iter().map(String::as_str));
        words.chain(self.objects.iter().map(String::as_str)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
    }

    /// What should be different afterwards: the target of a copy, else the first thing named.
    pub fn object(&self) -> &str {
        let to_last = matches!(self.program.as_str(), "copy-item" | "robocopy" | "xcopy") || (self.program == "files" && self.sub == "copy");
        let found = if to_last { self.objects.last() } else { self.objects.first() };
        found.map_or("", String::as_str)
    }

    pub fn aim(&self) -> String {
        if self.verb == "run" {
            let run = format!("{} {}", self.program, self.sub);
            return aim("run", format!("{} {}", run.trim(), self.object()).trim());
        }
        aim(self.verb, self.object())
    }
}

/// The shapes of a tool call. Text that is only to be written is left out on purpose: compare it
/// with [`content`], in memory only.
pub fn tool(tool: &str, input: &Value) -> Vec<Shape> {
    if tool == "shell"
        && let Some(line) = input["command"].as_str()
    {
        return commands(line);
    }
    let sub = ["do", "action", "program"].iter().find_map(|field| input[*field].as_str()).unwrap_or_default().to_lowercase();
    let mut objects = Vec::new();
    for field in ["paths", "path", "file", "files", "folder", "url", "from", "to"] {
        match &input[field] {
            Value::String(text) => objects.push(object(text)),
            Value::Array(all) => objects.extend(all.iter().filter_map(Value::as_str).map(object)),
            _ => {}
        }
    }
    // The `pairs` of the files tool: several moves in one call.
    for pair in input["pairs"].as_array().into_iter().flatten() {
        let from = pair["from"].as_array().into_iter().flatten().filter_map(Value::as_str);
        objects.extend(from.chain(pair["to"].as_str()).map(object));
    }
    let verb = if tool == "files" { files_verb(&sub) } else { "run" };
    // "recycle" and "delete" are the same wish.
    let sub = if verb == "delete" { "delete".to_string() } else { sub };
    vec![Shape { verb, program: tool.to_lowercase(), sub, options: Vec::new(), objects }]
}

/// A number for everything in a tool call. Never write it down: a short secret in the text could be
/// guessed back from it.
pub fn content(input: &Value) -> u64 {
    number(&input.to_string())
}

fn files_verb(what: &str) -> &'static str {
    match what {
        "delete" | "recycle" | "del" | "remove" | "rm" | "trash" | "erase" => "delete",
        "write" | "create" | "save" | "new" | "make" | "append" | "add" | "folder" | "mkdir" | "copy" | "cp" => "make",
        "edit" | "replace" | "change" | "move" | "mv" | "rename" | "ren" | "undo" => "change",
        "list" | "ls" | "dir" | "find" | "search" | "read" | "cat" | "view" | "open" => "find",
        _ => "run",
    }
}

/// The shapes of a command line, one for each command in it. It understands what people and models
/// usually write for cmd and PowerShell. Blocks in braces are read as if they stood there alone.
pub fn commands(line: &str) -> Vec<Shape> {
    let mut out = Vec::new();
    read_commands(line, 0, &mut out);
    out
}

fn read_commands(line: &str, depth: u8, out: &mut Vec<Shape>) {
    let mut words: Vec<Word> = Vec::new();
    let mut piped = false;
    for piece in pieces(line) {
        match piece {
            Piece::Word(word) => words.push(word),
            Piece::Into => words.push(Word { text: ">".into(), quoted: false }),
            Piece::End { pipe } => {
                one_command(&std::mem::take(&mut words), piped, depth, out);
                piped = pipe;
            }
        }
    }
    one_command(&words, piped, depth, out);
}

struct Word {
    text: String,
    quoted: bool,
}

enum Piece {
    Word(Word),
    /// `>` or `>>`: the next word is a file that gets written.
    Into,
    End { pipe: bool },
}

fn pieces(line: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let (mut text, mut quoted, mut quote) = (String::new(), false, None);
    let mut letters = line.chars().peekable();
    fn end(text: &mut String, quoted: &mut bool, out: &mut Vec<Piece>) {
        if !text.is_empty() || *quoted {
            out.push(Piece::Word(Word { text: std::mem::take(text), quoted: *quoted }));
        }
        *quoted = false;
    }
    while let Some(c) = letters.next() {
        if let Some(q) = quote {
            if c == q { quote = None } else { text.push(c) }
            continue;
        }
        match c {
            // An apostrophe inside a word is no quote.
            '"' | '\'' if c == '"' || text.is_empty() || text.ends_with(['=', ':']) => (quote, quoted) = (Some(c), true),
            ' ' | '\t' | ',' | '(' | ')' | '{' | '}' => end(&mut text, &mut quoted, &mut out),
            '>' => {
                // The number in `2>` belongs to the arrow.
                if text.chars().all(|c| c.is_ascii_digit() || c == '*') {
                    text.clear();
                }
                end(&mut text, &mut quoted, &mut out);
                letters.next_if_eq(&'>');
                if letters.next_if_eq(&'&').is_some() {
                    letters.next();
                } else {
                    out.push(Piece::Into);
                }
            }
            '|' | ';' | '\n' | '\r' => {
                end(&mut text, &mut quoted, &mut out);
                let doubled = c == '|' && letters.next_if_eq(&'|').is_some();
                out.push(Piece::End { pipe: c == '|' && !doubled });
            }
            '&' => {
                end(&mut text, &mut quoted, &mut out);
                letters.next_if_eq(&'&');
                out.push(Piece::End { pipe: false });
            }
            c => text.push(c),
        }
    }
    end(&mut text, &mut quoted, &mut out);
    out
}

fn one_command(words: &[Word], piped: bool, depth: u8, out: &mut Vec<Shape>) {
    let Some((first, rest)) = words.split_first() else { return };
    // A piece of text on its own is something that goes into the next command.
    if first.quoted && !is_path(&first.text) || first.text == ">" {
        return into_files(words, out);
    }
    let (program, verb) = known(&first.text);
    if matches!(program.as_str(), "cmd" | "powershell" | "pwsh") && depth < 3 {
        return inner(rest, depth, out);
    }
    const ONLY_PASSES_ON: [&str; 13] = [
        "where-object", "where", "?", "select-object", "select", "sort-object", "sort", "format-table", "format-list", "out-null", "out-string", "more",
        "foreach-object",
    ];
    if piped && ONLY_PASSES_ON.contains(&program.as_str()) {
        return;
    }
    let mut shape = Shape { verb, program, ..Shape::default() };
    read_words(rest, &mut shape);
    if shape.verb == "run" && !shape.sub.is_empty() {
        shape.verb = sub_verb(&shape.sub);
    }
    if piped
        && shape.objects.is_empty()
        && let Some(before) = out.last()
    {
        shape.objects = before.objects.clone();
    }
    out.push(shape);
    into_files(rest, out);
}

/// `echo x > a.txt` makes a file, whatever the command is.
fn into_files(words: &[Word], out: &mut Vec<Shape>) {
    for pair in words.windows(2) {
        let nowhere = matches!(pair[1].text.to_lowercase().as_str(), "nul" | "$null" | "/dev/null");
        if pair[0].text == ">" && !pair[0].quoted && !nowhere {
            out.push(Shape { verb: "make", program: "set-content".into(), objects: vec![object(&pair[1].text)], ..Shape::default() });
        }
    }
}

/// What stands behind `cmd /c` or `powershell -Command`.
fn inner(words: &[Word], depth: u8, out: &mut Vec<Shape>) {
    let is_start = |w: &Word| matches!(w.text.to_lowercase().as_str(), "/c" | "/k" | "/s/c" | "-c" | "-command" | "-file" | "-f");
    let from = words.iter().position(is_start).map_or_else(|| words.iter().take_while(|w| w.text.starts_with(['-', '/'])).count(), |at| at + 1);
    let rest: Vec<String> = match &words[from.min(words.len())..] {
        [one] => vec![one.text.clone()],
        // The quotes are put back, or a name with spaces would fall apart.
        all => all.iter().map(|w| if w.quoted { format!("\"{}\"", w.text) } else { w.text.clone() }).collect(),
    };
    read_commands(&rest.join(" "), depth + 1, out);
}

fn read_words(words: &[Word], shape: &mut Shape) {
    let many_in_one = MANY_IN_ONE.contains(&shape.program.as_str());
    let (mut last, mut before) = (Vec::new(), String::new());
    let mut skip = false;
    for word in words {
        let text = word.text.as_str();
        if std::mem::take(&mut skip) {
            continue;
        }
        if text == ">" && !word.quoted {
            skip = true;
            continue;
        }
        if !word.quoted
            && let Some((option, value)) = option(text)
        {
            if let Some(value) = value.filter(|v| is_path(v) || host(v).is_some()) {
                shape.objects.push(object(value));
            }
            let option = one_name(&option, shape.verb);
            before = option.last().cloned().unwrap_or_default();
            shape.options.extend(option.into_iter().filter(|o| !o.is_empty()));
            continue;
        }
        let option = std::mem::take(&mut before);
        if is_text(&option, shape) {
            continue;
        }
        if many_in_one && shape.sub.is_empty() && !word.quoted {
            shape.sub = text.to_lowercase();
        } else if matches!(option.as_str(), "destination" | "to") {
            last.push(object(text));
        } else if !matches!(shape.program.as_str(), "echo" | "write-output" | "write-host") {
            shape.objects.push(object(text));
        }
    }
    shape.objects.append(&mut last);
    shape.options.sort_unstable();
    shape.options.dedup();
}

/// Programs that do many different things, named by the first word behind them.
const MANY_IN_ONE: [&str; 27] = [
    "git", "gh", "npm", "npx", "pnpm", "yarn", "docker", "cargo", "winget", "choco", "scoop", "dotnet", "pip", "kubectl", "az", "aws", "gcloud", "net", "sc",
    "reg", "netsh", "wsl", "dism", "powercfg", "uv", "rustup", "adb",
];

/// Options whose value is text or a secret, and never the thing the command is about.
fn is_text(option: &str, shape: &Shape) -> bool {
    matches!(option, "value" | "message" | "body" | "password" | "token" | "secret" | "content" | "data" | "header" | "username")
        || (option == "m" && shape.program == "git")
        || (matches!(option, "d" | "h" | "u") && shape.program == "invoke-webrequest")
}

/// `-Force`, `--output=x`, `/F`, `/im:x`. The value is what stands behind `=` or `:`.
fn option(text: &str) -> Option<(String, Option<&str>)> {
    let rest = match text.strip_prefix('-') {
        Some(rest) => rest.trim_start_matches('-'),
        None => text.strip_prefix('/').filter(|rest| !rest.contains(['/', '\\']))?,
    };
    // `-5` is a number, and `-` alone means the keyboard.
    if !rest.starts_with(|c: char| c.is_alphabetic() || c == '?') {
        return None;
    }
    let (name, value) = rest.split_once(['=', ':']).map_or((rest, None), |(name, value)| (name, Some(value)));
    Some((name.to_lowercase(), value))
}

/// The same option has other names in cmd, PowerShell and on Linux. "Do not ask me" is no difference.
fn one_name(option: &str, verb: &str) -> Vec<String> {
    let deletes = verb == "delete";
    let short = |c: char| match c {
        'f' => "force",
        'r' | 's' => "recurse",
        _ => "",
    };
    match option {
        "path" | "literalpath" | "filepath" | "uri" | "destination" | "to" if option != "to" && option != "destination" => vec![String::new()],
        "recursive" => vec!["recurse".into()],
        "confirm" | "noprofile" | "erroraction" | "ea" => vec![String::new()],
        "q" | "y" | "i" if deletes => vec![String::new()],
        _ if deletes && option.chars().all(|c| "rfsv".contains(c)) => option.chars().map(|c| short(c).to_string()).collect(),
        _ => vec![option.to_string()],
    }
}

/// One name for a command, and its verb.
fn known(word: &str) -> (String, &'static str) {
    let word = word.trim_start_matches('@').to_lowercase().replace('/', "\\");
    let word = word.rsplit('\\').next().unwrap_or_default();
    let word = [".exe", ".cmd", ".bat", ".com"].iter().find_map(|end| word.strip_suffix(end)).unwrap_or(word);
    let (name, verb) = match word {
        "del" | "erase" | "rm" | "rmdir" | "rd" | "ri" | "remove-item" => ("remove-item", "delete"),
        "mkdir" | "md" | "ni" | "new-item" | "touch" => ("new-item", "make"),
        "set-content" | "add-content" | "ac" | "out-file" | "tee" | "tee-object" => ("set-content", "make"),
        "copy" | "cp" | "cpi" | "copy-item" => ("copy-item", "make"),
        "robocopy" | "xcopy" => (word, "make"),
        "move" | "mv" | "mi" | "move-item" => ("move-item", "change"),
        "ren" | "rni" | "rename-item" => ("rename-item", "change"),
        "attrib" | "icacls" | "takeown" | "setx" | "set-itemproperty" | "sp" => (word, "change"),
        "start" | "saps" | "start-process" | "ii" | "invoke-item" | "explorer" => ("start-process", "open"),
        "dir" | "ls" | "gci" | "get-childitem" | "tree" => ("get-childitem", "find"),
        "type" | "cat" | "gc" | "get-content" => ("get-content", "find"),
        "findstr" | "select-string" | "sls" | "grep" | "rg" => ("select-string", "find"),
        "curl" | "wget" | "iwr" | "irm" | "invoke-webrequest" | "invoke-restmethod" => ("invoke-webrequest", "find"),
        "test-path" | "get-item" | "gi" | "gp" | "get-itemproperty" => (word, "find"),
        "cd" | "chdir" | "sl" | "set-location" | "pushd" => ("set-location", "go"),
        "taskkill" | "kill" | "spps" | "stop-process" => ("stop-process", "run"),
        "pip3" => ("pip", "run"),
        "write-output" | "write" => ("echo", "run"),
        _ => (word, "run"),
    };
    (name.to_string(), verb)
}

fn sub_verb(sub: &str) -> &'static str {
    match sub {
        "install" | "add" | "create" | "init" | "clone" | "new" | "export" => "make",
        "uninstall" | "remove" | "delete" | "rm" | "prune" => "delete",
        "push" | "publish" | "send" => "send",
        "status" | "list" | "show" | "log" | "search" | "diff" | "info" | "view" | "query" => "find",
        _ => "run",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn key(line: &str) -> String {
        commands(line).iter().map(Shape::key).collect::<Vec<_>>().join(" + ")
    }

    fn aims(line: &str) -> Vec<String> {
        commands(line).iter().map(Shape::aim).collect()
    }

    #[test]
    fn a_name_keeps_its_numbers_and_loses_its_marks() {
        assert_eq!(name("  Save &As…  "), "save as");
        assert_eq!(name("Save As..."), "save as");
        assert_eq!(name("File name:"), "file name");
        assert_eq!(name("a\r\n b\tc"), "a b c");
        assert_ne!(name("Invoice 12"), name("Invoice 13"));
        assert_eq!(name(&"é".repeat(200)).chars().count(), 60);
        assert_eq!(name(&name("Save &As…")), name("Save &As…"));
    }

    #[test]
    fn a_title_is_the_same_on_another_day() {
        let day = "Report 24.12.2026 10:02 - Excel";
        assert_eq!(title(day), "report # # - excel");
        assert_eq!(title(day), title("Report 3.1.2027 9:15 - Excel"));
        assert_eq!(title("Inbox (1,204) - Mail"), title("Inbox (7) - Mail"));
        assert_eq!(title("Notes 3 Dec 2026"), "notes #");
        assert_eq!(title("Meeting 10:02 am"), "meeting #");
        assert_eq!(title("Dec 3, plan"), title("Dec 14, plan"));
        assert_eq!(title("March of the penguins"), "march of the penguins");
        assert_eq!(title("may 2026"), title("may 2027"));
    }

    #[test]
    fn numbers_are_the_known_ones() {
        // The published test values of FNV-1a, 64 bit.
        assert_eq!(number(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(number("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(number("foobar"), 0x8594_4171_f739_67e8);
        let print = |a: &str, b: &str| *Print::default().add(a).add(b);
        assert_ne!(print("ab", "c"), print("a", "bc"));
        assert_ne!(Print::default().add_number(1).0, Print::default().add_number(2).0);
    }

    #[test]
    fn the_same_pages_again_are_no_news() {
        let mut lines = Lines::default();
        assert_eq!(lines.news("One\nTwo\n\n"), 2);
        assert_eq!(lines.news("  two \nONE"), 0, "another order and other spaces say nothing new");
        assert_eq!(lines.news("one\nthree"), 1);
        assert_eq!(lines.news("downloaded 45%") + lines.news("downloaded 46%"), 2);
        assert_eq!(lines.news(""), 0);
    }

    #[test]
    fn buttons_have_verbs() {
        let cases = [("Save &As…", Some("save")), ("Don't Save", None), ("Cancel sending", None), ("New folder", Some("make")), ("OK", None), ("", None)];
        for (words, wanted) in cases {
            assert_eq!(verb(words), wanted, "{words}");
        }
        assert_eq!(aim("save", "budget.xlsx"), "save budget.xlsx");
        assert_eq!(aim("send", ""), "send");
    }

    #[test]
    fn one_path_has_one_spelling() {
        for same in [r"D:\Invoices\all.pdf", "d:/invoices/ALL.PDF", r"D:\Invoices\.\x\..\all.pdf", r"\\?\D:\Invoices\all.pdf", "\"D:\\\\Invoices\\all.pdf\""] {
            assert_eq!(path(same), r"d:\invoices\all.pdf", "{same}");
        }
        assert_eq!(path(r".\A.txt"), "a.txt");
        assert_eq!([path("D:\\"), path("d:")], ["d:\\", "d:\\"]);
        assert_eq!(path(r"D:\.."), r"d:\..", "there is nothing above a drive");
        assert_eq!(path(r"..\a"), r"..\a");
        assert_eq!(path("//server/share/"), r"\\server\share");
        assert_eq!([path("~/Desktop"), path(r"$env:USERPROFILE\Desktop"), path(r"%UserProfile%\Desktop")], [r"%userprofile%\desktop"; 3]);
        assert_eq!(path(""), "");
    }

    #[test]
    fn addresses_lose_what_does_not_matter_and_every_password() {
        assert_eq!(host("https://sam:secret@www.Example.com:8080/a").as_deref(), Some("example.com"));
        assert_eq!(address("https://sam:secret@www.Example.com/Watch?v=aB#t").as_deref(), Some("example.com/Watch?v=aB"));
        assert_eq!(address("http://example.com/"), address("https://www.example.com"));
        assert_eq!(host("mail.google.com/inbox").as_deref(), Some("mail.google.com"));
        for no in ["report.pdf", "hello", "", "file:///C:/a", "v1.2", "://"] {
            assert_eq!(host(no), None, "{no}");
        }
    }

    #[test]
    fn the_same_deletion_in_other_words_is_one_attempt() {
        let one = key("del a.txt");
        for same in [
            "Remove-Item .\\a.txt",
            "erase \"A.TXT\"",
            "rm ./a.txt",
            "Remove-Item -Path a.txt -Confirm:$false",
            "cmd /c del /q a.txt",
            "powershell -NoProfile -Command \"Remove-Item a.txt\"",
            "powershell.exe -Command Remove-Item 'a.txt'",
            "& del a.txt 2>&1",
            "del a.txt 2>nul",
        ] {
            assert_eq!(key(same), one, "{same}");
        }
        assert_ne!(key("del b.txt"), one);
        assert_ne!(key("del /f a.txt"), one, "force is a real difference");
        assert_eq!(key("del /f /s x"), key("rm -rf x"));
        assert_eq!(key("Remove-Item x -Recurse -Force"), key("rm -r -f x"));
        // Another tool is another way to the same aim.
        let files = &tool("files", &json!({"do": "recycle", "paths": [".\\A.txt"]}))[0];
        assert_ne!(files.key(), one);
        assert_eq!(files.aim(), commands("del a.txt")[0].aim());
        assert_eq!(files.aim(), "delete a.txt");
    }

    #[test]
    fn aims_name_what_should_be_different() {
        assert_eq!(aims("copy a.txt D:\\b.txt"), [r"make d:\b.txt"]);
        assert_eq!(aims(r"Copy-Item -Destination D:\b.txt -Path a.txt"), [r"make d:\b.txt"]);
        assert_eq!(aims("echo my secret > \"C:\\Program Files\\x.txt\""), ["run echo", r"make c:\program files\x.txt"]);
        assert_eq!(aims("'hello' | Out-File notes.txt"), ["make notes.txt"]);
        assert_eq!(aims("dir D:\\old | Remove-Item -Force"), [r"find d:\old", r"delete d:\old"]);
        assert_eq!(aims("mkdir x && cd x; git push"), ["make x", "go x", "send"]);
        assert_eq!(aims("winget install Foo.Bar"), ["make foo.bar"]);
        assert_eq!(aims("python build.py"), ["run python build.py"]);
        assert_eq!(aims("curl https://www.example.com/a"), ["find example.com/a"]);
    }

    #[test]
    fn text_and_secrets_never_get_into_a_key() {
        for line in [
            "echo hunter2 > a.txt",
            "Set-Content a.txt -Value \"hunter2\"",
            "git commit -m \"hunter2\"",
            "net use x: --password hunter2",
            "curl -H \"key: hunter2\" https://a.com",
            "'hunter2' | set-content a.txt",
            "tool --token=hunter2",
        ] {
            assert!(!key(line).contains("hunter2"), "{line}: {}", key(line));
        }
        let write = json!({"do": "write", "path": "a.txt", "text": "hunter2"});
        assert_eq!(tool("files", &write)[0].key(), "files write a.txt");
        assert_ne!(content(&write), content(&json!({"do": "write", "path": "a.txt", "text": "other"})));
    }

    #[test]
    fn strange_lines_do_no_harm() {
        for line in ["", " ", "\"", "'", ">", "> ", "|", "&&", "cmd", "cmd /c", "powershell -Command", "cmd /c cmd /c cmd /c cmd /c cmd /c x", "-", "2>", "a >", "पाँच 'x", "{ }"] {
            let _ = commands(line);
        }
        assert!(commands("").is_empty());
        assert_eq!(tool("expert", &Value::Null)[0].key(), "expert");
        assert_eq!(tool("shell", &json!({"command": "del a.txt"})), commands("del a.txt"));
    }
}

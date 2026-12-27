//! Reads a PowerShell command far enough to know what it could do.
//!
//! One rule keeps this safe: whatever is not understood counts as risky. So this only
//! has to follow the parts of the language that people use to look things up. What it
//! may never do is take something for plain words that PowerShell would run. That is
//! why it knows every kind of quote and dash that PowerShell accepts, looks inside
//! strings, brackets and blocks, and gives up on anything unusual.

use glider_core::Risk::{self, Command, Delete, Install, Pay, Security, Send};

use super::{known, programs};
use crate::secrets;

/// The kinds of harm that were found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Harms(u8);

impl Harms {
    /// Worst first.
    const ORDER: [Risk; 6] = [Pay, Security, Delete, Send, Install, Command];

    pub fn add(&mut self, risk: Risk) {
        self.0 |= Harms::bit(risk);
    }

    fn join(&mut self, more: Harms) {
        self.0 |= more.0;
    }

    fn bit(risk: Risk) -> u8 {
        1 << Harms::ORDER.iter().position(|r| *r == risk).unwrap_or(Harms::ORDER.len() - 1)
    }

    pub fn worst_first(self) -> impl Iterator<Item = Risk> {
        Harms::ORDER.into_iter().filter(move |r| self.0 & Harms::bit(*r) != 0)
    }
}

/// Everything a command could do. Empty means that it only looks at things.
pub fn harms(line: &str) -> Harms {
    judge_nested(line, 0)
}

fn judge_nested(line: &str, depth: usize) -> Harms {
    const LONGEST: usize = 20_000;
    let text: Vec<char> = line.chars().take(LONGEST + 1).collect();
    let mut reader = Reader { text: &text, at: 0, depth, harms: Harms::default(), lists_files: mentions_files(line), pieces: String::new() };
    if text.len() > LONGEST || reader.script(None).is_err() {
        reader.harms.add(Command);
        reader.harms.join(rough_look(line));
    }
    reader.harms
}

/// For commands that could not be read: words that are bad news wherever they stand.
fn rough_look(line: &str) -> Harms {
    let small = line.to_lowercase();
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '\\');
    let words: Vec<&str> = small.split(|c| !is_part(c)).filter(|w| !w.is_empty()).collect();
    let mut harms = Harms::default();
    for (at, word) in words.iter().enumerate() {
        let full = known::full_name(word);
        if full.contains('-') && !full.starts_with('-') {
            harms.add(if known::only_reads(full) { Command } else { known::harm(full) });
        } else {
            let behind = &words[at + 1..words.len().min(at + 5)];
            harms.add(programs::harm(word.trim_end_matches(".exe"), behind));
        }
        if is_private(word) {
            harms.add(Security);
        }
    }
    harms
}

/// `$x.Replace(a, b)` changes a text, unless `$x` is a file. Then it replaces the file.
fn mentions_files(line: &str) -> bool {
    let small = line.to_lowercase();
    ["childitem", "get-item", "fileinfo"].iter().any(|w| small.contains(w))
        || small.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "gci" | "gi" | "dir" | "ls"))
}

/// The command contains something this reader does not follow.
#[derive(Debug)]
struct Lost;

type Read<T> = Result<T, Lost>;

/// What an expression gives, as far as it matters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Text,
    Other,
}

/// One word behind a command.
#[derive(Debug, Default)]
struct Arg {
    /// The word as the command will get it. Variables stay as they were written.
    text: String,
    /// Contains a variable or a calculation, so `text` is not the whole truth.
    dynamic: bool,
    quoted: bool,
    block: bool,
}

impl Arg {
    fn calculated() -> Arg {
        Arg { dynamic: true, ..Arg::default() }
    }
    fn is_switch(&self) -> bool {
        !self.quoted && self.text.starts_with('-') && self.text.chars().nth(1).is_some_and(|c| !c.is_ascii_digit())
    }
}

struct Reader<'t> {
    text: &'t [char],
    at: usize,
    depth: usize,
    harms: Harms,
    lists_files: bool,
    /// The last texts between quotes, put together.
    pieces: String,
}

/// PowerShell takes curly quotes for straight ones.
pub fn is_single_quote(c: char) -> bool {
    matches!(c, '\'' | '‘' | '’' | '‚' | '‛')
}

pub fn is_double_quote(c: char) -> bool {
    matches!(c, '"' | '“' | '”' | '„')
}

fn is_dash(c: char) -> bool {
    matches!(c, '-' | '–' | '—' | '―')
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{A0}')
}

fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r')
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Ends a word that stands without quotes.
fn ends_word(c: char) -> bool {
    is_space(c) || is_line_end(c) || matches!(c, ';' | '|' | '&' | '(' | ')' | '{' | '}' | ',' | '<' | '>')
}

// ---------------------------------------------------------------- moving through the text

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn after(&self, steps: usize) -> Option<char> {
        self.text.get(self.at + steps).copied()
    }

    fn take(&mut self, c: char) -> Read<()> {
        if self.peek() == Some(c) {
            self.at += 1;
            Ok(())
        } else {
            Err(Lost)
        }
    }

    fn next_is(&self, test: fn(char) -> bool) -> bool {
        self.peek().is_some_and(test)
    }

    /// Skips spaces, comments, and lines that go on after a backtick.
    fn skip_space(&mut self) -> Read<()> {
        loop {
            match self.peek() {
                Some(c) if is_space(c) => self.at += 1,
                Some('`') if self.after(1).is_some_and(is_line_end) => {
                    self.at += if self.after(1) == Some('\r') && self.after(2) == Some('\n') { 3 } else { 2 };
                }
                Some('#') => {
                    self.comment_may_start_here()?;
                    while self.peek().is_some_and(|c| !is_line_end(c)) {
                        self.at += 1;
                    }
                }
                Some('<') if self.after(1) == Some('#') => {
                    self.comment_may_start_here()?;
                    self.at += 2;
                    while !(self.peek() == Some('#') && self.after(1) == Some('>')) {
                        self.peek().ok_or(Lost)?;
                        self.at += 1;
                    }
                    self.at += 2;
                }
                _ => return Ok(()),
            }
        }
    }

    /// A # in the middle of a word is part of the word. Right behind a quote it could
    /// be either, so that is not decided here.
    fn comment_may_start_here(&self) -> Read<()> {
        let before = self.at.checked_sub(1).and_then(|at| self.text.get(at)).copied();
        match before {
            None => Ok(()),
            Some(c) if is_space(c) || is_line_end(c) || matches!(c, ';' | '|' | '(' | ')' | '{' | '}' | '>') => Ok(()),
            _ => Err(Lost),
        }
    }

    fn skip_lines(&mut self) -> Read<()> {
        loop {
            self.skip_space()?;
            if !self.next_is(is_line_end) {
                return Ok(());
            }
            self.at += 1;
        }
    }

    /// The plain word that starts here, without moving.
    fn word_ahead(&self) -> String {
        let is_part = |c: &&char| is_name(**c) || matches!(c, '-' | '.' | ':' | '\\' | '/' | '?' | '%');
        self.text[self.at.min(self.text.len())..].iter().take_while(is_part).collect::<String>().to_lowercase()
    }

    /// Moves over `word` if it comes next, maybe on a later line.
    fn take_word_on_next_line(&mut self, word: &str) -> Read<bool> {
        let start = self.at;
        self.skip_lines()?;
        if self.word_ahead() == word {
            self.at += word.chars().count();
            return Ok(true);
        }
        self.at = start;
        Ok(false)
    }
}

// ---------------------------------------------------------------- statements

impl Reader<'_> {
    /// Statements up to the bracket that closes them, or to the end of the text.
    fn script(&mut self, end: Option<char>) -> Read<()> {
        self.go_deeper()?;
        loop {
            self.skip_lines()?;
            match self.peek() {
                None if end.is_none() => break,
                Some(c) if end == Some(c) => {
                    self.at += 1;
                    break;
                }
                Some(';') => {
                    self.at += 1;
                    continue;
                }
                None | Some(')' | '}') => return Err(Lost),
                Some(_) => {}
            }
            let closed_itself = self.statement()?;
            self.skip_space()?;
            match self.peek() {
                None | Some(';') => {}
                Some(c) if is_line_end(c) || end == Some(c) => {}
                Some('&') if self.after(1) == Some('&') => self.at += 2,
                Some('|') if self.after(1) == Some('|') => self.at += 2,
                Some(_) if closed_itself => {}
                Some(_) => return Err(Lost),
            }
        }
        self.depth -= 1;
        Ok(())
    }

    /// Counts brackets inside brackets, so that thousands of them cannot use up the
    /// memory of this thread. Every caller counts back down at its end.
    fn go_deeper(&mut self) -> Read<()> {
        const DEEPEST: usize = 100;
        self.depth += 1;
        if self.depth > DEEPEST { Err(Lost) } else { Ok(()) }
    }

    /// One statement. True if it ends with a block, so another may follow directly.
    fn statement(&mut self) -> Read<bool> {
        let word = self.word_ahead();
        let length = word.chars().count();
        let is_keyword = |list: &[&str]| list.contains(&word.as_str());
        // These give names a new meaning, which would make all that follows a guess.
        if is_keyword(&[
            "function", "filter", "class", "enum", "using", "param", "begin", "process", "end", "dynamicparam", "trap", "data", "workflow", "configuration",
            "parallel", "sequence", "inlinescript", "var", "from", "define", "clean", "else", "elseif", "catch", "finally", "until", "in",
        ]) {
            return Err(Lost);
        }
        if is_keyword(&["return", "throw", "exit", "break", "continue"]) {
            self.at += length;
            self.skip_space()?;
            if self.peek().is_some_and(|c| !is_line_end(c) && !matches!(c, ';' | ')' | '}')) {
                self.pipeline()?;
            }
            return Ok(false);
        }
        if !is_keyword(&["if", "while", "for", "foreach", "do", "switch", "try"]) {
            self.pipeline()?;
            return Ok(false);
        }
        self.at += length;
        match word.as_str() {
            "if" => {
                self.condition_and_block()?;
                while self.take_word_on_next_line("elseif")? {
                    self.condition_and_block()?;
                }
                if self.take_word_on_next_line("else")? {
                    self.block()?;
                }
            }
            "foreach" => self.for_each()?,
            "do" => {
                self.block()?;
                if !self.take_word_on_next_line("while")? && !self.take_word_on_next_line("until")? {
                    return Err(Lost);
                }
                self.condition()?;
            }
            "switch" => {
                self.condition()?;
                self.switch_cases()?;
            }
            "try" => self.try_blocks()?,
            _ => self.condition_and_block()?,
        }
        Ok(true)
    }

    fn condition(&mut self) -> Read<()> {
        self.skip_lines()?;
        self.take('(')?;
        self.script(Some(')'))
    }

    fn condition_and_block(&mut self) -> Read<()> {
        self.condition()?;
        self.block()
    }

    fn block(&mut self) -> Read<()> {
        self.skip_lines()?;
        self.take('{')?;
        self.script(Some('}'))
    }

    /// `($file in Get-ChildItem) { … }`
    fn for_each(&mut self) -> Read<()> {
        self.skip_space()?;
        self.take('(')?;
        self.skip_lines()?;
        self.take('$')?;
        let name = self.name();
        if name.is_empty() || !known::may_be_set(&name.to_lowercase()) {
            return Err(Lost);
        }
        if !self.take_word_on_next_line("in")? {
            return Err(Lost);
        }
        self.skip_lines()?;
        self.pipeline()?;
        self.skip_lines()?;
        self.take(')')?;
        self.block()
    }

    fn switch_cases(&mut self) -> Read<()> {
        self.skip_lines()?;
        self.take('{')?;
        loop {
            self.skip_lines()?;
            match self.peek().ok_or(Lost)? {
                '}' => {
                    self.at += 1;
                    return Ok(());
                }
                ';' => self.at += 1,
                _ => {
                    self.argument()?;
                    self.block()?;
                }
            }
        }
    }

    fn try_blocks(&mut self) -> Read<()> {
        self.block()?;
        let mut complete = false;
        while self.take_word_on_next_line("catch")? {
            self.skip_space()?;
            while self.peek() == Some('[') {
                self.type_name()?;
                self.skip_space()?;
                if self.peek() == Some(',') {
                    self.at += 1;
                    self.skip_space()?;
                }
            }
            self.block()?;
            complete = true;
        }
        if self.take_word_on_next_line("finally")? {
            self.block()?;
            complete = true;
        }
        if complete { Ok(()) } else { Err(Lost) }
    }

    /// `one | two | three`
    fn pipeline(&mut self) -> Read<()> {
        loop {
            self.pipeline_part()?;
            self.skip_space()?;
            if self.peek() != Some('|') || self.after(1) == Some('|') {
                return Ok(());
            }
            self.at += 1;
            self.skip_lines()?;
        }
    }

    fn pipeline_part(&mut self) -> Read<()> {
        let c = self.peek().ok_or(Lost)?;
        let is_quote = is_single_quote(c) || is_double_quote(c);
        let calls = c == '&' && self.after(1) != Some('&')
            || c == '.' && self.after(1).is_some_and(|c| is_space(c) || is_single_quote(c) || is_double_quote(c) || matches!(c, '{' | '$' | '('));
        if calls {
            self.at += 1;
            self.called_by_sign()
        } else if is_quote || is_dash(c) || matches!(c, '$' | '(' | '@' | '[' | '{' | '!' | '+' | ',') || c.is_ascii_digit() && self.number_ahead().is_some() {
            self.calculation()
        } else {
            self.command()
        }
    }

    /// `& "name"` and `. name` and `& { … }`
    fn called_by_sign(&mut self) -> Read<()> {
        self.skip_space()?;
        match self.peek().ok_or(Lost)? {
            '{' => {
                self.block()?;
                self.arguments()?;
                Ok(())
            }
            '$' | '(' | '@' => Err(Lost),
            _ => self.command(),
        }
    }
}

// ---------------------------------------------------------------- commands and their words

impl Reader<'_> {
    fn command(&mut self) -> Read<()> {
        let start = self.at;
        let name = self.argument()?;
        // `r''m` and "r`m" both mean `rm`. Nobody writes that without a reason to hide it.
        let is_hidden = !name.quoted && self.text[start..self.at].iter().any(|c| *c == '`' || is_single_quote(*c) || is_double_quote(*c));
        if name.dynamic || name.block || name.text.is_empty() || is_hidden {
            return Err(Lost);
        }
        let args = self.arguments()?;
        self.judge(&name.text.to_lowercase(), &args)
    }

    fn arguments(&mut self) -> Read<Vec<Arg>> {
        let mut args = Vec::new();
        loop {
            self.skip_space()?;
            match self.peek() {
                None | Some(';' | '|' | ')' | '}' | '\n' | '\r') => return Ok(args),
                Some('&') if self.after(1) == Some('&') => return Ok(args),
                Some('&' | '<') => return Err(Lost),
                Some(',') => {
                    self.at += 1;
                    self.skip_lines()?;
                }
                Some(_) if self.redirect()? => {}
                Some(_) => args.push(self.argument()?),
            }
        }
    }

    /// `> file`, `2>$null`, `*>&1`. True if one was there.
    fn redirect(&mut self) -> Read<bool> {
        let steps = usize::from(self.peek().is_some_and(|c| c.is_ascii_digit() || c == '*'));
        if self.after(steps) != Some('>') {
            return Ok(false);
        }
        self.at += steps + 1;
        if self.peek() == Some('>') {
            self.at += 1;
        }
        if self.peek() == Some('&') {
            self.at += 1;
            if !self.next_is(|c| c.is_ascii_digit()) {
                return Err(Lost);
            }
            self.at += 1;
            return Ok(true);
        }
        self.skip_space()?;
        let start = self.at;
        self.argument()?;
        if !self.text[start..self.at].iter().collect::<String>().eq_ignore_ascii_case("$null") {
            // It writes a file, and replaces an old one without asking.
            self.harms.add(Command);
        }
        Ok(true)
    }

    fn argument(&mut self) -> Read<Arg> {
        match self.peek().ok_or(Lost)? {
            '(' => {
                self.operand()?;
                Ok(Arg::calculated())
            }
            '{' => {
                self.block()?;
                Ok(Arg { block: true, ..Arg::calculated() })
            }
            // `@name` hands over words from a table that is not looked into.
            '@' if !matches!(self.after(1), Some('(' | '{' | '"' | '\'')) => Err(Lost),
            '@' => {
                self.operand()?;
                Ok(Arg::calculated())
            }
            c if is_single_quote(c) || is_double_quote(c) => {
                let mut arg = self.string()?;
                arg.quoted = true;
                self.note_quoted(&arg.text);
                if self.peek() == Some('.') {
                    self.members(Value::Text)?;
                    arg.dynamic = true;
                }
                Ok(arg)
            }
            _ => self.bare_word(),
        }
    }

    /// A word without quotes around it. It may still hold variables and quoted parts.
    fn bare_word(&mut self) -> Read<Arg> {
        let mut arg = Arg::default();
        while let Some(c) = self.peek() {
            // In the name of a switch these are ordinary signs: `-a`;b` ends at the `;`.
            let in_switch = arg.is_switch() && !arg.text.starts_with("--") && !arg.text.contains(':');
            match c {
                c if ends_word(c) => break,
                '`' | '$' if in_switch => return Err(Lost),
                '`' => {
                    let hidden = self.after(1).ok_or(Lost)?;
                    if is_line_end(hidden) {
                        // Here the line ends all the same, and a new command begins.
                        return Err(Lost);
                    }
                    arg.text.push(hidden);
                    arg.dynamic = true;
                    self.at += 2;
                }
                '$' => {
                    let start = self.at;
                    let is_first = arg.text.is_empty();
                    self.variable()?;
                    if is_first && matches!(self.peek(), Some('.' | '[')) {
                        self.members(Value::Other)?;
                    }
                    arg.text.extend(&self.text[start..self.at]);
                    arg.dynamic = true;
                }
                c if is_single_quote(c) || is_double_quote(c) => {
                    let part = self.string()?;
                    arg.text.push_str(&part.text);
                    arg.dynamic |= part.dynamic;
                }
                c if is_dash(c) => {
                    arg.text.push('-');
                    self.at += 1;
                }
                c if c.is_ascii_graphic() || c.is_alphanumeric() => {
                    arg.text.push(c);
                    self.at += 1;
                }
                // Something invisible, or a sign nobody types into a command.
                _ => return Err(Lost),
            }
        }
        // Behind `--%` PowerShell stops reading and hands over the rest as it is. And
        // `a>b` is one word for it, while `a >b` writes a file.
        if arg.text == "--%" || arg.text.is_empty() && !arg.dynamic || matches!(self.peek(), Some('<' | '>')) {
            return Err(Lost);
        }
        self.pieces.clear();
        self.note(&arg.text);
        Ok(arg)
    }

    /// Looks at a piece of plain text that may be a path, or hold one.
    fn note(&mut self, text: &str) {
        let small = text.trim().to_lowercase();
        if places(&small).any(is_private) {
            self.harms.add(Security);
        }
        if leads_to_another_pc(&small) {
            self.harms.add(Command);
        }
    }

    /// The same for text between quotes. A name can be cut in pieces to hide it, as in
    /// `"\.s" + "sh"`, so the last pieces are also read as one.
    fn note_quoted(&mut self, text: &str) {
        const REMEMBERED: usize = 300;
        self.note(text);
        self.pieces.push_str(text);
        if self.pieces.len() > text.len() {
            let together = std::mem::take(&mut self.pieces);
            self.note(&together);
            self.pieces = together;
        }
        if let Some((cut, _)) = self.pieces.char_indices().rev().nth(REMEMBERED) {
            self.pieces.drain(..cut);
        }
    }
}

/// Everything in a text that could be a path: all of it, its words, and what stands
/// behind `:` or `=` in them, as in `-Path:x`, `--file=x` and `HEAD:.env`.
fn places(text: &str) -> impl Iterator<Item = &str> {
    const LONGEST: usize = 500;
    let words = text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '<' | '>' | '|')).filter(|w| w.len() <= LONGEST);
    let parts = words.flat_map(|word| {
        let is_path = word.starts_with('.') || word.contains(['\\', '/']);
        word.match_indices([':', '=']).map(|(at, _)| &word[at + 1..]).chain(is_path.then_some(word))
    });
    std::iter::once(text).chain(parts)
}

fn is_private(place: &str) -> bool {
    let variable = place.strip_prefix("env:").map(|name| name.trim_start_matches(['\\', '/']));
    let is_private_variable = variable.is_some_and(|name| !known::harmless_environment(name)) || place.starts_with("environment::");
    is_private_variable || secrets::secret(place).is_some() || secrets::may_mean_a_secret(place)
}

/// `\\server\share`. Opening one hands the user's name and a hash of the password to
/// that computer. A search pattern such as `\\d+` only looks similar.
fn leads_to_another_pc(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let is_slash = |at: usize| matches!(chars.get(at), Some('\\' | '/'));
    (0..chars.len()).any(|at| {
        if !is_slash(at) || !is_slash(at + 1) || !may_begin_a_path(&chars[..at], chars[at] == '/' && chars[at + 1] == '/') {
            return false;
        }
        let host = chars[at + 2..].iter().take_while(|c| !matches!(c, '\\' | '/' | ' ' | '"' | '\'')).collect::<String>();
        let length = host.chars().count();
        let is_name = length > 0 && host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '$' | '@' | '?'));
        // The Linux that runs inside Windows looks like another computer, but is not.
        let is_this_pc = matches!(host.as_str(), "wsl$" | "wsl.localhost");
        // `\\d` alone is a pattern for a digit, and `\\server` is a computer.
        is_name && !is_this_pc && (length > 1 || is_slash(at + 2 + length))
    })
}

/// Whether a path can start behind these letters. `C:\\Users` and `https://a.b` go on
/// with something that started before.
fn may_begin_a_path(before: &[char], web_slashes: bool) -> bool {
    let Some((last, before)) = before.split_last() else { return true };
    if *last != ':' {
        return is_space(*last) || matches!(last, '"' | '\'' | '=' | ',' | ';' | '(' | '{' | '}' | '|' | '<' | '>');
    }
    let start = before.iter().rposition(|c| is_space(*c) || matches!(c, '"' | '\'' | '=' | ',' | '(')).map_or(0, |at| at + 1);
    let word: String = before[start..].iter().collect();
    let is_drive = word.chars().count() == 1 || word.chars().rev().nth(1) == Some(':');
    let is_web = web_slashes && word != "file" && !word.is_empty() && word.chars().all(char::is_alphabetic);
    !is_drive && !is_web
}

// ---------------------------------------------------------------- calculations

impl Reader<'_> {
    /// `$x = …`, `1 + 1`, `"a" -replace "b"`, `$list.Count`
    fn calculation(&mut self) -> Read<()> {
        let start = self.at;
        self.expression(false)?;
        let left: String = self.text[start..self.at].iter().collect();
        self.skip_space()?;
        let sign_length = match (self.peek(), self.after(1)) {
            (Some('='), next) if next != Some('=') => 1,
            (Some('+' | '-' | '*' | '/' | '%'), Some('=')) => 2,
            _ => {
                while self.redirect()? {
                    self.skip_space()?;
                }
                return Ok(());
            }
        };
        self.at += sign_length;
        if !only_sets_a_variable(&left) {
            self.harms.add(Command);
        }
        self.skip_lines()?;
        self.statement()?;
        Ok(())
    }

    /// Values with signs between them. Inside brackets it may go on over several lines.
    fn expression(&mut self, in_brackets: bool) -> Read<()> {
        loop {
            self.skip_space_in(in_brackets)?;
            while self.sign_before_value()? {
                self.skip_space()?;
            }
            self.operand()?;
            if matches!((self.peek(), self.after(1)), (Some('+'), Some('+')) | (Some('-'), Some('-'))) {
                self.at += 2;
            }
            self.skip_space_in(in_brackets)?;
            if !self.sign_between_values()? {
                return Ok(());
            }
            self.skip_lines()?;
        }
    }

    fn skip_space_in(&mut self, brackets: bool) -> Read<()> {
        if brackets { self.skip_lines() } else { self.skip_space() }
    }

    /// `!`, `-not`, `-`, `++`, `,`
    fn sign_before_value(&mut self) -> Read<bool> {
        let c = self.peek().ok_or(Lost)?;
        if matches!(c, '!' | '+' | ',') {
            self.at += 1;
            return Ok(true);
        }
        if !is_dash(c) {
            return Ok(false);
        }
        self.at += 1;
        let word = self.word_ahead();
        if word.starts_with(|c: char| c.is_alphabetic()) {
            if !matches!(word.as_str(), "not" | "bnot" | "split" | "join" | "isplit" | "csplit") {
                return Err(Lost);
            }
            self.at += word.chars().count();
        }
        Ok(true)
    }

    /// `+`, `-eq`, `..`, `,` and so on.
    fn sign_between_values(&mut self) -> Read<bool> {
        let (Some(c), next) = (self.peek(), self.after(1)) else { return Ok(false) };
        if is_dash(c) && next.is_some_and(char::is_alphabetic) {
            self.at += 1;
            let word = self.word_ahead();
            if !is_comparison(&word) {
                return Err(Lost);
            }
            self.at += word.chars().count();
            return Ok(true);
        }
        let length = match (c, next) {
            // `+=` belongs to whoever called.
            (_, Some('=')) => return Ok(false),
            ('.', Some('.')) => 2,
            ('+' | '*' | '/' | '%' | ',', _) => 1,
            (c, _) if is_dash(c) => 1,
            _ => return Ok(false),
        };
        self.at += length;
        Ok(true)
    }

    fn operand(&mut self) -> Read<Value> {
        self.go_deeper()?;
        let value = match self.peek().ok_or(Lost)? {
            '$' => {
                let start = self.at;
                self.variable()?;
                if self.at == start + 1 {
                    return Err(Lost);
                }
                Value::Other
            }
            '(' => {
                self.at += 1;
                self.script(Some(')'))?;
                Value::Other
            }
            '{' => {
                self.block()?;
                Value::Other
            }
            '[' => self.type_and_what_follows()?,
            '@' => self.list_table_or_text()?,
            c if is_single_quote(c) || is_double_quote(c) => {
                let text = self.string()?.text;
                self.note_quoted(&text);
                Value::Text
            }
            c if c.is_ascii_digit() || c == '.' && self.after(1).is_some_and(|c| c.is_ascii_digit()) => {
                self.at += usize::from(c == '.');
                self.at += self.number_ahead().ok_or(Lost)?;
                Value::Other
            }
            _ => return Err(Lost),
        };
        self.depth -= 1;
        self.members(value)
    }

    /// `@( … )`, `@{ … }` and texts over several lines.
    fn list_table_or_text(&mut self) -> Read<Value> {
        match self.after(1) {
            Some('(') => {
                self.at += 2;
                self.script(Some(')'))?;
                Ok(Value::Other)
            }
            Some('{') => {
                self.at += 2;
                self.table()?;
                Ok(Value::Other)
            }
            Some('"' | '\'') => {
                let text = self.string_over_lines()?;
                self.note(&text);
                Ok(Value::Text)
            }
            _ => Err(Lost),
        }
    }

    /// `.Name`, `[0]`, `.Split(",")` behind a value.
    fn members(&mut self, mut value: Value) -> Read<Value> {
        loop {
            match (self.peek(), self.after(1)) {
                (Some('['), _) => {
                    self.at += 1;
                    self.expression(true)?;
                    self.skip_lines()?;
                    self.take(']')?;
                    value = Value::Other;
                }
                (Some('.'), Some(next)) if next != '.' && !next.is_ascii_digit() => {
                    self.at += 1;
                    let name = self.member_name()?;
                    let calls = matches!(self.peek(), Some('(' | '{'));
                    match name {
                        Some(name) => {
                            if calls {
                                self.method(&name, value)?;
                            }
                            value = if known::gives_text(&name) { Value::Text } else { Value::Other };
                        }
                        // A calculated name is fine for reading, but not for calling.
                        None if calls => return Err(Lost),
                        None => value = Value::Other,
                    }
                }
                (Some(':'), Some(':')) => return Err(Lost),
                _ => return Ok(value),
            }
        }
    }

    /// The name behind a dot in small letters, or None if it is calculated.
    fn member_name(&mut self) -> Read<Option<String>> {
        match self.peek().ok_or(Lost)? {
            '$' => {
                self.variable()?;
                Ok(None)
            }
            '(' => {
                self.at += 1;
                self.script(Some(')'))?;
                Ok(None)
            }
            c if is_single_quote(c) || is_double_quote(c) => {
                let name = self.string()?;
                Ok((!name.dynamic).then(|| name.text.to_lowercase()))
            }
            c if is_name(c) => Ok(Some(self.name().to_lowercase())),
            _ => Err(Lost),
        }
    }

    fn method(&mut self, name: &str, of: Value) -> Read<()> {
        let harmless = match name {
            "replace" => of == Value::Text || !self.lists_files,
            name => known::harmless_method(name),
        };
        if !harmless {
            self.harms.add(harm_of_method(name));
        }
        if self.peek() == Some('{') {
            return self.block();
        }
        self.take('(')?;
        self.skip_lines()?;
        if name == "foreach" && self.peek() != Some('{') {
            // `.ForEach("Delete")` calls the method of that name on every item.
            return Err(Lost);
        }
        self.values_up_to_bracket()
    }

    fn values_up_to_bracket(&mut self) -> Read<()> {
        self.skip_lines()?;
        if self.peek() != Some(')') {
            self.expression(true)?;
            self.skip_lines()?;
        }
        self.take(')')
    }

    /// `[int]`, `[int]$x`, `[Math]::Round(2.5)`
    fn type_and_what_follows(&mut self) -> Read<Value> {
        let name = known::type_name(&self.type_name()?);
        let harmless = known::harmless_type(&name);
        if self.peek() == Some(':') && self.after(1) == Some(':') {
            self.at += 2;
            return self.static_member(&name, harmless);
        }
        if !harmless {
            self.harms.add(Command);
        }
        self.skip_space()?;
        let Some(c) = self.peek() else { return Ok(Value::Other) };
        let is_negative = is_dash(c) && self.after(1).is_some_and(|c| c.is_ascii_digit());
        self.at += usize::from(is_negative);
        if !is_negative && !matches!(c, '$' | '(' | '@' | '[' | '{') && !is_single_quote(c) && !is_double_quote(c) && !c.is_ascii_digit() {
            return Ok(Value::Other);
        }
        let value = self.operand()?;
        Ok(if name == "string" { Value::Text } else { value })
    }

    fn static_member(&mut self, of: &str, harmless_type: bool) -> Read<Value> {
        let member = self.member_name()?.ok_or(Lost)?;
        if self.peek() == Some('(') {
            if !known::harmless_static(of, &member) {
                self.harms.add(harm_of_method(&member));
            }
            self.at += 1;
            self.values_up_to_bracket()?;
        } else if !harmless_type {
            self.harms.add(Command);
        }
        let is_text = matches!(of, "io.path" | "string") || known::gives_text(&member);
        self.members(if is_text { Value::Text } else { Value::Other })
    }

    /// The words between `[` and the bracket that closes it.
    fn type_name(&mut self) -> Read<String> {
        self.take('[')?;
        let mut open = 1;
        let mut name = String::new();
        loop {
            let c = self.peek().ok_or(Lost)?;
            self.at += 1;
            match c {
                '[' => open += 1,
                ']' => open -= 1,
                c if is_name(c) || matches!(c, '.' | ',' | ' ' | '`' | '+') => {}
                _ => return Err(Lost),
            }
            if open == 0 {
                return Ok(name);
            }
            name.push(c);
        }
    }

    /// `@{ Name = 'Size'; Expression = { $_.Length / 1MB } }`
    fn table(&mut self) -> Read<()> {
        loop {
            self.skip_lines()?;
            match self.peek().ok_or(Lost)? {
                '}' => {
                    self.at += 1;
                    return Ok(());
                }
                ';' => {
                    self.at += 1;
                    continue;
                }
                c if is_name(c) && !c.is_ascii_digit() => {
                    self.name();
                }
                _ => {
                    self.operand()?;
                }
            }
            self.skip_lines()?;
            self.take('=')?;
            self.skip_lines()?;
            self.statement()?;
            self.skip_space()?;
            if !self.peek().is_some_and(|c| is_line_end(c) || matches!(c, ';' | '}')) {
                return Err(Lost);
            }
        }
    }

    fn name(&mut self) -> String {
        let name: String = self.text[self.at.min(self.text.len())..].iter().take_while(|c| is_name(**c)).collect();
        self.at += name.chars().count();
        name
    }

    /// Length of the number that starts here, such as `12`, `1.5`, `10MB` or `0xFF`.
    /// None if it is the start of a name, such as `7z`.
    fn number_ahead(&self) -> Option<usize> {
        let mut length = 0;
        let mut has_dot = false;
        while let Some(c) = self.after(length) {
            if c == '.' && !has_dot && self.after(length + 1).is_some_and(|c| c.is_ascii_digit()) {
                has_dot = true;
            } else if !is_name(c) {
                break;
            }
            length += 1;
        }
        let text = self.text[self.at..self.at + length].iter().collect::<String>().to_lowercase();
        let hexadecimal = text.strip_prefix("0x").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_hexdigit()));
        let number = ["kb", "mb", "gb", "tb", "pb", "l", "d"].iter().find_map(|unit| text.strip_suffix(unit)).unwrap_or(&text);
        let decimal = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit() || c == '.');
        ((hexadecimal || decimal) && self.after(length).is_none_or(|c| self.may_follow_number(c, length))).then_some(length)
    }

    fn may_follow_number(&self, c: char, length: usize) -> bool {
        // `7..9` is a range. Any other dot makes it a name, such as `7.exe`.
        let is_range = c == '.' && self.after(length + 1) == Some('.');
        is_range || ends_word(c) && !matches!(c, '<' | '>') || is_dash(c) || matches!(c, '+' | '*' | '/' | '%' | ']' | '=' | '!')
    }
}

fn is_comparison(word: &str) -> bool {
    // These also exist with `c` or `i` in front, to say if capitals matter.
    const WITH_CASE: &[&str] = &[
        "eq", "ne", "gt", "ge", "lt", "le", "like", "notlike", "match", "notmatch", "contains", "notcontains", "in", "notin", "split", "replace",
    ];
    const OTHERS: &[&str] = &["join", "is", "isnot", "as", "and", "or", "xor", "band", "bor", "bxor", "shl", "shr", "f"];
    WITH_CASE.contains(&word) || OTHERS.contains(&word) || word.strip_prefix(['c', 'i']).is_some_and(|w| WITH_CASE.contains(&w))
}

/// True if the left side of `=` is a plain variable, or one of the few settings that
/// only change how text is shown.
fn only_sets_a_variable(left: &str) -> bool {
    let small: String = left.to_lowercase().chars().filter(|c| !is_space(*c)).collect();
    if matches!(small.as_str(), "[console]::outputencoding" | "[console]::inputencoding" | "$outputencoding" | "$null") {
        return true;
    }
    small.split(',').all(|part| {
        let mut part = part;
        while let Some(rest) = part.strip_prefix('[') {
            part = rest.split_once(']').map_or("", |(_, rest)| rest);
        }
        let Some(name) = part.strip_prefix('$') else { return false };
        let name = ["script:", "local:", "private:", "global:"].iter().find_map(|s| name.strip_prefix(s)).unwrap_or(name);
        // `$table["key"] = …` fills a table that lives in a variable.
        let (name, index) = name.split_once('[').unwrap_or((name, ""));
        let plain_index = index.is_empty() || index.ends_with(']') && !index.contains("].");
        plain_index && !name.is_empty() && name.chars().all(is_name) && known::may_be_set(name)
    })
}

fn harm_of_method(name: &str) -> Risk {
    if ["delete", "remove", "clear", "empty"].iter().any(|w| name.contains(w)) {
        Delete
    } else if ["send", "upload", "post"].iter().any(|w| name.contains(w)) {
        Send
    } else {
        Command
    }
}

// ---------------------------------------------------------------- variables and strings

impl Reader<'_> {
    /// `$name`, `$env:NAME`, `${name}`, `$(…)`. A lonely `$` is just a sign.
    fn variable(&mut self) -> Read<()> {
        self.take('$')?;
        match self.peek() {
            Some('(') => {
                self.at += 1;
                self.script(Some(')'))
            }
            Some('{') => {
                self.at += 1;
                let name: String = self.text[self.at..].iter().take_while(|c| **c != '}').collect();
                self.at += name.chars().count();
                self.take('}')?;
                self.check_variable(&name)
            }
            Some('$' | '?' | '^') => {
                self.at += 1;
                Ok(())
            }
            Some(c) if is_name(c) => {
                let start = self.at;
                self.name();
                if self.peek() == Some(':') && self.after(1).is_some_and(is_name) {
                    self.at += 1;
                    self.name();
                }
                if matches!(self.peek(), Some('?' | ':')) {
                    // PowerShell takes these signs as part of the name.
                    return Err(Lost);
                }
                let name: String = self.text[start..self.at].iter().collect();
                self.check_variable(&name)
            }
            _ => Ok(()),
        }
    }

    fn check_variable(&mut self, name: &str) -> Read<()> {
        let small = name.to_lowercase();
        let Some((place, name)) = small.split_once(':') else { return Ok(()) };
        match place {
            "script" | "global" | "local" | "private" | "using" | "variable" => Ok(()),
            "env" => {
                if !known::harmless_environment(name) {
                    self.harms.add(Security);
                }
                Ok(())
            }
            // `${C:\file.txt}` reads a file.
            _ => Err(Lost),
        }
    }

    fn string(&mut self) -> Read<Arg> {
        let single = self.next_is(is_single_quote);
        let is_end: fn(char) -> bool = if single { is_single_quote } else { is_double_quote };
        self.at += 1;
        let mut arg = Arg::default();
        loop {
            let c = self.peek().ok_or(Lost)?;
            if !is_end(c) {
                self.string_part(c, single, &mut arg)?;
                continue;
            }
            self.at += 1;
            if !self.next_is(is_end) {
                return Ok(arg);
            }
            // Two in a row stand for one.
            arg.text.push(c);
            self.at += 1;
        }
    }

    /// `@"` … `"@`, which only ends at the start of a line.
    fn string_over_lines(&mut self) -> Read<String> {
        let single = self.after(1).is_some_and(is_single_quote);
        self.at += 2;
        while self.next_is(is_space) {
            self.at += 1;
        }
        if !self.next_is(is_line_end) {
            return Err(Lost);
        }
        let mut arg = Arg::default();
        loop {
            let c = self.peek().ok_or(Lost)?;
            let line_starts = self.text[self.at - 1] == '\n';
            let closes = if single { is_single_quote(c) } else { is_double_quote(c) };
            if line_starts && closes && self.after(1) == Some('@') {
                self.at += 2;
                return Ok(arg.text);
            }
            self.string_part(c, single, &mut arg)?;
        }
    }

    fn string_part(&mut self, c: char, single: bool, arg: &mut Arg) -> Read<()> {
        match c {
            '`' if !single => {
                arg.text.push(self.after(1).ok_or(Lost)?);
                self.at += 2;
            }
            '$' if !single => {
                let start = self.at;
                self.variable()?;
                arg.text.extend(&self.text[start..self.at]);
                arg.dynamic |= self.at > start + 1;
            }
            c => {
                arg.text.push(c);
                self.at += 1;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- the judgement

impl Reader<'_> {
    fn judge(&mut self, name: &str, args: &[Arg]) -> Read<()> {
        let full = known::full_name(name);
        let words: Vec<String> = args.iter().map(|a| a.text.to_lowercase()).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match full {
            "invoke-expression" => return self.judge_text(args),
            "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe" => return self.judge_other_powershell(args),
            "cmd" | "cmd.exe" => self.judge_cmd(args),
            "new-object" => self.judge_new_object(args),
            // Goes to another folder.
            "cd.." | r"cd\" => {}
            drive if matches!(drive.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic()) => {}
            full if known::only_reads(full) => self.judge_reading(full, args, &words),
            full if is_verb_and_noun(full) => self.harms.add(harm_of_command(full, &words)),
            full => self.judge_program(full, args, &words),
        }
        Ok(())
    }

    /// Commands that only read, unless they are asked to do it on another computer.
    fn judge_reading(&mut self, command: &str, args: &[Arg], words: &[&str]) {
        const ELSEWHERE: &[&str] = &[
            "-computername", "-cimsession", "-credential", "-session", "-asjob", "-online", "-outvariable", "-ov", "-pipelinevariable", "-pv", "-errorvariable",
            "-ev", "-warningvariable", "-wv", "-informationvariable", "-iv",
        ];
        let asks_elsewhere = args.iter().filter(|a| a.is_switch()).any(|a| {
            let small = a.text.to_lowercase();
            let switch = small.split(':').next().unwrap_or_default();
            // PowerShell takes any beginning of a name: -comp, -cred.
            ELSEWHERE.iter().any(|e| *e == switch || switch.len() >= 4 && e.starts_with(switch))
        });
        let block_from_elsewhere = matches!(command, "where-object" | "measure-command") && args.first().is_some_and(|a| a.dynamic && !a.block);
        let is_short = |w: &&str| w.starts_with('-') || w.len() <= 40 && w.split('.').all(|part| part.len() <= 20);
        let asks_the_internet = matches!(command, "test-connection" | "resolve-dnsname" | "test-netconnection")
            && (args.iter().any(|a| a.dynamic) || !words.iter().all(is_short));
        // Asking for this list makes Windows repair every installed program.
        let repairs = words.iter().any(|w| w.contains("win32_product"));
        if asks_elsewhere || block_from_elsewhere || asks_the_internet || repairs {
            self.harms.add(Command);
        }
        if command == "foreach-object"
            && let Some(method) = args.iter().find(|a| !a.is_switch() && !a.block && !known::harmless_member(&a.text.to_lowercase()))
        {
            self.harms.add(harm_of_method(&method.text.to_lowercase()));
        }
    }

    fn judge_new_object(&mut self, args: &[Arg]) {
        let is_short_for = |switch: &str, full: &str| full.starts_with(&switch.to_lowercase());
        let harmless_type = args.iter().find(|a| !a.is_switch()).is_some_and(|a| !a.dynamic && known::harmless_type(&known::type_name(&a.text)));
        let harmless_switches =
            args.iter().filter(|a| a.is_switch()).all(|a| ["-typename", "-argumentlist", "-property"].iter().any(|full| is_short_for(&a.text, full)));
        if !harmless_type || !harmless_switches {
            self.harms.add(Command);
        }
    }

    fn judge_program(&mut self, name: &str, args: &[Arg], words: &[&str]) {
        let bare = name.strip_prefix(r"c:\windows\system32\").unwrap_or(name);
        let bare = bare.strip_suffix(".exe").or_else(|| bare.strip_suffix(".com")).unwrap_or(bare);
        // A variable may hold any option, so only programs without a harmful one get by.
        let dynamic_is_fine = matches!(bare, "where" | "findstr" | "tree" | "fc" | "more" | "grep" | "head" | "tail" | "wc");
        let plain_words: Vec<&str> = args.iter().map(|a| a.text.as_str()).collect();
        let readable = dynamic_is_fine || !args.iter().any(|a| a.dynamic);
        if !readable || !programs::only_reads(bare, &plain_words) {
            self.harms.add(programs::harm(bare, words));
        }
    }

    /// `Invoke-Expression "text"`
    fn judge_text(&mut self, args: &[Arg]) -> Read<()> {
        match args {
            [text] if !text.dynamic && !text.is_switch() => {
                self.harms.join(judge_nested(&text.text, self.depth + 1));
                Ok(())
            }
            _ => Err(Lost),
        }
    }

    /// `powershell -NoProfile -Command "…"` and `-EncodedCommand …`
    fn judge_other_powershell(&mut self, args: &[Arg]) -> Read<()> {
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            if arg.block {
                // Its content was read already.
                continue;
            }
            if arg.dynamic {
                return Err(Lost);
            }
            if !arg.is_switch() {
                return self.judge_words(std::iter::once(arg).chain(rest));
            }
            let switch = arg.text.to_lowercase();
            match switch.as_str() {
                "-noprofile" | "-nop" | "-noninteractive" | "-noni" | "-nologo" | "-nol" | "-sta" | "-mta" | "-version" | "--version" => {}
                "-command" | "-c" => return self.judge_words(rest),
                "-executionpolicy" | "-ep" | "-ex" | "-exec" | "-windowstyle" | "-w" | "-inputformat" | "-outputformat" => {
                    rest.next();
                }
                switch if switch == "-ec" || "-encodedcommand".starts_with(switch) => {
                    let text = rest.next().and_then(|a| decode(&a.text)).ok_or(Lost)?;
                    self.harms.join(judge_nested(&text, self.depth + 1));
                    return Ok(());
                }
                _ => return Err(Lost),
            }
        }
        Ok(())
    }

    /// Words that another PowerShell will read as one command.
    fn judge_words<'a>(&mut self, words: impl Iterator<Item = &'a Arg>) -> Read<()> {
        let words: Vec<&Arg> = words.collect();
        if words.iter().any(|a| a.dynamic && !a.block) {
            return Err(Lost);
        }
        let text = words.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ");
        self.harms.join(judge_nested(&text, self.depth + 1));
        Ok(())
    }

    /// `cmd /c dir`
    fn judge_cmd(&mut self, args: &[Arg]) {
        let text = match args {
            [first, rest @ ..] if first.text.eq_ignore_ascii_case("/c") && !rest.iter().any(|a| a.dynamic) => {
                rest.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ")
            }
            _ => return self.harms.add(Command),
        };
        text.split_whitespace().for_each(|word| self.note(word));
        if !programs::cmd_only_reads(&text) {
            self.harms.add(Command);
            self.harms.join(rough_look(&text));
        }
    }
}

/// `Get-Date`, the way PowerShell names its commands. One program does it too.
fn is_verb_and_noun(name: &str) -> bool {
    name.contains('-') && !name.contains(['\\', '/', '.']) && name != "nvidia-smi"
}

/// Commands whose harm depends on how they are used.
fn harm_of_command(command: &str, words: &[&str]) -> Risk {
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let mentions = |list: &[&str]| words.iter().any(|w| list.iter().any(|part| w.contains(part)));
    match command {
        "invoke-webrequest" | "invoke-restmethod" => {
            let sends = words.iter().any(|w| ["-body", "-infile", "-form"].iter().any(|s| w.starts_with(s))) || has(&["post", "put", "patch", "delete"]);
            if sends { Send } else { Command }
        }
        "start-process" if has(&["runas"]) => Security,
        "stop-service" | "set-service" | "stop-process" if has(&["windefend", "mpssvc", "wscsvc", "wuauserv", "msmpeng", "sense"]) => Security,
        "new-itemproperty" | "set-itemproperty" | "remove-itemproperty"
            if mentions(&["policies", "defender", r"currentversion\run", "winlogon", "firewall", "enablelua"]) =>
        {
            Security
        }
        command => known::harm(command),
    }
}

/// The text inside `-EncodedCommand`: base64 over UTF-16.
fn decode(text: &str) -> Option<String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()?;
    let (units, rest) = bytes.as_chunks();
    let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    if rest.is_empty() { String::from_utf16(&units).ok() } else { None }
}

//! What a model writes: one step per line. This file knows the grammar, both ways, and how
//! much harm each kind of line can do.
//!
//! Lines are read while they are being written. The first step of an answer runs long before
//! the last one is there.

use std::fmt;

use glider_core::{Button, DrawWith, Kind, Sound, WindowOp};
use serde_json::Value;

use crate::sketch::Sketch;

/// The thing a line is about.
#[derive(Clone, Debug, PartialEq)]
pub enum On {
    /// `14`: a number from the control list.
    Row(u32),
    /// `"Save"`, `button "Save"`, `"Save"#2`: by name. Must fit exactly one control, or the line fails.
    Name { name: String, kind: Option<Kind>, nth: Option<u8> },
    /// `@734,144`: a place in the last picture the model was sent, in that picture's pixels.
    Spot(i32, i32),
    /// `it`: what the condition of this very line has just found.
    It,
}

/// `@x,y,w,h` in the last picture's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Something code can check without a model.
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// `14 = "text"`
    Value(On, String),
    /// `14 on`, `14 off`, `14 open`, `14 closed`, `14 enabled`, `14 gone`, `14 there`
    State(On, State),
    /// `window "Save as"`
    Window(String),
    /// `text "Saved"`: a control with these words is in the list.
    Text(String),
    /// `changed 14`, `changed @x,y,w,h`
    Changed(Where),
    /// `still`: nothing moves any more.
    Still,
    /// `color #2a6cff in @x,y,w,h`
    Color { rgb: [u8; 3], part: Part },
    /// `after 5s`, `after 10m`, `after 2h`
    After(f32),
    /// `at 18:30`, on the user's own clock.
    At { hour: u8, minute: u8 },
    /// `time "tomorrow at nine"`: the user's own words, from which code works out the moment.
    Time(String),
    /// `clap`, `snap`
    Sound(Sound),
    /// `user 14`: the user pressed it. For teaching.
    User(On),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    Open,
    Closed,
    Enabled,
    Gone,
    There,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Where {
    On(On),
    Part(Part),
}

/// A note on top of the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Arrow { to: On, label: Option<String> },
    Circle { on: On, label: Option<String> },
    Underline { on: On },
    Spotlight { on: On },
    Step { n: u8, on: On, text: Option<String> },
    Bubble { text: String, near: Option<On> },
    Style { bubble: Option<String>, ink: Option<String>, size: Option<f32> },
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// `name` is what the model believes to be there. Only for a bare place, `press @734,144 "Send"`.
    Press { on: On, name: Option<String>, button: Button, times: u8, hold: Vec<String> },
    /// Glider's own pointer goes there. Nothing is pressed.
    Point { on: On },
    /// Puts text into a field, replacing what was there.
    Set { on: On, text: String },
    /// Types where the cursor is.
    Type { text: String },
    Key { combo: String, times: u8 },
    Choose { on: On, option: String },
    Toggle { on: On, to: Option<bool> },
    Drag { path: Vec<On>, hold: Vec<String> },
    Scroll { on: Option<On>, down: i32, right: i32 },
    Open { what: String },
    Window { name: String, op: WindowOp },
    /// Any tool of any deck: files, commands, clipboard, web, painting, expert programs.
    Use { tool: String, input: Value },
    Help { topic: String },
    Expect { cond: Cond },
    Until { cond: Cond, step: Option<Box<Line>> },
    When { cond: Cond, step: Box<Line>, always: bool },
    Each { name: String, step: Box<Line> },
    Look { at: Option<Where> },
    Find { words: String },
    Show { note: Note },
    Draw { svg: String, at: Option<Part>, with: DrawWith },
    Say { text: String },
    Ask { text: String, choices: Vec<String> },
    /// The user's sentence as it was meant, where the ear got words wrong. It is shown, and allows nothing.
    Heard { text: String },
    /// Something the user wants to be remembered after this task.
    Remember { what: String },
    /// He wants to speak another language from now on.
    Language { name: String },
    /// Only as the step of a rule: tells the model that it happened.
    Wake { why: String },
    Hard { why: String },
    Skip,
    /// The user is done with Glider for now.
    Sleep,
    Done { text: String },
    /// `!` before a line: the model believes that this needs the user's word.
    Careful(Box<Line>),
}

/// A line that cannot be carried out, with one corrected example for the model.
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    pub line: String,
    pub why: String,
}

/// How much harm a line can do if the words turn out differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Looks, points, scrolls, opens, brings forward, changes tab, draws.
    Harmless,
    /// Changes something that this very step can put back.
    Undoable,
    /// Everything else, and everything in doubt.
    Lasting,
}

/// How far a line reaches. `kind` is what the control really is, if it is known.
pub fn reach(line: &Line, kind: Option<Kind>) -> Reach {
    match line {
        Line::Press { button: Button::Left, hold, .. } if hold.is_empty() => match kind {
            Some(Kind::Tab | Kind::TreeItem | Kind::Edit | Kind::Heading | Kind::Combo) => Reach::Harmless,
            _ => Reach::Lasting,
        },
        // Sound, light and colours are put back as easily as they are changed.
        Line::Use { tool, input } if tool == "pc" && matches!(input["do"].as_str(), Some("volume" | "mute" | "unmute" | "brightness" | "dark" | "play" | "pause" | "next" | "previous")) => Reach::Undoable,
        Line::Press { .. } | Line::Type { .. } | Line::Drag { .. } | Line::Use { .. } | Line::Careful(_) | Line::Remember { .. } => Reach::Lasting,
        Line::Set { .. } | Line::Choose { .. } | Line::Toggle { .. } => Reach::Undoable,
        // A picture costs a little of the user's plan, so half a sentence is not enough for it.
        Line::Draw { with: DrawWith::Brush, .. } => Reach::Undoable,
        Line::Key { combo, .. } => match combo.to_lowercase().as_str() {
            "pagedown" | "pageup" | "home" | "end" | "up" | "down" | "left" | "right" | "tab" | "shift+tab" | "escape" | "esc" | "ctrl+tab" | "ctrl+shift+tab"
            | "ctrl+f" | "ctrl+t" | "ctrl+l" | "f5" | "ctrl+home" | "ctrl+end" | "alt+right" | "ctrl+1" | "ctrl+2" | "ctrl+3" | "ctrl+4" | "ctrl+5" | "ctrl+6" | "ctrl+7" | "ctrl+8" | "ctrl+9"
            | "ctrl+plus" | "ctrl+minus" | "ctrl+0" => Reach::Harmless,
            "alt+left" | "ctrl+a" | "ctrl+shift+t" | "ctrl+n" => Reach::Undoable,
            // It takes the place of what was copied before.
            "ctrl+c" => Reach::Undoable,
            _ => Reach::Lasting,
        },
        Line::Window { op: WindowOp::Close, .. } => Reach::Lasting,
        Line::Open { what } if starts_a_program_file(what) => Reach::Lasting,
        Line::Each { step, .. } | Line::When { step, .. } | Line::Until { step: Some(step), .. } => reach(step, None),
        _ => Reach::Harmless,
    }
}

/// A downloaded program or script, and not an app, a document or a page.
pub fn starts_a_program_file(what: &str) -> bool {
    let what = what.trim().trim_matches('"').to_lowercase();
    if let Some((_, rest)) = what.split_once("://") {
        // The program itself, and not a page about it. A script ends like many a page, so only the clear ones count.
        let path = rest.split(['?', '#']).next().unwrap_or_default().split_once('/').map_or("", |(_, path)| path);
        return [".exe", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".scr", ".reg", ".msix", ".appx", ".jar", ".hta"].iter().any(|end| path.ends_with(end));
    }
    [".exe", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".js", ".scr", ".reg", ".msix", ".appx", ".lnk", ".jar", ".hta"].iter().any(|end| what.ends_with(end))
}

// ---------------------------------------------------------------- reading

/// Turns pieces of a streamed answer into lines, each as soon as it is complete.
#[derive(Default)]
pub struct Reader {
    rest: String,
    open: Open,
}

/// Something that goes over several lines.
#[derive(Default)]
enum Open {
    #[default]
    Nothing,
    /// `set 14 <<`, then the text, then `>>`.
    Text { head: String, body: String },
    Draw(Sketch),
    /// `use files {` without its end.
    Json(String),
    /// `set 14 "Hi Maya,` and the text goes on in the next line.
    Quote(String),
}

pub type Read = Result<Line, Broken>;

impl Reader {
    pub fn push(&mut self, piece: &str) -> Vec<Read> {
        self.rest.push_str(piece);
        let mut out = Vec::new();
        while let Some(end) = self.rest.find('\n') {
            let line: String = self.rest.drain(..=end).collect();
            self.whole(line.trim_end_matches(['\n', '\r']), &mut out);
        }
        if let Open::Draw(sketch) = &mut self.open
            && !sketch.is_whole()
        {
            // A drawing starts to appear while its line is still being written.
            sketch.add(&std::mem::take(&mut self.rest));
            out.extend(sketch.ready().map(Ok));
            // Only the end mark may still come in pieces.
            if let Some(back) = sketch.give_back() {
                self.rest = back;
            }
        }
        out
    }

    /// The answer is over: whatever is left is the last line. An open quote or block is broken.
    pub fn finish(&mut self) -> Vec<Read> {
        let mut out = Vec::new();
        let rest = std::mem::take(&mut self.rest);
        self.whole(&rest, &mut out);
        match std::mem::take(&mut self.open) {
            Open::Nothing => {}
            Open::Text { head, .. } => out.push(Err(broken(&head, "end the text with >> on a line of its own"))),
            Open::Json(line) => out.push(Err(broken(&line, "the {json} has no end, write: use files {\"do\":\"list\",\"paths\":[\"Desktop\"]}"))),
            Open::Draw(sketch) => out.extend(sketch.finish()),
            // The quote never ended, so each line was one of its own.
            Open::Quote(all) => out.extend(all.lines().map(str::trim).filter(|l| !l.is_empty()).map(read_line)),
        }
        out
    }

    fn whole(&mut self, line: &str, out: &mut Vec<Read>) {
        // A block inside of {json} is often closed together with it.
        let closes_json = |head: &str| of_tool(head).is_some() && matches!(line.trim().replace(' ', "").as_str(), ">>}" | ">>\"}");
        let is_end = line.trim() == ">>" || matches!(&self.open, Open::Text { head, .. } if closes_json(head));
        match &mut self.open {
            Open::Text { head, body } => {
                if is_end {
                    let (head, body) = (std::mem::take(head), std::mem::take(body));
                    self.open = Open::Nothing;
                    let mut text = body.strip_suffix('\n').unwrap_or(&body);
                    if of_tool(&head).is_some() {
                        text = without_fence(text);
                    }
                    out.push(read_line(&format!("{head} {}", Quoted(text))));
                } else {
                    body.push_str(line);
                    body.push('\n');
                }
            }
            Open::Draw(sketch) => {
                if is_end {
                    if let Open::Draw(sketch) = std::mem::take(&mut self.open) {
                        out.extend(sketch.finish());
                    }
                    return;
                }
                sketch.add(line);
                sketch.add("\n");
                out.extend(sketch.ready().map(Ok));
            }
            Open::Json(so_far) => {
                // A line break inside of a text has to be written as \n there, and often is not.
                so_far.push_str(if ends_in_text(so_far) { "\\n" } else { "\n" });
                so_far.push_str(line);
                if json_is_open(so_far) {
                    return;
                }
                let whole = std::mem::take(so_far);
                self.open = Open::Nothing;
                self.start(&whole, out);
            }
            Open::Quote(so_far) => {
                so_far.push('\n');
                so_far.push_str(line);
                if ends_in_text(so_far) {
                    return;
                }
                let whole = std::mem::take(so_far);
                self.open = Open::Nothing;
                out.push(read_line(&whole));
            }
            Open::Nothing => self.start(line, out),
        }
    }

    fn start(&mut self, line: &str, out: &mut Vec<Read>) {
        let line = line.trim();
        // Models like to put fences around things. A lone >> ends a block that was over already.
        if line.is_empty() || line.starts_with("```") || line == ">>" {
            return;
        }
        if let Some((head, first)) = block_of_tool(line) {
            self.open = Open::Text { head, body: first };
            return;
        }
        if let Some(head) = line.strip_suffix("<<") {
            let head = head.trim();
            self.open = match draw_head(head) {
                Some(Ok((at, with))) => Open::Draw(Sketch::new(at, with)),
                Some(Err(e)) => return out.push(Err(e)),
                None => Open::Text { head: head.into(), body: String::new() },
            };
            return;
        }
        if json_is_open(line) {
            self.open = Open::Json(line.into());
            return;
        }
        let verb = line.trim_start_matches(['!', ' ']).split(' ').next().unwrap_or_default();
        if matches!(verb, "set" | "type" | "say") && ends_in_text(line) {
            self.open = Open::Quote(line.into());
            return;
        }
        out.push(read_line(line));
    }
}

/// `use TOOL {` with braces that are still open.
fn json_is_open(line: &str) -> bool {
    let Some(json) = of_tool(line) else { return false };
    let mut values = serde_json::Deserializer::from_str(json).into_iter::<Value>();
    matches!(values.next(), Some(Err(e)) if e.is_eof())
}

/// The JSON and what follows it, if this is `use files {`, or `files {` without the first word.
fn of_tool(line: &str) -> Option<&str> {
    let line = line.trim_start().trim_start_matches('!').trim_start();
    let line = line.strip_prefix("use ").unwrap_or(line);
    let (name, _) = line.split_once('{')?;
    let is_name = !name.trim().is_empty() && name.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    is_name.then(|| &line[name.len()..])
}

/// True if a quote is still open at the end.
fn ends_in_text(json: &str) -> bool {
    let (mut inside, mut escaped) = (false, false);
    for c in json.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = inside,
            '"' => inside = !inside,
            _ => {}
        }
    }
    inside
}

/// Long text of a tool in a block, in each way that models write it: `use expert {"program":"x"} script <<`, the same
/// without `script`, and `use expert {"program":"x","script": <<`. Gives the line in front of the text and the text so far.
fn block_of_tool(line: &str) -> Option<(String, String)> {
    let json = of_tool(line)?;
    let front = &line[..line.len() - json.len()];
    let (head, first) = json.split_once("<<")?;
    if ends_in_text(head) {
        return None;
    }
    let first = first.trim_start().trim_start_matches("```python").trim_start_matches("```").to_string();
    let first = if first.trim().is_empty() { String::new() } else { format!("{first}\n") };
    let head = head.trim_end();
    if let Some(open) = head.strip_suffix(':') {
        // The name of the field is the last text of the JSON, which has no end yet.
        let open = open.trim_end().strip_suffix('"')?;
        let (values, field) = open.rsplit_once('"')?;
        return Some((format!("{front}{}}} {field}", values.trim_end().trim_end_matches(',')), first));
    }
    match head.ends_with('}') {
        true => Some((format!("{front}{head} script"), first)),
        false => Some((format!("{front}{head}"), first)),
    }
}

fn without_fence(text: &str) -> &str {
    let inside = text.trim().strip_prefix("```").and_then(|t| t.strip_suffix("```")).and_then(|t| t.split_once('\n'));
    inside.map_or(text, |(_, t)| t.trim_end())
}

/// `draw @x,y,w,h pencil`. None if it is another word.
fn draw_head(head: &str) -> Option<Result<(Option<Part>, DrawWith), Broken>> {
    let mut c = Cursor(head);
    if !c.eat("draw") {
        return None;
    }
    let (mut at, mut with) = (None, DrawWith::Pen);
    loop {
        if let Some(part) = c.part() {
            at = Some(part);
        } else if c.eat("pen") {
            with = DrawWith::Pen;
        } else if c.eat("pencil") {
            with = DrawWith::Pencil;
        } else if c.eat("brush") {
            with = DrawWith::Brush;
        } else {
            break;
        }
    }
    Some(if c.is_over() { Ok((at, with)) } else { Err(broken(head, "write: draw @100,100,600,400 brush <<")) })
}

fn broken(line: &str, why: &str) -> Broken {
    Broken { line: crate::words::cut(line.lines().next().unwrap_or_default(), 80), why: why.into() }
}

/// Reads one whole line.
pub fn read_line(text: &str) -> Read {
    let mut c = Cursor(text.trim());
    let careful = c.0.starts_with('!');
    c.0 = c.0.trim_start_matches('!');
    let line = c.line().map_err(|why| broken(text, &why))?;
    if !c.is_over() {
        return Err(broken(text, &format!("\"{}\" is too much here, write: {}", crate::words::cut(c.0.trim(), 30), example(&line))));
    }
    Ok(if careful { Line::Careful(Box::new(line)) } else { line })
}

/// The same line the way it should have been written, without private text.
fn example(line: &Line) -> String {
    crate::words::cut(&line.to_string(), 80)
}

type Grammar<T> = Result<T, String>;

/// A place in a line that is being read.
struct Cursor<'a>(&'a str);

const TARGET: &str = "say on what, by number, name or place: 14, \"Save\" or @120,80";

impl<'a> Cursor<'a> {
    fn trim(&mut self) -> &'a str {
        self.0 = self.0.trim_start();
        self.0
    }

    fn is_over(&mut self) -> bool {
        self.trim().is_empty()
    }

    /// The next bare word, without taking it.
    fn peek(&mut self) -> &'a str {
        let rest = self.trim();
        let end = rest.find(|c: char| c.is_whitespace() || is_quote(c)).unwrap_or(rest.len());
        &rest[..end]
    }

    fn word(&mut self) -> Option<&'a str> {
        let word = self.peek();
        self.0 = &self.0[word.len()..];
        Some(word).filter(|w| !w.is_empty())
    }

    /// Takes this word if it is the next one.
    fn eat(&mut self, word: &str) -> bool {
        let is_it = self.peek().trim_end_matches([':', ',']).eq_ignore_ascii_case(word);
        if is_it {
            self.word();
        }
        is_it
    }

    /// Text in quotes. `\n`, `\"` and `\\` mean what they usually do.
    fn text(&mut self) -> Grammar<Option<String>> {
        let rest = self.trim();
        let Some(first) = rest.chars().next().filter(|c| is_quote(*c)) else { return Ok(None) };
        let end_mark = |c: char| if first == '"' { c == '"' } else { matches!(c, '”' | '"') };
        let (mut out, mut escaped) = (String::new(), false);
        for (at, c) in rest.char_indices().skip(1) {
            match c {
                'n' if escaped => out.push('\n'),
                't' if escaped => out.push('\t'),
                c if escaped => {
                    // Windows paths are often written with single backslashes.
                    if !matches!(c, '"' | '\\' | '”') {
                        out.push('\\');
                    }
                    out.push(c);
                }
                '\\' => {
                    escaped = true;
                    continue;
                }
                c if end_mark(c) => {
                    self.0 = &rest[at + c.len_utf8()..];
                    return Ok(Some(out));
                }
                c => out.push(c),
            }
            escaped = false;
        }
        Err("the quote has no end, write: type \"text\"".into())
    }

    fn need_text(&mut self, example: &str) -> Grammar<String> {
        self.text()?.ok_or_else(|| format!("write: {example}"))
    }

    /// Everything that is left, with or without quotes. For words that cannot be mistaken.
    fn rest_text(&mut self) -> Grammar<String> {
        if let Some(text) = self.text()? {
            return Ok(text);
        }
        let rest = self.trim();
        self.0 = "";
        Ok(rest.trim_end().to_string())
    }

    fn numbers(&mut self) -> Option<Vec<i32>> {
        let word = self.peek().strip_prefix('@')?;
        let numbers: Option<Vec<i32>> = word.trim_end_matches(',').split(',').map(|n| n.trim().parse().ok()).collect();
        numbers.filter(|n| n.len() == 2 || n.len() == 4)
    }

    /// Where a picture is: words to search for, a file, or a part of the screen.
    fn source(&mut self) -> Grammar<String> {
        match self.part() {
            Some(p) => Ok(p.to_string()),
            None => self.need_text("like \"Audi R8\""),
        }
    }

    fn part(&mut self) -> Option<Part> {
        let n = self.numbers().filter(|n| n.len() == 4 && n[2] > 0 && n[3] > 0)?;
        self.word();
        Some(Part { x: n[0], y: n[1], w: n[2], h: n[3] })
    }

    fn target(&mut self) -> Grammar<Option<On>> {
        if let Some(n) = self.numbers() {
            self.word();
            // The middle of a part is a place as well.
            return Ok(Some(if n.len() == 2 { On::Spot(n[0], n[1]) } else { On::Spot(n[0] + n[2] / 2, n[1] + n[3] / 2) }));
        }
        let word = self.peek();
        if let Ok(id) = word.trim_matches(['[', ']', ',']).parse() {
            self.word();
            return Ok(Some(On::Row(id)));
        }
        if word == "it" {
            self.word();
            return Ok(Some(On::It));
        }
        let before = self.0;
        let kind = kind(word);
        if kind.is_some() {
            self.word();
        }
        let Some(name) = self.text()? else {
            self.0 = before;
            return Ok(None);
        };
        let mut nth = None;
        if let Some(rest) = self.0.strip_prefix('#') {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            nth = rest[..end].parse().ok().filter(|n| *n > 0);
            self.0 = &rest[end..];
        }
        Ok(Some(On::Name { name, kind, nth }))
    }

    fn need_target(&mut self) -> Grammar<On> {
        self.target()?.ok_or_else(|| TARGET.into())
    }

    fn place(&mut self) -> Grammar<Option<Where>> {
        match self.part() {
            Some(part) => Ok(Some(Where::Part(part))),
            None => Ok(self.target()?.map(Where::On)),
        }
    }

    /// `x3`, `3`
    fn times(&mut self) -> Option<u8> {
        let times = self.peek().trim_start_matches(['x', '×']).parse().ok()?;
        self.word();
        Some(times)
    }

    fn hold(&mut self) -> Vec<String> {
        if !self.eat("with") {
            return Vec::new();
        }
        let keys = self.word().unwrap_or_default();
        keys.split('+').filter(|k| !k.is_empty()).map(str::to_lowercase).collect()
    }

    fn cond(&mut self) -> Grammar<Cond> {
        const WHAT: &str = "write a condition like: text \"Saved\", window \"Save as\", 14 = \"3 mm\", 14 gone, still, after 5s";
        let word = self.peek().to_lowercase();
        let before = self.0;
        self.word();
        match word.as_str() {
            "window" => return Ok(Cond::Window(self.need_text("window \"Save as\"")?)),
            "text" => return Ok(Cond::Text(self.need_text("text \"Saved\"")?)),
            "time" => return Ok(Cond::Time(self.need_text("time \"tomorrow at nine\"")?)),
            "changed" => return Ok(Cond::Changed(self.place()?.ok_or(TARGET)?)),
            "still" => return Ok(Cond::Still),
            "clap" => return Ok(Cond::Sound(Sound::Clap)),
            "snap" => return Ok(Cond::Sound(Sound::Snap)),
            "user" => return Ok(Cond::User(self.need_target()?)),
            "after" => {
                let long = self.word().and_then(seconds).ok_or("write: after 5s, after 10m or after 2h")?;
                return Ok(Cond::After(long));
            }
            "at" => {
                let (hour, minute) = self.word().and_then(clock_time).ok_or("write: at 18:30")?;
                return Ok(Cond::At { hour, minute });
            }
            "color" | "colour" => {
                let rgb = self.word().and_then(colour).ok_or("write: color #2a6cff in @10,10,200,100")?;
                self.eat("in");
                let part = self.part().ok_or("write: color #2a6cff in @10,10,200,100")?;
                return Ok(Cond::Color { rgb, part });
            }
            _ => self.0 = before,
        }
        let on = self.target()?.ok_or(WHAT)?;
        if self.trim().starts_with('=') {
            self.0 = self.0.trim_start_matches('=');
            // `14 = gone` is a state, and only a text has quotes.
            if self.trim().starts_with(is_quote) {
                return Ok(Cond::Value(on, self.need_text("14 = \"3 mm\"")?));
            }
        }
        let state = match self.word().unwrap_or_default().to_lowercase().as_str() {
            "on" => State::On,
            "off" => State::Off,
            "open" => State::Open,
            "closed" => State::Closed,
            "enabled" => State::Enabled,
            "gone" => State::Gone,
            "there" | "" => State::There,
            _ => return Err(WHAT.into()),
        };
        Ok(Cond::State(on, state))
    }

    /// The step behind `do`.
    fn step(&mut self) -> Grammar<Box<Line>> {
        let careful = self.trim().starts_with('!');
        self.0 = self.0.trim_start_matches('!');
        let line = Box::new(self.line()?);
        match *line {
            Line::When { .. } | Line::Until { .. } | Line::Each { .. } => Err("one rule cannot hold another one".into()),
            _ if careful => Ok(Box::new(Line::Careful(line))),
            _ => Ok(line),
        }
    }

    fn need_step(&mut self) -> Grammar<Box<Line>> {
        if !self.eat("do") {
            return Err("write: when text \"Saved\" do press \"Close\"".into());
        }
        self.step()
    }

    fn line(&mut self) -> Grammar<Line> {
        let word = self.word().unwrap_or_default().trim_end_matches(':').to_lowercase();
        Ok(match word.as_str() {
            "press" | "click" => {
                let on = self.need_target()?;
                let name = if matches!(on, On::Spot(..)) { self.text()? } else { None };
                let (mut button, mut times) = (Button::Left, 1);
                match self.peek().to_lowercase().as_str() {
                    "right" => button = Button::Right,
                    "middle" => button = Button::Middle,
                    "double" => times = 2,
                    "triple" => times = 3,
                    _ => return Ok(Line::Press { on, name, button, times, hold: self.hold() }),
                }
                self.word();
                Line::Press { on, name, button, times, hold: self.hold() }
            }
            "point" => Line::Point { on: self.need_target()? },
            "set" => {
                let on = self.need_target()?;
                // `set 14 = "text"` can only mean the same.
                if self.trim().starts_with('=') {
                    self.0 = self.trim().trim_start_matches('=');
                }
                Line::Set { on, text: self.need_text("set 14 \"text\"")? }
            }
            "type" => Line::Type { text: self.need_text("type \"text\"")? },
            "key" | "keys" => {
                let combo = self.word().ok_or("write: key ctrl+s")?.to_lowercase();
                Line::Key { combo, times: self.times().unwrap_or(1).max(1) }
            }
            "choose" => Line::Choose { on: self.need_target()?, option: self.need_text("choose 14 \"option\"")? },
            "toggle" => {
                let on = self.need_target()?;
                let to = if self.eat("on") {
                    Some(true)
                } else if self.eat("off") {
                    Some(false)
                } else {
                    None
                };
                Line::Toggle { on, to }
            }
            "drag" => {
                let mut path = Vec::new();
                while let Some(on) = self.target()? {
                    path.push(on);
                }
                if path.len() < 2 {
                    return Err("write: drag 14 to 20 as: drag 14 20, or drag @10,10 @200,80".into());
                }
                Line::Drag { path, hold: self.hold() }
            }
            "scroll" => self.scroll()?,
            "open" => Line::Open { what: some(self.rest_text()?, "open \"notepad\"")? },
            "window" => {
                let name = self.need_text("window \"Notepad\" front")?;
                let op = match self.word().unwrap_or("front").to_lowercase().as_str() {
                    "front" | "focus" => WindowOp::Focus,
                    "min" | "minimize" => WindowOp::Minimize,
                    "max" | "maximize" => WindowOp::Maximize,
                    "restore" => WindowOp::Restore,
                    "close" => WindowOp::Close,
                    "left" => WindowOp::LeftHalf,
                    "right" => WindowOp::RightHalf,
                    _ => return Err("write: window \"Notepad\" front, min, max, restore, close, left or right".into()),
                };
                Line::Window { name, op }
            }
            "use" => self.tool(None)?,
            "help" => Line::Help { topic: some(self.rest_text()?, "help files")?.to_lowercase() },
            "expect" => Line::Expect { cond: self.cond()? },
            "until" => {
                let cond = self.cond()?;
                Line::Until { cond, step: if self.eat("do") { Some(self.step()?) } else { None } }
            }
            "always" => {
                self.eat("when");
                Line::When { cond: self.cond()?, step: self.need_step()?, always: true }
            }
            "when" => Line::When { cond: self.cond()?, step: self.need_step()?, always: false },
            "every" => {
                let long = self.word().and_then(seconds).ok_or("write: every 5m do look")?;
                Line::When { cond: Cond::After(long), step: self.need_step()?, always: true }
            }
            "each" => Line::Each { name: self.need_text("each \"Delete\" do press it")?, step: self.need_step()? },
            "look" => Line::Look { at: self.place()? },
            "find" => Line::Find { words: some(self.rest_text()?, "find \"words\"")? },
            "paint" => {
                let at = self.part();
                let words = self.need_text("paint \"tabby cat window\" \"what to paint\"")?;
                let what = self.text()?.unwrap_or_else(|| words.clone());
                let mut wish = serde_json::json!({"name": words, "what": what});
                while let Some(field) = ["like", "from"].into_iter().find(|w| self.eat(w)) {
                    wish[field] = self.source()?.into();
                }
                Line::Draw { svg: format!("<svg paint>{wish}</svg>"), at, with: DrawWith::Brush }
            }
            "repaint" => {
                let at = self.part();
                let what = self.need_text("repaint \"the sky is full of stars\"")?;
                let mut wish = serde_json::json!({"name": "", "what": what, "change": true});
                if self.eat("from") {
                    wish["from"] = self.source()?.into();
                }
                Line::Draw { svg: format!("<svg paint>{wish}</svg>"), at, with: DrawWith::Brush }
            }
            "draw" => return Err("write: draw @100,100,600,400 pen <<, then the SVG, then >> on its own line".into()),
            "say" => Line::Say { text: self.need_text("say \"text\"")? },
            "ask" => {
                let text = self.need_text("ask \"question\"")?;
                let mut choices = Vec::new();
                while let Some(choice) = self.text()? {
                    choices.push(choice);
                }
                Line::Ask { text, choices }
            }
            "language" => Line::Language { name: some(self.rest_text()?, "language \"german\"")? },
            "remember" => Line::Remember { what: some(self.rest_text()?, "remember \"what\"")? },
            "heard" => Line::Heard { text: some(self.rest_text()?, "heard \"the whole sentence as it was meant\"")? },
            "wake" => Line::Wake { why: self.rest_text()? },
            "hard" => Line::Hard { why: self.rest_text()? },
            "skip" => Line::Skip,
            "sleep" => Line::Sleep,
            "done" => Line::Done { text: self.rest_text()? },
            "style" => self.style()?,
            // The word in front is easily forgotten, and nothing else looks like this.
            _ if self.trim().starts_with('{') => self.tool(Some(&word))?,
            _ => match self.note(&word)? {
                Some(note) => Line::Show { note },
                None => return Err(format!("there is no line \"{}\", write for example: press 14", crate::words::cut(&word, 20))),
            },
        })
    }

    fn scroll(&mut self) -> Grammar<Line> {
        let on = self.target()?;
        let way = self.word().unwrap_or("down").to_lowercase();
        let far = self.times().map_or(5, i32::from);
        let (down, right) = match way.as_str() {
            "down" => (far, 0),
            "up" => (-far, 0),
            "right" => (0, far),
            "left" => (0, -far),
            _ => return Err("write: scroll down 5".into()),
        };
        Ok(Line::Scroll { on, down, right })
    }

    /// `use files {json}`, `use expert {json} script "text"`: long text need not be inside the JSON.
    fn tool(&mut self, name: Option<&str>) -> Grammar<Line> {
        const EXAMPLE: &str = "write: use files {\"do\":\"list\",\"paths\":[\"Desktop\"]}";
        let tool = name.or_else(|| self.word()).ok_or(EXAMPLE)?.to_string();
        // An example about another tool would only lead away from this one.
        let example = format!("write: use {tool} {{\"name\":\"value\"}}. Long text goes after it: use {tool} {{...}} script <<, the text, then >> on its own line");
        let mut input = Value::Object(Default::default());
        let rest = self.trim();
        if rest.starts_with('{') {
            let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            input = match values.next() {
                Some(Ok(v)) => v,
                Some(Err(e)) => return Err(format!("the {{json}} does not read ({e}), {example}")),
                None => return Err(example),
            };
            self.0 = &rest[values.byte_offset()..];
        }
        if let Some(field) = self.word() {
            input[field] = self.need_text("use expert {\"program\":\"FreeCAD\"} script <<")?.into();
        }
        Ok(Line::Use { tool, input })
    }

    fn style(&mut self) -> Grammar<Line> {
        let (mut bubble, mut ink, mut size) = (None, None, None);
        while let Some(word) = self.word() {
            let value = self.text()?.or_else(|| self.word().map(String::from)).ok_or("write: style bubble #202020 ink white size 1.5")?;
            match word.to_lowercase().as_str() {
                "bubble" => bubble = Some(value),
                "ink" => ink = Some(value),
                "size" => size = value.parse().ok().filter(|s: &f32| (0.3..=6.0).contains(s)),
                _ => return Err("write: style bubble #202020 ink white size 1.5".into()),
            }
        }
        Ok(Line::Show { note: Note::Style { bubble, ink, size } })
    }

    fn note(&mut self, word: &str) -> Grammar<Option<Note>> {
        Ok(Some(match word {
            "arrow" => Note::Arrow { to: self.need_target()?, label: self.text()? },
            "circle" => Note::Circle { on: self.need_target()?, label: self.text()? },
            "underline" => Note::Underline { on: self.need_target()? },
            "spotlight" => Note::Spotlight { on: self.need_target()? },
            "step" => {
                let n = self.times().ok_or("write: step 1 14 \"text\"")?;
                Note::Step { n, on: self.need_target()?, text: self.text()? }
            }
            "bubble" => Note::Bubble { text: self.need_text("bubble \"text\"")?, near: self.target()? },
            "clear" => Note::Clear,
            _ => return Ok(None),
        }))
    }
}

fn some(text: String, example: &str) -> Grammar<String> {
    if text.trim().is_empty() { Err(format!("write: {example}")) } else { Ok(text) }
}

const fn is_quote(c: char) -> bool {
    matches!(c, '"' | '“' | '”')
}

fn kind(word: &str) -> Option<Kind> {
    use Kind::*;
    const ALL: [Kind; 26] = [
        Button, Link, Edit, Text, Check, Radio, Combo, List, Item, Menu, MenuItem, Tab, Tree, TreeItem, Table, Row, Cell, Slider, Spinner, Image, Heading,
        Document, Toolbar, Progress, Group, Other,
    ];
    let word = word.to_lowercase();
    ALL.into_iter().find(|k| k.word() == word).or(match word.as_str() {
        "field" => Some(Edit),
        "check" => Some(Check),
        "combo" => Some(Combo),
        _ => None,
    })
}

/// "5s", "10m", "2h", "90". Zero makes no sense.
fn seconds(word: &str) -> Option<f32> {
    let end = word.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(word.len());
    let number: f32 = word[..end].parse().ok()?;
    let unit = match &word[end..] {
        "" | "s" | "sec" | "secs" => 1.0,
        "ms" => 0.001,
        "m" | "min" | "mins" => 60.0,
        "h" | "hr" => 3600.0,
        _ => return None,
    };
    Some(number * unit).filter(|s| *s > 0.0)
}

/// "18:30", "6:30pm", "6pm"
pub fn clock_time(word: &str) -> Option<(u8, u8)> {
    let word = word.to_lowercase();
    let (digits, half) = match (word.strip_suffix("am"), word.strip_suffix("pm")) {
        (Some(d), _) => (d, Some(0)),
        (_, Some(d)) => (d, Some(12)),
        _ => (word.as_str(), None),
    };
    let (hour, minute) = digits.trim().split_once([':', '.']).unwrap_or((digits.trim(), "0"));
    let (hour, minute): (u8, u8) = (hour.parse().ok()?, minute.parse().ok()?);
    let hour = match half {
        Some(add) if (1..=12).contains(&hour) => hour % 12 + add,
        Some(_) => return None,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some((hour, minute))
}

fn colour(word: &str) -> Option<[u8; 3]> {
    let hex = word.strip_prefix('#')?;
    let number = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
    Some([(number >> 16) as u8, (number >> 8) as u8, number as u8])
}

// ---------------------------------------------------------------- writing

/// Text in quotes, on one line.
struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t"))
    }
}

impl fmt::Display for On {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            On::Row(id) => write!(f, "{id}"),
            On::Name { name, kind, nth } => {
                if let Some(kind) = kind {
                    write!(f, "{} ", kind.word())?;
                }
                write!(f, "{}", Quoted(name))?;
                nth.map_or(Ok(()), |n| write!(f, "#{n}"))
            }
            On::Spot(x, y) => write!(f, "@{x},{y}"),
            On::It => f.write_str("it"),
        }
    }
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{},{},{},{}", self.x, self.y, self.w, self.h)
    }
}

impl fmt::Display for Where {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Where::On(on) => on.fmt(f),
            Where::Part(part) => part.fmt(f),
        }
    }
}

impl fmt::Display for Cond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cond::Value(on, text) => write!(f, "{on} = {}", Quoted(text)),
            Cond::State(on, state) => {
                let word = match state {
                    State::On => "on",
                    State::Off => "off",
                    State::Open => "open",
                    State::Closed => "closed",
                    State::Enabled => "enabled",
                    State::Gone => "gone",
                    State::There => "there",
                };
                write!(f, "{on} {word}")
            }
            Cond::Window(name) => write!(f, "window {}", Quoted(name)),
            Cond::Text(words) => write!(f, "text {}", Quoted(words)),
            Cond::Changed(what) => write!(f, "changed {what}"),
            Cond::Still => f.write_str("still"),
            Cond::Color { rgb: [r, g, b], part } => write!(f, "color #{r:02x}{g:02x}{b:02x} in {part}"),
            Cond::After(long) => write!(f, "after {long}s"),
            Cond::At { hour, minute } => write!(f, "at {hour}:{minute:02}"),
            Cond::Time(words) => write!(f, "time {}", Quoted(words)),
            Cond::Sound(Sound::Clap) => f.write_str("clap"),
            Cond::Sound(Sound::Snap) => f.write_str("snap"),
            Cond::User(on) => write!(f, "user {on}"),
        }
    }
}

fn label(f: &mut fmt::Formatter<'_>, text: &Option<String>) -> fmt::Result {
    text.as_ref().map_or(Ok(()), |t| write!(f, " {}", Quoted(t)))
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Note::Arrow { to, label: text } => write!(f, "arrow {to}").and_then(|()| label(f, text)),
            Note::Circle { on, label: text } => write!(f, "circle {on}").and_then(|()| label(f, text)),
            Note::Underline { on } => write!(f, "underline {on}"),
            Note::Spotlight { on } => write!(f, "spotlight {on}"),
            Note::Step { n, on, text } => write!(f, "step {n} {on}").and_then(|()| label(f, text)),
            Note::Bubble { text, near } => {
                write!(f, "bubble {}", Quoted(text))?;
                near.as_ref().map_or(Ok(()), |on| write!(f, " {on}"))
            }
            Note::Style { bubble, ink, size } => {
                f.write_str("style")?;
                for (name, value) in [("bubble", bubble), ("ink", ink)] {
                    if let Some(value) = value {
                        write!(f, " {name} {}", Quoted(value))?;
                    }
                }
                size.map_or(Ok(()), |s| write!(f, " size {s}"))
            }
            Note::Clear => f.write_str("clear"),
        }
    }
}

fn with(f: &mut fmt::Formatter<'_>, hold: &[String]) -> fmt::Result {
    if hold.is_empty() { Ok(()) } else { write!(f, " with {}", hold.join("+")) }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Line::Press { on, name, button, times, hold } => {
                write!(f, "press {on}")?;
                if let Some(name) = name {
                    write!(f, " {}", Quoted(name))?;
                }
                match (button, times) {
                    (Button::Right, _) => f.write_str(" right")?,
                    (Button::Middle, _) => f.write_str(" middle")?,
                    (_, 2) => f.write_str(" double")?,
                    (_, 3..) => f.write_str(" triple")?,
                    _ => {}
                }
                with(f, hold)
            }
            Line::Point { on } => write!(f, "point {on}"),
            Line::Set { on, text } => write!(f, "set {on} {}", Quoted(text)),
            Line::Type { text } => write!(f, "type {}", Quoted(text)),
            Line::Key { combo, times: 1 } => write!(f, "key {combo}"),
            Line::Key { combo, times } => write!(f, "key {combo} x{times}"),
            Line::Choose { on, option } => write!(f, "choose {on} {}", Quoted(option)),
            Line::Toggle { on, to } => match to {
                Some(true) => write!(f, "toggle {on} on"),
                Some(false) => write!(f, "toggle {on} off"),
                None => write!(f, "toggle {on}"),
            },
            Line::Drag { path, hold } => {
                f.write_str("drag")?;
                for on in path {
                    write!(f, " {on}")?;
                }
                with(f, hold)
            }
            Line::Scroll { on, down, right } => {
                f.write_str("scroll")?;
                if let Some(on) = on {
                    write!(f, " {on}")?;
                }
                match (*down, *right) {
                    (0, r) if r < 0 => write!(f, " left {}", -r),
                    (0, r) => write!(f, " right {r}"),
                    (d, _) if d < 0 => write!(f, " up {}", -d),
                    (d, _) => write!(f, " down {d}"),
                }
            }
            Line::Open { what } => write!(f, "open {}", Quoted(what)),
            Line::Window { name, op } => {
                let op = match op {
                    WindowOp::Focus => "front",
                    WindowOp::Minimize => "min",
                    WindowOp::Maximize => "max",
                    WindowOp::Restore => "restore",
                    WindowOp::Close => "close",
                    WindowOp::LeftHalf => "left",
                    WindowOp::RightHalf => "right",
                };
                write!(f, "window {} {op}", Quoted(name))
            }
            Line::Use { tool, input } => write!(f, "use {tool} {input}"),
            Line::Help { topic } => write!(f, "help {topic}"),
            Line::Expect { cond } => write!(f, "expect {cond}"),
            Line::Until { cond, step } => {
                write!(f, "until {cond}")?;
                step.as_ref().map_or(Ok(()), |s| write!(f, " do {s}"))
            }
            Line::When { cond, step, always } => write!(f, "{}when {cond} do {step}", if *always { "always " } else { "" }),
            Line::Each { name, step } => write!(f, "each {} do {step}", Quoted(name)),
            Line::Look { at } => {
                f.write_str("look")?;
                at.as_ref().map_or(Ok(()), |a| write!(f, " {a}"))
            }
            Line::Find { words } => write!(f, "find {}", Quoted(words)),
            Line::Show { note } => note.fmt(f),
            Line::Draw { svg, at, with } => {
                f.write_str("draw")?;
                if let Some(at) = at {
                    write!(f, " {at}")?;
                }
                let with = match with {
                    DrawWith::Pen => "pen",
                    DrawWith::Pencil => "pencil",
                    DrawWith::Brush => "brush",
                };
                write!(f, " {with} <<\n{svg}\n>>")
            }
            Line::Say { text } => write!(f, "say {}", Quoted(text)),
            Line::Ask { text, choices } => {
                write!(f, "ask {}", Quoted(text))?;
                choices.iter().try_for_each(|c| write!(f, " {}", Quoted(c)))
            }
            Line::Language { name } => write!(f, "language {}", Quoted(name)),
            Line::Remember { what } => write!(f, "remember {}", Quoted(what)),
            Line::Heard { text } => write!(f, "heard {}", Quoted(text)),
            Line::Wake { why } => write!(f, "wake {}", Quoted(why)),
            Line::Hard { why } => write!(f, "hard {}", Quoted(why)),
            Line::Skip => f.write_str("skip"),
            Line::Sleep => f.write_str("sleep"),
            Line::Done { text } => write!(f, "done {}", Quoted(text)),
            Line::Careful(line) => write!(f, "!{line}"),
        }
    }
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;

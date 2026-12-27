//! Cleaning up the words programs use, and finding what somebody meant by a few of them.

/// Names longer than this are cut. A control that carries a whole page of text
/// would otherwise fill the memory and the model's budget.
const LONGEST_NAME: usize = 500;

/// One clean line: no icon-font letters, no invisible marks, single spaces.
pub fn tidy(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(LONGEST_NAME));
    let mut gap = false;
    let mut length = 0;
    for c in raw.chars() {
        if is_invisible(c) {
            continue;
        }
        if c.is_whitespace() || c.is_control() {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(' ');
            gap = false;
        }
        out.push(c);
        length += 1;
        if length >= LONGEST_NAME {
            out.push('…');
            break;
        }
    }
    out
}

/// Letters that draw an icon or steer text direction. They mean nothing to a reader.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{10FFFF}'
        | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}'
        | '\u{FEFF}' | '\u{00AD}' | '\u{FFFC}')
}

/// True if there is something to read: a letter or a digit, not only dots and bars.
pub fn says_something(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Lower case words with everything else turned into single spaces.
/// Plus and hash stay, or "Notepad++" and "Notepad" would be the same program.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '+' || c == '#' {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') && c != '\'' && c != '’' {
            out.push(' ');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Browsers end the name of a tab with " - Memory usage - 24.5 MB". The number is never
/// the same twice, so every reading would look like a change.
pub fn without_memory_use(tab: &str) -> &str {
    let is_size = |s: &str| {
        let (number, unit) = s.split_once([' ', '\u{a0}']).unwrap_or((s, ""));
        matches!(unit, "KB" | "MB" | "GB") && number.starts_with(|c: char| c.is_ascii_digit())
    };
    match tab.rsplit_once(" - ") {
        Some((rest, size)) if is_size(size) => rest.rsplit_once(" - ").map_or(rest, |(name, _)| name),
        _ => tab,
    }
}

/// Words made from the name a programmer gave a control: "btnSaveAs" becomes "save as".
/// `None` when it looks made up by a machine.
pub fn from_program_name(id: &str) -> Option<String> {
    const FILLER: [&str; 22] = [
        "btn", "button", "txt", "text", "textbox", "lbl", "label", "chk", "checkbox", "cmd", "img", "image", "ico", "icon",
        "ctrl", "control", "id", "part", "root", "item", "view", "element",
    ];
    let digits = id.chars().filter(char::is_ascii_digit).count();
    if id.is_empty() || id.len() > 48 || digits > 2 || id.contains(':') {
        return None;
    }
    let words: Vec<String> = split_words(id).into_iter().filter(|w| !FILLER.contains(&w.as_str())).collect();
    let readable = words.iter().any(|w| w.len() >= 3 && w.chars().any(|c| "aeiouy".contains(c)));
    readable.then(|| words.join(" "))
}

/// Splits "saveAsPDF_now" into "save", "as", "pdf", "now".
fn split_words(id: &str) -> Vec<String> {
    let letters: Vec<char> = id.chars().collect();
    let mut words = vec![String::new()];
    for (n, &c) in letters.iter().enumerate() {
        let before = n.checked_sub(1).map(|p| letters[p]);
        let after = letters.get(n + 1);
        let new_word = !c.is_alphanumeric()
            || (c.is_uppercase()
                && (before.is_some_and(char::is_lowercase)
                    || (before.is_some_and(char::is_uppercase) && after.is_some_and(|a| a.is_lowercase()))));
        if new_word {
            words.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// How well `candidate` fits what was asked for: 0 is not at all, 100 is the same words.
pub fn fit(asked: &str, candidate: &str) -> u32 {
    let (asked, candidate) = (plain(asked), plain(candidate));
    if asked.is_empty() || candidate.is_empty() {
        return 0;
    }
    if asked == candidate {
        return 100;
    }
    let a: Vec<&str> = asked.split(' ').collect();
    let c: Vec<&str> = candidate.split(' ').collect();
    let base = fit_words(&asked, &a, &candidate, &c);
    // Of two equally good fits the one with fewer extra words is what was meant.
    let extra = c.len().saturating_sub(a.len()).min(5) as u32;
    if base == 0 { 0 } else { base - extra }
}

fn fit_words(asked: &str, a: &[&str], candidate: &str, c: &[&str]) -> u32 {
    let (asked_joined, joined) = (a.concat(), c.concat());
    if asked_joined == joined {
        return 97;
    }
    if c.starts_with(a) {
        return 92;
    }
    if c.windows(a.len()).any(|run| run == a) {
        return 86;
    }
    if a.iter().all(|w| c.contains(w)) {
        return 80;
    }
    if a.iter().all(|w| c.iter().any(|k| k.starts_with(w))) {
        return 72;
    }
    if covers(a, c) {
        return 66;
    }
    if asked.chars().count() >= 3 && (candidate.contains(asked) || joined.contains(&asked_joined)) {
        return 60;
    }
    if a.iter().all(|w| c.iter().any(|k| nearly(w, k))) {
        return 50;
    }
    0
}

/// Every asked word starts a word of the candidate, or is made of the first letters
/// of several: "vs code" covers "visual studio code".
fn covers(asked: &[&str], candidate: &[&str]) -> bool {
    let mut left = candidate;
    asked.iter().all(|word| {
        // The earliest place is always the best one: it leaves the most for the next word.
        let end = (0..left.len()).filter_map(|start| Some(start + stands_for(word, &left[start..])?)).min();
        left = end.map_or(&[], |end| &left[end..]);
        end.is_some()
    })
}

/// How many words, from the first one on, the asked word stands for.
fn stands_for(asked: &str, words: &[&str]) -> Option<usize> {
    let letters = asked.chars().count();
    let are_initials = || {
        (2..=5).contains(&letters) && words.len() >= letters && asked.chars().zip(words).all(|(letter, word)| word.starts_with(letter))
    };
    if words.first()?.starts_with(asked) { Some(1) } else { are_initials().then_some(letters) }
}

/// The same word with a small typing mistake in it.
fn nearly(asked: &str, word: &str) -> bool {
    let length = asked.chars().count();
    let allowed = match length {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    mistakes(asked, word, allowed) <= allowed
}

/// How many letters are missing, extra, wrong or swapped. Stops counting above `enough`.
fn mistakes(a: &str, b: &str, enough: usize) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > enough {
        return enough + 1;
    }
    let mut older: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let wrong = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j - 1] + wrong).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(older[j - 2] + 1);
            }
        }
        older = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

/// The one candidate that was meant, or several that fit equally well.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    One(usize),
    Several(Vec<usize>),
    Nothing,
}

pub fn pick<S: AsRef<str>>(asked: &str, candidates: &[S]) -> Found {
    let scores: Vec<u32> = candidates.iter().map(|c| fit(asked, c.as_ref())).collect();
    let best = scores.iter().copied().max().unwrap_or(0);
    if best == 0 {
        return Found::Nothing;
    }
    let winners: Vec<usize> = (0..scores.len()).filter(|&n| scores[n] == best).collect();
    match winners[..] {
        [only] => Found::One(only),
        // The same words twice is one choice shown twice, not a riddle.
        [first, ..] if best == 100 => Found::One(first),
        _ => Found::Several(winners),
    }
}

/// Search words, ready to be tried on many controls.
pub struct Search {
    words: Vec<String>,
    /// The same without words like "button" or "field", which describe the control
    /// and are usually not written on it.
    core: Vec<String>,
}

impl Search {
    pub fn new(find: &str) -> Search {
        const DESCRIBING: [&str; 21] = [
            "button", "link", "field", "box", "input", "textbox", "checkbox", "tick", "dropdown", "menu", "tab", "icon", "the", "a",
            "an", "option", "item", "text", "label", "edit", "control",
        ];
        let words: Vec<String> = plain(find).split(' ').filter(|w| !w.is_empty()).map(str::to_owned).collect();
        let core: Vec<String> = words.iter().filter(|w| !DESCRIBING.contains(&w.as_str())).cloned().collect();
        Search { core: if core.is_empty() { words.clone() } else { core }, words }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// 3 for all words, 2 for all but the describing ones, 1 with small typing mistakes, 0 for no.
    pub fn hits(&self, text: &str) -> u8 {
        let text = plain(text);
        if self.is_empty() || text.is_empty() {
            return 0;
        }
        let all_in = |words: &[String]| words.iter().all(|w| text.contains(w.as_str()));
        if all_in(&self.words) {
            3
        } else if all_in(&self.core) {
            2
        } else {
            u8::from(self.core.iter().all(|w| text.split(' ').any(|t| nearly(w, t))))
        }
    }
}

/// True if two names say the same apart from numbers: "Inbox (3)" and "Inbox (4)",
/// or "2 minutes ago" and "3 minutes ago".
pub fn same_apart_from_numbers(a: &str, b: &str) -> bool {
    let bare = |s: &str| plain(s).split(' ').filter(|w| !w.chars().any(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(" ");
    a == b || bare(a) == bare(b)
}

/// True if every word of `before` is in `now` as well. Both are plain words.
pub fn still_says(before: &str, now: &str) -> bool {
    let now: Vec<&str> = now.split(' ').collect();
    before.split(' ').all(|word| now.contains(&word))
}

/// True if at least half of the words of the shorter name are in the other one.
pub fn mostly_same(a: &str, b: &str) -> bool {
    if same_apart_from_numbers(a, b) {
        return true;
    }
    let (a, b) = (plain(a), plain(b));
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split(' ').collect(), b.split(' ').collect());
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let shared = short.iter().filter(|w| !w.is_empty() && long.contains(w)).count();
    shared > 0 && shared * 2 >= short.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_one_clean_line() {
        assert_eq!(tidy("  Save\r\n  as…\t(Ctrl+S) "), "Save as… (Ctrl+S)");
        assert_eq!(tidy("\u{E74D} Delete\u{200B}\u{FEFF}"), "Delete");
        assert_eq!(tidy("\u{E74D}"), "");
        assert_eq!(tidy(&"x".repeat(9000)).chars().count(), LONGEST_NAME + 1);
        assert!(!says_something("• | …"));
        assert!(says_something("é"));
    }

    #[test]
    fn tabs_lose_their_changing_memory_number() {
        assert_eq!(without_memory_use("Orders - Shop - Memory usage - 24.5 MB"), "Orders - Shop");
        assert_eq!(without_memory_use("Bestellungen - Arbeitsspeicher - 1,2 GB"), "Bestellungen");
        assert_eq!(without_memory_use("Room 12 - 24 MB file"), "Room 12 - 24 MB file");
        assert_eq!(without_memory_use("Inbox"), "Inbox");
    }

    #[test]
    fn program_names_turn_into_words_only_when_they_mean_something() {
        assert_eq!(from_program_name("btnSaveAs").as_deref(), Some("save as"));
        assert_eq!(from_program_name("CloseButton").as_deref(), Some("close"));
        assert_eq!(from_program_name("exportPDFNow").as_deref(), Some("export pdf now"));
        assert_eq!(from_program_name("nav-back_arrow").as_deref(), Some("nav back arrow"));
        for junk in ["", "1001", "ember1234", ":r1a:", "PART_Button", "b1", "btn", "e3b0c442-98fc-1c14-9afb-f4c8996fb924"] {
            assert_eq!(from_program_name(junk), None, "{junk}");
        }
    }

    #[test]
    fn the_better_fit_scores_higher() {
        let order = |asked: &str, best: &str, worse: &str| {
            assert!(fit(asked, best) > fit(asked, worse), "{asked}: {best} {} vs {worse} {}", fit(asked, best), fit(asked, worse));
        };
        order("chrome", "Google Chrome", "Chromebook Recovery Utility");
        order("word", "Word", "WordPad");
        order("word", "Microsoft Word", "WordPad");
        order("notepad", "Notepad", "Notepad++");
        order("notepad++", "Notepad++", "Notepad");
        order("vs code", "Visual Studio Code", "Visual Studio 2026");
        order("one note", "OneNote", "Sticky Notes");
        order("calculater", "Calculator", "Calendar");
        order("excel", "Excel", "Excel Viewer Tools");
        assert_eq!(fit("spotify", "Microsoft Edge"), 0);
        assert_eq!(fit("", "x"), 0);
        assert_eq!(fit("!!", "x"), 0);
    }

    #[test]
    fn asking_with_many_words_takes_no_time() {
        // Trying every way to spread the words would take years.
        let (asked, title) = ([["a"; 30].as_slice(), &["z"]].concat(), ["ab"; 200]);
        assert!(!covers(&asked, &title));
        assert!(covers(&asked[..30], &title));
        assert!(covers(&["vs", "code", "in"], &["visual", "studio", "code", "insiders"]));
        assert!(!covers(&["code", "vs"], &["visual", "studio", "code"]), "in the wrong order");
    }

    #[test]
    fn typing_mistakes_are_counted_fairly() {
        assert_eq!(mistakes("kitten", "sitting", 5), 3);
        assert_eq!(mistakes("calender", "calendar", 2), 1);
        assert_eq!(mistakes("teh", "the", 2), 1, "swapped letters are one mistake");
        assert!(mistakes("a", "abcdef", 2) > 2);
        assert!(!nearly("cat", "car"), "short words must be right");
    }

    #[test]
    fn picking_an_option() {
        let countries = ["India", "Indiana", "British Indian Ocean Territory", "Indonesia"];
        assert_eq!(pick("india", &countries), Found::One(0));
        assert_eq!(pick("ind", &countries), Found::Several(vec![0, 1, 3]));
        assert_eq!(pick("United", &["United States", "United Kingdom"]), Found::Several(vec![0, 1]));
        assert_eq!(pick("mars", &countries), Found::Nothing);
        assert_eq!(pick("red", &["Red", "Red"]), Found::One(0));
        assert_eq!(pick::<&str>("red", &[]), Found::Nothing);
    }

    #[test]
    fn searching_forgives_describing_words_and_small_mistakes() {
        let s = Search::new("the Send button");
        assert_eq!(s.hits("Send"), 2);
        assert_eq!(s.hits("Send button for the mail"), 3);
        assert_eq!(s.hits("Sent items"), 1, "one letter off is a weak hit");
        assert_eq!(s.hits("Archive"), 0);
        assert_eq!(Search::new("button").hits("Button 7"), 3);
        assert!(Search::new("  ").is_empty());
    }

    #[test]
    fn a_name_may_count_up_without_becoming_another_control() {
        assert!(same_apart_from_numbers("Inbox (3)", "Inbox (14)"));
        assert!(!same_apart_from_numbers("Play", "Pause"));
        assert!(mostly_same("Alice, 3 new messages, 10:31", "Alice, 4 new messages, 10:32"));
        assert!(!mostly_same("Alice, lunch tomorrow", "Bob, invoice attached"));
        assert!(still_says("invoice 1001", "invoice 1001 now paid") && !still_says("invoice 1001", "invoice 1002"));
        assert!(still_says("", "") && !still_says("", "invoice"));
        assert!(!mostly_same("", "Bob"));
    }
}

//! Where the user's own words lead. Nothing about any site stands in the code: when the model has opened an address for
//! "open the timetable" or "search the library for owls", Glider writes down which one it was. The next time code does it
//! at once, and no model is asked. Which programs there are is known from Windows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, PoisonError, RwLock};

use serde::{Deserialize, Serialize};

/// Where the words of a search stand in an address.
const WORDS: &str = "{words}";
const MOST: usize = 400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// A name, its address, and how often that was so.
    sites: BTreeMap<String, (String, u32)>,
    /// The name of a place ("" = the web), its address with `{words}` in it, and how often that was so.
    searches: BTreeMap<String, (String, u32)>,
    /// The programs on this PC, by the names Windows shows.
    #[serde(skip)]
    programs: BTreeSet<String>,
}

static KNOWN: LazyLock<RwLock<Known>> = LazyLock::new(|| RwLock::new(start()));

#[cfg(not(test))]
fn start() -> Known {
    path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn path() -> Option<std::path::PathBuf> {
    Some(glider_core::paths::file("places.json"))
}

fn with<T>(work: impl FnOnce(&Known) -> T) -> T {
    work(&KNOWN.read().unwrap_or_else(PoisonError::into_inner))
}

/// The programs of this PC, told once at the start.
pub fn set_programs(names: impl IntoIterator<Item = String>) {
    let names: BTreeSet<String> = names.into_iter().map(|n| crate::words::plain(&n)).filter(|n| !n.is_empty()).collect();
    if !names.is_empty() {
        KNOWN.write().unwrap_or_else(PoisonError::into_inner).programs = names;
    }
}

pub fn is_program(name: &str) -> bool {
    with(|k| k.programs.contains(name))
}

/// Text on a page could talk the model into a wrong address once. So one that does not carry the name itself counts from
/// the second time.
fn is_sure(name: &str, (url, times): &(String, u32)) -> bool {
    *times > 1 || says(url, name)
}

/// The address behind this name.
pub fn site(name: &str) -> Option<String> {
    with(|k| k.sites.get(name).filter(|s| is_sure(name, s)).map(|(url, _)| url.clone()))
}

pub fn is_site(url: &str) -> bool {
    with(|k| k.sites.iter().any(|(n, s)| s.0 == url && is_sure(n, s)))
}

/// The names one can search in, the longest first, each with its address.
pub fn searches() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = with(|k| k.searches.iter().filter(|(n, s)| !n.is_empty() && is_sure(n, s)).map(|(n, (u, _))| (n.clone(), u.clone())).collect());
    all.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    all
}

/// The address of a search for these words. "" = the web.
pub fn search(place: &str, words: &str) -> Option<String> {
    let place = if ["the web", "the internet", "web", "internet", "online"].contains(&place) { "" } else { place };
    with(|k| k.searches.get(place).filter(|s| is_sure(place, s)).map(|(url, _)| filled(url, words)))
}

pub fn filled(url: &str, words: &str) -> String {
    url.replace(WORDS, &encoded(words))
}

/// Is this a search in the web, as the user usually has it?
pub fn is_web_search(url: &str) -> bool {
    with(|k| k.searches.get("").and_then(|(u, _)| u.split(WORDS).next()).is_some_and(|start| url.starts_with(start)))
}

/// Every name that is known, for the ear.
pub fn names() -> Vec<String> {
    with(|k| k.sites.keys().chain(&k.programs).cloned().collect())
}

/// The model has opened this address, and these were all the words. True = something new was learned.
pub fn learn(said: &str, url: &str) -> bool {
    let Some(news) = lesson(said, url) else { return false };
    let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    if !take(&mut known, news) {
        return false;
    }
    if !cfg!(test) && let (Some(path), Ok(text)) = (path(), serde_json::to_vec_pretty(&*known)) {
        _ = glider_core::paths::save(&path, &text);
    }
    true
}

#[derive(Debug, PartialEq)]
enum Lesson {
    Site(String, String),
    Search(String, String),
}

fn take(known: &mut Known, news: Lesson) -> bool {
    if known.sites.len() + known.searches.len() >= MOST {
        return false;
    }
    let (all, name, url) = match news {
        Lesson::Site(name, url) => (&mut known.sites, name, url),
        Lesson::Search(place, url) => (&mut known.searches, place, url),
    };
    let old = all.entry(name).or_insert((url.clone(), 0));
    // It leads somewhere else now, so it begins again.
    *old = if old.0 == url { (url, old.1.saturating_add(1)) } else { (url, 1) };
    old.1 <= 2
}

fn lesson(said: &str, url: &str) -> Option<Lesson> {
    let words = crate::instant::bare(said);
    let is_web = url.starts_with("https://") || url.starts_with("http://");
    // Whoever is named in an address, or has a key in it, stays out of the file.
    if !is_web || url.len() > 300 || url.split('/').nth(2)?.contains('@') {
        return None;
    }
    if let Some((what, place)) = crate::reflex::searched(&words) {
        let found = [encoded(what), encoded(what).replace('+', "%20")].into_iter().find(|w| w.len() > 2 && url.to_lowercase().matches(&w.to_lowercase()).count() == 1)?;
        let at = url.to_lowercase().find(&found.to_lowercase())?;
        let place = if ["the web", "the internet", "web", "internet", "online"].contains(&place) { "" } else { place };
        return Some(Lesson::Search(place.into(), format!("{}{WORDS}{}", &url[..at], &url[at + found.len()..])));
    }
    let name = crate::reflex::opened(&words)?;
    // Only a front door. A page behind it may be another one tomorrow.
    let path = url.splitn(4, '/').nth(3).unwrap_or_default();
    (!url.contains('?') && path.len() < 40).then(|| Lesson::Site(name.into(), url.trim_end_matches('/').into()))
}

/// "youtube" and "www.youtube.com": then once is enough to be sure.
fn says(url: &str, name: &str) -> bool {
    let host = url.split('/').nth(2).unwrap_or_default();
    let name: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    name.len() > 2 && host.replace(['-', '.'], "").contains(&name)
}

pub fn encoded(words: &str) -> String {
    let mut out = String::new();
    for b in words.trim().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// What somebody has who has used Glider for a while. Only the tests begin with it.
#[cfg(test)]
fn start() -> Known {
    let mut known = Known::default();
    for (said, url) in tests::USED {
        assert!(take(&mut known, lesson(said, url).unwrap_or_else(|| panic!("{said}"))), "{said}");
        // Some are only sure the second time.
        take(&mut known, lesson(said, url).unwrap());
    }
    known.programs = tests::PROGRAMS.iter().map(|p| p.to_string()).collect();
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const USED: [(&str, &str); 19] = [
        ("open youtube", "https://www.youtube.com"), ("open gmail", "https://mail.google.com"), ("open google", "https://www.google.com"), ("go to google docs", "https://docs.google.com"),
        ("open google maps", "https://www.google.com/maps"), ("open google drive", "https://drive.google.com"), ("open google calendar", "https://calendar.google.com"), ("open github", "https://github.com"),
        ("open reddit", "https://www.reddit.com"), ("open wikipedia", "https://www.wikipedia.org"), ("open excalidraw", "https://excalidraw.com"), ("open netflix", "https://www.netflix.com"),
        ("search for owls on google images", "https://www.google.com/search?tbm=isch&q=owls"), ("search for owls on google maps", "https://www.google.com/maps/search/owls"),
        ("search for owls on youtube", "https://www.youtube.com/results?search_query=owls"), ("search for owls on google", "https://www.google.com/search?q=owls"),
        ("search for owls on wikipedia", "https://en.wikipedia.org/w/index.php?search=owls"), ("search for owls on github", "https://github.com/search?q=owls"), ("search for owls", "https://www.google.com/search?q=owls"),
    ];
    pub const PROGRAMS: [&str; 26] = [
        "notepad", "calculator", "paint", "word", "excel", "powerpoint", "outlook", "teams", "spotify", "chrome", "google chrome", "edge", "microsoft edge", "firefox", "file explorer", "vs code",
        "visual studio code", "terminal", "settings", "whatsapp", "discord", "telegram", "slack", "blender", "figma", "zoom",
    ];

    #[test]
    fn what_the_model_did_once_is_known_afterwards() {
        let mut known = Known::default();
        let mut learn = |said: &str, url: &str| lesson(said, url).is_some_and(|l| take(&mut known, l));
        // Nobody has ever heard of these.
        assert!(learn("open the plonk timetable", "https://bus.example/plonk"));
        assert!(learn("please search for blue herons on birdbase", "https://birdbase.example/find?text=blue%20herons&lang=en"));
        assert!(learn("search for red pandas", "https://find.example/?q=red+pandas"));
        for (said, url) in [("open it", "https://a.example"), ("open the second one", "https://b.example"), ("open my report and send it", "https://c.example"), ("search for x on y", "https://d.example/home"), ("open notes", "file:///c:/notes.txt")] {
            assert!(!learn(said, url), "{said}");
        }
        assert_eq!(known.sites["plonk timetable"], ("https://bus.example/plonk".into(), 1));
        assert_eq!(known.searches["birdbase"].0, "https://birdbase.example/find?text={words}&lang=en");
        // The first carries its name. The other one has to come a second time.
        assert!(is_sure("birdbase", &known.searches["birdbase"]) && !is_sure("", &known.searches[""]));
        take(&mut known, lesson("search for old maps", "https://find.example/?q=old+maps").unwrap());
        assert!(is_sure("", &known.searches[""]));
        assert_eq!(filled(&known.searches[""].0, "grey owls & co"), "https://find.example/?q=grey+owls+%26+co");
    }

    #[test]
    fn a_name_that_is_not_in_the_address_counts_from_the_second_time() {
        assert!(says("https://www.youtube.com", "youtube") && !says("https://mail.google.com", "gmail"));
    }
}

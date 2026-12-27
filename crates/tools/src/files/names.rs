//! Compares file names the way people do, and knows what kind of file an ending means.

use std::path::Path;

use crate::risk::plain::push_folded;

/// Small letters, no accents, and one kind of space, dash and quote. Screenshots from a
/// Mac have a special narrow space in their name that nobody can see or type.
pub fn fold(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\u{0300}'..='\u{036F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' => {}
            c if c.is_whitespace() || c == '_' => out.push(' '),
            '\u{2010}'..='\u{2015}' | '\u{2212}' => out.push('-'),
            '‘' | '’' | '´' | '`' => out.push('\''),
            '“' | '”' => out.push('"'),
            c => push_folded(&mut out, c),
        }
    }
    out
}

/// What every `*` stands for if `name` fits `pattern`. A `?` is any one letter.
pub fn fits(pattern: &str, name: &str) -> Option<Vec<String>> {
    // Everybody writes this for "all files", also for those without an ending.
    let pattern = if pattern == "*.*" { "*" } else { pattern };
    let name: Vec<char> = name.chars().collect();
    let parts: Vec<Vec<char>> = pattern.split('*').map(|part| part.chars().collect()).collect();
    let stands_at = |at: usize, part: &[char]| {
        name.len() >= at + part.len() && part.iter().zip(&name[at..]).all(|(p, n)| *p == '?' || p == n || p.to_lowercase().eq(n.to_lowercase()))
    };
    let (first, rest) = parts.split_first()?;
    if !stands_at(0, first) {
        return None;
    }
    let mut at = first.len();
    let mut stars = Vec::new();
    let Some((last, middle)) = rest.split_last() else {
        return (at == name.len()).then_some(stars);
    };
    for part in middle {
        let found = (at..=name.len()).find(|&here| stands_at(here, part))?;
        stars.push(name[at..found].iter().collect());
        at = found + part.len();
    }
    let end = name.len().checked_sub(last.len()).filter(|&end| end >= at && stands_at(end, last))?;
    stars.push(name[at..end].iter().collect());
    Some(stars)
}

pub fn has_star(text: &str) -> bool {
    text.contains(['*', '?'])
}

/// The ending in small letters, without the dot: "pdf".
pub fn ending(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The words for a kind of file, and the endings that belong to it.
const KINDS: &[(&str, &str)] = &[
    ("image picture photo screenshot img", "jpg jpeg png gif webp heic heif bmp tif tiff svg ico avif raw cr2 cr3 nef arw dng psd"),
    ("video movie clip film", "mp4 mkv mov avi wmv webm m4v mpg mpeg 3gp flv srt"),
    ("audio music song sound voice recording", "mp3 m4a wav flac aac ogg opus wma amr aiff"),
    ("document doc text", "pdf doc docx docm odt rtf txt md pages epub"),
    ("word", "doc docx docm dotx odt rtf"),
    ("spreadsheet excel sheet table", "xlsx xls xlsm xlsb csv tsv ods numbers"),
    ("presentation powerpoint slide slideshow", "pptx ppt pptm ppsx odp"),
    ("archive compressed zipped", "zip rar 7z tar gz tgz bz2 xz"),
    ("program app application installer executable setup", "exe msi msix appx msixbundle"),
    ("code script source", "py js ts tsx jsx rs go java c cc cpp h hpp cs rb php swift kt sh ps1 bat cmd html css scss sql json yaml yml toml xml ipynb"),
];

/// Other endings that are real ones, not the end of a name like "Report v1.2".
const OTHERS: &str = "log ini cfg conf bak tmp vtt ics vcf eml msg ttf otf dwg dxf stl obj fbx glb blend ai indd eps xps mobi azw3 iso img db sqlite torrent bat cmd vbs vbe wsf hta reg lnk url scr pif com cpl jar dll key";

/// Which files are wanted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Any,
    Folders,
    Files,
    /// Files with one of these endings.
    Endings(Vec<String>),
}

impl Kind {
    /// Reads "pdf", ".pdf", "*.pdf", "images", "jpg, png", "folders".
    pub fn read(words: &str) -> Kind {
        let mut endings = Vec::new();
        for word in words.split([',', ';', '|', ' ', '/']).filter(|w| !w.is_empty()) {
            let word = word.trim_start_matches(['*', '.']).to_lowercase();
            let single = word.strip_suffix('s').unwrap_or(&word);
            match single {
                "" | "any" | "all" => return Kind::Any,
                "folder" | "directory" | "directorie" | "dir" => return Kind::Folders,
                // "pdf files" and "image file" say nothing new.
                "file" => continue,
                _ => {}
            }
            match KINDS.iter().find(|(names, _)| names.split(' ').any(|n| n == single)) {
                Some((_, list)) => endings.extend(list.split(' ').map(str::to_string)),
                None => endings.push(word),
            }
        }
        match endings.is_empty() {
            true if words.trim().is_empty() => Kind::Any,
            true => Kind::Files,
            false => Kind::Endings(endings),
        }
    }

    pub fn allows(&self, path: &Path, is_folder: bool) -> bool {
        match self {
            Kind::Any => true,
            Kind::Folders => is_folder,
            Kind::Files => !is_folder,
            Kind::Endings(list) => !is_folder && list.contains(&ending(path)),
        }
    }
}

/// True for "pdf" and "jpg", false for the "2" in "Report v1.2".
pub fn is_known_ending(ending: &str) -> bool {
    KINDS.iter().map(|(_, list)| *list).chain([OTHERS]).any(|list| list.split(' ').any(|e| e == ending))
}

/// Files that Windows runs when somebody opens them.
pub fn is_run_when_opened(path: &Path) -> bool {
    const RUN: &[&str] =
        &["exe", "com", "scr", "pif", "bat", "cmd", "vbs", "vbe", "wsf", "wsh", "hta", "reg", "lnk", "url", "msi", "msix", "appx", "cpl", "jar"];
    RUN.contains(&ending(path).as_str())
}

/// "picture" for `a.png`, or None for kinds that have no name here.
pub fn kind_name(path: &Path) -> Option<&'static str> {
    let ending = ending(path);
    let names = KINDS.iter().find(|(_, list)| list.split(' ').any(|e| e == ending))?.0;
    names.split(' ').next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_look_the_same_are_the_same() {
        assert_eq!(fold("Screenshot 2026-12-24 at 1.30.05\u{202F}PM.png"), fold("screenshot 2026‑12‑24 at 1.30.05 pm.PNG"));
        assert_eq!(fold("Résumé_final.docx"), "resume final.docx");
        assert_eq!(fold("Re\u{301}sume\u{301}.pdf"), "resume.pdf");
        assert_ne!(fold("a.txt"), fold("b.txt"));
    }

    #[test]
    fn stars_stand_for_anything() {
        for (pattern, name, stars) in [
            ("*.pdf", "a.PDF", Some(vec!["a"])),
            ("*.pdf", "a.pdf.txt", None),
            ("IMG_*.jpg", "img_12.jpg", Some(vec!["12"])),
            ("*report*", "my report 2.docx", Some(vec!["my ", " 2.docx"])),
            ("*.*", "README", Some(vec!["README"])),
            ("*", "", Some(vec![""])),
            ("a?c", "abc", Some(vec![])),
            ("a?c", "ac", None),
            ("a*a", "a", None),
            ("abc", "abc", Some(vec![])),
            ("*.tar.gz", "x.tar.gz", Some(vec!["x"])),
            ("*a*b*", "xaybz", Some(vec!["x", "y", "z"])),
        ] {
            let wanted = stars.map(|s: Vec<&str>| s.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            assert_eq!(fits(pattern, name), wanted, "{pattern} {name}");
        }
    }

    #[test]
    fn kinds_are_read_from_many_words() {
        let endings = |list: &str| Kind::Endings(list.split(' ').map(str::to_string).collect());
        for words in ["pdf", ".pdf", "*.pdf", "PDF", "pdf files"] {
            assert_eq!(Kind::read(words), endings("pdf"), "{words}");
        }
        assert_eq!(Kind::read("jpg, png"), endings("jpg png"));
        assert_eq!(Kind::read("folders"), Kind::Folders);
        assert_eq!(Kind::read("directories"), Kind::Folders);
        assert_eq!(Kind::read("files"), Kind::Files);
        assert_eq!(Kind::read(""), Kind::Any);
        assert!(Kind::read("Photos").allows(Path::new("a.HEIC"), false));
        assert!(!Kind::read("photos").allows(Path::new("a.png"), true));
        assert_eq!(kind_name(Path::new("a.xlsx")), Some("spreadsheet"));
        assert_eq!(kind_name(Path::new("a.zzz")), None);
    }
}

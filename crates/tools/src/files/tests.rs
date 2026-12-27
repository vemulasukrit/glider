//! The whole tool, called the way a model calls it, in folders of its own.

use glider_core::{Risk, Stop};
use serde_json::{Value, json};

use super::places::Places;
use super::{Covers, Files, tool};
use crate::ask::Ask;
use crate::testing::Folder;

struct Desk {
    temp: Folder,
    files: Files,
}

impl Desk {
    fn new() -> Desk {
        let temp = Folder::new();
        let mut files = Files::new(Places::inside(temp.path()), &temp.path().join(".glider-test"), &["keepass".into()]);
        files.whole_pc = false;
        Desk { temp, files }
    }

    fn with(list: &[&str]) -> Desk {
        let desk = Desk::new();
        for name in list {
            desk.temp.file(name, *name);
        }
        desk
    }

    /// Says yes to every question.
    fn call(&self, input: Value) -> Result<String, String> {
        let ask = Ask::read(&input, "paths");
        let covers = self.files.question(&ask).map(|(_, covers)| covers);
        self.files.call(&ask, covers, &Stop::new())
    }

    fn ok(&self, input: Value) -> String {
        self.call(input.clone()).unwrap_or_else(|why| panic!("{input} failed: {why}"))
    }

    fn err(&self, input: Value) -> String {
        match self.call(input.clone()) {
            Err(why) => why,
            Ok(text) => panic!("{input} worked: {text}"),
        }
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.temp.path().join(name)).unwrap_or_else(|_| "(missing)".into())
    }

    /// All files under the folder of the test, sorted, without Glider's own notes.
    fn all(&self) -> Vec<String> {
        fn go(folder: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                let name = path.strip_prefix(root).unwrap().display().to_string().replace('\\', "/");
                if name == ".glider-test" {
                    continue;
                }
                if path.is_dir() {
                    go(&path, root, out);
                } else {
                    out.push(name);
                }
            }
        }
        let mut out = Vec::new();
        go(self.temp.path(), self.temp.path(), &mut out);
        out.sort();
        out
    }
}

#[test]
fn moving_many_files_and_taking_it_back() {
    let before = ["Documents/b.pdf", "Downloads/a.pdf", "Downloads/b.pdf", "Downloads/c.txt"];
    let desk = Desk::with(&before);
    let said = desk.ok(json!({"do": "move", "paths": ["Downloads/*.pdf"], "to": "Documents"}));
    assert_eq!(said, "Moved 2 files to Documents. b.pdf was there already, so the new one is b (2).pdf. do=undo takes it back.");
    assert_eq!(desk.all(), ["Documents/a.pdf", "Documents/b (2).pdf", "Documents/b.pdf", "Downloads/c.txt"]);
    assert_eq!(desk.text("Documents/b (2).pdf"), "Downloads/b.pdf");
    let said = desk.ok(json!({"do": "undo"}));
    assert!(said.starts_with("Taken back: Moved 2 files to Documents (today "), "{said}");
    assert_eq!(desk.all(), before);
    assert!(desk.ok(json!({"do": "undo"})).contains("has not changed any files"));
}

#[test]
fn a_new_folder_is_made_and_removed_again() {
    let desk = Desk::with(&["Downloads/a.pdf"]);
    assert_eq!(
        desk.ok(json!({"do": "move", "path": "Downloads/a.pdf", "to": "Documents/2026/PDFs"})),
        r"Moved Downloads\a.pdf to Documents\2026\PDFs (a new folder). do=undo takes it back."
    );
    assert_eq!(desk.all(), ["Documents/2026/PDFs/a.pdf"]);
    desk.ok(json!({"do": "undo"}));
    assert_eq!(desk.all(), ["Downloads/a.pdf"]);
    assert!(!desk.temp.path().join("Documents/2026").exists());
}

#[test]
fn renaming_says_what_the_names_are_now() {
    let desk = Desk::with(&["Pictures/IMG_1.jpg", "Pictures/IMG_2.jpg"]);
    assert_eq!(
        desk.ok(json!({"do": "rename", "paths": ["Pictures/IMG_*.jpg"], "to": "Goa {n}"})),
        "Renamed 2 files in Pictures: IMG_1.jpg → Goa 1.jpg, IMG_2.jpg → Goa 2.jpg. do=undo takes it back."
    );
    assert_eq!(desk.ok(json!({"do": "rename", "path": "Pictures/Goa 1.jpg", "to": "beach"})), r"Renamed Pictures\Goa 1.jpg to beach.jpg. do=undo takes it back.");
    let said = desk.ok(json!({"do": "undo"}));
    assert!(said.contains("Before that: Renamed 2 files in Pictures"), "{said}");
    desk.ok(json!({"do": "undo"}));
    assert_eq!(desk.all(), ["Pictures/IMG_1.jpg", "Pictures/IMG_2.jpg"]);
}

#[test]
fn copying_files_and_folders() {
    let desk = Desk::with(&["Downloads/a.txt", "Downloads/Trip/day 1/x.txt", "Downloads/Trip/y.txt"]);
    let said = desk.ok(json!({"do": "copy", "paths": ["Downloads/a.txt", "Downloads/Trip"], "to": "Documents"}));
    assert_eq!(said, "Copied 1 file and 1 folder to Documents. do=undo takes it back.");
    assert_eq!(desk.text("Documents/Trip/day 1/x.txt"), "Downloads/Trip/day 1/x.txt");
    // A copy in the same folder gets a name of its own.
    assert!(desk.ok(json!({"do": "copy", "paths": ["Downloads/a.txt"], "to": "Downloads"})).contains("a (2).txt"));
    desk.ok(json!({"do": "undo"}));
    desk.ok(json!({"do": "undo"}));
    assert_eq!(desk.all(), ["Downloads/Trip/day 1/x.txt", "Downloads/Trip/y.txt", "Downloads/a.txt"]);
}

#[test]
fn a_changed_copy_is_not_taken_back() {
    let desk = Desk::with(&["Downloads/a.txt"]);
    desk.ok(json!({"do": "copy", "path": "Downloads/a.txt", "to": "Documents"}));
    desk.temp.file("Documents/a.txt", "hours of work by the user");
    assert!(desk.err(json!({"do": "undo"})).contains("was changed since, so it stays"));
    assert_eq!(desk.text("Documents/a.txt"), "hours of work by the user");
}

#[test]
fn replacing_keeps_the_old_file_in_the_bin() {
    let desk = Desk::with(&["Documents/a.txt", "Downloads/a.txt"]);
    let said = desk.ok(json!({"do": "move", "path": "Downloads/a.txt", "to": "Documents", "replace": true}));
    assert_eq!(said, r"Moved Downloads\a.txt to Documents. do=undo takes it back.");
    assert_eq!(desk.text("Documents/a.txt"), "Downloads/a.txt");
    desk.ok(json!({"do": "undo"}));
    assert_eq!((desk.text("Documents/a.txt").as_str(), desk.text("Downloads/a.txt").as_str()), ("Documents/a.txt", "Downloads/a.txt"));
}

#[test]
fn recycling_asks_first_and_comes_back() {
    let desk = Desk::with(&["Downloads/a.pdf", "Downloads/b.pdf", "Downloads/Trip/x.txt"]);
    let input = json!({"do": "delete", "paths": ["Downloads/*.pdf"]});
    let ask = Ask::read(&input, "paths");
    let (question, covers) = desk.files.question(&ask).unwrap();
    assert_eq!((question.title.as_str(), question.yes.as_str(), question.risk), ("Delete 2 files?", "Delete", Risk::Delete));
    assert_eq!(question.detail, "Downloads\\a.pdf, Downloads\\b.pdf\nThey go to the Recycle Bin.");
    // This one arrives while the question is on the screen, so nobody said yes to it.
    desk.temp.file("Downloads/new.pdf", "new");
    let said = desk.files.call(&ask, Some(covers), &Stop::new()).unwrap();
    assert_eq!(said, r"Moved 2 files (Downloads\a.pdf, Downloads\b.pdf) to the Recycle Bin. do=undo takes it back.");
    assert_eq!(desk.all(), ["Downloads/Trip/x.txt", "Downloads/new.pdf"]);
    desk.ok(json!({"do": "undo"}));
    assert_eq!(desk.all(), ["Downloads/Trip/x.txt", "Downloads/a.pdf", "Downloads/b.pdf", "Downloads/new.pdf"]);

    let folder = Ask::read(&json!({"do": "recycle", "path": "Downloads/Trip"}), "paths");
    let (question, _) = desk.files.question(&folder).unwrap();
    assert_eq!(question.title, "Delete the folder Trip?");
    assert_eq!(question.detail, "Downloads\\Trip\n1 file inside, 20 B. It goes to the Recycle Bin.");
}

#[test]
fn only_risky_requests_ask() {
    let desk = Desk::with(&["Downloads/a.txt", "Downloads/b.txt", "Documents/a.txt", "Documents/b.txt"]);
    let asked = |input: Value| desk.files.question(&Ask::read(&input, "paths")).map(|(a, _)| (a.title, a.risk));
    for free in [
        json!({"do": "list", "paths": ["Downloads"]}),
        json!({"do": "read", "paths": ["Downloads/a.txt"]}),
        json!({"do": "move", "paths": ["Downloads/*.txt"], "to": "Documents"}),
        json!({"do": "move", "paths": ["Downloads/a.txt"], "to": "Documents", "replace": true}),
        json!({"do": "write", "paths": ["Documents/new.txt"], "text": "x"}),
        json!({"do": "undo"}),
        json!({"do": "recycle", "paths": ["Downloads/nothing.txt"]}),
    ] {
        assert_eq!(asked(free.clone()), None, "{free}");
    }
    let many = json!({"do": "move", "paths": ["Downloads/*.txt"], "to": "Documents", "replace": true});
    assert_eq!(asked(many), Some(("Replace 2 files?".into(), Risk::Delete)));
    let program = json!({"do": "write", "paths": ["Desktop/start.bat"], "text": "del *"});
    assert_eq!(asked(program), Some(("Write start.bat?".into(), Risk::Command)));
    let disguised = json!({"do": "rename", "paths": ["Downloads/a.txt"], "to": "a.bat"});
    assert_eq!(asked(disguised), Some(("Make a.bat?".into(), Risk::Command)));
}

#[test]
fn writing_never_loses_a_text() {
    let desk = Desk::new();
    assert_eq!(desk.ok(json!({"do": "write", "paths": ["list.txt"], "text": "milk\neggs"})), r"Wrote Documents\list.txt (2 lines). do=undo takes it back.");
    let second = desk.ok(json!({"do": "write", "paths": ["Documents/list.txt"], "text": "bread"}));
    assert!(second.contains(r"Wrote Documents\list (2).txt") && second.contains("do=edit"), "{second}");
    assert_eq!(desk.text("Documents/list.txt"), "milk\neggs");
    let added = desk.ok(json!({"do": "write", "paths": ["Documents/list.txt"], "text": "tea", "append": true}));
    assert_eq!(added, r"Added the text to the end of Documents\list.txt. Line 3 is now: tea do=undo takes it back.");
    assert_eq!(desk.text("Documents/list.txt"), "milk\neggs\ntea");
    desk.ok(json!({"do": "write", "paths": ["Documents/list.txt"], "text": "all new", "replace": "true"}));
    assert_eq!(desk.text("Documents/list.txt"), "all new");
    for wanted in ["milk\neggs\ntea", "milk\neggs"] {
        desk.ok(json!({"do": "undo"}));
        assert_eq!(desk.text("Documents/list.txt"), wanted);
    }
    desk.ok(json!({"do": "undo"}));
    desk.ok(json!({"do": "undo"}));
    assert!(desk.all().is_empty());
    assert!(desk.err(json!({"do": "write", "paths": ["a.docx"], "text": "x"})).contains("Word"));
}

#[test]
fn editing_changes_only_what_was_asked() {
    let desk = Desk::new();
    let file = desk.temp.file("Documents/plan.txt", b"\xFF\xFEa\0\r\0\n\0b\0".as_slice());
    let said = desk.ok(json!({"do": "edit", "path": "plan.txt", "old": "a\nb", "new": "a\nc ₹"}));
    assert_eq!(said, r"Changed 1 place in Documents\plan.txt. Line 2 is now: c ₹ do=undo takes it back.");
    assert_eq!(super::text::decode(&std::fs::read(&file).unwrap()).unwrap(), "a\r\nc ₹");
    assert!(desk.err(json!({"do": "edit", "path": "plan.txt", "old": "zzz", "new": "x"})).contains("is not there"));
    desk.ok(json!({"do": "undo"}));
    assert_eq!(std::fs::read(&file).unwrap(), b"\xFF\xFEa\0\r\0\n\0b\0");
}

#[test]
fn secrets_and_the_system_stay_closed() {
    let desk = Desk::with(&["Documents/.env", "Documents/keepass/x.txt", ".ssh/id_rsa", ".glider-test/settings.json"]);
    assert!(desk.err(json!({"do": "read", "path": "Documents/.env"})).contains("does not open it"));
    assert!(desk.err(json!({"do": "read", "path": "~/../.ssh/id_rsa"})).len() > 10);
    let ssh = desk.temp.path().join(".ssh").display().to_string();
    assert!(desk.err(json!({"do": "list", "path": ssh})).contains("does not go there"));
    let own = desk.temp.path().join(r".glider-test\settings.json").display().to_string();
    for action in ["read", "recycle", "edit"] {
        assert!(desk.err(json!({"do": action, "path": own, "old": "a", "new": "b"})).contains("belongs to Glider"), "{action}");
    }
    assert!(desk.err(json!({"do": "list", "path": "Documents/keepass"})).contains("hidden from Glider"));
    assert!(desk.err(json!({"do": "copy", "path": "Documents/.env", "to": r"C:\Windows\x"})).contains("belongs to Windows"));
    assert!(desk.err(json!({"do": "write", "path": r"C:\Windows\x.txt", "text": "x"})).contains("belongs to Windows"));
    assert!(desk.err(json!({"do": "recycle", "path": "Downloads"})).contains("main folder"));
    let list = desk.ok(json!({"do": "list", "path": "Documents"}));
    assert!(list.contains(".env") && !list.contains("keepass"), "{list}");
}

#[test]
fn small_models_are_understood() {
    let desk = Desk::with(&["Downloads/a.txt", "Downloads/b.txt"]);
    assert!(desk.ok(json!({"action": "list_files", "directory": "Downloads"})).contains("a.txt"));
    assert!(desk.ok(json!({"path": "Downloads"})).contains("a.txt"));
    assert!(desk.ok(json!("Downloads/a.txt")).ends_with("Downloads/a.txt\n"));
    assert!(desk.ok(json!({"do": "search", "query": "b"})).contains("b.txt"));
    assert!(desk.ok(json!({"do": "find", "paths": ["b.txt"]})).contains(r"Downloads\b.txt"));
    assert!(desk.ok(json!({"do": "mkdir", "path": "Documents/New"})).contains("Made the folder"));
    assert!(desk.ok(json!({"do": "mkdir", "path": "Documents/New"})).contains("there already"));
    assert!(desk.ok(json!({"source": "Downloads/a.txt", "destination": "Documents/New"})).contains(r"to Documents\New"));
    assert!(desk.ok(json!({"do": "remove", "file": "Downloads/b"})).contains("Recycle Bin"));
    desk.ok(json!({"do": "undo"}));
    assert!(desk.err(json!({"do": "fly"})).contains("Say what to do"));
    assert!(desk.err(json!({})).contains("Say what to do"));
    assert!(desk.err(json!(null)).contains("Say what to do"));
}

#[test]
fn nothing_starts_after_a_stop() {
    let desk = Desk::with(&["Downloads/a.txt"]);
    let ask = Ask::read(&json!({"do": "move", "path": "Downloads/a.txt", "to": "Documents/New/"}), "paths");
    let stop = Stop::new();
    stop.cancel();
    assert_eq!(desk.files.call(&ask, None, &stop), Err("Stopped.".into()));
    assert_eq!(desk.all(), ["Downloads/a.txt"]);
    let delete = Ask::read(&json!({"do": "recycle", "path": "Downloads/a.txt"}), "paths");
    assert!(desk.files.call(&delete, Some(Covers::Recycle(vec![desk.temp.path().join("Downloads/a.txt")])), &stop).is_err());
    assert_eq!(desk.all(), ["Downloads/a.txt"]);
}

#[test]
fn an_open_file_is_explained() {
    use std::os::windows::fs::OpenOptionsExt;
    let desk = Desk::with(&["Downloads/a.txt", "Downloads/b.txt"]);
    let open = std::fs::OpenOptions::new().read(true).share_mode(0).open(desk.temp.path().join("Downloads/a.txt")).unwrap();
    let said = desk.ok(json!({"do": "move", "paths": ["Downloads/*.txt"], "to": "Documents"}));
    assert!(said.starts_with(r"Moved Downloads\b.txt to Documents. Downloads\a.txt was not moved. It is open in "), "{said}");
    drop(open);
}

#[test]
fn what_is_open_can_be_taken_back_later() {
    use std::os::windows::fs::OpenOptionsExt;
    let desk = Desk::with(&["Downloads/a.txt", "Downloads/b.txt"]);
    desk.ok(json!({"do": "move", "paths": ["Downloads/*.txt"], "to": "Documents/New"}));
    let open = std::fs::OpenOptions::new().read(true).share_mode(0).open(desk.temp.path().join("Documents/New/b.txt")).unwrap();
    let said = desk.ok(json!({"do": "undo"}));
    assert!(said.starts_with("Taken back, but not all of it: Moved 2 files") && said.contains(r"Documents\New\b.txt: It is open in "), "{said}");
    assert!(desk.err(json!({"do": "undo"})).starts_with("This could not be taken back yet: "));
    assert_eq!(desk.all(), ["Documents/New/b.txt", "Downloads/a.txt"]);
    drop(open);
    desk.ok(json!({"do": "undo"}));
    assert_eq!(desk.all(), ["Downloads/a.txt", "Downloads/b.txt"]);
    assert!(!desk.temp.path().join("Documents/New").exists());
}

#[test]
fn undo_survives_a_restart() {
    let desk = Desk::with(&["Downloads/a.txt"]);
    desk.ok(json!({"do": "move", "path": "Downloads/a.txt", "to": "Documents"}));
    let again = Files::new(Places::inside(desk.temp.path()), &desk.temp.path().join(".glider-test"), &[]);
    again.call(&Ask::read(&json!({"do": "undo"}), "paths"), None, &Stop::new()).unwrap();
    assert_eq!(desk.all(), ["Downloads/a.txt"]);
}

#[test]
fn a_crash_in_the_middle_can_be_taken_back() {
    let desk = Desk::with(&["Documents/a.txt", "Documents/b.txt"]);
    // What Glider leaves behind when it is ended after one of many moves.
    let (from, to) = (desk.temp.path().join("Downloads/a.txt"), desk.temp.path().join("Documents/a.txt"));
    desk.temp.file(".glider-test/undo/now.jsonl", format!("{}\n{{\"did\":\"mov", json!({"did": "moved", "from": from, "to": to})));
    let said = desk.ok(json!({"do": "undo"}));
    assert!(said.starts_with("Taken back: Something that was cut off in the middle (today "), "{said}");
    assert_eq!(desk.all(), ["Documents/b.txt", "Downloads/a.txt"]);
    assert!(desk.ok(json!({"do": "undo"})).contains("has not changed any files"));
}

#[test]
fn a_change_waits_in_line_and_leaves_it_at_a_stop() {
    use std::os::windows::fs::OpenOptionsExt;
    let desk = Desk::with(&["Downloads/a.txt"]);
    // Somebody else is in the middle of a change.
    let log = desk.temp.file(".glider-test/undo/now.jsonl", "");
    let busy = std::fs::OpenOptions::new().write(true).share_mode(0).open(log).unwrap();
    let ask = Ask::read(&json!({"do": "move", "path": "Downloads/a.txt", "to": "Documents"}), "paths");
    let stop = Stop::new();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| desk.files.call(&ask, None, &stop));
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!waiting.is_finished());
        stop.cancel();
        assert_eq!(waiting.join().unwrap(), Err("Stopped.".into()));
    });
    assert_eq!(desk.all(), ["Downloads/a.txt"]);
    drop(busy);
    assert!(desk.files.call(&ask, None, &Stop::new()).is_ok());
}

#[test]
fn the_description_stays_small() {
    let tool = tool();
    let letters = tool.about.len() + tool.schema.to_string().len();
    // About 700 tokens. Every request pays for these.
    assert!(letters < 3_000, "{letters}");
}

use glider_core::{Act, Area, Outcome, Read, Stop, Target, WindowInfo, WindowOp};

use super::*;
use crate::attempt::Sure;

/// Hands that touch nothing and know one pretend window: this very test program.
struct NoHands;

impl Hands for NoHands {
    fn read(&self, _: &Read) -> anyhow::Result<Scene> {
        Ok(Scene::default())
    }
    fn windows(&self) -> Vec<WindowInfo> {
        let of = |app: &str, admin| WindowInfo { app: app.into(), pid: std::process::id(), admin, ..WindowInfo::default() };
        vec![of("notepad", false), of("regedit", true)]
    }
    fn locate(&self, _: Target) -> Option<Area> {
        None
    }
    fn describe(&self, _: Target) -> Option<String> {
        None
    }
    fn act(&self, _: &Act, _: &Stop) -> Outcome {
        Outcome::default()
    }
    fn window(&self, _: &str, _: WindowOp) -> Outcome {
        Outcome::default()
    }
    fn open(&self, _: &str) -> Outcome {
        Outcome::default()
    }
    fn private_areas(&self) -> Vec<Area> {
        Vec::new()
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("glider-mind-world-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn world() -> PcWorld {
    PcWorld::new(Arc::new(NoHands))
}

/// The first answer may come from a thread that was not fast enough on a busy PC.
fn patiently<T: PartialEq>(not_yet: T, ask: impl Fn() -> T) -> T {
    for _ in 0..500 {
        let answer = ask();
        if answer != not_yet {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    not_yet
}

#[test]
fn rights_are_as_big_as_windows_says() {
    let folder = Folder::new("rights");
    let world = world();
    let file = folder.file("a.txt", "x");
    for by in [By::Account, By::Glider] {
        assert_eq!(world.probe(&right(&folder.0, by)), Met::Yes);
        assert_eq!(world.probe(&right(&folder.0.join("new\\deep\\b.txt"), by)), Met::Yes, "the next folder above answers");
    }
    let mut rights = std::fs::metadata(&file).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&file, rights.clone()).unwrap();
    assert_eq!(wall(&world, &right(&file, By::Glider)), Some(right(&file, By::Account)), "this file only, not the folder");
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    std::fs::set_permissions(&file, rights).unwrap();
    assert_eq!(world.probe(&right(&file, By::Account)), Met::Yes, "it opens at once");
    if !pc::is_admin() {
        let system = Path::new(&std::env::var("WINDIR").unwrap()).join("System32");
        assert_eq!(world.probe(&right(&system, By::Account)), Met::No);
        let wall = cause::proven(&right(&system.join("x.txt"), By::Glider), &|n| world.probe(n));
        assert_eq!(wall, (right(&system, By::Account), Sure::Proven), "the whole folder is closed");
    }
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1, "looking has made nothing");
}

#[test]
fn an_open_file_is_not_free_until_it_is_closed() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = Folder::new("free");
    let (world, file) = (world(), folder.file("a.txt", "x"));
    let need = Need::Free(file.clone());
    assert_eq!(world.probe(&need), Met::Yes);
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&file).unwrap();
    assert_eq!(world.probe(&need), Met::No);
    drop(held);
    assert_eq!(world.probe(&need), Met::Yes);
    assert_eq!(world.probe(&Need::Free(folder.0.join("none.txt"))), Met::Yes);
}

#[test]
fn it_knows_what_is_there_and_says_when_it_does_not() {
    let folder = Folder::new("there");
    let (world, file) = (world(), folder.file("a.txt", "x"));
    let there = |p: &Path| world.probe(&Need::There(p.to_string_lossy().into_owned()));
    assert_eq!((there(&file), there(&folder.0.join("b.txt"))), (Met::Yes, Met::No));
    let ask = |need: Need| patiently(Met::NotKnown, || world.probe(&need));
    assert_eq!(ask(Need::Program("powershell".into())), Met::Yes);
    assert_eq!(ask(Need::Program("glider-has-no-such.exe".replace('-', ""))), Met::No);
    assert_eq!(world.probe(&Need::Program("get-childitem".into())), Met::NotKnown);
    assert_eq!(ask(Need::Space(cause::drive_of(&crate::fold::path(&folder.0.to_string_lossy())))), Met::Yes);
    assert_eq!(ask(Need::Right { what: "notepad".into(), by: By::Account }), Met::Yes);
    if !pc::is_admin() {
        assert_eq!(ask(Need::Right { what: "regedit".into(), by: By::Account }), Met::No);
    }
    let nobody_knows = [Need::Time, Need::Wording, Need::There("button \"save\"".into()), Need::There("a.txt".into()), Need::Enabled("x".into()), Need::Offers { app: "x".into(), what: "y".into() }];
    for need in nobody_knows {
        assert_eq!(world.probe(&need), Met::NotKnown, "{need:?}");
    }
}

#[test]
fn a_version_comes_from_the_program_file() {
    let world = world();
    let system = Path::new(&std::env::var("WINDIR").unwrap()).join("System32\\notepad.exe");
    if system.exists() {
        let version = pc::version_of(&system).unwrap();
        assert!(version.split('.').count() == 3 && !version.starts_with("0."), "{version}");
    }
    assert!(pc::program_of(std::process::id()).unwrap().exists());
    assert_eq!(world.version("no such app"), None);
    assert_eq!(world.version(""), None);
}

#[test]
fn checks_read_the_disk() {
    let folder = Folder::new("checks");
    let world = world();
    let at = folder.0.to_string_lossy().into_owned();
    folder.file("all.csv", "name,amount\nMaya,12\nTom,13\n");
    folder.file("a.pdf", "%PDF-1.7");
    let see = |text: &str| {
        let check: Check = text.replace("AT", &at).parse().unwrap_or_else(|e| panic!("{text}: {e}"));
        let late = Found::CannotTell("it is still being read, ask again in a moment".into());
        patiently(late, || world.check(&check, &Scene::default()))
    };
    for yes in [
        r#"file "AT\all.csv" exists"#,
        r#"file "AT\all.csv" has "Maya,12""#,
        r#"file "AT\all.csv" is at least 20 bytes"#,
        r#"rows in "AT\all.csv" = 2"#,
        r#"row "tom" is in "AT\all.csv" and file "AT\a.pdf" exists"#,
        r#"folder "AT" has 1 files like "*.PDF""#,
    ] {
        let found = see(&yes.replace("\"tom\"", "\"Tom\""));
        assert!(found.is_yes(), "{yes}: {found:?}");
    }
    for no in [r#"file "AT\b.csv" exists"#, r#"file "AT" exists"#, r#"rows in "AT\all.csv" = 7"#, r#"folder "AT" has 2 files like "*.pdf""#, r#"folder "AT\none" has 1 files"#, r#"file "AT\all.csv" is at least 1 kB"#] {
        assert!(matches!(see(no), Found::No(_)), "{no}: {:?}", see(no));
    }
    for unknown in [r#"file "AT\a.pdf" has "Maya""#, "all items done", "user says yes", r#"file "a.csv" exists"#, r#"measure "AT\all.csv" volume 5"#] {
        assert!(matches!(see(unknown), Found::CannotTell(_)), "{unknown}: {:?}", see(unknown));
    }
}

#[test]
fn a_change_is_seen_against_the_first_look() {
    let folder = Folder::new("changed");
    let world = world();
    let file = folder.file("a.txt", "one");
    let check = Check::FileChanged(file.clone());
    let look = || world.check(&check, &Scene::default());
    assert!(!look().is_yes());
    std::fs::write(&file, "one two").unwrap();
    assert!(look().is_yes());
    let new = Check::FileChanged(folder.0.join("new.txt"));
    assert!(!world.check(&new, &Scene::default()).is_yes());
    folder.file("new.txt", "x");
    assert!(world.check(&new, &Scene::default()).is_yes());
}

#[test]
fn a_harmless_command_can_be_a_check() {
    let world = world();
    let check: Check = r#"command "Get-Date -Format yyyy" says "20""#.parse().unwrap();
    let late = Found::CannotTell("it is still being read, ask again in a moment".into());
    let found = patiently(late, || world.check(&check, &Scene::default()));
    assert!(found.is_yes(), "{found:?}");
    let bad = Check::Command { line: "Remove-Item C:\\x".into(), says: "x".into() };
    assert!(matches!(world.check(&bad, &Scene::default()), Found::CannotTell(why) if why.contains("could change")));
}

#[test]
fn a_question_that_hangs_holds_up_nobody() {
    let desk: Arc<Desk<u8>> = Desk::new();
    let began = Instant::now();
    let slow = || {
        std::thread::sleep(Duration::from_millis(300));
        7
    };
    assert_eq!(desk.ask("slow", Duration::from_millis(3), Duration::ZERO, slow), None);
    assert!(began.elapsed() < Duration::from_millis(250), "{:?}", began.elapsed());
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(desk.ask("slow", Duration::from_millis(3), STALE, || 8), Some(7), "the late answer is not lost");
    let broken: Arc<Desk<u8>> = Desk::new();
    let _ = broken.ask("x", Duration::from_secs(5), Duration::ZERO, || std::panic::resume_unwind(Box::new(())));
    assert_eq!(broken.ask("x", Duration::from_secs(5), Duration::ZERO, || 1), Some(1), "a question that went wrong can be asked again");
}

#[test]
fn the_load_is_believable() {
    let world = world();
    std::thread::sleep(Duration::from_millis(50));
    let load = world.load();
    assert!(load.free_mb > 50 && (0.0..=1.0).contains(&load.cpu), "{load:?}");
}

/// A step asks about up to twelve needs. A drive that sleeps may cost it the wait for one, not for each one again.
#[test]
fn a_look_up_that_hangs_is_waited_for_only_once() {
    let desk: Arc<Desk<Met>> = Desk::new();
    let (free, hold) = std::sync::mpsc::channel::<()>();
    let look = move || {
        let _ = hold.recv_timeout(Duration::from_secs(20));
        Met::Yes
    };
    assert_eq!(desk.ask("drive", PROBE, Duration::ZERO, look), None);
    std::thread::sleep(PROBE * 2);
    let began = Instant::now();
    for _ in 0..500 {
        assert_eq!(desk.ask("drive", PROBE, Duration::ZERO, || Met::No), None);
    }
    // Waiting each time would take 1.5 seconds.
    assert!(began.elapsed() < Duration::from_millis(700), "{:?}", began.elapsed());
    drop(free);
    assert_eq!(desk.ask("drive", Duration::from_secs(10), Duration::from_secs(60), || Met::No), Some(Met::Yes), "a patient one still gets it");
}

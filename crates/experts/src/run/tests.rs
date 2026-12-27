use super::*;
use crate::programs::Com;
use owner::{Process, World};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use glider_core::Risk;

/// Programs that are on every PC play the hard ones, so nothing here needs an installation.
const POWERSHELL: &[&str] = &["%SystemRoot%/System32/WindowsPowerShell/v1.0/powershell.exe"];
const PLAIN: Way = Way {
    script: Script::File { ending: "ps1", language: "PowerShell" },
    through: POWERSHELL,
    arguments: &[&["-NoProfile", "-ExecutionPolicy", "Bypass"], &["-File", "{script}"], &["{file}"]],
    surroundings: &[("GLIDER_TEST", "{home}")],
    shows: "",
    needs: None,
    waits_for: "",
};
const fn program(id: &'static str, alone: Way) -> Program {
    Program { id, name: "Pretend", listed_as: &[], places: POWERSHELL, alone: Some(alone), open: None, makes: "x", tips: "x" }
}
static SHELL: Program = program("shell", PLAIN);
static CLOSED: Program = program("closed", Way { waits_for: "no-such-process", ..PLAIN });
const fn object(name: &'static str, first: &'static str) -> Way {
    com(name, "process $(4200 + 42)", first)
}
const fn saying(says: &'static str) -> Way {
    com("Scripting.Dictionary", says, "'touched'")
}
const fn com(name: &'static str, says: &'static str, first: &'static str) -> Way {
    // Lives inside PowerShell itself, so it neither starts nor shows anything.
    let com = Com { name, process: "pretend", says, first, quit: "Quit", leave: "Set-Content left.txt 'x'" };
    Way { script: Script::Com(com), arguments: &[], ..PLAIN }
}
static OBJECT: Program = program("object", object("Scripting.Dictionary", "$app.Add('a', 1)"));
static BUSY: Program = program("busy", object("Scripting.Dictionary", "'hidden!'"));
/// Knows the number of its window, like Excel.
static WINDOW: Program = program("window", saying("window $(70 + 7)"));
static WRONG_WINDOW: Program = program("window", saying("window 78"));
static SILENT: Program = program("silent", saying("process $($app.NoSuchNumber)"));
/// Takes a while to start, and says so.
static SLOW: Program = program("slow", object("Scripting.Dictionary'; 'starting'; Start-Sleep -Milliseconds 1500; $null = 'x", "'hidden!'"));
static GAME: Program = program(
    "game",
    Way { script: Script::InProject { place: "Assets/Editor/Our.ps1", language: "x" }, arguments: &[&["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "& '{file}/Assets/Editor/Our.ps1'"]], needs: Some("the project"), ..PLAIN },
);

/// All tests share one private folder of Glider, set before anybody asks for it.
pub(crate) fn private() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("glider-experts-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // SAFETY: the tests of this crate read this name only after coming through here.
        unsafe { std::env::set_var("GLIDER_HOME", &folder) };
        folder
    })
}

fn asked(program: &'static Program, script: &str) -> Asked {
    private();
    Job::new(program, Order { script: script.into(), ..Order::default() }).unwrap().ask().unwrap()
}

fn run(program: &'static Program, script: &str, file: Option<PathBuf>) -> Result<Done, String> {
    private();
    Job::new(program, Order { script: script.into(), file, ..Order::default() }).unwrap().ask().unwrap().run(&mut |_| {}, &Stop::new())
}

/// A pretend list of processes. No real one is ever looked at or ended.
struct Pretend {
    before: Vec<Process>,
    now: Mutex<Vec<Process>>,
    asked: AtomicU32,
    ended: Mutex<Vec<u32>>,
}

impl Pretend {
    /// The program that the scripts get is number 4242.
    fn new(before: &[Process], now: &[Process]) -> Arc<Pretend> {
        Arc::new(Pretend { before: before.to_vec(), now: Mutex::new(now.to_vec()), asked: AtomicU32::new(0), ended: Mutex::default() })
    }

    fn show_its_window(&self) {
        self.now.lock().unwrap().iter_mut().for_each(|p| p.has_window = true);
    }

    fn ended(&self) -> Vec<u32> {
        self.ended.lock().unwrap().clone()
    }
}

impl World for Pretend {
    fn list(&self, name: &str) -> Option<Vec<Process>> {
        assert_eq!(name, "pretend");
        let is_first = self.asked.fetch_add(1, Ordering::SeqCst) == 0;
        Some(if is_first { self.before.clone() } else { self.now.lock().unwrap().clone() })
    }
    fn now(&self) -> u64 {
        100
    }
    fn behind(&self, window: isize) -> Option<u32> {
        (window == 77).then_some(4242)
    }
    fn end(&self, process: &Process) -> bool {
        self.now.lock().unwrap().retain(|p| p != process);
        self.ended.lock().unwrap().push(process.id);
        true
    }
}

/// Just started by Windows for a script.
const FRESH: Process = Process { id: 4242, started: 150, is_for_scripts: true, has_window: false };
/// The user is working in it.
const USERS: Process = Process { id: 4242, started: 20, is_for_scripts: false, has_window: true };

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "waited too long for: {what}");
        std::thread::sleep(LOOK);
    }
}

#[test]
fn a_run_reports_its_files_and_its_words() {
    let mut heard = Vec::new();
    private();
    let job = Job::new(&SHELL, Order { script: "```powershell\n'hello'; Set-Content made.txt 'x'; mkdir sub | Out-Null; Set-Content sub/b.txt 'yy'; Test-Path $env:GLIDER_TEST\n```".into(), ..Order::default() }).unwrap().ask().unwrap();
    let done = job.run(&mut |l| heard.push(l.to_string()), &Stop::new()).unwrap();
    assert_eq!(done.printed, "hello\nTrue");
    assert_eq!(heard, ["hello", "True"]);
    let names: Vec<_> = done.files.iter().map(|(p, _)| p.strip_prefix(&done.folder).unwrap().to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(names, ["made.txt", "sub/b.txt"]);
    assert!(done.folder.starts_with(private()) && done.folder.join("output.txt").exists());
}

#[test]
fn a_failed_run_says_why() {
    let said = run(&SHELL, "Write-Output 'fine'\nWrite-Output 'Error: the edge is gone'\nexit 3", None).unwrap_err();
    assert!(said.starts_with("The script failed in Pretend (code 3).\nError: the edge is gone\n"), "{said}");
}

#[test]
fn stop_ends_it_within_a_blink() {
    private();
    let stop = Stop::new();
    let job = asked(&SHELL, "'up'; Start-Sleep 300");
    let mut told = None;
    let result = job.run(
        &mut |_| {
            stop.cancel();
            told = Some(Instant::now());
        },
        &stop,
    );
    assert_eq!(result.unwrap_err(), "Stopped.");
    let late = told.unwrap().elapsed();
    println!("Stop took {late:?}");
    // The goal is 50 ms. A PC that is busy with other things gets some more here.
    assert!(late < Duration::from_millis(500), "{late:?}");
}

#[test]
fn nothing_starts_after_a_stop() {
    let stop = Stop::new();
    stop.cancel();
    let sign = private().join("started-after-a-stop.txt");
    let job = asked(&SHELL, &format!("Set-Content '{}' 'x'", sign.display()));
    assert_eq!(job.run(&mut |_| {}, &stop).unwrap_err(), "Stopped.");
    // The folder of the run is made before, the list of what was printed only with the program.
    let runs = std::fs::read_dir(super::runs()).unwrap().flatten().map(|e| e.path());
    let ours: Vec<_> = runs.filter(|p| std::fs::read_to_string(p.join("script.ps1")).is_ok_and(|s| s.contains("started-after-a-stop"))).collect();
    assert!(ours.len() == 1 && !ours[0].join("output.txt").exists() && !sign.exists());
}

#[test]
fn com_scripts_get_the_program_and_their_errors_have_a_line() {
    let run = |script: &str| {
        let world = Pretend::new(&[], &[FRESH]);
        let job = asked(&OBJECT, script);
        let own = job.script().parent().unwrap().to_path_buf();
        let done = job.run_in(world, &mut |_| {}, &Stop::new());
        assert!(own.join("answer.quit").exists(), "our own copy is closed, whatever the script did");
        done
    };
    assert_eq!(run("$app.Add('ü', 2)\n\"count $($app.Count)\"; $app.Keys()").unwrap().printed, "count 2\na\nü");
    let said = run("$x = 1\n$app.NoSuchThing()").unwrap_err();
    assert!(said.contains("NoSuchThing") && said.contains("Line 2 of the script: $app.NoSuchThing()"), "{said}");
}

#[test]
fn the_program_of_the_user_is_neither_touched_nor_closed() {
    let new = Process { started: 150, ..USERS };
    // Open all the time, opened by a click right now, the hidden one of another script from
    // before, and one that is not in the list at all.
    let worlds = [(vec![USERS], vec![USERS]), (vec![], vec![Process { has_window: false, ..new.clone() }]), (vec![Process { started: 20, ..FRESH }], vec![Process { started: 20, ..FRESH }]), (vec![], vec![])];
    for (before, now) in worlds {
        let world = Pretend::new(&before, &now);
        let job = asked(&BUSY, "'ran'");
        let own = job.script().parent().unwrap().to_path_buf();
        let said = job.run_in(world.clone(), &mut |_| {}, &Stop::new()).unwrap_err();
        assert!(said.contains("cannot run twice") && !said.contains("hidden!") && !said.contains("ran\n"), "{said}");
        assert!(own.join("answer.theirs").exists() && !own.join("answer.quit").exists());
        assert!(world.ended().is_empty());
    }
}

#[test]
fn a_program_has_to_say_which_one_it_is() {
    let run = |program| asked(program, "'ran'").run_in(Pretend::new(&[], &[FRESH]), &mut |_| {}, &Stop::new());
    assert_eq!(run(&WINDOW).unwrap().printed, "touched\nran");
    for program in [&WRONG_WINDOW, &SILENT] {
        let said = run(program).unwrap_err();
        assert!(said.contains("cannot run twice") && !said.contains("touched"), "{said}");
    }
}

#[test]
fn a_program_that_the_user_took_over_stays_open() {
    let world = Pretend::new(&[], &[FRESH]);
    let job = asked(&OBJECT, "'working'; Start-Sleep -Milliseconds 300");
    let done = job.run_in(world.clone(), &mut |_| world.show_its_window(), &Stop::new()).unwrap();
    assert!(done.folder.join("answer.leave").exists() && !done.folder.join("answer.quit").exists());
    assert!(done.folder.join("left.txt").exists(), "what was changed for the script is put back");
    // The same when a stop comes.
    let (world, stop) = (Pretend::new(&[], &[FRESH]), Stop::new());
    let said = asked(&OBJECT, "'working'; Start-Sleep 300").run_in(
        world.clone(),
        &mut |_| {
            world.show_its_window();
            stop.cancel();
        },
        &stop,
    );
    assert_eq!(said.unwrap_err(), "Stopped.");
    std::thread::sleep(Duration::from_millis(500));
    assert!(world.ended().is_empty());
}

#[test]
fn a_stop_ends_our_own_copy() {
    let (world, stop) = (Pretend::new(&[], &[FRESH]), Stop::new());
    let said = asked(&OBJECT, "'working'; Start-Sleep 300").run_in(world.clone(), &mut |_| stop.cancel(), &stop);
    assert_eq!((said.unwrap_err().as_str(), world.ended()), ("Stopped.", vec![4242]));
    // A script can also leave in the middle of everything.
    let world = Pretend::new(&[], &[FRESH]);
    asked(&OBJECT, "[Environment]::Exit(0)").run_in(world.clone(), &mut |_| {}, &Stop::new()).unwrap();
    wait_for("the program that nobody uses any more", || world.ended() == [4242]);
}

#[test]
fn a_stop_while_the_program_is_starting_leaves_nothing_open() {
    // Ours, and one of the user that came instead of it.
    for (now, is_ours) in [(FRESH, true), (Process { started: 150, ..USERS }, false)] {
        let (world, stop) = (Pretend::new(&[], &[now]), Stop::new());
        let sign = private().join("ran-after-a-stop.txt");
        let job = asked(&SLOW, &format!("Set-Content '{}' 'x'", sign.display()));
        let own = job.script().parent().unwrap().to_path_buf();
        let mut told = None;
        let result = job.run_in(
            world.clone(),
            &mut |line| {
                assert_eq!(line, "starting");
                stop.cancel();
                told = Some(Instant::now());
            },
            &stop,
        );
        let late = told.unwrap().elapsed();
        assert_eq!(result.unwrap_err(), "Stopped.");
        println!("Stop took {late:?} while the program was starting");
        assert!(late < Duration::from_millis(500), "{late:?}");
        assert!(world.ended().is_empty() && !own.join("answer.ours").exists(), "it is not known yet which one it is");
        if is_ours {
            // Asked to close itself first. The pretend one does not, so it is ended.
            wait_for("the end of our program", || world.ended() == [4242]);
            assert!(own.join("answer.quit").exists());
        } else {
            wait_for("the answer", || own.join("answer.theirs").exists());
            std::thread::sleep(Duration::from_millis(1000));
            assert!(world.ended().is_empty() && !own.join("answer.quit").exists());
        }
        let printed = std::fs::read_to_string(own.join("output.txt")).unwrap();
        assert!(!sign.exists() && !printed.contains("hidden!"), "nothing of the script ran: {printed}");
    }
}

#[test]
fn a_guest_in_a_project_leaves_nothing_behind() {
    let project = private().join("project");
    std::fs::create_dir_all(project.join("Assets")).unwrap();
    let done = run(&GAME, "Test-Path $PSCommandPath; Set-Content ($PSCommandPath + '.meta') 'x'", Some(project.clone())).unwrap();
    assert_eq!(done.printed, "True");
    assert!(project.join("Assets").exists() && !project.join("Assets/Editor").exists());
    // What the user has there is never replaced.
    std::fs::create_dir_all(project.join("Assets/Editor")).unwrap();
    std::fs::write(project.join("Assets/Editor/Our.ps1"), "mine").unwrap();
    assert!(run(&GAME, "x", Some(project.clone())).unwrap_err().contains("does not replace"));
    assert_eq!(std::fs::read_to_string(project.join("Assets/Editor/Our.ps1")).unwrap(), "mine");
}

#[test]
fn the_question_says_what_the_script_does_and_where_to_read_it() {
    let job = asked(&SHELL, "Remove-Item 'D:/old/x.stl'\n'done ₹'");
    let ask = job.approval();
    assert_eq!((ask.title.as_str(), ask.yes.as_str(), ask.risk), ("Run this script in Pretend?", "Run", Risk::Command));
    let name = job.script().strip_prefix(private().parent().unwrap()).unwrap().to_string_lossy().replace('\\', "/");
    assert!(ask.detail.starts_with(&format!("2 lines, to read in {name}. ")) && name.ends_with("/script.ps1"), "{}", ask.detail);
    assert!(ask.detail.contains("it also deletes files.") && ask.detail.contains("It names D:/old/x.stl."), "{}", ask.detail);
    assert_eq!(std::fs::read(job.script()).unwrap(), "Remove-Item 'D:/old/x.stl'\n'done ₹'".as_bytes());
    // Only up to 160 letters are read aloud. The folder of the tests has a longer name.
    let ask = asked(&SHELL, "'done'").approval();
    let usual = format!("{}\n{}", ask.title, ask.detail).replace(&*private().file_name().unwrap().to_string_lossy(), ".glider");
    assert!(usual.starts_with("Run this script in Pretend?\n1 line, to read in .glider/experts/shell-") && usual.len() < 100, "{usual}");
}

#[test]
fn only_the_text_that_could_be_read_runs() {
    // The script, and the lines of ours around it.
    let sign = private().join("ran-a-changed-script.txt");
    let text = format!("Set-Content '{}' 'x'", sign.display());
    for (program, file) in [(&SHELL, "script.ps1"), (&OBJECT, "script.ps1"), (&OBJECT, "run.ps1")] {
        type Change = fn(&Path);
        let changes: [(Change, &str); 2] = [(|p| std::fs::write(p, format!("{} ", std::fs::read_to_string(p).unwrap())).unwrap(), "was changed after the question"), (|p| std::fs::remove_file(p).unwrap(), "was deleted after the question")];
        for (change, why) in changes {
            let job = asked(program, &text);
            change(&job.script().with_file_name(file));
            let said = job.run_in(Pretend::new(&[], &[FRESH]), &mut |_| {}, &Stop::new()).unwrap_err();
            assert!(said.starts_with("Nothing ran: ") && said.contains(why) && !sign.exists(), "{said}");
        }
    }
    // While it runs, nobody can change it, not even the script itself.
    let said = run(&SHELL, "try { Set-Content $PSCommandPath 'x' } catch { 'locked' }\ntry { Remove-Item $PSCommandPath -ErrorAction Stop } catch { 'locked' }\ntry { Rename-Item $PSScriptRoot 'other' -ErrorAction Stop } catch { 'locked' }", None);
    assert_eq!(said.unwrap().printed, "locked\nlocked\nlocked");
}

#[test]
fn a_question_without_a_yes_leaves_no_files() {
    let job = asked(&OBJECT, "'x'");
    let own = job.script().parent().unwrap().to_path_buf();
    assert_eq!(std::fs::read_dir(&own).unwrap().count(), 2);
    drop(job);
    assert!(!own.exists());
    let job = asked(&SHELL, "'x'");
    let own = job.script().parent().unwrap().to_path_buf();
    std::fs::write(own.join("notes.txt"), "of the user").unwrap();
    drop(job);
    assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1, "only what Glider made goes");
}

#[test]
fn wrong_orders_are_explained() {
    let order = |script: &str| Order { script: script.into(), ..Order::default() };
    let error = |p: &'static Program, o: Order| Job::new(p, o).err().unwrap();
    assert!(error(&SHELL, order(" ")).contains("takes: PowerShell"));
    assert!(error(&GAME, order("x")).contains("needs `file`: the project"));
    assert!(error(&SHELL, Order { open: true, ..order("x") }).contains("cannot be reached while it is open"));
    // What can change from one moment to the next is looked at when it runs. The user is
    // asked anyway, or a script could slip through between the question and the start.
    private();
    let job = Job::new(&SHELL, Order { file: Some("C:/no/such.dwg".into()), ..order("x") }).unwrap().ask().unwrap();
    assert_eq!(job.approval().risk, Risk::Command);
    assert!(job.run(&mut |_| {}, &Stop::new()).unwrap_err().contains("There is no"));
    let job = Job::new(&CLOSED, order("x")).unwrap().ask().unwrap();
    assert_eq!(job.run(&mut |_| {}, &Stop::new()).unwrap_err(), "Pretend is not open. It has to be open for this.");
}

#[test]
fn command_lines_are_split_like_people_write_them() {
    assert_eq!(words("ffmpeg -i \"C:\\my videos\\a.mov\" -vf 'scale=1280:-2, fps=30' \\\n -y out.mp4", "ffmpeg").unwrap(), ["-i", r"C:\my videos\a.mov", "-vf", "scale=1280:-2, fps=30", "-y", "out.mp4"]);
    assert_eq!(words(r#"-metadata title="say \"hi\"" """#, "ffmpeg").unwrap(), ["-metadata", "title=say \"hi\"", ""]);
    // Joined into one long word, this would fail in a way that nobody understands.
    assert!(words("-i C:/Bob's/a.mp4 out.mp4", "ffmpeg").unwrap_err().contains("is not closed"));
}

//! These run on a window station of their own. It has a clipboard of its own, so that
//! what the user has copied is never touched.

use windows::Win32::Foundation::{CloseHandle, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0};
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows_core::PWSTR;

use super::*;
use crate::act::stopped;

const EVERYTHING: u32 = 0x1000_0000; // GENERIC_ALL

#[test]
fn the_clipboard_is_lent_and_given_back() {
    unsafe {
        let users = GetProcessWindowStation().expect("the station of this program");
        let station = CreateWindowStationW(PCWSTR::null(), 0, EVERYTHING, None).expect("a station can be made");
        // A desktop is always made on the station the program is on. Threads keep the
        // desktop they are on, so the other tests do not notice this.
        SetProcessWindowStation(station).expect("the new station can be entered");
        let desktop = CreateDesktopW(w!("glider-hands-clipboard"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), EVERYTHING, None);
        SetProcessWindowStation(users).expect("the old station can be entered again");
        let desktop = desktop.expect("a desktop can be made");
        let code = run_there(&format!("{}\\glider-hands-clipboard", station_name(station)));
        let _ = CloseDesktop(desktop);
        let _ = CloseWindowStation(station);
        assert_eq!(code, 0, "what went wrong stands above");
    }
}

/// Starts this program again on another desktop, with only the test below. What goes
/// wrong there is printed here.
unsafe fn run_there(place: &str) -> u32 {
    let me = std::env::current_exe().expect("this program has a path");
    let mut line = wide(&format!("\"{}\" --exact --ignored --nocapture clipboard::tests::on_a_station_of_its_own", me.display()));
    let mut place = wide(place);
    let mut child = PROCESS_INFORMATION::default();
    unsafe {
        let trouble = GetStdHandle(STD_ERROR_HANDLE).unwrap_or_default();
        let _ = SetHandleInformation(trouble, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(place.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdError: trouble,
            ..Default::default()
        };
        CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_NO_WINDOW, None, PCWSTR::null(), &start, &mut child)
            .expect("the test starts again");
        let mut code = 99;
        if WaitForSingleObject(child.hProcess, 60_000) == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(child.hProcess, &mut code);
        } else {
            let _ = TerminateProcess(child.hProcess, 98);
        }
        let _ = CloseHandle(child.hThread);
        let _ = CloseHandle(child.hProcess);
        code
    }
}

fn station_name(station: HWINSTA) -> String {
    let mut text = [0u16; 128];
    let bytes = size_of_val(&text) as u32;
    unsafe { GetUserObjectInformationW(HANDLE(station.0), UOI_NAME, Some(text.as_mut_ptr().cast()), bytes, None) }.expect("its name");
    String::from_utf16_lossy(&text[..text.iter().position(|c| *c == 0).unwrap_or(0)])
}

/// Another program: a window that copies and pastes, on a thread that keeps listening,
/// because Windows tells the last owner of the clipboard whenever it changes hands.
struct Program {
    handle: Handle,
    jobs: Sender<Job>,
}

type Job = Box<dyn FnOnce(&OfferWindow) + Send>;

impl Program {
    fn start() -> Program {
        let (jobs, to_do) = channel::<Job>();
        let (tell_handle, handle) = channel();
        std::thread::spawn(move || {
            let window = unsafe {
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
            };
            let window = OfferWindow(window.expect("a window"));
            tell_handle.send(window.0.0 as Handle).expect("somebody waits for it");
            loop {
                listen(Duration::from_millis(3));
                match to_do.try_recv() {
                    Ok(job) => job(&window),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => return,
                }
            }
        });
        Program { handle: handle.recv().expect("the program starts"), jobs }
    }

    fn does<T: Send + 'static>(&self, job: impl FnOnce(&OfferWindow) -> T + Send + 'static) -> T {
        let (tell, answer) = channel();
        self.jobs.send(Box::new(move |window| tell.send(job(window)).expect("somebody waits"))).expect("the program runs");
        answer.recv().expect("the program answers")
    }

    fn copy(&self, content: &[(u32, Vec<u8>)]) {
        let content = content.to_vec();
        self.does(move |window| {
            let _open = window.open_clipboard().expect("the clipboard is free");
            unsafe { EmptyClipboard() }.expect("it can be emptied");
            assert!(content.iter().all(|(format, bytes)| set(*format, bytes)));
        });
    }

    fn paste(&self, format: u32) -> Option<Vec<u8>> {
        self.does(move |window| {
            let _open = window.open_clipboard().expect("the clipboard is free");
            unsafe { IsClipboardFormatAvailable(format) }.ok()?;
            bytes_of(format)
        })
    }

    fn paste_text(&self) -> Option<String> {
        let bytes = self.paste(TEXT)?;
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

fn text(words: &str) -> Vec<u8> {
    wide(words).into_iter().flat_map(u16::to_le_bytes).collect()
}

#[test]
#[ignore = "started by the test above, on a window station of its own"]
fn on_a_station_of_its_own() {
    let here = station_name(unsafe { GetProcessWindowStation() }.expect("a station"));
    if here.eq_ignore_ascii_case("WinSta0") {
        return println!("this is the user's own clipboard, so nothing was tried");
    }
    let program = Program::start();
    let own_format = unsafe { RegisterClipboardFormatW(w!("Glider test data")) };
    let users = [(TEXT, text("what the user copied")), (own_format, vec![7, 0, 9, 250])];
    let is_back = |what: &str| {
        assert_eq!(program.paste_text().as_deref(), Some("what the user copied"), "{what}");
        let own = program.paste(own_format).expect("the program's own format");
        assert_eq!(own[..4], [7, 0, 9, 250], "{what}");
    };
    let go = Stop::new();

    program.copy(&users);
    let mut pasted = None;
    let lent = lend("Line one\nLine two é😀", program.handle, &go, || {
        pasted = program.paste_text();
        Ok(true)
    });
    assert_eq!(lent, Ok(Lent::Taken));
    assert_eq!(pasted.as_deref(), Some("Line one\r\nLine two é😀"));
    is_back("after a paste");

    assert_eq!(lend("nobody wants this", program.handle, &go, || Ok(true)), Ok(Lent::NotTaken));
    is_back("after nobody took it");

    let started = Instant::now();
    assert_eq!(lend("the order did not get through", program.handle, &go, || Ok(false)), Ok(Lent::NotTaken));
    assert!(started.elapsed() < TAKE_LIMIT, "there was nothing to wait for");
    is_back("after a paste that never happened");

    // The order may have been on its way already, so the text has to stay for a while.
    let failed = lend("x", program.handle, &go, || Err(stopped()));
    assert_eq!(failed, Err(stopped()));
    std::thread::sleep(TAKE_LIMIT + Duration::from_millis(400));
    is_back("after an error");

    let newer = lend("x", program.handle, &go, || {
        program.copy(&[(TEXT, text("copied meanwhile"))]);
        Ok(false)
    });
    assert_eq!(newer, Ok(Lent::NotTaken));
    assert_eq!(program.paste_text().as_deref(), Some("copied meanwhile"), "newer content is not overwritten");

    program.copy(&[]);
    let _ = lend("x", program.handle, &go, || Ok(program.paste_text().is_some()));
    assert_eq!(unsafe { CountClipboardFormats() }, 0, "an empty clipboard is empty again");

    program.copy(&users);
    let other = Program::start();
    other.does(|window| std::mem::forget(window.open_clipboard().expect("the clipboard is free")));
    let lent = lend("x", program.handle, &go, || panic!("there was nothing to paste"));
    other.does(|_| drop(OpenedClipboard));
    assert_eq!(lent, Ok(Lent::Unavailable));
    is_back("after another program kept the clipboard open");

    // Content its program promised but does not deliver, and content nobody else can read.
    let never = || -> Tried<bool> { panic!("there was nothing to paste") };
    program.does(|window| {
        let _open = window.open_clipboard().expect("the clipboard is free");
        let _ = unsafe { (EmptyClipboard(), SetClipboardData(TEXT, None)) };
    });
    let state = unsafe { GetClipboardSequenceNumber() };
    assert_eq!(lend("x", program.handle, &go, never), Ok(Lent::Unavailable));
    const ONLY_FOR_ITSELF: u32 = 0x0201;
    assert!(unsafe { IsClipboardFormatAvailable(TEXT) }.is_ok() && unsafe { GetClipboardSequenceNumber() } == state, "it was thrown away");
    program.copy(&[(ONLY_FOR_ITSELF, vec![1, 2, 3])]);
    assert_eq!(lend("x", program.handle, &go, never), Ok(Lent::Unavailable));
    assert!(program.paste(ONLY_FOR_ITSELF).is_some());

    // Something is copied right after Glider made its copy.
    program.copy(&users);
    let window = OfferWindow::open(wide("x"), 0).expect("a window");
    let before = keep(&window).expect("it can be read");
    program.copy(&[(TEXT, text("copied just now"))]);
    assert!(!offer(&window, before.state));
    assert_eq!(program.paste_text().as_deref(), Some("copied just now"));
    drop(window);

    program.copy(&users);
    let stop = Stop::new();
    let started = Instant::now();
    let halted = lend("x", program.handle, &stop, || {
        stop.cancel();
        Ok(true)
    });
    assert_eq!(halted, Err(stopped()));
    assert!(started.elapsed() < TAKE_LIMIT, "it did not wait for the text to be taken");
    std::thread::sleep(TAKE_LIMIT + Duration::from_millis(400));
    is_back("after a stop");
}

#[test]
fn pictures_and_live_links_are_not_copied_as_plain_memory() {
    const PLAIN_TEXT: u32 = 1;
    const PICTURE_AS_MEMORY: u32 = 8;
    const PICTURE_HANDLE: u32 = 2;
    const FILES: u32 = 15;
    assert!([PLAIN_TEXT, TEXT, PICTURE_AS_MEMORY, FILES].iter().all(|f| can_be_copied(*f, "")));
    assert!(can_be_copied(0xC0AB, "HTML Format"));
    assert!(!can_be_copied(PICTURE_HANDLE, "") && !can_be_copied(0xC0AC, "DataObject") && !can_be_copied(0x0301, ""));
}

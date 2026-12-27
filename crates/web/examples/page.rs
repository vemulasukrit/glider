//! Opens a page in a window that nobody sees and saves what it shows. `page <address> <out.png> <data folder>`

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use glider_web::{Browser, Seen};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

thread_local!(static SEEN: Cell<Vec<Seen>> = const { Cell::new(Vec::new()) });

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("trial"), WS_POPUP, -4000, 0, 1100, 760, None, None, None, None)?;
        let tell = Arc::new(|s: Seen| SEEN.set([SEEN.take(), vec![s]].concat()));
        let b = Browser::open(hwnd.0 as isize, std::path::Path::new(&a[3]), tell)?;
        let over = Rc::new(Cell::new(false));
        let mut msg = MSG::default();
        SetTimer(Some(hwnd), 1, 50, None);
        while !over.get() && t.elapsed().as_secs() < 25 && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            for s in SEEN.take() {
                println!("{:.2} s {s:?} {:?}", t.elapsed().as_secs_f32(), b.place());
                match s {
                    Seen::Ready => {
                        b.put(RECT { left: 0, top: 0, right: 1100, bottom: 760 }, 1.0);
                        b.show(true);
                        b.go(&a[1]);
                    }
                    Seen::Loaded => {
                        let (o, out) = (over.clone(), a[2].clone());
                        b.command("Runtime.evaluate", r#"{"expression":"document.images.length + ' pictures, ' + document.links.length + ' links'"}"#, |r| println!("{r:?}"))?;
                        b.picture(move |png| {
                            println!("{:?}", png.map(|p| std::fs::write(&out, &p).map(|_| p.len())));
                            o.set(true);
                        })?;
                    }
                    Seen::Failed => return Err(anyhow::anyhow!("failed")),
                    _ => {}
                }
            }
        }
        println!("{:.2} s over {}", t.elapsed().as_secs_f32(), over.get());
    }
    Ok(())
}

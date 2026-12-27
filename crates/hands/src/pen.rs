//! A pretend pen. Windows lets a program tap the screen with one, which presses what is
//! under it and leaves the user's mouse where it is. Works only on what can be seen.

use std::sync::{Mutex, PoisonError};

use glider_core::{Button, Point, Stop};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::Pointer::*;
use windows::Win32::UI::WindowsAndMessaging::{PEN_FLAG_BARREL, PEN_MASK_PRESSURE, PT_PEN};

use crate::act::{Tried, nap};
use crate::coords::{distance, pen_spot};
use crate::input::{Event, all_screens, note_our_touch, pointer, send};
use crate::win::input_is_ours;

/// Made at the first tap and kept, because a new pen for every tap would make some
/// programs greet it every time.
#[derive(Default)]
pub struct Pen(Mutex<Option<Device>>);

struct Device(HSYNTHETICPOINTERDEVICE);

// SAFETY: the handle belongs to the whole process, and only one thread at a time gets
// to it through the lock.
unsafe impl Send for Device {}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { DestroySyntheticPointerDevice(self.0) };
    }
}

const NEAR: POINTER_FLAGS = POINTER_FLAGS(POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UPDATE.0 | POINTER_FLAG_PRIMARY.0);
const DOWN: POINTER_FLAGS =
    POINTER_FLAGS(POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_DOWN.0 | POINTER_FLAG_PRIMARY.0);
const UP: POINTER_FLAGS = POINTER_FLAGS(POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UP.0 | POINTER_FLAG_PRIMARY.0);
const AWAY: POINTER_FLAGS = POINTER_FLAGS(POINTER_FLAG_UPDATE.0 | POINTER_FLAG_PRIMARY.0);

impl Pen {
    /// Taps a spot. `Ok(false)` if Windows has no pen for us or refused it.
    pub fn tap(&self, spot: Point, button: Button, times: u8, stop: &Stop) -> Tried<bool> {
        const CONTACT_MS: u64 = 25;
        const BETWEEN_TAPS_MS: u64 = 70;
        if button == Button::Middle || !input_is_ours() {
            return Ok(false);
        }
        let mut pen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if pen.is_none() {
            *pen = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) }.ok().map(Device);
        }
        let Some(device) = &*pen else { return Ok(false) };
        let mouse_before = pointer();
        let right = button == Button::Right;
        let mut fine = device.put(spot, NEAR, right);
        let mut stopped = Ok(());
        for n in 0..times {
            if n > 0 {
                stopped = nap(BETWEEN_TAPS_MS, stop);
            }
            if stopped.is_err() {
                break;
            }
            fine = fine && device.put(spot, DOWN, right);
            // Not interrupted by a stop: the pen must not stay on the glass.
            std::thread::sleep(std::time::Duration::from_millis(CONTACT_MS));
            fine = device.put(spot, UP, right) && fine;
        }
        device.put(spot, AWAY, false);
        note_our_touch();
        put_mouse_back(mouse_before, spot, stop);
        if !fine {
            // Windows took this pen away, as it does when the screens change. The next tap gets a new one.
            *pen = None;
        }
        stopped.map(|()| fine)
    }
}

impl Device {
    fn put(&self, spot: Point, flags: POINTER_FLAGS, barrel: bool) -> bool {
        let touches = flags.0 & POINTER_FLAG_INCONTACT.0 != 0;
        let info = POINTER_PEN_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_PEN,
                pointerFlags: flags,
                ptPixelLocation: pen_spot(spot, all_screens()),
                ..Default::default()
            },
            penFlags: if barrel { PEN_FLAG_BARREL } else { 0 },
            penMask: PEN_MASK_PRESSURE,
            pressure: if touches { 512 } else { 0 },
            ..Default::default()
        };
        let one = POINTER_TYPE_INFO { r#type: PT_PEN, Anonymous: POINTER_TYPE_INFO_0 { penInfo: info } };
        unsafe { InjectSyntheticPointerInput(self.0, &[one]) }.is_ok()
    }
}

/// Programs that do not know pens get mouse messages instead, and Windows moves the
/// pointer along, once for the press and once for the release, when the program gets to
/// them. If the pointer is anywhere else, the user moved it.
fn put_mouse_back(before: Option<Point>, tapped: Point, stop: &Stop) {
    const SAME_SPOT: f64 = 3.0;
    const LOOKS: usize = 10;
    let is_there = |p: Point| distance(p, tapped) <= SAME_SPOT;
    let Some(before) = before.filter(|&p| !is_there(p)) else { return };
    for _ in 0..LOOKS {
        if pointer().is_some_and(is_there) {
            let _ = send(&[Event::Go(before)]);
        }
        if nap(15, stop).is_err() {
            return;
        }
    }
}

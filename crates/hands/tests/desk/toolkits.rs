//! Windows Forms and WPF, which most business programs are made with. Both only believe
//! what was typed into a field once the keyboard has left it.

use std::time::{Duration, Instant};

use glider_core::{How, Kind, Read, Scene};

use crate::checks::{Check, checks};
use crate::kit::*;
use crate::stage::Place;

pub fn list() -> Vec<Check> {
    checks!(Place::HiddenDesktop, Some("starts PowerShell twice, which takes some 15 seconds"), [toolkit_windows_forms, toolkit_wpf])
}

/// Nothing may wait for a window to come to the front, because none may.
const QUICK: Duration = Duration::from_millis(1500);

fn toolkit_windows_forms() {
    let kit = Kit::with(Host::made_with("forms"), "Glider forms window");
    let scene = kit.read();
    let started = Instant::now();
    let typed = kit.does(type_into(&find(&scene, Kind::Edit, "Client"), "Acme"));
    assert!(typed.how == How::Message && started.elapsed() < QUICK, "{typed:?} after {:?}", started.elapsed());
    kit.host.says("client shows Acme");
    let started = Instant::now();
    let pressed = kit.press(&find(&scene, Kind::Button, "Save"));
    assert!(pressed.ok && started.elapsed() < QUICK, "{pressed:?} after {:?}", started.elapsed());
    kit.host.says("client saved Acme");
    kit.host.says("saved");
    kit.does(switch(&find(&scene, Kind::Check, "Send me news"), Some(true)));
    kit.host.says("news True");
    kit.does(choose(&find(&scene, Kind::Combo, "Country"), "India"));
    kit.host.says("country India");
    let picked = kit.press(&find(&scene, Kind::Item, "Fruit 3"));
    assert!(picked.ok, "{picked:?}");
    kit.host.says("fruit Fruit 3");
    kit.does(write_over(&amount_in(&scene), "12"));
    assert!(kit.press(&find(&scene, Kind::Button, "Save")).ok);
    kit.host.says("amount 12");
    kit.host.says("saved");
}

/// A number field with arrows. Windows Forms calls it a dropdown.
fn amount_in(scene: &Scene) -> glider_core::Item {
    scene.items.iter().find(|i| i.name == "Amount").unwrap_or_else(|| panic!("{}", scene.text(None))).clone()
}

fn toolkit_wpf() {
    let kit = Kit::with(Host::made_with("wpf"), "Glider wpf window");
    let scene = kit.read();
    // The very first request loads parts of WPF, so the time only counts from the second on.
    kit.does(write_over(&find(&scene, Kind::Edit, "Client"), "A"));
    kit.host.says("client shows A");
    let started = Instant::now();
    let typed = kit.does(write_over(&find(&scene, Kind::Edit, "Client"), "Acme"));
    assert!(typed.how == How::Direct && started.elapsed() < QUICK, "{typed:?} after {:?}", started.elapsed());
    kit.host.says("client shows Acme");
    let started = Instant::now();
    let pressed = kit.press(&find(&scene, Kind::Button, "Save"));
    assert!(pressed.ok && pressed.how == How::Direct && started.elapsed() < QUICK, "{pressed:?} after {:?}", started.elapsed());
    kit.host.says("client saved Acme");
    kit.host.says("saved");
    kit.does(switch(&find(&scene, Kind::Check, "Send me news"), Some(true)));
    kit.host.says("news True");
    kit.does(choose(&find(&scene, Kind::Combo, "Country"), "India"));
    kit.host.says("country India");
    kit.does(type_into(&find(&scene, Kind::Slider, "Loudness"), "4"));
    kit.host.says("loudness 4");
    assert!(kit.press(&find(&scene, Kind::Item, "Fruit 3")).ok);
    kit.host.says("fruit Fruit 3");
    // Rows further down do not exist before the list is moved there.
    kit.does(choose(&find(&scene, Kind::List, "Fruit"), "Fruit 47"));
    kit.host.says("fruit Fruit 47");
    let looked = glider_core::Hands::read(&kit.hands, &Read { window: Some(kit.title.into()), find: Some("save".into()), limit: 0 });
    assert_eq!(looked.expect("the window can be read").items.len(), 1);
}

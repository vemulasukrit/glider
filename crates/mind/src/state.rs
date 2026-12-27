//! What the screen looks like as a few numbers, and which control is which (MIND.md 1.2 and 1.4). Pure.

use std::collections::{HashMap, HashSet};

use glider_core::{Item, Kind, Point, Scene};

use crate::attempt::Prints;
use crate::fold::{self, Print};
use crate::tuning::Tuning;

/// The name of a control that stays the same when its number changes: kind, folded name, up to two
/// named parents, and its number among equals.
pub fn identity(scene: &Scene, item: &Item) -> String {
    let own = plain(item);
    let Some(at) = scene.items.iter().position(|i| std::ptr::eq(i, item)).or_else(|| scene.items.iter().position(|i| i.id == item.id)) else {
        return own;
    };
    let above = parents(&scene.items, at);
    // Folding a name takes a while, and names of another length are other names.
    let may_be_equal = |i: &Item| i.kind == item.kind && i.name.len().abs_diff(item.name.len()) <= 4;
    let is_equal = |n: &usize| may_be_equal(&scene.items[*n]) && plain(&scene.items[*n]) == own && parents(&scene.items, *n) == above;
    let before = (0..at).filter(is_equal).count();
    let number = if before > 0 { format!("#{}", before + 1) } else { String::new() };
    let inside: String = above.iter().map(|p| format!(" in \"{p}\"")).collect();
    format!("{own}{number}{inside}")
}

fn plain(item: &Item) -> String {
    format!("{} \"{}\"", item.kind.word(), fold::name(&item.name))
}

/// Folded names of the two closest named boxes around a control, the closest first.
fn parents(items: &[Item], at: usize) -> Vec<String> {
    let mut depth = items[at].depth;
    let mut out = Vec::new();
    for item in items[..at].iter().rev() {
        if depth == 0 || out.len() == 2 {
            break;
        }
        if item.depth < depth {
            depth = item.depth;
            let name = fold::name(&item.name);
            if !name.is_empty() {
                out.push(name);
            }
        }
    }
    out
}

/// The one control that is called this, for steps whose target came as a place in a picture. `words`
/// begin with the kind: `button "Save"`.
pub fn named<'a>(scene: &'a Scene, words: &str) -> Option<&'a Item> {
    let (kind, rest) = words.split_once('"')?;
    let name = fold::name(rest.rsplit_once('"')?.0);
    let kind = kind.trim();
    let mut fits = scene.items.iter().filter(|i| i.kind.word() == kind && fold::name(&i.name) == name);
    let one = fits.next().filter(|_| !name.is_empty())?;
    fits.next().is_none().then_some(one)
}

/// The cell of a 64 x 64 grid over the window, for a spot that hits no control.
pub fn cell(scene: &Scene, at: Point) -> String {
    let area = scene.window.as_ref().map(|w| w.area).filter(|a| !a.is_empty());
    let (x, y) = match area {
        Some(a) => ((at.x - a.x) * 64 / a.w, (at.y - a.y) * 64 / a.h),
        None => (at.x / 32, at.y / 32),
    };
    format!("spot {x},{y}")
}

/// The name of the document or page in front: the window title without the mark for "not saved", the
/// name of the program, and everything that changes from day to day.
pub fn document(scene: &Scene) -> String {
    let title = scene.window.as_ref().map_or("", |w| w.title.as_str());
    let title = title.split(" - ").next().unwrap_or(title).trim_matches(['*', '•', '●', ' ']);
    fold::title(title)
}

/// The fingerprints, without restless controls and without password fields. For a step without a control
/// (a key), `item` is the one that has the keyboard.
pub fn prints(scene: &Scene, item: Option<&Item>, version: Option<&str>, restless: &Restless) -> Prints {
    let window = scene.window.as_ref();
    let title = window.map(|w| w.title.trim_start_matches(['*', '•', '●', ' '])).unwrap_or_default();
    let app = window.map_or("", |w| w.app.as_str());
    let quiet = restless.hidden(scene);
    let [mut form, mut place, mut all, mut words] = [Print::default(); 4];
    form.add(app);
    place.add(app).add(version.unwrap_or_default()).add(&fold::title(title));
    all.add(app).add(&window.map_or(String::new(), |w| fold::name(&w.title)));
    for (n, i) in scene.items.iter().enumerate() {
        if i.password || quiet.contains(&n) {
            continue;
        }
        let name = fold::name(&i.name);
        // That a progress bar is there says something. How far it is does not.
        if i.kind == Kind::Progress {
            all.add("progress").add(&name);
            continue;
        }
        let state = u64::from(i.enabled) | state_of(i.on) << 1 | state_of(i.open) << 3;
        let value = i.value.as_deref().map_or(0, fold::number);
        words.add(i.kind.word()).add(&without_digits(&name)).add_number(state);
        if is_field(i) {
            form.add(i.kind.word()).add(&name).add_number(value).add_number(state_of(i.on));
        } else if i.on == Some(true) {
            // What is selected decides what most buttons do.
            form.add("chosen").add(&name);
        }
        if i.can.anything() {
            place.add(i.kind.word()).add(&name);
        }
        all.add(i.kind.word()).add(&name).add_number(value).add_number(state);
    }
    Prints { spot: spot(scene, item, title), form: form.0, place: place.0, all: all.0, words: words.0 }
}

/// Every row of digits as one `#`. `fold::title` does more, but this runs for each control before each step.
fn without_digits(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c.is_ascii_digit() {
            true if out.ends_with('#') => {}
            true => out.push('#'),
            false => out.push(c),
        }
    }
    out
}

/// The state of the control itself, and which dialog it is in.
fn spot(scene: &Scene, item: Option<&Item>, title: &str) -> u64 {
    let mut print = Print::default();
    print.add(&fold::title(title));
    let Some(item) = item else { return print.0 };
    // The control as it is in this list. The one handed over may be older.
    let now = scene.items.iter().find(|i| i.id == item.id && i.kind == item.kind).unwrap_or(item);
    let is_empty = now.value.as_deref().is_none_or(|v| v.trim().is_empty());
    let filled = if now.password { 0 } else { u64::from(!is_empty) };
    print.add(&plain(now)).add_number(u64::from(now.enabled)).add_number(state_of(now.on)).add_number(state_of(now.open)).add_number(filled);
    print.0
}

const fn state_of(is: Option<bool>) -> u64 {
    match is {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }
}

/// A field, a tick or a slider: something the user fills in.
fn is_field(i: &Item) -> bool {
    i.can.fill || matches!(i.kind, Kind::Edit | Kind::Check | Kind::Radio | Kind::Combo | Kind::Slider | Kind::Spinner)
}

/// Whether a field may never count as restless. A slider may: the one of a film moves by itself.
fn is_filled_by_people(i: &Item) -> bool {
    i.can.fill || matches!(i.kind, Kind::Edit | Kind::Check | Kind::Radio | Kind::Combo | Kind::Spinner)
}

/// Controls that change while nobody acts. One list for each window, which ends with the window.
#[derive(Clone, Debug, Default)]
pub struct Restless {
    /// How often each control of a window (by its handle) has changed by itself.
    changes: HashMap<isize, HashMap<String, u8>>,
    /// From so many changes on, a control is left out.
    enough: u8,
}

/// A control by its number, which stays the same as long as the control lives.
fn by_id(item: &Item) -> String {
    format!("id {}", item.id)
}

/// A control by its place: an advert is made anew every time, with a new number and a new name.
fn seats(scene: &Scene) -> Vec<String> {
    let mut count: HashMap<String, u32> = HashMap::new();
    let seat = |at: usize| {
        let seat = format!("{} {}", scene.items[at].kind.word(), parents(&scene.items, at).join("/"));
        let n = count.entry(seat.clone()).or_default();
        *n += 1;
        format!("{seat} {n}")
    };
    (0..scene.items.len()).map(seat).collect()
}

impl Restless {
    /// Two readings of the same window with no step in between. `quiet_s` = seconds since the last step
    /// of Glider or the last use of mouse or keyboard by the user.
    pub fn learn(&mut self, before: &Scene, after: &Scene, quiet_s: f64, t: &Tuning) {
        self.enough = t.restless.0;
        let (Some(old), Some(new)) = (&before.window, &after.window) else { return };
        self.changes.retain(|window, _| *window == new.hwnd || after.others.is_empty() || after.others.iter().any(|w| w.hwnd == *window));
        if old.hwnd != new.hwnd || fold::title(&old.title) != fold::title(&new.title) || quiet_s <= t.restless.1 {
            return;
        }
        let known: HashMap<u32, &Item> = before.items.iter().map(|i| (i.id, i)).collect();
        let shared = after.items.iter().filter(|i| known.contains_key(&i.id)).count();
        // Most of it is new: this is another page, and says nothing about single controls.
        if shared * 2 < after.items.len() {
            return;
        }
        let mut changed: HashSet<String> = HashSet::new();
        let may = |i: &Item| !is_filled_by_people(i);
        for i in after.items.iter().filter(|i| may(i)) {
            if known.get(&i.id).is_some_and(|was| !is_same(was, i)) {
                changed.insert(by_id(i));
            }
        }
        if before.items.len() == after.items.len() {
            let now: HashSet<u32> = after.items.iter().map(|i| i.id).collect();
            let was: HashMap<String, &Item> = seats(before).into_iter().zip(&before.items).collect();
            for (seat, i) in seats(after).into_iter().zip(&after.items) {
                let made_anew = !known.contains_key(&i.id) && was.get(&seat).is_some_and(|was| !now.contains(&was.id) && !is_same(was, i));
                if made_anew && may(i) {
                    changed.insert(seat);
                }
            }
        }
        let list = self.changes.entry(new.hwnd).or_default();
        for key in changed {
            let n = list.entry(key).or_default();
            *n = n.saturating_add(1);
        }
    }

    /// Which controls of a scene are left out of the fingerprints, by their place in the list.
    fn hidden(&self, scene: &Scene) -> HashSet<usize> {
        let list = scene.window.as_ref().and_then(|w| self.changes.get(&w.hwnd));
        let Some(list) = list.filter(|l| l.values().any(|n| *n >= self.enough)) else { return HashSet::new() };
        let is_restless = |key: &str| list.get(key).is_some_and(|n| *n >= self.enough);
        let seats = seats(scene);
        let fits = |n: &usize| (is_restless(&by_id(&scene.items[*n])) || is_restless(&seats[*n])) && !is_filled_by_people(&scene.items[*n]);
        (0..scene.items.len()).filter(fits).collect()
    }
}

fn is_same(a: &Item, b: &Item) -> bool {
    (&a.name, &a.value, a.on, a.open, a.enabled) == (&b.name, &b.value, b.on, b.open, b.enabled)
}

#[cfg(test)]
mod tests {
    use glider_core::{Area, Can, WindowInfo};

    use super::*;

    fn item(id: u32, kind: Kind, name: &str) -> Item {
        let press = matches!(kind, Kind::Button | Kind::Item);
        Item { id, kind, name: name.into(), enabled: true, can: Can { press, fill: kind == Kind::Edit, ..Can::default() }, ..Item::default() }
    }

    fn scene(items: Vec<Item>) -> Scene {
        let window = WindowInfo { hwnd: 7, title: "*Budget 2026 - Excel".into(), app: "excel".into(), area: Area::new(100, 100, 640, 640), ..WindowInfo::default() };
        Scene { window: Some(window), items, ..Scene::default() }
    }

    fn look(s: &Scene) -> Prints {
        prints(s, s.items.first(), Some("16.0"), &Restless::default())
    }

    #[test]
    fn a_control_keeps_its_name_when_its_number_changes() {
        let group = |id, name| Item { depth: 0, ..item(id, Kind::Group, name) };
        let inner = |id, name| Item { depth: 1, ..item(id, Kind::Button, name) };
        let a = scene(vec![group(1, "Header"), inner(2, "&Save…"), group(3, "Footer"), inner(4, "Save"), inner(5, "Save")]);
        assert_eq!(identity(&a, &a.items[1]), "button \"save\" in \"header\"");
        assert_eq!(identity(&a, &a.items[3]), "button \"save\" in \"footer\"");
        assert_eq!(identity(&a, &a.items[4]), "button \"save\"#2 in \"footer\"");
        let mut b = a.clone();
        b.items.iter_mut().for_each(|i| i.id += 100);
        assert_eq!(identity(&b, &b.items[4]), identity(&a, &a.items[4]));
        assert_eq!(identity(&a, &item(99, Kind::Link, "Elsewhere")), "link \"elsewhere\"");
    }

    #[test]
    fn a_place_in_a_picture_finds_its_control_only_if_there_is_one() {
        let s = scene(vec![item(1, Kind::Button, "Save"), item(2, Kind::Button, "Next"), item(3, Kind::Button, "Next")]);
        assert_eq!(named(&s, "button \"Save\"").map(|i| i.id), Some(1));
        assert_eq!(named(&s, "button \"Next\"").map(|i| i.id), None, "two fit");
        for none in ["link \"Save\"", "a place", "", "control \"\"", "\""] {
            assert!(named(&s, none).is_none(), "{none}");
        }
        assert_eq!(cell(&s, Point::new(105, 109)), "spot 0,0");
        assert_eq!(cell(&s, Point::new(420, 739)), "spot 32,63");
        assert_eq!(cell(&Scene::default(), Point::new(64, 0)), "spot 2,0");
        assert_eq!([document(&s), document(&Scene::default())], ["budget #", ""]);
    }

    #[test]
    fn each_print_sees_its_own_part() {
        let field = Item { value: Some("1".into()), ..item(2, Kind::Edit, "Date") };
        let a = scene(vec![item(1, Kind::Button, "Save"), field, item(3, Kind::Text, "Ready")]);
        let (now, mut b) = (look(&a), a.clone());
        assert_eq!(look(&b), now);
        b.items[1].value = Some("2".into());
        let other = look(&b);
        assert!(other.form != now.form && other.spot == now.spot && other.place == now.place && other.all != now.all);
        let mut b = a.clone();
        b.items[0].enabled = false;
        let other = look(&b);
        assert!(other.spot != now.spot && other.form == now.form && other.place == now.place);
        let mut b = a.clone();
        b.items[2].name = "Saved".into();
        let other = look(&b);
        assert!((other.spot, other.form, other.place) == (now.spot, now.form, now.place) && other.all != now.all && other.words != now.words);
        let mut b = a.clone();
        b.items[2].name = "Ready 5".into();
        let five = look(&b);
        b.items[2].name = "Ready 6".into();
        assert!(look(&b).all != five.all && look(&b).words == five.words, "a counter is only in `all`");
        let mut b = a.clone();
        b.items.push(item(4, Kind::Button, "New"));
        assert!(look(&b).place != now.place && look(&b).form == now.form);
        // Which row is chosen belongs to the form: "Delete" does nothing without one.
        let mut b = a.clone();
        b.items.push(Item { on: Some(true), ..item(5, Kind::Item, "report.pdf") });
        assert_ne!(look(&b).form, now.form);
    }

    #[test]
    fn passwords_and_cursors_are_in_no_print() {
        let box_with = |text: &str| Item { password: true, value: Some(text.into()), ..item(2, Kind::Edit, "Password") };
        let a = scene(vec![item(1, Kind::Button, "OK"), box_with("a")]);
        let mut b = scene(vec![item(1, Kind::Button, "OK"), box_with("b")]);
        b.items[0].focused = true;
        assert_eq!(look(&a), look(&b));
        let at_box = |s: &Scene| prints(s, Some(&s.items[1]), None, &Restless::default());
        assert_eq!(at_box(&a), at_box(&b));
    }

    #[test]
    fn a_clock_an_advert_and_a_bar_change_nothing_after_a_while() {
        let t = Tuning::default();
        let at = |n: u32| {
            let bar = Item { value: Some(n.to_string()), ..item(3, Kind::Progress, "Copying") };
            let film = Item { value: Some(n.to_string()), ..item(6, Kind::Slider, "Time") };
            // The advert is a new control every time.
            scene(vec![item(1, Kind::Button, "Save"), item(2, Kind::Text, &format!("10:{n:02}")), bar, item(100 + n, Kind::Link, &format!("Buy {n}")), film, item(4, Kind::Edit, "Name"), item(5, Kind::Text, "Total")])
        };
        let mut restless = Restless::default();
        let look = |n, r: &Restless| prints(&at(n), None, None, r);
        assert_ne!(look(1, &restless), look(2, &restless));
        for n in 1..=2 {
            restless.learn(&at(n), &at(n + 1), 11.0, &t);
            restless.learn(&at(n), &at(n + 1), 9.0, &t);
        }
        assert_ne!(look(3, &restless), look(4, &restless), "two changes are not enough, and those soon after a step do not count");
        restless.learn(&at(3), &at(4), 60.0, &t);
        assert_eq!(look(4, &restless), look(5, &restless));
        let mut typed = at(5);
        typed.items[5].value = Some("Maya".into());
        assert_ne!(prints(&typed, None, None, &restless), look(5, &restless), "the rest is still seen");
    }

    #[test]
    fn a_field_is_never_restless_and_the_list_ends_with_the_window() {
        let t = Tuning::default();
        let with = |v: &str| scene(vec![Item { value: Some(v.into()), ..item(1, Kind::Edit, "Price") }, item(2, Kind::Text, v)]);
        let mut restless = Restless::default();
        for _ in 0..5 {
            restless.learn(&with("1"), &with("2"), 99.0, &t);
        }
        let look = |v: &str, r: &Restless| prints(&with(v), None, None, r);
        assert_ne!(look("1", &restless).form, look("2", &restless).form);
        assert_eq!(restless.hidden(&with("1")).len(), 1);
        let mut other = with("1");
        other.window.as_mut().unwrap().hwnd = 8;
        other.others.push(WindowInfo { hwnd: 9, ..WindowInfo::default() });
        restless.learn(&other, &other, 99.0, &t);
        assert!(restless.hidden(&with("1")).is_empty());
    }
}

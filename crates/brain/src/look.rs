//! Reading the screen: the list of controls, and finding the one that is meant.

use std::sync::Arc;
use std::time::Duration;

use glider_core::{Area, Item, Kind, Look, LookAt, Picture, Point, Read, Scene, Target};

use crate::Body;
use crate::lines::{On, Part};
use crate::words::{cut, plain};

/// A control or a place that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub target: Target,
    pub item: Option<Item>,
}

/// What a line may refer to: the newest list, and the last picture the model has seen.
#[derive(Clone, Default)]
pub struct View {
    pub scene: Arc<Scene>,
    pub picture: Option<Arc<Picture>>,
    /// What the condition of this very line has found.
    pub it: Option<Found>,
    /// Glider has changed something since the list was read, so a name in it may stand for something else now.
    pub stale: bool,
    /// The list was read a moment ago, and nothing was done since.
    pub fresh: bool,
}

/// Runs something that blocks, without holding up anybody else. None if it broke down.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

/// Sleeps, but not at all for 0: even the shortest sleep of Windows takes up to 16 ms.
pub async fn pause(ms: u64) {
    if ms > 0 {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}

/// Only to see whether something is different: it takes a hundredth of what a list takes.
pub const SMALL: Look = Look { at: LookAt::Front, max_w: 480, max_h: 300, sharp: false };

/// The front window as it is now. A window that cannot be read counts as one that says nothing.
pub fn read(body: &Body) -> Scene {
    body.hands.read(&Read::default()).unwrap_or_else(|_| Scene { thin: true, ..Scene::default() })
}

/// Desktop pixels of a part of the last picture.
pub fn to_desktop(picture: Option<&Picture>, part: Part) -> Option<Area> {
    let p = picture?;
    // Edges, not the middles of dots as for a press: a copy must fit to the pixel.
    let edge = |at: i32, size: u32, start: i32, length: i32| start + (f64::from(at) * f64::from(length) / f64::from(size.max(1))).round() as i32;
    let (x, y) = (|at| edge(at, p.w, p.covers.x, p.covers.w), |at| edge(at, p.h, p.covers.y, p.covers.h));
    let (left, top) = (x(part.x), y(part.y));
    Some(Area::new(left, top, (x(part.x + part.w) - left).max(1), (y(part.y + part.h) - top).max(1)))
}

const NO_PICTURE: &str = "there was no picture to measure @x,y in, use a number or write: look";

impl View {
    /// Finds a target without waiting. `Err` says why, for the model.
    pub fn find(&self, body: &Body, on: &On) -> Result<Found, String> {
        match on {
            On::It => self.it.clone().ok_or_else(|| "there is no \"it\" here, name the control".into()),
            On::Spot(x, y) => {
                let picture = self.picture.as_ref().ok_or(NO_PICTURE)?;
                // The corner of a screen is a button too ("show desktop"), so a place outside is never moved to the edge.
                let (w, h) = (f64::from(picture.w), f64::from(picture.h));
                if !(0.0..w).contains(&f64::from(*x)) || !(0.0..h).contains(&f64::from(*y)) {
                    return Err(format!("@{x},{y} is outside of the picture, which is {w} x {h}"));
                }
                let at = picture.to_desktop((*x).into(), (*y).into());
                Ok(Found { target: Target::At(at), item: crate::place::under(&self.scene, at).cloned() })
            }
            On::Row(id) => {
                let there = body.hands.locate(Target::Id(*id)).is_some();
                let item = self.scene.item(*id).cloned();
                if there { Ok(Found { target: Target::Id(*id), item }) } else { Err(format!("control {id} is gone")) }
            }
            On::Name { name, kind, nth } => {
                let all = by_name(&self.scene, name, *kind);
                let item = match (nth, all.as_slice()) {
                    (Some(n), all) => all.get(usize::from(*n) - 1).ok_or_else(|| format!("there are only {} \"{}\"", all.len(), cut(name, 40)))?,
                    (None, [one]) => one,
                    (None, []) => return Err(format!("there is no \"{}\" here", cut(name, 60))),
                    // The same page in two tabs: either will do, and the open one is nearest.
                    (None, many) if many.iter().all(|i| i.kind == Kind::Tab && i.name == many[0].name) => many.iter().find(|i| i.on == Some(true)).unwrap_or(&many[0]),
                    (None, many) => return Err(format!("{} controls fit \"{}\", use a number: {}", many.len(), cut(name, 40), rows(many))),
                };
                Ok(Found { target: Target::Id(item.id), item: Some((*item).clone()) })
            }
        }
    }

    /// Like `find`, but looks again if it is not there yet: windows need a moment to open.
    pub async fn find_soon(&mut self, body: &Arc<Body>, on: &On) -> Result<Found, String> {
        // On a long page each look takes a second. The model finds another way sooner than a missing button comes.
        const ENOUGH: Duration = Duration::from_millis(2200);
        let (mut last, began) = (String::new(), std::time::Instant::now());
        for wait in [0, 60, 200, 500, 900] {
            if wait > 60 && began.elapsed() > ENOUGH {
                break;
            }
            pause(wait).await;
            let (view, wanted, body) = (self.clone(), on.clone(), body.clone());
            let first = wait == 0 && !self.stale;
            let looked = blocking(move || {
                // The newest list is usually good enough. Only a miss costs a new one.
                let mut view = view;
                if !first {
                    view.scene = Arc::new(read(&body));
                }
                let mut found = view.find(&body, &wanted);
                if let (Err(_), false, On::Name { name, .. }) = (&found, first, &wanted) {
                    // A long window shows only a part of its controls. Ask for this one by name.
                    let ask = Read { find: Some(name.clone()), ..Read::default() };
                    if let Ok(scene) = body.hands.read(&ask) {
                        let wide = View { scene: Arc::new(scene), ..view.clone() };
                        found = wide.find(&body, &wanted).or(found);
                    }
                }
                (view.scene, found)
            });
            let Some((scene, found)) = looked.await else { continue };
            self.scene = scene;
            (self.stale, self.fresh) = (false, self.fresh || !first);
            match found {
                Ok(found) => return Ok(found),
                // Waiting does not bring a picture, and does not make two buttons one.
                Err(why) if matches!(on, On::Spot(..) | On::It) || (wait > 0 && why.contains("controls fit")) => return Err(why),
                Err(why) => last = why,
            }
        }
        Err(last)
    }
}

fn rows(items: &[&Item]) -> String {
    let some = items.iter().take(6).map(|i| cut(&i.line(None), 60));
    some.collect::<Vec<_>>().join(", ")
}

/// The controls with this name, best kind of match only: the whole name, else its beginning,
/// else a part of it.
pub fn by_name<'a>(scene: &'a Scene, name: &str, kind: Option<Kind>) -> Vec<&'a Item> {
    let want = plain(name);
    if want.is_empty() {
        return Vec::new();
    }
    let whole = |i: &&Item| plain(&i.name) == want;
    let begins = |i: &&Item| plain(&i.name).strip_prefix(&want).is_some_and(|rest| rest.starts_with(' '));
    let holds = |i: &&Item| format!(" {} ", plain(&i.name)).contains(&format!(" {want} "));
    for wanted in [kind, None] {
        let fits = || scene.items.iter().filter(|i| wanted.is_none_or(|k| i.kind == k));
        for all in [fits().filter(whole).collect::<Vec<_>>(), fits().filter(begins).collect(), fits().filter(holds).collect()] {
            if !all.is_empty() {
                return useful(all);
            }
        }
        if kind.is_none() {
            break;
        }
    }
    Vec::new()
}

/// "Save" is often there twice: as a button and as the words on it.
fn useful(all: Vec<&Item>) -> Vec<&Item> {
    for better in [|i: &&Item| i.can.anything() && i.enabled, |i: &&Item| i.can.anything(), |i: &&Item| !matches!(i.kind, Kind::Text | Kind::Group)] {
        let some: Vec<&Item> = all.iter().copied().filter(better).collect();
        if !some.is_empty() {
            return some;
        }
    }
    all
}

/// "3" is the same value as "3.00", and "Priya " the same as "priya".
pub fn same_value(is: &str, want: &str) -> bool {
    if is.trim() == want.trim() || plain(is) == plain(want) {
        return true;
    }
    let number = |t: &str| {
        let t = t.trim();
        let end = t.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-'))).unwrap_or(t.len());
        t[..end].parse::<f64>().ok().map(|n| (n, t[end..].trim().to_lowercase()))
    };
    match (number(is), number(want)) {
        (Some((a, unit)), Some((b, wanted))) => (a - b).abs() < 1e-9 && (unit == wanted || wanted.is_empty() || unit.is_empty()),
        _ => false,
    }
}

/// Where a found thing is, in desktop pixels.
pub fn area_of(body: &Body, found: &Found) -> Option<Area> {
    match found.target {
        Target::At(Point { x, y }) => Some(Area::new(x - 12, y - 12, 24, 24)),
        id => body.hands.locate(id),
    }
}

#[cfg(test)]
mod tests {
    use glider_core::Can;

    use super::*;

    fn item(id: u32, kind: Kind, name: &str) -> Item {
        Item { id, kind, name: name.into(), enabled: true, can: Can { press: kind != Kind::Text, ..Can::default() }, ..Item::default() }
    }

    #[test]
    fn the_right_one_is_found_by_name() {
        let scene = Scene {
            items: vec![
                item(1, Kind::Text, "Save"),
                item(2, Kind::Button, "Save"),
                item(3, Kind::Button, "Save as…"),
                item(4, Kind::Link, "Save"),
                item(5, Kind::Button, "Don't save"),
                item(6, Kind::Button, "Print (Ctrl+P)"),
            ],
            ..Scene::default()
        };
        let ids = |name: &str, kind| by_name(&scene, name, kind).iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids("save", None), [2, 4]);
        assert_eq!(ids("Save", Some(Kind::Button)), [2]);
        assert_eq!(ids("Save as", None), [3]);
        assert_eq!(ids("print", None), [6]);
        assert_eq!(ids("Print", Some(Kind::MenuItem)), [6], "a wrong kind does not hide the only one");
        assert!(ids("Send", None).is_empty() && ids("sav", None).is_empty());
    }

    #[test]
    fn values_are_compared_like_a_person_would() {
        assert!(same_value("4.00 mm", "4 mm") && same_value("4", "4.0") && same_value("Priya ", "priya") && same_value("4 mm", "4"));
        assert!(!same_value("3 mm", "4 mm") && !same_value("4 cm", "4 mm") && !same_value("", "4"));
    }
}

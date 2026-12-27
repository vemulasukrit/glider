//! Puts one reading of a window together for the model.

use std::time::Instant;

use glider_core::{Item, Read, Scene, WindowInfo};

use crate::DeskHands;
use crate::book::{Live, Sighting};
use crate::desktop::{Front, desktop_icons, info};
use crate::flatten::{Flat, Names, USUAL_LIMIT, Wish, flatten};
use crate::namesakes::{Namesakes, ToldBy, outward};
use crate::uia::{Element, Snapshot};
use crate::win::Handle;
use crate::words::Search;

impl DeskHands {
    /// The error is written for the model.
    pub(crate) fn scene(&self, ask: &Read) -> Result<Scene, String> {
        let started = Instant::now();
        let front = match &ask.window {
            Some(name) => Front::Window(self.desk.find(name)?),
            None => self.desk.front(),
        };
        let mut scene = match front {
            Front::Window(window) => self.window_scene(window, ask)?,
            Front::Hidden => Scene { window: Some(hidden_window()), ..Scene::default() },
            Front::Desktop => self.icons_scene(ask),
        };
        let shown = scene.window.as_ref().map_or(0, |w| w.hwnd);
        scene.others = self.desk.all().into_iter().filter(|w| w.hwnd != shown).collect();
        scene.ms = started.elapsed().as_millis() as u32;
        Ok(scene)
    }

    fn window_scene(&self, window: WindowInfo, ask: &Read) -> Result<Scene, String> {
        self.workplace.note(window.hwnd, &self.desk);
        if window.admin {
            // Windows shows us such a window but does not let us look into it.
            return Ok(Scene { window: Some(window), thin: true, ..Scene::default() });
        }
        let (items, more, thin) = self.items_of(&window, ask)?;
        Ok(Scene { window: Some(window), items, more, thin, ..Scene::default() })
    }

    /// With no window open there are still the icons on the desktop.
    fn icons_scene(&self, ask: &Read) -> Scene {
        let icons = desktop_icons().map(info).and_then(|desktop| self.items_of(&desktop, ask).ok());
        let (items, more, _) = icons.unwrap_or_default();
        Scene { items, more, ..Scene::default() }
    }

    /// The controls, how many were left out, and whether a picture is needed as well.
    fn items_of(&self, window: &WindowInfo, ask: &Read) -> Result<(Vec<Item>, usize, bool), String> {
        /// A longer list would only drown a model, however much it asked for.
        const MOST_ITEMS: usize = 2_000;
        let search = ask.find.as_deref().map(Search::new).filter(|s| !s.is_empty());
        let snapshot = self.reader.read(window, search.is_some(), None)?;
        self.secrets.learn(window.hwnd, &snapshot);
        let flat = flatten(
            &snapshot.nodes,
            &Wish {
                window: window.area,
                popups_end: snapshot.popups_end,
                search: search.as_ref(),
                limit: if ask.limit == 0 { USUAL_LIMIT } else { ask.limit.min(MOST_ITEMS) },
                no_places: window.minimized,
            },
        );
        let numbers = self.numbers(window, &snapshot, &flat);
        let items = flat.lines.into_iter().zip(numbers).map(|(line, id)| Item { id, ..line.item }).collect();
        Ok((items, flat.more, flat.thin))
    }

    fn numbers(&self, window: &WindowInfo, snapshot: &Snapshot, flat: &Flat) -> Vec<u32> {
        let names = Names::find(&snapshot.nodes);
        let namesakes = Namesakes::find(&snapshot.nodes, &names);
        let seen = flat.lines.iter().map(|line| sighting(snapshot, line.node, &line.item.name, namesakes.told_by(line.node)));
        let seen: Vec<Sighting<Element>> = seen.collect();
        self.book().number(window.hwnd, window.pid, &seen)
    }
}

/// A control of a reading, ready to be written into the book.
pub fn sighting<'a>(snapshot: &'a Snapshot, i: usize, name: &'a str, told_by: ToldBy) -> Sighting<'a, Element> {
    let row = told_by.row().map(|row| snapshot.elements[outward(&snapshot.nodes, i, row.steps)].clone());
    let live = Live { control: snapshot.elements[i].clone(), row };
    Sighting { top: snapshot.top_of(i), nodes: &snapshot.nodes, at: i, name, told_by, live }
}

/// Stands for a window the model must not know anything about.
fn hidden_window() -> WindowInfo {
    const NO_WINDOW: Handle = 0;
    WindowInfo { hwnd: NO_WINDOW, title: "(a window the user keeps hidden from Glider)".into(), front: true, ..WindowInfo::default() }
}

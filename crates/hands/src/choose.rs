//! Picking one of several: dropdowns, lists, tabs and radio buttons. And switches.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use glider_core::{How, Kind, Outcome, Stop, Target};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

use crate::DeskHands;
use crate::act::{Tried, nap};
use crate::aim::{Aim, Control, LOOK};
use crate::flatten::{shorten, tick_of};
use crate::messages::{self, page_around};
use crate::node::{Maker, Node};
use crate::patterns::Over;
use crate::press::{Click, refuse_greyed_out};
use crate::uia::{Fault, Snapshot};
use crate::win::Handle;
use crate::words::{Found, pick, says_something};

/// How long a dropdown may take to show its options.
const OPENING: Duration = Duration::from_millis(1800);
/// How often a long list is moved on to look for an option further down.
const MOST_PAGES: usize = 40;

/// One thing that can be picked.
struct Choice {
    top: Handle,
    control: Control,
}

impl DeskHands {
    pub(crate) fn choose(&self, on: Target, option: &str, stop: &Stop) -> Tried {
        let aim = self.aim(on, stop)?;
        refuse_greyed_out(&aim)?;
        let Some(list) = aim.control.clone() else { return Err(Outcome::failed("there is no list or dropdown at that spot")) };
        self.choose_in(&aim, &list, option, stop)
    }

    pub(crate) fn choose_in(&self, aim: &Aim, list: &Control, option: &str, stop: &Stop) -> Tried {
        if !says_something(option) {
            return Err(Outcome::failed("say which option to choose"));
        }
        let dropdown = list.node.hwnd;
        if let Some(options) = self.ask_window(aim.top, stop, move || messages::dropdown_options(dropdown))? {
            return self.choose_in_old_dropdown(aim.top, list, &options, option, stop);
        }
        let shown = self.choices_in(aim.top, list, stop)?;
        let closed = list.node.kind == Kind::Combo && list.node.open != Some(true);
        if let Some(choice) = best(&shown, option)? {
            // The options of a closed dropdown are known, but cannot be pressed.
            if !closed {
                return self.take(list, choice, stop);
            }
            if let Some(done) = self.pick_by_letters(aim, list, &choice.control.name, stop)? {
                return Ok(done);
            }
        } else if !shown.is_empty() && !list.node.can.fill {
            return self.look_further(aim.top, list, shown, option, stop);
        }
        self.open_and_choose(aim, list, option, stop)
    }

    fn choose_in_old_dropdown(&self, top: Handle, list: &Control, options: &[String], option: &str, stop: &Stop) -> Tried {
        let words = list.words();
        let n = match pick(option, options) {
            Found::One(n) => n,
            Found::Several(fits) => return Err(too_many(option, fits.iter().map(|&n| options[n].as_str()))),
            Found::Nothing => {
                return Err(Outcome::failed(format!("there is no option \"{}\" in {words}; there are: {}", shorten(option, 60), some_of(options))));
            }
        };
        let (dropdown, name) = (list.node.hwnd, shorten(&options[n], 60));
        if self.ask_window(top, stop, move || messages::pick_in_dropdown(dropdown, n))? {
            Ok(Outcome::done(format!("{words} is \"{name}\" now"), How::Message))
        } else {
            Err(Outcome::failed(format!("{words} did not take \"{name}\"")))
        }
    }

    /// What can be picked inside a control right now.
    fn choices_in(&self, top: Handle, list: &Control, stop: &Stop) -> Tried<Vec<Choice>> {
        let element = list.element.clone();
        let snapshot = self.ask_about(LOOK, stop, move |client| client.read_inside(&element))?.unwrap_or_default();
        Ok(choices(&snapshot, |_| true).into_iter().map(|control| Choice { top, control }).collect())
    }

    /// Pages let their plain dropdowns be set by typing the first letters of an option,
    /// without opening them. Nobody sees a thing.
    fn pick_by_letters(&self, aim: &Aim, list: &Control, option: &str, stop: &Stop) -> Tried<Option<Outcome>> {
        if list.node.maker != Maker::Web || list.node.can.fill {
            return Ok(None);
        }
        let Some(page) = page_around(aim.top, list.node.area) else { return Ok(None) };
        if !self.focus_in_page(list, Over::Caret, stop)? {
            return Ok(None);
        }
        let letters: Vec<u16> = option.encode_utf16().collect();
        if !messages::write(page, &letters) {
            return Ok(None);
        }
        let wanted = option.to_owned();
        let shows = self.waits_for(list, stop, move |n| shown_text(n) == wanted)?;
        Ok(shows.then(|| Outcome::done(format!("{} is \"{}\" now", list.words(), shorten(option, 60)), How::Message)))
    }

    fn open_and_choose(&self, aim: &Aim, list: &Control, option: &str, stop: &Stop) -> Tried {
        let known = self.known_before(aim.top, stop)?;
        if list.node.open != Some(true) {
            self.press_aim(&Aim { spot: None, control: Some(list.clone()), top: aim.top }, &Click::plain(), stop)?;
        }
        let mut shown = self.new_choices(aim.top, &known, OPENING, stop)?;
        if shown.is_empty() && list.node.can.expand {
            // Fields with suggestions only take the keyboard when they are pressed.
            let element = list.element.clone();
            self.put_to(aim.top, stop, move || element.open())?;
            shown = self.new_choices(aim.top, &known, OPENING, stop)?;
        }
        if let Some(choice) = best(&shown, option)? {
            return self.take(list, choice, stop);
        }
        if list.node.can.fill {
            return self.choose_by_typing(aim, list, &known, option, stop);
        }
        if shown.is_empty() {
            return Err(Outcome::failed(format!("{} shows no options to choose from", list.words())));
        }
        let result = self.look_further(aim.top, list, shown, option, stop);
        if result.is_err() {
            self.close(aim, list, stop);
        }
        result
    }

    /// Goes on through a list that only knows the options it shows.
    fn look_further(&self, top: Handle, list: &Control, shown: Vec<Choice>, option: &str, stop: &Stop) -> Tried {
        let mut names: Vec<String> = shown.iter().map(|c| c.control.name.clone()).collect();
        let part = self.scrolling_parts(&Aim { top, control: shown.first().map(|c| c.control.clone()), spot: None }, stop)?;
        if let Some(part) = part.into_iter().find(|p| !p.node.area.intersect(list.node.area).is_empty() || list.node.kind == Kind::Combo) {
            for _ in 0..MOST_PAGES {
                let element = part.element.clone();
                if self.ask_about(LOOK, stop, move |_| element.scroll_page(0, 1))?.is_err() {
                    break;
                }
                nap(60, stop)?;
                let now = self.choices_in(top, &part, stop)?;
                if let Some(choice) = best(&now, option)? {
                    return self.take(list, choice, stop);
                }
                let before = names.len();
                names.extend(now.into_iter().map(|c| c.control.name).filter(|n| !names.contains(n)).collect::<Vec<_>>());
                if names.len() == before {
                    break;
                }
            }
        }
        Err(Outcome::failed(format!("there is no option \"{}\" in {}; there are: {}", shorten(option, 60), list.words(), some_of(&names))))
    }

    /// For fields that only suggest something once a few letters are in them.
    fn choose_by_typing(&self, aim: &Aim, list: &Control, known: &Known, option: &str, stop: &Stop) -> Tried {
        self.put_text(&Aim { top: aim.top, control: Some(list.clone()), spot: None }, option, Over::Everything, stop)?;
        let until = Instant::now() + OPENING;
        loop {
            let shown = self.new_choices(aim.top, known, Duration::ZERO, stop)?;
            if let Some(choice) = best(&shown, option)? {
                return self.take(list, choice, stop);
            }
            if Instant::now() >= until {
                let names: Vec<String> = shown.into_iter().map(|c| c.control.name).collect();
                let there = if names.is_empty() { "it suggests nothing".into() } else { format!("it only suggests: {}", some_of(&names)) };
                return Err(Outcome::failed(format!("typed \"{}\" into {}, but {there}", shorten(option, 60), list.words())));
            }
            nap(80, stop)?;
        }
    }

    /// Picks what was found, and looks what the dropdown says then.
    fn take(&self, list: &Control, choice: &Choice, stop: &Stop) -> Tried {
        let name = choice.control.name.clone();
        let done = self.press_aim(&Aim { top: choice.top, control: Some(choice.control.clone()), spot: None }, &Click::plain(), stop)?;
        if list.node.kind != Kind::Combo {
            return Ok(done);
        }
        let wanted = name.clone();
        let fits = self.waits_for(list, stop, move |n| shown_text(n).contains(&wanted) || n.name.contains(&wanted))?;
        let words = list.words();
        let note = if fits { format!("{words} is \"{}\" now", shorten(&name, 60)) } else { format!("chose \"{}\" in {words}, which does not show it", shorten(&name, 60)) };
        Ok(Outcome { note, ..done })
    }

    /// Puts a dropdown back the way it was. Nothing depends on whether that works.
    fn close(&self, aim: &Aim, list: &Control, stop: &Stop) {
        let element = list.element.clone();
        let closed = self.ask_about(LOOK, stop, move |_| element.close());
        if !matches!(closed, Ok(Ok(())))
            && let Some(page) = page_around(aim.top, list.node.area)
        {
            messages::strike(page, VK_ESCAPE.0);
        }
    }

    /// Waits a moment until a control looks a certain way.
    fn waits_for(&self, control: &Control, stop: &Stop, looks: impl Fn(&Node) -> bool) -> Tried<bool> {
        const PATIENCE: Duration = Duration::from_millis(900);
        let until = Instant::now() + PATIENCE;
        loop {
            let element = control.element.clone();
            let now = self.ask_about(LOOK, stop, move |client| client.look(&element))?;
            if now.is_ok_and(|n| looks(&n)) {
                return Ok(true);
            }
            if Instant::now() >= until {
                return Ok(false);
            }
            nap(40, stop)?;
        }
    }

    fn known_before(&self, top: Handle, stop: &Stop) -> Tried<Known> {
        let snapshot = self.read_during(top, false, stop)?;
        Ok(Known(choices(&snapshot, |_| true).into_iter().map(|c| c.node.runtime).collect()))
    }

    /// The options that were not there before, in the window or in one that opened
    /// above it. Waits until there are some and no more are coming.
    fn new_choices(&self, top: Handle, known: &Known, patience: Duration, stop: &Stop) -> Tried<Vec<Choice>> {
        let until = Instant::now() + patience;
        let mut last = 0;
        loop {
            let snapshot = self.read_during(top, false, stop)?;
            let new = choices(&snapshot, |n| !known.0.contains(&n.runtime));
            if (!new.is_empty() && new.len() == last) || Instant::now() >= until {
                let tops = |c: &Control| snapshot.nodes.iter().position(|n| n.runtime == c.node.runtime).map_or(top, |i| snapshot.top_of(i));
                return Ok(new.into_iter().map(|control| Choice { top: tops(&control), control }).collect());
            }
            last = new.len();
            nap(50, stop)?;
        }
    }

    /// Switches something on or off, and makes sure of it.
    pub(crate) fn toggle(&self, on: Target, to: Option<bool>, stop: &Stop) -> Tried {
        let mut aim = self.aim(on, stop)?;
        refuse_greyed_out(&aim)?;
        self.take_its_tick(&mut aim, stop)?;
        let Some(control) = &aim.control else { return Err(Outcome::failed("there is no switch at that spot")) };
        let words = control.words();
        let says = |on: Option<bool>| on.map_or("partly on", |on| if on { "on" } else { "off" });
        let Some(mut state) = self.state_of(control, stop)? else {
            let mut done = self.press_aim(&aim, &Click::plain(), stop)?;
            done.note.push_str("; it does not say whether it is on or off");
            return Ok(done);
        };
        let wanted = to.unwrap_or(state != Some(true));
        if state == Some(wanted) {
            return Ok(Outcome::done(format!("{words} is {} already", says(state)), How::Direct));
        }
        if !wanted && control.node.kind == Kind::Radio {
            return Err(Outcome::failed(format!("{words} only goes off when another one is chosen")));
        }
        // A box that can also be partly on may need a second press.
        for _ in 0..2 {
            let done = self.press_aim(&aim, &Click::plain(), stop)?;
            let before = state;
            self.becomes(control, stop, move |e| Ok(e.state()? != before))?;
            state = self.state_of(control, stop)?.unwrap_or(before);
            if state == Some(wanted) {
                return Ok(Outcome { note: format!("{words} is {} now", says(state)), ..done });
            }
            if state == before {
                break;
            }
        }
        Err(Outcome::failed(format!("pressed {words}, but it still says {}", says(state))))
    }

    /// To tick a mail in a list is to press the box in its row, not the row, which would open the mail.
    fn take_its_tick(&self, aim: &mut Aim, stop: &Stop) -> Tried<()> {
        let Some(control) = aim.control.as_mut().filter(|c| matches!(c.node.kind, Kind::Item | Kind::Row) && !c.node.can.toggle) else { return Ok(()) };
        let element = control.element.clone();
        let tick = self.ask_about(LOOK, stop, move |client| {
            let row = client.read_inside(&element)?;
            tick_of(&row.nodes, 0).map(|at| (row.elements[at].clone(), row.nodes[at].clone())).ok_or(Fault::Unsupported)
        })?;
        if let Ok((element, node)) = tick {
            (control.element, control.node) = (element, node);
            aim.spot = None;
        }
        Ok(())
    }

    /// `None` if it is not something that is on or off.
    fn state_of(&self, control: &Control, stop: &Stop) -> Tried<Option<Option<bool>>> {
        let element = control.element.clone();
        Ok(self.ask_about(LOOK, stop, move |_| element.state())?.ok())
    }
}

/// The runtime ids of what could be picked before a dropdown was opened.
struct Known(HashSet<Vec<i32>>);

/// The controls in a reading that can be picked and have a name.
fn choices(snapshot: &Snapshot, wanted: impl Fn(&Node) -> bool) -> Vec<Control> {
    let nodes = &snapshot.nodes;
    let found: Vec<usize> = (0..nodes.len()).filter(|&i| is_choice(nodes, i) && wanted(&nodes[i])).collect();
    if found.is_empty() {
        return Vec::new();
    }
    let names = crate::flatten::Names::find(nodes);
    let control = |i: usize| Control { element: snapshot.elements[i].clone(), node: nodes[i].clone(), name: names.shown[i].to_string() };
    found.into_iter().map(control).filter(|c| says_something(&c.name)).collect()
}

fn is_choice(nodes: &[Node], i: usize) -> bool {
    let n = &nodes[i];
    let kind = matches!(n.kind, Kind::Item | Kind::Radio | Kind::Tab | Kind::MenuItem | Kind::TreeItem) || (n.kind == Kind::Row && n.can.select);
    // The row of a table is picked as a whole, not by one of its cells.
    let inner = n.kind == Kind::Item && std::iter::successors(n.parent, |&p| nodes[p].parent).take(3).any(|p| nodes[p].kind == Kind::Item);
    kind && !n.junk && !inner
}

/// The option that was meant. An error if there are several.
fn best<'a>(shown: &'a [Choice], option: &str) -> Tried<Option<&'a Choice>> {
    let names: Vec<&str> = shown.iter().map(|c| c.control.name.as_str()).collect();
    match pick(option, &names) {
        Found::One(n) => Ok(Some(&shown[n])),
        Found::Several(fits) => Err(too_many(option, fits.iter().map(|&n| names[n]))),
        Found::Nothing => Ok(None),
    }
}

fn too_many<'a>(option: &str, fits: impl Iterator<Item = &'a str>) -> Outcome {
    let names: Vec<&str> = fits.collect();
    Outcome::failed(format!("several options fit \"{}\": {}; say the whole name", shorten(option, 60), some_of(&names)))
}

fn some_of<S: AsRef<str>>(names: &[S]) -> String {
    const MOST: usize = 25;
    let list: Vec<String> = names.iter().take(MOST).map(|n| format!("\"{}\"", shorten(n.as_ref(), 40))).collect();
    let rest = names.len().saturating_sub(MOST);
    if rest == 0 { list.join(", ") } else { format!("{} and {rest} more", list.join(", ")) }
}

fn shown_text(n: &Node) -> String {
    n.value.clone().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use glider_core::Can;

    use super::*;

    #[test]
    fn long_lists_of_options_are_cut_honestly() {
        let names: Vec<String> = (0..30).map(|n| format!("Option {n}")).collect();
        let text = some_of(&names);
        assert!(text.ends_with("\"Option 24\" and 5 more"), "{text}");
        assert_eq!(some_of(&["Red", "Blue"]), "\"Red\", \"Blue\"");
    }

    #[test]
    fn only_things_that_can_be_picked_are_choices() {
        let node = |kind: Kind, parent: Option<usize>| Node { kind, parent, ..Node::default() };
        let row = Node { can: Can { select: true, ..Can::default() }, ..node(Kind::Row, Some(0)) };
        let nodes = [node(Kind::List, None), node(Kind::Item, Some(0)), node(Kind::Item, Some(1)), node(Kind::Button, Some(0)), row, node(Kind::Row, Some(0))];
        let picked: Vec<usize> = (0..nodes.len()).filter(|&i| is_choice(&nodes, i)).collect();
        assert_eq!(picked, [1, 4], "not the list, the item inside an item, the button or a row that cannot be picked");
    }
}

//! The tools page: which abilities the model may use. What is off is not even mentioned to
//! it, and a call that comes anyway is refused.

use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use glider_core::{Approval, CallResult, Deck, Stop, Tool, paths};
use glider_screens::window::ToolRow;
use glider_ui::Pic;
use serde_json::Value;

struct Part {
    /// Never changes, because it is written down in the file.
    id: String,
    row: ToolRow,
    deck: Arc<dyn Deck>,
    /// Names of the tools in `deck` that belong to this row. Empty = all.
    names: &'static [&'static str],
}

/// Clones share the same switches.
#[derive(Clone)]
pub struct Switches(Arc<Inner>);

struct Inner {
    parts: Vec<Part>,
    off: RwLock<BTreeSet<String>>,
    save: bool,
}

#[derive(Default)]
pub struct Build(Vec<Part>);

impl Build {
    pub fn add(mut self, id: &str, group: &str, pic: Pic, name: &str, note: &str, deck: Arc<dyn Deck>, names: &'static [&'static str]) -> Build {
        let row = ToolRow { pic, name: name.into(), note: note.into(), on: true, group: group.into() };
        self.0.push(Part { id: id.into(), row, deck, names });
        self
    }
    pub fn done(self) -> Switches {
        let off = std::fs::read(paths::file("tools-off.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        Switches(Arc::new(Inner { parts: self.0, off: RwLock::new(off), save: true }))
    }
    #[cfg(test)]
    fn only_here(self) -> Switches {
        Switches(Arc::new(Inner { parts: self.0, off: RwLock::default(), save: false }))
    }
}

impl Part {
    fn has(&self, tool: &str) -> bool {
        match self.names.is_empty() {
            true => self.deck.tools().iter().any(|t| t.name == tool),
            false => self.names.contains(&tool),
        }
    }
}

impl Switches {
    fn is_on(&self, p: &Part) -> bool {
        !self.0.off.read().unwrap_or_else(|e| e.into_inner()).contains(&p.id)
    }

    pub fn rows(&self) -> Vec<ToolRow> {
        self.0.parts.iter().map(|p| ToolRow { on: self.is_on(p), ..p.row.clone() }).collect()
    }

    pub fn flip(&self, n: usize) {
        let Some(p) = self.0.parts.get(n) else { return };
        let mut off = self.0.off.write().unwrap_or_else(|e| e.into_inner());
        if !off.remove(&p.id) {
            off.insert(p.id.clone());
        }
        if self.0.save
            && let Ok(t) = serde_json::to_vec(&*off)
        {
            let _ = paths::save(&paths::file("tools-off.json"), &t);
        }
    }

    fn owner(&self, tool: &str) -> Option<&Part> {
        self.0.parts.iter().find(|p| p.has(tool))
    }
}

#[async_trait]
impl Deck for Switches {
    fn tools(&self) -> Vec<Tool> {
        self.0.parts.iter().filter(|p| self.is_on(p)).flat_map(|p| p.deck.tools().into_iter().filter(|t| p.has(&t.name))).collect()
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let no = |text: String| CallResult { text, failed: true, ..CallResult::default() };
        match self.owner(name) {
            None => no(format!("There is no tool called {name}.")),
            Some(p) if !self.is_on(p) => no(format!("The user has switched off \"{}\". Do not try another way around it.", p.row.name)),
            Some(p) => p.deck.call(name, input, stop).await,
        }
    }

    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        self.owner(name)?.deck.risk(name, input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Two;
    #[async_trait]
    impl Deck for Two {
        fn tools(&self) -> Vec<Tool> {
            ["files", "shell"].iter().map(|n| Tool { name: (*n).into(), about: String::new(), schema: Value::Null }).collect()
        }
        async fn call(&self, name: &str, _: Value, _: &Stop) -> CallResult {
            CallResult { text: format!("did {name}"), ..CallResult::default() }
        }
    }

    #[tokio::test]
    async fn what_is_off_is_neither_offered_nor_done() {
        let two: Arc<dyn Deck> = Arc::new(Two);
        let s = Build::default()
            .add("files", "On this PC", Pic::Folder, "Files", "", two.clone(), &["files"])
            .add("shell", "On this PC", Pic::Terminal, "Commands", "", two, &["shell"])
            .only_here();
        assert_eq!(s.tools().len(), 2);
        s.flip(1);
        assert_eq!(s.tools().iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["files"]);
        let r = s.call("shell", Value::Null, &Stop::new()).await;
        assert!(r.failed && r.text.contains("Commands"), "{}", r.text);
        assert_eq!(s.call("files", Value::Null, &Stop::new()).await.text, "did files");
        s.flip(1);
        assert!(s.rows()[1].on);
    }
}

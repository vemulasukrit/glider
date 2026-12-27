//! Help cards. The fixed prompt only names the topics. A card is read when it is needed, once
//! per conversation, so tools that are not used cost nothing.

use glider_core::{Deck, Decks, Tool};
use serde_json::Value;

/// About 400 tokens.
const LONGEST: usize = 1600;

/// The brain's own topics.
const OWN: [(&str, &str); 5] = [
    ("draw", ""),
    (
        "loop",
        "use loop {\"name\":\"tidy the rows\"} script <<\nplain JavaScript (2017: no ?. ?? {...x} async), then >> on its own line. It runs on this PC at full speed, without you. Places are numbers of the last picture (look first).\n\
         act('press \"Next\"') any line of yours that uses hands; true = the screen changed, throws if it cannot\n\
         see() {title, items:[{n,kind,name,value,on,enabled,x,y,w,h}]}   pic(x,y,w,h,cols,rows) [[\"rrggbb\"]] the main colour of each part   near(a,b) 0-255\n\
         read(x,y,w,h) the words there as text, lines(...) [{text,x,y,w,h}]   still(ms) until calm   until(()=>x, ms)   wait(ms)   say(\"shown to the user\")\n\
         Look, decide by a rule or a search in code, act, check that it did what it should, again. If something is not as expected, return at once what you found: then write a better loop. return {done:..., left:...}. \
         Nothing that sends, pays or deletes: such a line you write yourself. No limit on steps, but always a way to end.",
    ),
    (
        "paint",
        "Copies a picture that is on the screen, stroke by stroke. You need not describe it. use paint {\"from\":\"@x,y,w,h\",\"to\":\"@x,y,w,h\"}, both \
         in the last picture. Without \"to\" it is painted beside the original.",
    ),
    (
        "teach",
        "The user wants to learn it, so the user does the steps and you only point. One step at a time:\nspotlight 14\nbubble \"Press New to start a drawing\" 14\n\
         say \"First press New.\"\nuntil user 14\nThen the next step. If the user does something else, help kindly. End with clear and done.",
    ),
    (
        "agent",
        "Gives a long job with files or code to the user's own coding agent, which works alone and answers at the end. It is slow and uses much of the \
         user's plan, so only for big jobs: use agent {\"task\":\"everything it must know\"}",
    ),
];

/// Glider inside the Claude app: everything that is not on the screen is the app's own work.
const APP: &str = "Gives a job to Claude with all tools of the user's Claude app: files, folders, commands, code, web pages, connected services. It works out of \
    sight and answers at the end, so say \"...\" first. Never for what is on the screen. use agent {\"task\":\"everything it must know, with the user's own words\"}";

pub struct Cards {
    tools: Vec<Tool>,
}

impl Cards {
    pub fn new(more: &Decks) -> Cards {
        let mut tools = more.tools();
        // Always the same order, or the provider's cache would be lost.
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        Cards { tools }
    }

    pub fn topics(&self) -> String {
        let mut names: Vec<&str> = OWN.iter().map(|(name, _)| *name).chain(self.tools.iter().map(|t| t.name.as_str())).collect();
        names.sort_unstable();
        names.dedup();
        // Its name alone does not say that it has a camera.
        names.iter_mut().filter(|n| **n == "capture").for_each(|n| *n = "capture (photo or film of the screen as a file; the user's camera)");
        names.join(", ")
    }

    /// Files and commands are not Glider's own here.
    pub fn is_inside(&self) -> bool {
        !self.has_tool("files") && !self.has_tool("shell")
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.tools.iter().any(|t| t.name == name)
    }

    pub fn card(&self, topic: &str) -> Result<String, String> {
        let topic = topic.trim();
        if topic == "draw" {
            return Ok(format!(
                "Things are drawn in the order you write them, on top of the screen, for showing and teaching. In a drawing program its own shapes are better: most take an SVG by use clipboard {{\"do\":\"set\"}} svg << and ctrl+v on an empty place: draw @100,100,600,400 pen <<, the SVG, then >> on its own line. Leave out \
                 the @ if the place does not matter. Flat things (logo, diagram, plan, pattern) are one SVG with a viewBox, by pen or pencil, and start while \
                 you write. Everything that exists in the world (animal, person, place, thing) you never draw as an SVG: it would look childish. \
                 Glider builds it as a scene with real light. For it write one line: paint \"tabby cat\" \"Photo of a grey tabby on a worn window sill, 50 mm lens, dull evening light from the left, drops on the glass\"."
            ));
        }
        if topic == "agent" && self.is_inside() {
            return Ok(APP.into());
        }
        if let Some(tool) = self.tools.iter().find(|t| t.name == topic) {
            return Ok(card_of(tool));
        }
        let own = OWN.iter().find(|(name, _)| *name == topic).map(|(_, text)| text.to_string());
        own.ok_or_else(|| format!("there is no card \"{}\". Topics: {}", crate::words::cut(topic, 30), self.topics()))
    }
}

fn card_of(tool: &Tool) -> String {
    let mut out = format!("use {} {{json}}\n{}\n", tool.name, tool.about.trim());
    let needed: Vec<&str> = tool.schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    for (name, field) in tool.schema["properties"].as_object().into_iter().flatten() {
        let kinds = field["enum"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|"));
        let kind = kinds.unwrap_or_else(|| field["type"].as_str().unwrap_or("any").to_string());
        let must = if needed.contains(&name.as_str()) { ", needed" } else { "" };
        let about = field["description"].as_str().map(|d| format!(": {d}")).unwrap_or_default();
        out += &format!("- {name} ({kind}{must}){about}\n");
    }
    out += &format!("Long text: use {} {{json}} {} << then the text, then >> on its own line.", tool.name, long_field(tool));
    crate::words::cut(&out, LONGEST)
}

/// The field that most likely holds something long.
fn long_field(tool: &Tool) -> &str {
    ["script", "text", "command"].into_iter().find(|f| tool.schema["properties"].get(*f).is_some()).unwrap_or("text")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glider_core::Settings;
    use glider_tools::PcDeck;

    use super::*;
    use crate::words::tokens;

    #[test]
    fn every_card_is_small_and_says_how() {
        let cards = Cards::new(&Decks(vec![Arc::new(PcDeck::new(&Settings::default()))]));
        assert_eq!(cards.topics(), "agent, clipboard, draw, files, loop, paint, pc, shell, teach");
        for topic in cards.topics().split(", ") {
            let card = cards.card(topic).unwrap();
            assert!((20..=400).contains(&tokens(&card)), "{topic}: {}", tokens(&card));
            assert!(!card.ends_with('…'), "{topic} is cut off: {card}");
        }
        assert!(cards.card("files").unwrap().contains("use files {json}"));
        assert!(cards.card("cooking").unwrap_err().contains("Topics: agent"));
    }
}

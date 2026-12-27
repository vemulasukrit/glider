//! Makes the tools of other people's servers fit for every model, also small ones:
//! names every service accepts, plain schemas, short texts.

use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};

use glider_core::{CallResult, Picture};
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents};
use serde_json::{Map, Value, json};

use crate::{pictures, wording};

/// The longest name every service accepts.
const NAME: usize = 64;
/// About 4,000 tokens. More would push out what the conversation is about.
const RESULT: usize = 16_000;
/// How much of that is kept from the end, where errors and totals stand.
const TAIL: usize = 4_000;
const ABOUT: usize = 1_000;
/// Letters a schema may take as JSON before it is cut down harder.
const SCHEMA: usize = 6_000;
/// More choices than this are described instead of listed.
const CHOICES: usize = 60;
/// A small schema that leads to itself in many ways can be endlessly large when
/// written out. After this many steps the rest is left open.
const STEPS: usize = 20_000;

/// `<server>__<tool>`, with only the letters every service accepts. Names that had to
/// be changed end in a number made from the original, so that two never become one.
pub fn tool_name(server: &str, tool: &str) -> String {
    let wanted = format!("{server}__{tool}");
    let clean = safe(&wanted);
    if clean == wanted && clean.len() <= NAME {
        return clean;
    }
    let mut print = DefaultHasher::new();
    wanted.hash(&mut print);
    let ending = format!("_{:06x}", print.finish() & 0xFF_FFFF);
    format!("{}{ending}", &clean[..clean.len().min(NAME - ending.len())])
}

/// Only letters, digits, "_" and "-". Always plain ASCII, so it can be cut anywhere.
pub fn safe(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

pub fn about(text: &str) -> String {
    wording::cut(text.trim(), ABOUT)
}

/// The same description of the input, but plain. It only ever drops rules, so
/// whatever fits the original still fits; the server checks the rest by itself.
pub fn schema(original: &Map<String, Value>) -> Value {
    let root = Value::Object(original.clone());
    // Most fit at the first try. The others lose their explanations, then their depth.
    let tries = [(300, 6), (100, 5), (40, 3), (0, 2)];
    let mut clean = Value::Null;
    for (words, deepest) in tries {
        clean = Cleaner { root: &root, words, deepest, steps: Cell::new(0) }.top();
        if clean.to_string().len() <= SCHEMA {
            break;
        }
    }
    clean
}

struct Cleaner<'a> {
    root: &'a Value,
    /// The most letters of an explanation.
    words: usize,
    deepest: usize,
    steps: Cell<usize>,
}

impl Cleaner<'_> {
    /// The outermost level must be one plain object. Several services refuse
    /// anything else there.
    fn top(&self) -> Value {
        let mut whole = self.flat(self.root, &mut Vec::new());
        for choice in ["anyOf", "oneOf"] {
            let Some(Value::Array(forms)) = whole.remove(choice) else { continue };
            // Every form's fields are offered, but only what all of them need is a must.
            let forms: Vec<Map<String, Value>> = forms.iter().map(|f| self.flat(f, &mut Vec::new())).collect();
            let everywhere = |name: &Value| forms.iter().all(|f| names(f).any(|n| n == name));
            let mut needed: Vec<Value> = names(&whole).cloned().collect();
            needed.extend(forms.first().into_iter().flat_map(names).filter(|n| everywhere(n)).cloned());
            for form in &forms {
                merge(&mut whole, form.clone());
            }
            whole.insert("required".into(), needed.into());
        }
        whole.insert("type".into(), "object".into());
        whole.remove("description");
        let mut clean = self.clean(whole, 0, &mut Vec::new());
        if let Some(rules) = clean.as_object_mut() {
            rules.entry("properties").or_insert_with(|| json!({}));
        }
        clean
    }

    /// Follows references and joins `allOf`, so that all rules stand in one place.
    fn flat(&self, node: &Value, path: &mut Vec<String>) -> Map<String, Value> {
        self.steps.set(self.steps.get() + 1);
        let Some(rules) = node.as_object().filter(|_| self.steps.get() <= STEPS) else { return Map::new() };
        let mut rules = rules.clone();
        if let Some(Value::String(to)) = rules.remove("$ref") {
            // A form inside itself has no end. The inner one is left open.
            if !path.contains(&to)
                && let Some(other) = to.strip_prefix('#').and_then(|at| self.root.pointer(at))
            {
                path.push(to);
                let mut found = self.flat(other, path);
                // What stands next to a reference is more exact than what it leads to.
                merge(&mut found, rules);
                rules = found;
            }
        }
        if let Some(Value::Array(parts)) = rules.remove("allOf") {
            for part in &parts {
                let part = self.flat(part, path);
                merge(&mut rules, part);
            }
        }
        rules
    }

    fn part(&self, node: &Value, depth: usize, path: &mut Vec<String>) -> Value {
        let before = path.len();
        let rules = self.flat(node, path);
        let clean = self.clean(rules, depth, path);
        path.truncate(before);
        clean
    }

    fn clean(&self, mut rules: Map<String, Value>, depth: usize, path: &mut Vec<String>) -> Value {
        for choice in ["anyOf", "oneOf"] {
            if let Some(Value::Array(forms)) = rules.remove(choice) {
                self.choose(&mut rules, &forms, path);
            }
        }
        let mut out = Map::new();
        let kind = kind(&rules);
        if let Some(kind) = &kind {
            out.insert("type".into(), kind.clone());
        }
        let mut text = rules.get("description").and_then(Value::as_str).unwrap_or_default().trim().to_string();
        if let Some(only) = rules.get("const") {
            out.insert("enum".into(), json!([only]));
        } else if let Some(Value::Array(all)) = rules.get("enum") {
            let all = once(all.iter().filter(|v| !v.is_null()));
            match all.len() {
                // Only "nothing" was allowed. Many services refuse an empty list.
                0 => {}
                1..=CHOICES => drop(out.insert("enum".into(), json!(all))),
                many => {
                    let some: Vec<String> = all.iter().take(8).map(|v| v.as_str().map_or_else(|| v.to_string(), String::from)).collect();
                    text = format!("{text} One of {many} values, such as {}.", some.join(", ")).trim().to_string();
                }
            }
        }
        if !text.is_empty() && self.words > 0 {
            out.insert("description".into(), wording::cut(&text, self.words).into());
        }
        for simple in ["format", "default", "minimum", "maximum", "minItems", "maxItems"] {
            if let Some(v) = rules.get(simple).filter(|v| !v.is_null() && !v.is_object()) {
                out.insert(simple.into(), v.clone());
            }
        }
        if depth < self.deepest {
            self.insides(&rules, &mut out, depth, path);
        }
        Value::Object(out)
    }

    /// The fields of an object and the entries of a list.
    fn insides(&self, rules: &Map<String, Value>, out: &mut Map<String, Value>, depth: usize, path: &mut Vec<String>) {
        if let Some(fields) = rules.get("properties").and_then(Value::as_object) {
            let good = fields.iter().filter(|(name, _)| acceptable(name));
            let fields: Map<String, Value> = good.map(|(name, rule)| (name.clone(), self.part(rule, depth + 1, path))).collect();
            let needed = once(names(rules).filter(|n| n.as_str().is_some_and(|n| fields.contains_key(n))));
            if !needed.is_empty() {
                out.insert("required".into(), json!(needed));
            }
            out.insert("properties".into(), Value::Object(fields));
        }
        // "true" and "false" say nothing a model needs. A form for unknown names does.
        if let Some(rest) = rules.get("additionalProperties").filter(|r| r.is_object()) {
            out.insert("additionalProperties".into(), self.part(rest, depth + 1, path));
        }
        let entries = match rules.get("prefixItems").or_else(|| rules.get("items")) {
            // A row of different forms, one per place. Few services know this, so it is left open.
            Some(Value::Array(_)) => Some(json!({})),
            Some(one) => Some(self.part(one, depth + 1, path)),
            // Some services insist on this for every list.
            None => rules.get("type").filter(|t| *t == "array").map(|_| json!({})),
        };
        if let Some(entries) = entries {
            out.insert("items".into(), entries);
        }
    }

    /// One of several forms. Often there is only one real one, and the other is
    /// "nothing", or all of them are fixed words.
    fn choose(&self, rules: &mut Map<String, Value>, forms: &[Value], path: &mut Vec<String>) {
        let mut real: Vec<Map<String, Value>> = Vec::new();
        for form in forms {
            // What the forms refer to stays in the path, because their insides may be used below.
            let form = self.flat(form, path);
            if form.get("type").is_none_or(|t| t != "null") {
                real.push(form);
            }
        }
        if let [only] = real.as_slice() {
            return merge(rules, only.clone());
        }
        let words = |f: &Map<String, Value>| match (f.get("const"), f.get("enum")) {
            (Some(one), _) => Some(vec![one.clone()]),
            (None, Some(Value::Array(some))) => Some(some.clone()),
            _ => None,
        };
        if let Some(all) = real.iter().map(words).collect::<Option<Vec<_>>>() {
            rules.insert("enum".into(), all.concat().into());
            return;
        }
        // Different forms. A list of their kinds is plain enough for every model; what
        // is inside them goes into the explanation, where a model can still read it.
        let mut kinds: Vec<Value> = real.iter().filter_map(kind).flat_map(|k| if let Value::Array(k) = k { k } else { vec![k] }).collect();
        kinds.dedup();
        let shared = real.iter().find(|f| f.contains_key("properties") || f.contains_key("items"));
        let told: Vec<&str> = real.iter().filter_map(|f| f.get("description").and_then(Value::as_str)).collect();
        if !rules.contains_key("description") && !told.is_empty() {
            rules.insert("description".into(), told.join(" Or: ").into());
        }
        if let Some(form) = shared {
            for part in ["properties", "items"] {
                if let Some(v) = form.get(part) {
                    rules.entry(part).or_insert_with(|| v.clone());
                }
            }
        }
        if !kinds.is_empty() {
            rules.insert("type".into(), kinds.into());
        }
    }
}

/// Adds what is missing. Fields and musts of both are kept.
fn merge(into: &mut Map<String, Value>, more: Map<String, Value>) {
    for (name, value) in more {
        match (into.get_mut(&name), value) {
            (Some(Value::Object(have)), Value::Object(new)) if name == "properties" => {
                for (field, rule) in new {
                    have.entry(field).or_insert(rule);
                }
            }
            (Some(Value::Array(have)), Value::Array(new)) if name == "required" => {
                let new: Vec<Value> = new.into_iter().filter(|n| !have.contains(n)).collect();
                have.extend(new);
            }
            (Some(_), _) => {}
            (None, value) => {
                into.insert(name, value);
            }
        }
    }
}

fn names(rules: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    rules.get("required").and_then(Value::as_array).into_iter().flatten()
}

/// The kind, without "or nothing": leaving a field out says the same.
fn kind(rules: &Map<String, Value>) -> Option<Value> {
    match rules.get("type") {
        Some(Value::Array(kinds)) => {
            let mut kinds: Vec<Value> = kinds.iter().filter(|k| *k != "null").cloned().collect();
            if kinds.len() > 1 { Some(kinds.into()) } else { kinds.pop() }
        }
        Some(kind) => Some(kind.clone()),
        None if rules.contains_key("properties") => Some("object".into()),
        None if rules.contains_key("items") => Some("array".into()),
        None => None,
    }
}

/// Without repetitions, which some services refuse.
fn once<'a>(all: impl Iterator<Item = &'a Value>) -> Vec<&'a Value> {
    let mut kept: Vec<&Value> = Vec::new();
    for one in all {
        if !kept.contains(&one) {
            kept.push(one);
        }
    }
    kept
}

fn acceptable(name: &str) -> bool {
    (1..=NAME).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// What a tool gave back: all its text, not too long, and its first picture.
pub fn result(got: CallToolResult) -> CallResult {
    let failed = got.is_error == Some(true);
    let mut text: Vec<String> = Vec::new();
    let mut picture: Option<Picture> = None;
    let mut left_out = 0;
    for block in got.content {
        match block {
            ContentBlock::Text(t) => text.push(t.text),
            ContentBlock::Image(_) if picture.is_some() => left_out += 1,
            ContentBlock::Image(i) => match pictures::from_text(&i.data, &i.mime_type) {
                Ok(p) => picture = Some(p),
                Err(why) => text.push(format!("({why})")),
            },
            ContentBlock::Resource(r) => text.push(match r.resource {
                ResourceContents::TextResourceContents { text, .. } => text,
                ResourceContents::BlobResourceContents { uri, .. } => format!("(a file that is not text: {uri})"),
                _ => "(something Glider can't show)".into(),
            }),
            ContentBlock::ResourceLink(l) => text.push(format!("{}: {}", l.name, l.uri)),
            ContentBlock::Audio(_) => text.push("(a sound, which Glider can't pass on)".into()),
            _ => text.push("(something Glider can't show)".into()),
        }
    }
    if text.iter().all(|t| t.trim().is_empty())
        && let Some(facts) = got.structured_content.filter(|v| !v.is_null())
    {
        text = vec![facts.to_string()];
    }
    if left_out > 0 {
        text.push(format!("(more pictures, left out: {left_out})"));
    }
    let mut text = shorten(text.join("\n").trim());
    if text.is_empty() && picture.is_none() {
        text = if failed { "It failed without saying why.".into() } else { "Done.".into() };
    }
    CallResult { id: String::new(), text, picture, failed }
}

/// Keeps the beginning and the end and says how much is missing in between.
fn shorten(text: &str) -> String {
    let all = text.chars().count();
    if all <= RESULT {
        return text.to_string();
    }
    let head: String = text.chars().take(RESULT - TAIL).collect();
    let tail: String = text.chars().skip(all - TAIL).collect();
    format!("{head}\n\n[… {} letters left out. Ask for a smaller part to see them. …]\n\n{tail}", all - RESULT)
}

#[cfg(test)]
mod tests {
    use rmcp::model::CallToolResult;

    use super::*;
    use crate::pictures::samples;

    fn cleaned(v: Value) -> Value {
        schema(v.as_object().unwrap())
    }

    #[test]
    fn names_fit_everywhere_and_stay_different() {
        assert_eq!(tool_name("github", "create_issue"), "github__create_issue");
        let odd = tool_name("my server", "do.it");
        assert!(odd.starts_with("my_server__do_it_"), "{odd}");
        assert_ne!(odd, tool_name("my server", "do/it"));
        let long = tool_name("server", &"x".repeat(200));
        assert_eq!(long.len(), NAME);
        assert_ne!(long, tool_name("server", &"x".repeat(201)));
        assert!(safe("名前 é").is_ascii());
        assert!(tool_name("名前", &"é".repeat(100)).len() <= NAME);
    }

    #[test]
    fn what_python_servers_send_becomes_plain() {
        // The shape pydantic makes for an optional field and a nested model.
        let got = cleaned(json!({
            "$schema": "http://json-schema.org/draft-07/schema#", "title": "searchArguments", "type": "object", "additionalProperties": false,
            "$defs": {"Sort": {"title": "Sort", "type": "object", "properties": {"by": {"enum": ["date", "size"], "title": "By", "type": "string"}}, "required": ["by"]}},
            "properties": {
                "text": {"title": "Text", "type": "string", "description": " What to find. ", "minLength": 1, "pattern": "^.+$"},
                "limit": {"anyOf": [{"type": "integer"}, {"type": "null"}], "default": null, "title": "Limit"},
                "sort": {"$ref": "#/$defs/Sort", "description": "The order."},
                "tags": {"type": ["array", "null"], "items": {"type": "string"}},
                "bad name!": {"type": "string"}
            },
            "required": ["text", "bad name!"]
        }));
        assert_eq!(
            got,
            json!({
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": {"type": "string", "description": "What to find."},
                    "limit": {"type": "integer"},
                    "sort": {"type": "object", "description": "The order.", "required": ["by"], "properties": {"by": {"type": "string", "enum": ["date", "size"]}}},
                    "tags": {"type": "array", "items": {"type": "string"}}
                }
            })
        );
    }

    #[test]
    fn the_outside_is_always_one_object() {
        let got = cleaned(json!({
            "properties": {"id": {"type": "string"}},
            "required": ["id"],
            "oneOf": [
                {"properties": {"a": {"type": "string"}, "why": {"type": "string"}}, "required": ["a", "why"]},
                {"properties": {"b": {"type": "string"}, "why": {"type": "string"}}, "required": ["b", "why"]}
            ]
        }));
        assert_eq!(got["type"], "object");
        assert!(got.get("oneOf").is_none());
        assert_eq!(got["required"], json!(["id", "why"]));
        assert_eq!(got["properties"].as_object().unwrap().keys().collect::<Vec<_>>(), ["id", "a", "why", "b"]);
        assert_eq!(cleaned(json!({})), json!({"type":"object","properties":{}}));
        // Named by both the whole and all of its forms, but still only once.
        let forms = json!([{"required": ["a"]}, {"required": ["a"]}]);
        let twice = cleaned(json!({"properties": {"a": {}, "b": {}}, "required": ["a", "b", "b"], "anyOf": forms}));
        assert_eq!(twice["required"], json!(["a", "b"]));
        assert_eq!(cleaned(json!({"type":"string","allOf":[{"properties":{"x":{}}}]})), json!({"type":"object","properties":{"x":{}}}));
    }

    #[test]
    fn a_schema_inside_itself_ends() {
        let got = cleaned(json!({
            "type": "object",
            "$defs": {"Node": {"type": "object", "properties": {"name": {"type": "string"}, "children": {"type": "array", "items": {"$ref": "#/$defs/Node"}}}}},
            "properties": {"tree": {"$ref": "#/$defs/Node"}, "lost": {"$ref": "#/$defs/Missing"}, "other": {"$ref": "https://example.com/x"}}
        }));
        let text = got.to_string();
        assert!(!text.contains("$ref") && !text.contains("$defs"), "{text}");
        assert_eq!(got["properties"]["tree"]["properties"]["children"], json!({"type":"array","items":{}}));
        // The outermost level leading to itself must end as well.
        assert_eq!(cleaned(json!({"$ref": "#"}))["type"], "object");
    }

    #[test]
    fn schemas_made_to_explode_do_not() {
        // Every form holds the next one twice, thirty times over.
        let mut defs = Map::new();
        for i in 0..30 {
            let next = json!({"$ref": format!("#/$defs/f{}", i + 1)});
            defs.insert(format!("f{i}"), json!({"allOf": [next, next], "properties": {"a": next, "b": {"anyOf": [next, {"type": "null"}]}}}));
        }
        let began = std::time::Instant::now();
        let got = cleaned(json!({"$defs": defs, "properties": {"x": {"$ref": "#/$defs/f0"}}}));
        assert_eq!(got["type"], "object");
        assert!(began.elapsed().as_millis() < 2000, "{:?}", began.elapsed());

        // And one that leads to itself in thirty ways.
        let ways: Map<String, Value> = (0..30).map(|i| (format!("w{i}"), json!({"anyOf": [{"$ref": "#/$defs/n"}, {"type": "null"}]}))).collect();
        let got = cleaned(json!({"$defs": {"n": {"type": "object", "properties": ways}}, "properties": {"x": {"$ref": "#/$defs/n"}}}));
        assert_eq!(got["properties"]["x"]["properties"]["w0"], json!({}));
    }

    #[test]
    fn choices_become_words_or_kinds() {
        let got = cleaned(json!({"properties": {
            "colour": {"oneOf": [{"const": "red"}, {"const": "blue"}]},
            "size": {"anyOf": [{"type": "string", "description": "A name."}, {"type": "number", "description": "Pixels."}]},
            "country": {"type": "string", "enum": (0..200).map(|i| format!("c{i}")).collect::<Vec<_>>()},
            "mode": {"const": "fast"},
            "unit": {"anyOf": [{"enum": ["cm", "in"]}, {"enum": ["in", null]}]},
            "nothing": {"enum": [null]}
        }}));
        let fields = &got["properties"];
        assert_eq!(fields["colour"], json!({"enum": ["red", "blue"]}));
        assert_eq!(fields["size"], json!({"type": ["string", "number"], "description": "A name. Or: Pixels."}));
        assert_eq!(fields["mode"], json!({"enum": ["fast"]}));
        assert_eq!((&fields["unit"], &fields["nothing"]), (&json!({"enum": ["cm", "in"]}), &json!({})));
        assert!(fields["country"].get("enum").is_none());
        assert!(fields["country"]["description"].as_str().unwrap().contains("200 values"));
    }

    #[test]
    fn giants_are_cut_down() {
        let field = json!({"type": "object", "description": "long ".repeat(100), "properties": {"in": {"type": "object", "properties": {"deep": {"type": "string", "description": "x".repeat(500)}}}}});
        let fields: Map<String, Value> = (0..60).map(|i| (format!("field_{i}"), field.clone())).collect();
        let got = cleaned(json!({"type": "object", "properties": fields}));
        assert!(got.to_string().len() <= SCHEMA, "{}", got.to_string().len());
        assert_eq!(got["properties"].as_object().unwrap().len(), 60);
    }

    #[test]
    fn results_are_short_honest_and_keep_one_picture() {
        let p = samples::png(64, 48, 500);
        let shot = || ContentBlock::image(pictures::to_text(&p), "image/png");
        let got = result(CallToolResult::success(vec![ContentBlock::text("look"), shot(), shot(), ContentBlock::text("end")]));
        assert_eq!(got.text, "look\nend\n(more pictures, left out: 1)");
        assert_eq!(got.picture.unwrap().w, 64);

        let long = format!("start{}the end", "x".repeat(50_000));
        let got = result(CallToolResult::error(vec![ContentBlock::text(long)]));
        assert!(got.failed && got.text.starts_with("start") && got.text.ends_with("the end"));
        assert!(got.text.contains("34012 letters left out"), "{}", got.text.chars().skip(12_000).take(80).collect::<String>());

        assert_eq!(result(CallToolResult::success(vec![])).text, "Done.");
        assert_eq!(result(CallToolResult::error(vec![])).text, "It failed without saying why.");
        let mut facts = CallToolResult::success(vec![]);
        facts.structured_content = Some(json!({"n":1}));
        assert_eq!(result(facts).text, "{\"n\":1}");
    }
}

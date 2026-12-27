//! Checks what a model filled in against the tool's own description (JSON Schema).
//!
//! Small slips with only one possible meaning are put right, because sending them back
//! costs a whole extra turn: a number written as text, 3.0 for 3, `null` for "not given",
//! JSON wrapped in a string. Everything else is explained in words the model can act on.

use std::cell::Cell;

use serde_json::{Map, Value};

/// Schemas may refer to themselves. Nothing sensible is nested deeper than this.
const DEEPEST: u32 = 40;

/// Tools from other programs bring their own schemas. One that branches into itself could
/// keep this busy for ever, so checking stops after this many steps and lets the rest pass.
const MOST_STEPS: u32 = 50_000;

/// Checks `input`, putting small slips right on the way.
pub fn tidy(schema: &Value, input: &mut Value) -> Result<(), String> {
    if input.is_null() || input.as_str().is_some_and(|s| s.trim().is_empty()) {
        *input = Value::Object(Map::new());
    }
    Checker { root: schema, steps: Cell::new(0) }.fit(schema, input, "", 0)
}

struct Checker<'s> {
    root: &'s Value,
    steps: Cell<u32>,
}

impl Checker<'_> {
    fn fit(&self, schema: &Value, value: &mut Value, at: &str, depth: u32) -> Result<(), String> {
        let rules = match schema {
            Value::Object(rules) => rules,
            Value::Bool(false) => return Err(format!("{} is not allowed", called(at))),
            _ => return Ok(()),
        };
        self.steps.set(self.steps.get() + 1);
        if depth > DEEPEST || self.steps.get() > MOST_STEPS {
            return Ok(());
        }
        if let Some(other) = rules.get("$ref").and_then(Value::as_str).and_then(|r| self.find(r)) {
            self.fit(other, value, at, depth + 1)?;
        }
        for part in list(rules, "allOf") {
            self.fit(part, value, at, depth + 1)?;
        }
        for choice in ["anyOf", "oneOf"] {
            self.fit_any(list(rules, choice), value, at, depth + 1)?;
        }
        fit_type(rules, value, at)?;
        fit_choices(rules, value, at)?;
        match value {
            Value::Object(fields) => self.fit_fields(rules, fields, at, depth),
            Value::Array(items) => self.fit_items(rules, items, at, depth),
            Value::Number(n) => fit_range(rules, n.as_f64().unwrap_or_default(), at),
            Value::String(s) => fit_length(rules, s, at),
            _ => Ok(()),
        }
    }

    /// Only references inside the same schema, like `#/$defs/Step`, can be followed.
    fn find(&self, reference: &str) -> Option<&Value> {
        self.root.pointer(reference.strip_prefix('#')?)
    }

    /// Takes the first form that fits as it is, or else the first that fits after a small repair.
    fn fit_any(&self, forms: &[Value], value: &mut Value, at: &str, depth: u32) -> Result<(), String> {
        if forms.is_empty() {
            return Ok(());
        }
        let mut repaired = None;
        let mut problems = Vec::new();
        for form in forms {
            let mut copy = value.clone();
            match self.fit(form, &mut copy, at, depth) {
                Ok(()) if copy == *value => return Ok(()),
                Ok(()) => repaired = repaired.or(Some(copy)),
                Err(_) if form.get("type").and_then(Value::as_str) == Some("null") => {}
                Err(problem) => problems.push(problem),
            }
        }
        if let Some(good) = repaired {
            *value = good;
            return Ok(());
        }
        match problems.as_slice() {
            [only] => Err(only.clone()),
            // The form that got furthest is most likely the one that was meant.
            [_, ..] => Err(problems.into_iter().max_by_key(|p| depth_of(p)).unwrap_or_default()),
            [] => Err(format!("{} must be empty", called(at))),
        }
    }

    fn fit_fields(
        &self,
        rules: &Map<String, Value>,
        fields: &mut Map<String, Value>,
        at: &str,
        depth: u32,
    ) -> Result<(), String> {
        let nothing = Map::new();
        let known = rules.get("properties").and_then(Value::as_object).unwrap_or(&nothing);
        let needed: Vec<&str> = list(rules, "required").iter().filter_map(Value::as_str).collect();
        // Models often write null for "not given".
        fields.retain(|name, v| {
            !v.is_null() || needed.contains(&name.as_str()) || known.get(name).is_none_or(may_be_null)
        });
        if let Some(missing) = needed.iter().find(|n| !fields.contains_key(**n)) {
            return Err(format!("{} is missing", called(&inside(at, missing))));
        }
        for (name, v) in fields.iter_mut() {
            let rule = known.get(name).or_else(|| rules.get("additionalProperties"));
            match rule {
                Some(Value::Bool(false)) if !known.contains_key(name) => {
                    let names: Vec<&str> = known.keys().map(String::as_str).collect();
                    return Err(format!("{} does not exist. Use: {}", called(&inside(at, name)), names.join(", ")));
                }
                Some(rule) => self.fit(rule, v, &inside(at, name), depth + 1)?,
                None => {}
            }
        }
        Ok(())
    }

    fn fit_items(&self, rules: &Map<String, Value>, items: &mut [Value], at: &str, depth: u32) -> Result<(), String> {
        let count = items.len() as u64;
        if let Some(least) = rules.get("minItems").and_then(Value::as_u64).filter(|n| count < *n) {
            return Err(format!("{} needs at least {least}", called(at)));
        }
        if let Some(most) = rules.get("maxItems").and_then(Value::as_u64).filter(|n| count > *n) {
            return Err(format!("{} may hold at most {most}", called(at)));
        }
        let first = list(rules, "prefixItems");
        for (n, item) in items.iter_mut().enumerate() {
            if let Some(rule) = first.get(n).or_else(|| rules.get("items")) {
                self.fit(rule, item, &format!("{at}[{n}]"), depth + 1)?;
            }
        }
        Ok(())
    }
}

fn list<'a>(rules: &'a Map<String, Value>, name: &str) -> &'a [Value] {
    rules.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn inside(at: &str, name: &str) -> String {
    if at.is_empty() { name.to_owned() } else { format!("{at}.{name}") }
}

fn called(at: &str) -> String {
    if at.is_empty() { "the input".to_owned() } else { format!("\"{at}\"") }
}

/// How deep inside the input a problem was found, counted from its path.
fn depth_of(problem: &str) -> usize {
    let path = problem.split('"').nth(1).unwrap_or_default();
    path.matches(['.', '[']).count()
}

fn may_be_null(schema: &Value) -> bool {
    let named = |v: &Value| v.as_str() == Some("null");
    match schema.get("type") {
        Some(Value::Array(types)) => types.iter().any(named),
        Some(one) => named(one),
        None => {
            ["anyOf", "oneOf"].iter().any(|c| schema[*c].as_array().is_some_and(|forms| forms.iter().any(may_be_null)))
        }
    }
}

fn fit_type(rules: &Map<String, Value>, value: &mut Value, at: &str) -> Result<(), String> {
    let wanted: Vec<&str> = match rules.get("type") {
        Some(Value::String(one)) => vec![one],
        Some(Value::Array(some)) => some.iter().filter_map(Value::as_str).collect(),
        _ => return Ok(()),
    };
    if wanted.iter().any(|kind| is(value, kind)) {
        return Ok(());
    }
    match wanted.iter().find_map(|kind| turned_into(value, kind)) {
        Some(good) => {
            *value = good;
            Ok(())
        }
        None => {
            let names: Vec<&str> = wanted.iter().map(|kind| in_words(kind)).collect();
            Err(format!("{} must be {}, not {}", called(at), names.join(" or "), short(value)))
        }
    }
}

fn is(value: &Value, kind: &str) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        // A kind this code does not know can't be judged.
        _ => true,
    }
}

fn in_words(kind: &str) -> &str {
    match kind {
        "object" => "an object",
        "array" => "a list",
        "string" => "text",
        "integer" => "a whole number",
        "number" => "a number",
        "boolean" => "true or false",
        "null" => "null",
        other => other,
    }
}

/// The same value in the wanted kind, if there is only one way to read it.
fn turned_into(value: &Value, kind: &str) -> Option<Value> {
    match (kind, value) {
        ("integer", Value::Number(n)) => whole(n.as_f64()?),
        ("integer", Value::String(s)) => match s.trim().parse::<i64>() {
            Ok(n) => Some(n.into()),
            Err(_) => whole(s.trim().parse().ok()?),
        },
        ("number", Value::String(s)) => serde_json::Number::from_f64(s.trim().parse().ok()?).map(Value::Number),
        ("boolean", Value::String(s)) => s.trim().to_ascii_lowercase().parse::<bool>().ok().map(Value::Bool),
        ("string", Value::Number(_) | Value::Bool(_)) => Some(Value::String(value.to_string())),
        ("object" | "array", Value::String(s)) => serde_json::from_str(s).ok().filter(|v| is(v, kind)),
        ("array", Value::Object(_) | Value::Number(_)) => Some(Value::Array(vec![value.clone()])),
        _ => None,
    }
}

fn whole(n: f64) -> Option<Value> {
    (n.fract() == 0.0 && n.abs() < 9e15).then(|| Value::from(n as i64))
}

fn fit_choices(rules: &Map<String, Value>, value: &mut Value, at: &str) -> Result<(), String> {
    let only = rules.get("const").map(std::slice::from_ref).unwrap_or_default();
    for choices in [only, list(rules, "enum")] {
        if choices.is_empty() || choices.contains(value) {
            continue;
        }
        let same_word = |c: &&Value| match (c.as_str(), value.as_str()) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b.trim()),
            _ => false,
        };
        match choices.iter().find(same_word) {
            Some(meant) => *value = meant.clone(),
            None => {
                let words: Vec<String> = choices.iter().map(Value::to_string).collect();
                return Err(format!("{} must be {}, not {}", called(at), words.join(" or "), short(value)));
            }
        }
    }
    Ok(())
}

fn fit_range(rules: &Map<String, Value>, n: f64, at: &str) -> Result<(), String> {
    let limit = |name: &str| rules.get(name).and_then(Value::as_f64);
    if let Some(least) = limit("minimum").filter(|m| n < *m) {
        return Err(format!("{} must be at least {least}, not {n}", called(at)));
    }
    if let Some(most) = limit("maximum").filter(|m| n > *m) {
        return Err(format!("{} must be at most {most}, not {n}", called(at)));
    }
    if let Some(over) = limit("exclusiveMinimum").filter(|m| n <= *m) {
        return Err(format!("{} must be more than {over}, not {n}", called(at)));
    }
    if let Some(under) = limit("exclusiveMaximum").filter(|m| n >= *m) {
        return Err(format!("{} must be less than {under}, not {n}", called(at)));
    }
    Ok(())
}

fn fit_length(rules: &Map<String, Value>, text: &str, at: &str) -> Result<(), String> {
    let letters = text.chars().count() as u64;
    let limit = |name: &str| rules.get(name).and_then(Value::as_u64);
    if limit("minLength").is_some_and(|least| letters < least) {
        return Err(if text.is_empty() {
            format!("{} is empty", called(at))
        } else {
            format!("{} is too short", called(at))
        });
    }
    if limit("maxLength").is_some_and(|most| letters > most) {
        return Err(format!("{} is too long", called(at)));
    }
    Ok(())
}

/// The value as JSON, cut to a length that is still pleasant to read.
fn short(value: &Value) -> String {
    let text = value.to_string();
    match text.char_indices().nth(60) {
        Some((cut, _)) => format!("{}...", &text[..cut]),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tidied(schema: Value, mut input: Value) -> Result<Value, String> {
        tidy(&schema, &mut input).map(|()| input)
    }

    fn press() -> Value {
        json!({
            "type": "object",
            "properties": {
                "on": { "type": "integer", "minimum": 1 },
                "times": { "type": "integer", "minimum": 1, "maximum": 3 },
                "button": { "type": "string", "enum": ["left", "right"] },
                "hold": { "type": "array", "items": { "type": "string" } },
                "note": { "type": ["string", "null"] }
            },
            "required": ["on"],
            "additionalProperties": false
        })
    }

    #[test]
    fn good_input_is_left_alone() {
        let good = json!({ "on": 7, "button": "right", "hold": ["ctrl"], "note": null });
        assert_eq!(tidied(press(), good.clone()).unwrap(), good);
    }

    #[test]
    fn small_slips_are_put_right() {
        let slips = json!({ "on": "7", "times": 2.0, "button": "Left", "hold": "[\"ctrl\"]" });
        assert_eq!(tidied(press(), slips).unwrap(), json!({ "on": 7, "times": 2, "button": "left", "hold": ["ctrl"] }));
        assert_eq!(tidied(press(), json!({ "on": 7, "times": null })).unwrap(), json!({ "on": 7 }));
        let wants_text = json!({ "type": "object", "properties": { "text": { "type": "string" } } });
        assert_eq!(tidied(wants_text, json!({ "text": 42 })).unwrap(), json!({ "text": "42" }));
    }

    #[test]
    fn real_mistakes_are_explained() {
        let problem = |input| tidied(press(), input).unwrap_err();
        assert_eq!(problem(json!({})), "\"on\" is missing");
        assert_eq!(problem(Value::Null), "\"on\" is missing");
        assert_eq!(problem(json!({ "on": null })), "\"on\" must be a whole number, not null");
        assert_eq!(problem(json!({ "on": "the OK button" })), "\"on\" must be a whole number, not \"the OK button\"");
        assert_eq!(problem(json!({ "on": 0 })), "\"on\" must be at least 1, not 0");
        assert_eq!(problem(json!({ "on": 1, "times": 9 })), "\"times\" must be at most 3, not 9");
        assert_eq!(
            problem(json!({ "on": 1, "button": "side" })),
            "\"button\" must be \"left\" or \"right\", not \"side\""
        );
        assert_eq!(problem(json!({ "on": 1, "x": 5 })), "\"x\" does not exist. Use: on, times, button, hold, note");
        assert_eq!(problem(json!({ "on": 1, "hold": [["a"]] })), "\"hold[0]\" must be text, not [\"a\"]");
    }

    #[test]
    fn references_and_choices_between_forms_work() {
        // The shape that Rust and Python tools generate for "a list of one of these".
        let schema = json!({
            "type": "object",
            "properties": { "steps": { "type": "array", "minItems": 1, "items": { "$ref": "#/$defs/Step" } } },
            "required": ["steps"],
            "$defs": { "Step": { "oneOf": [
                { "type": "object", "properties": { "do": { "const": "press" }, "id": { "type": "integer" } }, "required": ["do", "id"] },
                { "type": "object", "properties": { "do": { "const": "type" }, "text": { "type": "string" } }, "required": ["do", "text"] },
                { "type": "null" }
            ] } }
        });
        let good = json!({ "steps": [{ "do": "press", "id": "3" }, { "do": "type", "text": "hi" }] });
        let fixed = json!({ "steps": [{ "do": "press", "id": 3 }, { "do": "type", "text": "hi" }] });
        assert_eq!(tidied(schema.clone(), good).unwrap(), fixed);
        assert_eq!(
            tidied(schema.clone(), json!({ "steps": { "do": "press", "id": 3 } })).unwrap(),
            json!({ "steps": [{ "do": "press", "id": 3 }] })
        );
        assert_eq!(tidied(schema.clone(), json!({ "steps": [] })).unwrap_err(), "\"steps\" needs at least 1");
        assert!(tidied(schema, json!({ "steps": [{ "do": "press" }] })).unwrap_err().contains("missing"));
    }

    #[test]
    fn endless_schemas_end() {
        let schema = json!({ "$ref": "#" });
        assert!(tidied(schema, json!({ "a": 1 })).is_ok());
        let tree = json!({ "type": "object", "properties": { "child": { "$ref": "#" } } });
        assert!(tidied(tree, json!({ "child": { "child": { "child": {} } } })).is_ok());
        let branching = json!({ "anyOf": [{ "$ref": "#" }, { "$ref": "#" }, { "type": "string", "$ref": "#" }] });
        assert!(tidied(branching, json!({ "a": 1 })).is_ok());
    }

    #[test]
    fn long_values_are_cut_in_the_explanation() {
        let schema = json!({ "type": "object", "properties": { "n": { "type": "integer" } } });
        let problem = tidied(schema, json!({ "n": "é".repeat(500) })).unwrap_err();
        assert!(problem.len() < 200, "{problem}");
    }
}

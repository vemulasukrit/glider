//! Reads what a model asks for. Small models mix up names and types, so `path`, `file`
//! and `Paths` are the same thing here, and "true" is as good as true.

use serde_json::{Map, Value};

/// The input of one tool call.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    fields: Vec<Field>,
}

#[derive(Clone, Debug)]
struct Field {
    /// Without capitals, dashes and underscores.
    name: String,
    /// The way the model wrote it.
    written: String,
    value: Value,
}

impl Field {
    fn new(written: &str, value: &Value) -> Field {
        Field { name: simple(written), written: written.to_string(), value: value.clone() }
    }
}

impl Ask {
    /// `main` is the field that is meant when the input is only a text.
    pub fn read(input: &Value, main: &str) -> Ask {
        match input {
            Value::Object(map) => Ask::from_map(map),
            Value::String(text) => match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(map)) => Ask::from_map(&map),
                _ => Ask { fields: vec![Field::new(main, input)] },
            },
            Value::Array(_) => Ask { fields: vec![Field::new(main, input)] },
            _ => Ask::default(),
        }
    }

    fn from_map(map: &Map<String, Value>) -> Ask {
        // Some models wrap everything in one more layer.
        const WRAPPERS: &[&str] = &["input", "arguments", "args", "parameters", "params", "request", "toolinput"];
        match map.iter().next() {
            Some((name, Value::Object(inner))) if map.len() == 1 && WRAPPERS.contains(&simple(name).as_str()) => Ask::from_map(inner),
            _ => Ask::from_plain_map(map),
        }
    }

    fn from_plain_map(map: &Map<String, Value>) -> Ask {
        Ask { fields: map.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| Field::new(k, v)).collect() }
    }

    /// The first field that has one of these names.
    fn field(&self, names: &[&str]) -> Option<&Value> {
        self.all(names).next()
    }

    fn all(&self, names: &[&str]) -> impl Iterator<Item = &Value> {
        names.iter().filter_map(|name| self.fields.iter().find(|f| f.name == *name)).map(|f| &f.value)
    }

    pub fn has(&self, names: &[&str]) -> bool {
        self.field(names).is_some()
    }

    /// Any field as text. Lists become lines.
    pub fn text(&self, names: &[&str]) -> Option<String> {
        self.field(names).map(as_text)
    }

    /// Like `text`, without blanks around it. Empty means missing.
    pub fn word(&self, names: &[&str]) -> Option<String> {
        self.text(names).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    /// One or many texts: "a", ["a", "b"], or a list written as text.
    pub fn list(&self, names: &[&str]) -> Vec<String> {
        self.all(names).flat_map(as_list).collect()
    }

    pub fn flag(&self, names: &[&str]) -> bool {
        match self.field(names) {
            Some(Value::Bool(on)) => *on,
            Some(Value::Number(n)) => n.as_f64() != Some(0.0),
            Some(Value::String(text)) => matches!(text.trim().to_lowercase().as_str(), "true" | "yes" | "1" | "on" | "all"),
            _ => false,
        }
    }

    /// Reads 5, "5", "5 MB" and "1,000".
    pub fn number(&self, names: &[&str]) -> Option<f64> {
        match self.field(names)? {
            Value::Number(n) => n.as_f64(),
            Value::String(text) => {
                let digits: String = text.trim().chars().filter(|c| *c != ',').take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+')).collect();
                digits.parse().ok()
            }
            _ => None,
        }
        .filter(|n: &f64| n.is_finite())
    }

    /// A list of small tables, such as `pairs`.
    pub fn tables(&self, names: &[&str]) -> Vec<Ask> {
        let read = |value: &Value| match value {
            Value::Array(items) => items.iter().filter_map(Value::as_object).map(Ask::from_plain_map).collect(),
            Value::Object(map) => vec![Ask::from_plain_map(map)],
            _ => Vec::new(),
        };
        match self.field(names) {
            Some(Value::String(text)) => serde_json::from_str(text).map(|v| read(&v)).unwrap_or_default(),
            Some(value) => read(value),
            None => Vec::new(),
        }
    }

    /// A table of the form `{"a.txt": "b.txt"}` as pairs of texts.
    pub fn plain_pairs(&self) -> Vec<(String, String)> {
        self.fields.iter().filter_map(|f| Some((f.written.clone(), f.value.as_str()?.to_string()))).collect()
    }
}

/// `Start_Line` and `startLine` are both `startline`.
fn simple(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(as_text).collect::<Vec<_>>().join("\n"),
        other => other.to_string(),
    }
}

fn as_list(value: &Value) -> Vec<String> {
    let texts = match value {
        Value::Array(items) => items.iter().flat_map(as_list).collect(),
        Value::String(text) if text.trim_start().starts_with('[') => match serde_json::from_str::<Vec<String>>(text) {
            Ok(items) => items,
            Err(_) => vec![text.clone()],
        },
        Value::String(text) => text.lines().map(str::to_string).collect(),
        // `{"path": "a.txt"}` where only the text was wanted.
        Value::Object(map) => ["path", "file", "from", "name"].iter().filter_map(|k| map.get(*k)).take(1).flat_map(as_list).collect(),
        other => vec![other.to_string()],
    };
    texts.into_iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn many_ways_to_say_the_same() {
        for input in [
            json!({"paths": ["a.txt"]}),
            json!({"Paths": "a.txt"}),
            json!({"paths": "[\"a.txt\"]"}),
            json!("{\"paths\": \"a.txt\"}"),
            json!("a.txt"),
            json!(["a.txt"]),
            json!({"input": {"paths": ["a.txt"]}}),
            json!({"paths": [{"path": "a.txt"}]}),
        ] {
            assert_eq!(Ask::read(&input, "paths").list(&["paths"]), ["a.txt"], "{input}");
        }
    }

    #[test]
    fn numbers_and_flags_may_be_text() {
        let ask = Ask::read(&json!({"min_mb": "5 MB", "Days": 7, "big": "1,000", "all": "true", "no": "false", "gone": null, "bad": "x"}), "x");
        assert_eq!(ask.number(&["minmb"]), Some(5.0));
        assert_eq!(ask.number(&["days"]), Some(7.0));
        assert_eq!(ask.number(&["big"]), Some(1000.0));
        assert_eq!(ask.number(&["bad"]), None);
        assert!(ask.flag(&["all"]) && !ask.flag(&["no"]) && !ask.flag(&["missing"]));
        assert!(!ask.has(&["gone"]));
        assert_eq!(ask.word(&["days"]), Some("7".into()));
    }

    #[test]
    fn pairs_come_as_tables_or_as_names() {
        let ask = Ask::read(&json!({"pairs": [{"from": "a", "to": "b"}, {"From": ["c", "d"], "to": "e"}]}), "x");
        let pairs = ask.tables(&["pairs"]);
        assert_eq!(pairs[1].list(&["from"]), ["c", "d"]);
        assert_eq!(pairs[0].word(&["to"]), Some("b".into()));
        let plain = Ask::read(&json!({"pairs": {"My_File.txt": "b.txt"}, "do": "move"}), "x").tables(&["pairs"]);
        assert_eq!(plain[0].plain_pairs(), [("My_File.txt".to_string(), "b.txt".to_string())]);
        assert_eq!(Ask::read(&json!(5), "x").list(&["x"]), Vec::<String>::new());
    }
}

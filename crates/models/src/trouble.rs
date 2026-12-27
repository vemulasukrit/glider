//! Sorts everything that can go wrong with a request by what can be done about it.

use std::fmt::Display;
use std::time::Duration;

use glider_core::ChatError;
use reqwest::header::HeaderMap;
use serde_json::Value;

/// How often a request is sent again before giving up.
pub const MOST_RETRIES: u32 = 2;

/// The user is waiting, so a service that wants a longer break than this is reported as
/// busy instead of being waited for in silence.
const PATIENCE: Duration = Duration::from_secs(3);

/// How long to tell people to wait when the service does not say.
const USUAL_BREAK: u32 = 10;

/// A request that failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub error: ChatError,
    /// Sending it again after this wait could help.
    pub retry: Option<Duration>,
    /// The service's own words, to find out which part of a request it did not like.
    pub words: String,
}

impl Trouble {
    /// Trying again would only fail again.
    pub fn new(error: ChatError) -> Trouble {
        Trouble { error, retry: None, words: String::new() }
    }

    pub fn other(message: impl Into<String>) -> Trouble {
        let words = message.into();
        Trouble { error: ChatError::Other(words.clone()), retry: None, words }
    }

    pub fn offline(detail: impl Display) -> Trouble {
        let error = ChatError::Offline(sentence(&detail.to_string()));
        Trouble { error, retry: Some(Duration::from_millis(300)), words: String::new() }
    }

    /// `wait` is the break the service asked for, if it did.
    pub fn busy(wait: Option<Duration>) -> Trouble {
        let seconds = wait.map_or(USUAL_BREAK, |w| (w.as_secs_f64().ceil() as u32).max(1));
        let retry = match wait {
            Some(long) if long > PATIENCE => None,
            Some(short) => Some(short.max(Duration::from_millis(100))),
            None => Some(Duration::from_millis(700)),
        };
        Trouble { error: ChatError::Busy(seconds), retry, words: String::new() }
    }

    /// True if the service did not like the request itself, so that the same one would only
    /// be refused again.
    pub fn is_about_the_request(&self) -> bool {
        self.retry.is_none() && matches!(self.error, ChatError::Other(_))
    }

    /// The wait before try number `tries + 1`, or `None` to give up.
    pub fn wait_before_retry(&self, tries: u32) -> Option<Duration> {
        let wait = self.retry.filter(|_| tries < MOST_RETRIES)?;
        Some(wait * 2u32.pow(tries))
    }
}

/// An error in the words of a service that speaks OpenAI's format.
#[derive(Debug, Default)]
pub struct Complaint {
    status: u16,
    code: String,
    words: String,
    wait: Option<Duration>,
}

impl Complaint {
    /// From an answer that was not a success.
    pub fn from_answer(status: u16, headers: &HeaderMap, body: &str) -> Complaint {
        let mut found = match serde_json::from_str::<Value>(body) {
            Ok(json) => Complaint::from_json(&json),
            // A web page about the error is of no use to anybody here.
            Err(_) if body.trim_start().starts_with('<') => Complaint::default(),
            Err(_) => Complaint { words: short(body), ..Complaint::default() },
        };
        found.status = status;
        found.wait = asked_wait(headers).or(found.wait);
        found
    }

    /// From an error inside a stream. The shapes differ a little from service to service.
    pub fn from_json(json: &Value) -> Complaint {
        // Gemini wraps its errors in a list.
        let json = json.get(0).unwrap_or(json);
        let inner = json.get("error").filter(|e| !e.is_null()).unwrap_or(json);
        let text = |v: &Value, names: &[&str]| {
            let found = names.iter().find_map(|n| match v.get(*n)? {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            found.unwrap_or_default()
        };
        let words = match inner {
            Value::String(plain) => plain.clone(),
            other => text(other, &["message", "detail", "msg"]),
        };
        // OpenRouter passes the real reason of the service behind it on in here.
        let reason = inner.pointer("/metadata/raw").and_then(Value::as_str).unwrap_or_default();
        let words = if reason.is_empty() { words } else { format!("{words}: {reason}") };
        let code = format!("{} {}", text(inner, &["code"]), text(inner, &["type", "status"]));
        let status = [json.get("status"), json.get("status_code"), inner.get("code"), inner.get("status")];
        let status = status.into_iter().flatten().find_map(Value::as_u64).unwrap_or_default();
        Complaint {
            status: status.try_into().unwrap_or_default(),
            wait: wait_in_words(&words),
            code: code.to_lowercase(),
            words: short(&words),
        }
    }

    /// True if the service gave this code.
    pub fn says(&self, code: &str) -> bool {
        self.code.contains(code)
    }

    /// Decides what this means. `who` is the name of the service.
    pub fn sort(self, who: &str) -> Trouble {
        let words = self.words.to_lowercase();
        let code_has = |parts: &[&str]| parts.iter().any(|p| self.says(p));
        let words_have = |parts: &[&str]| parts.iter().any(|p| words.contains(p));
        let said = if self.words.is_empty() {
            format!("{who} answered with error {}.", self.status)
        } else {
            sentence(&self.words)
        };

        let mut trouble = if self.status == 402
            || code_has(&["insufficient_quota", "billing", "insufficient_credits", "spend_limit"])
            || words_have(&["exceeded your current quota", "insufficient credit", "key limit exceeded"])
        {
            Trouble::new(ChatError::Money(said.clone()))
        } else if self.status != 429
            && (code_has(&["context_length", "context_window", "string_above_max_length"])
                || words_have(&[
                    "context length",
                    "context window",
                    "prompt is too long",
                    "maximum context",
                    "too many tokens",
                ]))
        {
            Trouble::new(ChatError::Full)
        } else if self.status == 401
            || code_has(&["invalid_api_key", "authentication"])
            || words_have(&["api key not valid", "incorrect api key", "invalid api key"])
        {
            // Some services repeat part of the key in their own message, so it is not shown.
            Trouble::new(ChatError::Key(format!("{who} refused it.")))
        } else {
            match self.status {
                413 => Trouble::new(ChatError::Full),
                429 => Trouble::busy(self.wait),
                _ if code_has(&["rate_limit", "overloaded", "slow_down", "resource_exhausted"]) => {
                    Trouble::busy(self.wait)
                }
                502 | 503 | 504 | 520..=529 => Trouble::busy(self.wait),
                408 => Trouble::offline(format!("{who} took too long.")),
                _ => Trouble::other(said.clone()),
            }
        };
        // These are hiccups on the other side, and the next try usually works.
        if self.status == 500 || code_has(&["server_error", "tool_use_failed"]) {
            trouble.retry = trouble.retry.or(Some(Duration::from_millis(500)));
        }
        trouble.words = self.words;
        trouble
    }
}

/// The break a service asks for in its headers.
fn asked_wait(headers: &HeaderMap) -> Option<Duration> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<f64>().ok().filter(|n| *n >= 0.0);
    let millis = number("retry-after-ms").map(|ms| ms / 1000.0);
    millis.or_else(|| number("retry-after")).and_then(|s| Duration::try_from_secs_f64(s).ok())
}

/// Finds the wait in "Please try again in 1m2.5s."
fn wait_in_words(words: &str) -> Option<Duration> {
    let words = words.to_lowercase();
    let mut rest = &words[words.find("try again in ")? + "try again in ".len()..];
    let mut seconds = 0.0;
    let mut found = false;
    while let Some(end) = rest.find(|c: char| !c.is_ascii_digit() && c != '.') {
        let Ok(number) = rest[..end].parse::<f64>() else { break };
        rest = rest[end..].trim_start();
        let (size, length) = if rest.starts_with("ms") {
            (0.001, 2)
        } else if rest.starts_with('s') {
            (1.0, 1)
        } else if rest.starts_with('m') {
            (60.0, 1)
        } else if rest.starts_with('h') {
            (3600.0, 1)
        } else {
            break;
        };
        seconds += number * size;
        found = true;
        rest = &rest[length..];
    }
    found.then(|| Duration::try_from_secs_f64(seconds).ok()).flatten()
}

/// One tidy sentence for a person to read, without anything that looks like a key.
pub fn sentence(words: &str) -> String {
    let secret = |word: &str| {
        let bare = word.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        bare.len() > 12 && ["sk-", "sk_", "gsk_", "csk-", "AIza", "xai-"].iter().any(|start| bare.starts_with(start))
    };
    let kept: Vec<&str> = words.split_whitespace().map(|w| if secret(w) { "(key)" } else { w }).collect();
    let mut line = short(&kept.join(" "));
    if !line.is_empty() && !line.ends_with(['.', '!', '?']) {
        line.push('.');
    }
    line
}

/// Error pages can be long. The first lines say it all.
fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(400) {
        Some((cut, _)) => format!("{}...", &text[..cut]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(status: u16, body: &str) -> Trouble {
        Complaint::from_answer(status, &HeaderMap::new(), body).sort("OpenAI")
    }

    fn error(status: u16, body: &str) -> ChatError {
        sorted(status, body).error
    }

    #[test]
    fn errors_are_sorted_by_what_to_do() {
        let no_key = r#"{"error":{"message":"Incorrect API key provided: sk-abcdefghijklmnop. Find yours at ...","type":"invalid_request_error","code":"invalid_api_key"}}"#;
        assert_eq!(error(401, no_key), ChatError::Key("OpenAI refused it.".into()));
        assert_eq!(
            error(
                400,
                r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#
            ),
            ChatError::Key("OpenAI refused it.".into())
        );
        assert!(matches!(
            error(
                429,
                r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#
            ),
            ChatError::Money(_)
        ));
        assert!(matches!(
            error(402, r#"{"error":{"message":"Insufficient credits","code":402}}"#),
            ChatError::Money(_)
        ));
        assert_eq!(error(400, r#"{"error":{"message":"too long","code":"context_length_exceeded"}}"#), ChatError::Full);
        assert_eq!(error(413, "Request Entity Too Large"), ChatError::Full);
        assert_eq!(error(404, r#"{"error":"model 'x' not found"}"#), ChatError::Other("model 'x' not found.".into()));
        assert_eq!(error(418, ""), ChatError::Other("OpenAI answered with error 418.".into()));
        assert_eq!(error(404, "\n<!DOCTYPE html><html>"), ChatError::Other("OpenAI answered with error 404.".into()));
    }

    #[test]
    fn short_breaks_are_waited_for_and_long_ones_reported() {
        let short = sorted(
            429,
            r#"{"error":{"message":"Rate limit reached. Please try again in 1.2s.","code":"rate_limit_exceeded"}}"#,
        );
        assert_eq!(short.error, ChatError::Busy(2));
        assert_eq!(short.wait_before_retry(0), Some(Duration::from_millis(1200)));
        let long = sorted(429, r#"{"error":{"message":"Rate limit reached. Please try again in 1m2.5s."}}"#);
        assert_eq!((long.error.clone(), long.retry), (ChatError::Busy(63), None));
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "20".parse().unwrap());
        assert_eq!(Complaint::from_answer(503, &headers, "busy").sort("Groq").error, ChatError::Busy(20));
    }

    #[test]
    fn hiccups_are_retried_only_a_few_times() {
        let hiccup = sorted(500, r#"{"error":{"message":"The server had an error","type":"server_error"}}"#);
        assert!(matches!(hiccup.error, ChatError::Other(_)));
        assert!(hiccup.wait_before_retry(0) < hiccup.wait_before_retry(1));
        assert_eq!(hiccup.wait_before_retry(MOST_RETRIES), None);
        assert_eq!(sorted(400, r#"{"error":{"message":"bad"}}"#).wait_before_retry(0), None);
    }

    #[test]
    fn errors_inside_a_stream_are_understood() {
        let event = serde_json::json!({ "type": "error", "status": 400, "error": { "type": "invalid_request_error", "code": "previous_response_not_found", "message": "Gone" } });
        let c = Complaint::from_json(&event);
        assert_eq!(c.status, 400);
        assert!(c.code.contains("previous_response_not_found"));
        let deep = serde_json::json!({ "error": { "code": 502, "message": "Provider returned error", "metadata": { "raw": "no memory" } } });
        assert_eq!(Complaint::from_json(&deep).sort("OpenRouter").error, ChatError::Busy(10));
    }

    #[test]
    fn keys_never_reach_the_screen() {
        assert_eq!(sentence("bad key 'sk-proj-abcdefghijk' given"), "bad key (key) given.");
        assert_eq!(sentence(&"long ".repeat(500)).chars().count(), 403);
    }
}

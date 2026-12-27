//! Sorts the errors of Anthropic's library by what can be done about them.

use std::time::Duration;

use anthropic::error::{ApiErrorKind, RequestError};
use anthropic::{CallError, StreamError};
use glider_core::ChatError;

use crate::trouble::{Trouble, sentence};

const NO_KEY: &str = "There is no Claude key on this PC yet. Add one in the settings.";

/// A request that was refused or never got through.
pub fn of_call(error: &CallError) -> Trouble {
    match error {
        CallError::Api(e) => {
            sort(e.kind(), e.error_code().map(|c| c.as_str()), e.message().unwrap_or(e.raw_body()), e.retry_after())
        }
        CallError::Request(RequestError::MissingCredentials { .. }) => Trouble::new(ChatError::Key(NO_KEY.into())),
        CallError::Request(RequestError::Credentials(e)) => {
            Trouble::new(ChatError::Key(format!("Signing in to Claude did not work. {}", sentence(&e.to_string()))))
        }
        CallError::Timeout(e) => slow(e.is_connect()),
        CallError::Connection(e) => lost(e.is_connect()),
        other => Trouble::other(sentence(&other.to_string())),
    }
}

/// An answer that broke off while it was arriving.
pub fn of_stream(error: &StreamError) -> Trouble {
    match error {
        StreamError::Event(e) => {
            sort(e.kind(), e.error_code().map(|c| c.as_str()), e.message().unwrap_or(e.raw_body()), e.retry_after())
        }
        StreamError::Timeout(e) => slow(e.is_connect()),
        StreamError::Connection(e) => lost(e.is_connect()),
        other => Trouble::other(sentence(&other.to_string())),
    }
}

fn slow(connecting: bool) -> Trouble {
    if connecting { lost(true) } else { Trouble { retry: None, ..Trouble::offline("Claude did not answer in time") } }
}

fn lost(connecting: bool) -> Trouble {
    Trouble::offline(if connecting { "Claude can't be reached" } else { "The connection to Claude broke off" })
}

fn sort(kind: ApiErrorKind, code: Option<&str>, words: &str, wait: Option<Duration>) -> Trouble {
    let said = sentence(words);
    let lower = words.to_lowercase();
    let mut trouble = if code.is_some_and(|c| c.ends_with("spend_limit_reached")) || lower.contains("credit balance") {
        Trouble::new(ChatError::Money(said))
    } else if lower.contains("prompt is too long") || (lower.contains("too many") && lower.contains("image")) {
        Trouble::new(ChatError::Full)
    } else {
        match kind {
            ApiErrorKind::Authentication => Trouble::new(ChatError::Key("Claude refused it.".into())),
            ApiErrorKind::PaymentRequired => Trouble::new(ChatError::Money(said)),
            ApiErrorKind::ContentTooLarge => Trouble::new(ChatError::Full),
            ApiErrorKind::RateLimit | ApiErrorKind::Overloaded | ApiErrorKind::ServiceUnavailable => {
                Trouble::busy(wait)
            }
            ApiErrorKind::InternalServerError | ApiErrorKind::GatewayTimeout => Trouble::busy(wait),
            ApiErrorKind::RequestTimeout | ApiErrorKind::Conflict => {
                Trouble { retry: Some(Duration::from_millis(300)), ..Trouble::other(said) }
            }
            _ => Trouble::other(said),
        }
    };
    trouble.words = words.to_owned();
    trouble
}

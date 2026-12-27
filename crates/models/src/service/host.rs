//! What is known about the places that offer OpenAI's chat format.
//!
//! They agree on the main things and differ in small ones: how to ask for less thinking,
//! how many pictures they take, and where people usually keep the key.

use std::net::IpAddr;
use std::time::Duration;

use glider_core::ChatError;
use reqwest::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A program on this PC or in this home, such as Ollama or LM Studio.
    Local,
    OpenRouter,
    Groq,
    OpenAi,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Host {
    pub kind: Kind,
    /// The address up to and including the version, without a slash at the end.
    pub base: String,
    /// Environment variables in which people keep the key for this address. They go by the
    /// address and never by the name the user gave the service, so that a key only ever
    /// travels to the place it belongs to.
    pub variables: &'static [&'static str],
    /// The way there is encrypted, or never leaves the house.
    pub keeps_secrets: bool,
}

impl Host {
    /// Reads the address from the settings. People paste it in many forms.
    pub fn read(address: &str) -> Result<Host, ChatError> {
        let wrong = || {
            ChatError::Other(format!(
                "\"{}\" is not a web address. It should look like https://openrouter.ai/api/v1.",
                address.trim()
            ))
        };
        let written = address.trim().trim_end_matches('/');
        let written = written.strip_suffix("/chat/completions").unwrap_or(written);
        // Programs show this address when they listen to everybody, but it leads nowhere.
        let written = &written.replacen("//0.0.0.0", "//127.0.0.1", 1);
        let url = Url::parse(written).map_err(|_| wrong())?;
        let name =
            url.host_str().filter(|_| matches!(url.scheme(), "http" | "https")).ok_or_else(wrong)?.to_lowercase();
        let nearby = is_nearby(&name);
        let is = |domain: &str| name == domain || name.ends_with(&format!(".{domain}"));
        let (kind, variables): (Kind, &[&str]) = match () {
            () if nearby => (Kind::Local, &[]),
            () if is("openrouter.ai") => (Kind::OpenRouter, &["OPENROUTER_API_KEY"]),
            () if is("groq.com") => (Kind::Groq, &["GROQ_API_KEY"]),
            () if is("api.openai.com") => (Kind::OpenAi, &["OPENAI_API_KEY"]),
            () if is("cerebras.ai") => (Kind::Other, &["CEREBRAS_API_KEY"]),
            () if is("generativelanguage.googleapis.com") => (Kind::Other, &["GEMINI_API_KEY", "GOOGLE_API_KEY"]),
            () if is("mistral.ai") => (Kind::Other, &["MISTRAL_API_KEY"]),
            () if is("deepseek.com") => (Kind::Other, &["DEEPSEEK_API_KEY"]),
            () if is("together.xyz") || is("together.ai") => (Kind::Other, &["TOGETHER_API_KEY"]),
            () if is("fireworks.ai") => (Kind::Other, &["FIREWORKS_API_KEY"]),
            () if is("x.ai") => (Kind::Other, &["XAI_API_KEY"]),
            () => (Kind::Other, &[]),
        };
        // "http://localhost:11434" is how the programs themselves show their address.
        let base = if url.path() == "/" { format!("{written}/v1") } else { written.to_owned() };
        Ok(Host { kind, base, variables, keeps_secrets: nearby || url.scheme() == "https" })
    }

    pub fn is_local(&self) -> bool {
        self.kind == Kind::Local
    }

    /// The longest silence. A program on this PC may first have to load a large model.
    pub fn patience(&self) -> Duration {
        Duration::from_secs(if self.is_local() { 600 } else { 120 })
    }

    /// How many pictures one request may hold. The newest ones matter; on this PC each one
    /// also takes a long time to read.
    pub fn most_pictures(&self) -> usize {
        match self.kind {
            Kind::Local => 2,
            Kind::Groq => 3,
            _ => 50,
        }
    }
}

/// True for this PC and for addresses that only exist inside a home or an office.
fn is_nearby(name: &str) -> bool {
    let bare = name.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_unspecified()
        }
        Err(_) => {
            bare == "localhost" || bare.ends_with(".localhost") || bare.ends_with(".local") || !bare.contains('.')
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_in_every_usual_form() {
        for (given, base, kind) in [
            ("https://openrouter.ai/api/v1", "https://openrouter.ai/api/v1", Kind::OpenRouter),
            (" https://api.groq.com/openai/v1/ ", "https://api.groq.com/openai/v1", Kind::Groq),
            ("https://openrouter.ai/api/v1/chat/completions", "https://openrouter.ai/api/v1", Kind::OpenRouter),
            ("http://localhost:11434", "http://localhost:11434/v1", Kind::Local),
            ("http://localhost:11434/v1/", "http://localhost:11434/v1", Kind::Local),
            ("http://192.168.1.20:1234/v1", "http://192.168.1.20:1234/v1", Kind::Local),
            ("http://0.0.0.0:11434", "http://127.0.0.1:11434/v1", Kind::Local),
            (
                "https://generativelanguage.googleapis.com/v1beta/openai",
                "https://generativelanguage.googleapis.com/v1beta/openai",
                Kind::Other,
            ),
        ] {
            let host = Host::read(given).unwrap();
            assert_eq!((host.base.as_str(), host.kind), (base, kind), "{given}");
        }
        for given in ["", "openrouter", "ftp://openrouter.ai", "https://"] {
            assert!(Host::read(given).is_err(), "{given}");
        }
    }

    #[test]
    fn a_key_only_goes_where_it_is_safe_and_where_it_belongs() {
        let read = |address| Host::read(address).unwrap();
        assert!(!read("http://openrouter.ai/api/v1").keeps_secrets);
        for safe in [
            "https://openrouter.ai/api/v1",
            "http://localhost:1234/v1",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:1234/v1",
        ] {
            assert!(read(safe).keeps_secrets, "{safe}");
        }
        assert_eq!(read("https://openrouter.ai/api/v1").variables, ["OPENROUTER_API_KEY"]);
        // A look-alike gets nothing.
        assert!(read("https://openrouter.ai.example.com/v1").variables.is_empty());
        assert!(read("https://evilgroq.com/v1").variables.is_empty());
    }
}

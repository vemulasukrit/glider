//! What a tool does, judged by its name. Every tool has a name; few servers say more.

use glider_core::Risk;
use serde_json::Value;

use crate::wording::words;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sounds {
    /// Only looks, or only shows the user something.
    Harmless,
    /// Does something, but nothing that would be hard to undo.
    Active,
    /// Changes something the user may want to be asked about.
    Risky(Risk),
    /// No word in the name says what it does.
    Unclear,
}

const LOOKS: &[&str] = &[
    "analyze", "analyse", "browse", "calculate", "capture", "check", "compare", "compute", "count", "describe", "detect", "diff", "discover", "echo",
    "estimate", "examine", "explain", "explore", "fetch", "find", "get", "grep", "help", "hover", "identify", "info", "inspect", "list", "listen",
    "locate", "look", "lookup", "measure", "monitor", "observe", "ocr", "parse", "peek", "ping", "poll", "preview", "query", "read", "recall",
    "retrieve", "review", "scan", "screenshot", "search", "see", "snapshot", "stat", "status", "summarize", "summarise", "think", "thinking",
    "translate", "validate", "verify", "view", "wait", "watch", "whoami", "zoom",
];

/// Glider's own way of talking: it draws over the screen and asks. Nothing of the user's is touched.
const TALKS: &[&str] =
    &["annotate", "arrow", "ask", "bubble", "circle", "draw", "explain", "highlight", "point", "say", "show", "speak", "spotlight", "tell", "underline"];

const ACTIVE: &[&str] = &[
    "activate", "back", "click", "convert", "download", "drag", "extract", "fill", "focus", "format", "forward", "go", "goto", "hold", "maximize",
    "minimize", "navigate", "open", "paste", "press", "refresh", "reload", "resize", "scroll", "select", "swipe", "switch", "tap", "type",
];

const RISKY: &[(Risk, &[&str])] = &[
    (
        Risk::Send,
        &["announce", "broadcast", "deploy", "dm", "invite", "merge", "notify", "post", "publish", "react", "release", "reply", "resend", "respond",
          "retweet", "send", "submit", "tweet", "vote"],
    ),
    (Risk::Pay, &["bid", "buy", "donate", "pay", "purchase", "refund", "sell", "subscribe", "trade", "withdraw"]),
    (
        Risk::Delete,
        &["cancel", "clean", "clear", "close", "del", "delete", "destroy", "discard", "drop", "empty", "erase", "kill", "overwrite", "prune", "purge",
          "remove", "reset", "revert", "rm", "rollback", "terminate", "truncate", "undo", "unlink", "unpublish", "unsubscribe", "wipe"],
    ),
    (Risk::Install, &["install", "reinstall", "uninstall", "upgrade"]),
    (Risk::Security, &["authorize", "authorise", "deauthorize", "grant", "impersonate", "lock", "permit", "revoke", "rotate", "unlock"]),
    (
        Risk::Command,
        &["add", "append", "apply", "approve", "assign", "attach", "change", "commit", "configure", "copy", "create", "disable", "duplicate", "edit",
          "enable", "eval", "evaluate", "exec", "execute", "finish", "fork", "generate", "import", "increment", "insert", "invoke", "launch", "make",
          "mark", "modify", "move", "mutate", "new", "patch", "pause", "perform", "pull", "push", "put", "rebase", "register", "rename", "replace",
          "restart", "restore", "resume", "run", "save", "schedule", "set", "shutdown", "spawn", "start", "stash", "stop", "store", "sync", "toggle",
          "transition", "trigger", "unassign", "update", "upload", "upsert", "write"],
    ),
];

/// Things as often as actions: "email_list", "send_email". They count only when no
/// clearer word is there.
const EITHER: &[(Risk, &[&str])] = &[
    (Risk::Send, &["call", "comment", "email", "follow", "like", "mail", "message", "share", "sms", "text"]),
    (Risk::Pay, &["book", "charge", "checkout", "deposit", "order", "payment", "transfer"]),
    (Risk::Delete, &["archive", "trash"]),
    (Risk::Command, &["bash", "cmd", "command", "powershell", "script", "shell", "terminal"]),
];

/// "create" is one thing for a file and another for an invoice.
const ABOUT: &[(Risk, &[&str])] = &[
    (
        Risk::Security,
        &["access", "admin", "collaborator", "credential", "credentials", "firewall", "password", "permission", "permissions", "policy", "role", "roles",
          "secret", "secrets", "token", "tokens"],
    ),
    (Risk::Pay, &["charge", "checkout", "invoice", "order", "payment", "payments", "payout", "refund", "subscription", "transaction", "transfer"]),
    (Risk::Send, &["comment", "discussion", "email", "event", "invitation", "invite", "issue", "mail", "message", "post", "pr", "reaction", "reply", "review", "tweet"]),
];

pub fn judge(name: &str) -> Sounds {
    let words = words(name);
    let mut found = Sounds::Unclear;
    let mut joined = false;
    for word in &words {
        // "read_and_delete": what comes after "and" is one more thing it does.
        if found == Sounds::Unclear || joined {
            found = worse(found, sound_of(word));
        }
        joined = matches!(word.as_str(), "and" | "or" | "then");
    }
    match found {
        Sounds::Unclear => either(&words),
        Sounds::Risky(Risk::Command) => Sounds::Risky(pick(ABOUT, &words).unwrap_or(Risk::Command)),
        found => found,
    }
}

fn sound_of(word: &str) -> Sounds {
    if LOOKS.contains(&word) || TALKS.contains(&word) {
        return Sounds::Harmless;
    }
    if ACTIVE.contains(&word) {
        return Sounds::Active;
    }
    RISKY.iter().find(|(_, list)| list.contains(&word)).map_or(Sounds::Unclear, |(risk, _)| Sounds::Risky(*risk))
}

fn worse(a: Sounds, b: Sounds) -> Sounds {
    let weight = |s: Sounds| match s {
        Sounds::Unclear => 0,
        Sounds::Harmless => 1,
        Sounds::Active => 2,
        Sounds::Risky(_) => 3,
    };
    if weight(b) > weight(a) { b } else { a }
}

fn either(words: &[String]) -> Sounds {
    pick(EITHER, words).map_or(Sounds::Unclear, Sounds::Risky)
}

fn pick(table: &[(Risk, &[&str])], words: &[String]) -> Option<Risk> {
    table.iter().find(|(_, list)| words.iter().any(|w| list.contains(&w.as_str()))).map(|(risk, _)| *risk)
}

/// Databases often have one tool, "query", for looking and for deleting alike.
pub fn changes_a_database(input: &Value) -> bool {
    const LONG_WAY_ROUND: [&str; 12] =
        ["insert", "update", "delete", "drop", "alter", "create", "truncate", "replace", "merge", "grant", "revoke", "copy"];
    let Some(fields) = input.as_object() else { return false };
    fields.iter().filter(|(name, _)| matches!(name.as_str(), "sql" | "query" | "statement" | "command")).any(|(_, value)| {
        let text = value.as_str().unwrap_or_default().to_ascii_lowercase();
        // Every statement counts, and "with x as (…) delete" hides the verb inside.
        text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|w| LONG_WAY_ROUND.contains(&w)) && looks_like_sql(&text)
    })
}

fn looks_like_sql(text: &str) -> bool {
    [" from ", " into ", " table ", " set ", " on ", " index ", " view ", " database ", " schema "].iter().any(|w| format!(" {text} ").contains(w))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn real_tools_of_real_servers() {
        use Risk::*;
        use Sounds::*;
        let expected = [
            ("read_file", Harmless),
            ("list_directory", Harmless),
            ("get_payment", Harmless),
            ("search_repositories", Harmless),
            ("slack_list_channels", Harmless),
            ("notion-search", Harmless),
            ("browser_take_screenshot", Harmless),
            ("sequentialthinking", Unclear),
            ("resolve-library-id", Unclear),
            ("browser_navigate", Active),
            ("browser_click", Active),
            ("download_file", Active),
            ("write_file", Risky(Command)),
            ("git_commit", Risky(Command)),
            ("execute_sql", Risky(Command)),
            ("shell", Risky(Command)),
            ("delete_entities", Risky(Delete)),
            ("git_reset", Risky(Delete)),
            ("read_and_delete", Risky(Delete)),
            ("send_email", Risky(Send)),
            ("slack_post_message", Risky(Send)),
            ("create_issue", Risky(Send)),
            ("add_issue_comment", Risky(Send)),
            ("merge_pull_request", Risky(Send)),
            ("email", Risky(Send)),
            ("email_list", Harmless),
            ("create_payment_link", Risky(Pay)),
            ("create_refund", Risky(Pay)),
            ("checkout", Risky(Pay)),
            ("install_package", Risky(Install)),
            ("update_permissions", Risky(Security)),
            ("grantAccess", Risky(Security)),
        ];
        for (name, sounds) in expected {
            assert_eq!(judge(name), sounds, "{name}");
        }
    }

    #[test]
    fn a_harmless_name_cannot_hide_a_delete_in_sql() {
        assert!(changes_a_database(&json!({"sql":"DELETE FROM users"})));
        assert!(changes_a_database(&json!({"query":"select 1; drop table users"})));
        assert!(changes_a_database(&json!({"query":"with old as (select 1) delete from users"})));
        assert!(!changes_a_database(&json!({"sql":"select created, deleted from users where id = 1"})));
        // A search for words is not SQL.
        assert!(!changes_a_database(&json!({"query":"how to delete a file"})));
        assert!(!changes_a_database(&json!("delete from users")));
    }
}

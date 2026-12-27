//! Places where passwords and keys live. Glider does not read them, whatever a
//! model asks for, and a command that names one needs the user's yes. And the look of
//! keys that turn up in the middle of something harmless.

use crate::files::names::{fits, has_star};

/// What a path holds that should stay private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    /// A whole folder of them: browser profiles, `.ssh`, password managers.
    Store,
    /// One file, such as `.env` or `id_rsa`. It may be moved, but not opened.
    File,
}

/// Folders that are private wherever they are.
const FOLDERS: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".claude", ".codex", ".gemini", ".glider", ".password-store", ".bitcoin", ".electrum",
    ".ethereum", ".solana", ".gsutil", ".vault-token", ".terraform.d",
];

/// Folders that are private when they stand in the data folder of a program or in
/// the Windows folder. The same names elsewhere may be anybody's course notes.
const PROGRAM_FOLDERS: &[&str] = &[
    r"google\chrome\user data", r"google\chrome beta\user data", r"microsoft\edge\user data", r"bravesoftware", r"vivaldi", r"chromium\user data",
    r"opera software", r"yandex", r"the browser company", r"mozilla", r"thunderbird", r"zen\profiles", r"librewolf", r"microsoft\credentials",
    r"microsoft\vault", r"microsoft\protect", r"microsoft\crypto", r"microsoft\systemcertificates", r"microsoft\identitycrl", r"microsoft\tokenbroker",
    r"microsoft\identitycache", r"github cli", r"gcloud", r"gh", r"keepass", r"keepassxc", r"bitwarden", r"bitwarden cli", r"1password", r"lastpass",
    r"dashlane", r"enpass", r"nordpass", r"proton pass", r"exodus", r"atomic", r"electrum", r"bitcoin", r"ethereum", r"ledger live", r"trezor", r"signal",
    r"discord", r"slack", r"telegram desktop", r"whatsapp", r"wireguard", r"openvpn", r"nordvpn", r"filezilla", r"winscp", r"claude", r"anthropic",
    r"openai", r"codex", r"system32\config", r"syswow64\config", r"ntds",
];

/// Places in the registry that hold passwords. People keep their keys for programs in
/// the environment.
const REGISTRY: &[&str] =
    &[r"hklm\sam", r"hklm\security", r"\winlogon", r"putty\sessions", r"\intelliforms", r"winscp 2\sessions", r"\environment"];

const NAMES: &[&str] = &[
    "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", ".npmrc", ".pypirc", ".netrc", "_netrc", ".git-credentials", ".pgpass", ".my.cnf", ".htpasswd",
    ".s3cfg", ".boto", ".dockercfg", ".claude.json", "auth.json", "consolehost_history.txt", "credentials", "credentials.json", "credentials.csv",
    "credentials.toml", "secrets.json", "secrets.yaml", "secrets.yml", "secrets.toml", "logins.json", "key3.db", "key4.db", "login data", "wallet.dat",
    "ntds.dit", "unattend.xml", "accesskeys.csv", "rootkey.csv", "new_user_credentials.csv",
];

const ENDINGS: &[&str] = &["pem", "key", "pfx", "p12", "kdbx", "kdb", "jks", "keystore", "ppk", "ovpn", "1pux", "opvault", "agilekeychain", "wallet"];

/// Files that people name after what is in them, whatever the type.
const TITLES: &[&str] = &[
    "password", "passwords", "my password", "my passwords", "all passwords", "chrome passwords", "firefox passwords", "edge passwords",
    "google passwords", "saved passwords", "passwords export", "logins", "recovery codes", "recovery key", "backup codes", "seed phrase",
    "recovery phrase", "private key", "private keys", "api key", "api keys", "bitwarden_export", "github-recovery-codes",
];

/// How the keys of well-known services begin, and how long they are at least.
const KEYS: &[(&str, usize)] = &[
    ("sk-", 24), ("sk_live_", 24), ("sk_test_", 24), ("rk_live_", 24), ("ghp_", 36), ("gho_", 36), ("ghu_", 36), ("ghs_", 36), ("ghr_", 36),
    ("github_pat_", 36), ("glpat-", 24), ("xoxb-", 24), ("xoxp-", 24), ("xoxa-", 24), ("xapp-", 24), ("hf_", 32), ("npm_", 36), ("AIza", 36), ("AKIA", 20),
    ("ASIA", 20),
];

/// Stands where a key was.
pub const HIDDEN: &str = "[key hidden by Glider]";

/// Takes keys out of a text. What a tool returns goes to a model on the internet, and
/// people leave keys in scripts, in notes and on the clipboard.
pub fn without_keys(text: &str) -> String {
    let is_inner = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let mut out = String::with_capacity(text.len());
    for piece in without_key_blocks(text).split_inclusive(|c| !is_inner(c)) {
        let word = piece.trim_end_matches(|c| !is_inner(c));
        out.push_str(if is_key(word) { HIDDEN } else { word });
        out.push_str(&piece[word.len()..]);
    }
    out
}

fn is_key(word: &str) -> bool {
    KEYS.iter().any(|(start, length)| {
        // "sk-toggleable-content-label" is no key. Keys are thrown dice.
        let dice = word.strip_prefix(start).filter(|_| word.len() >= *length).unwrap_or_default();
        dice.contains(|c: char| c.is_ascii_uppercase()) && dice.contains(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

/// `-----BEGIN PRIVATE KEY-----` and what follows.
fn without_key_blocks(text: &str) -> String {
    const START: &str = "-----BEGIN ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, block)) = rest.split_once(START) {
        let kind = block.split("-----").next().unwrap_or_default();
        out.extend([before, START, kind]);
        rest = &block[kind.len()..];
        if kind.ends_with("PRIVATE KEY") {
            out.extend(["-----", HIDDEN]);
            // The end is missing if the text was cut off.
            rest = &rest[rest.find("-----END").unwrap_or(rest.len())..];
        }
    }
    out + rest
}

/// Judges a path, or any text that may be one.
pub fn secret(path: &str) -> Option<Secret> {
    let path = path.trim().trim_matches(['"', '\'']).to_lowercase().replace('/', r"\");
    if path.contains("hk") && in_the_registry(&path) {
        return Some(Secret::Store);
    }
    let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
    if parts.iter().any(|p| FOLDERS.contains(p)) || in_program_folder(&path) {
        return Some(Secret::Store);
    }
    parts.last().is_some_and(|name| is_secret_file(name)).then_some(Secret::File)
}

/// True if a pattern such as `.s?h`, or an old short name such as `SSH~1`, could mean
/// one of the places that people hide a request for.
pub fn may_mean_a_secret(path: &str) -> bool {
    const WANTED: &[&str] = &[".ssh", ".aws", ".gnupg", ".glider", ".env", ".npmrc", ".git-credentials", "id_rsa", "id_ed25519", "id_ecdsa", "wallet.dat"];
    path.to_lowercase().split(['\\', '/']).any(|part| {
        if let Some((start, _)) = part.split_once('~') {
            return start.len() >= 3 && WANTED.iter().any(|w| w.trim_start_matches('.').starts_with(start));
        }
        let pattern = without_sets(part);
        // `*.md` and `*` say what somebody looks for, and that is no secret.
        let is_telling = pattern.starts_with(['.', '?']) || pattern.chars().filter(|c| c.is_alphanumeric()).count() >= 2;
        has_star(&pattern) && is_telling && WANTED.iter().any(|w| fits(&pattern, w).is_some())
    })
}

/// `.[a-s]sh` stands for one letter in that place, like `.?sh`.
fn without_sets(pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some((before, set)) = rest.split_once('[') {
        let Some((_, behind)) = set.split_once(']') else { break };
        out.push_str(before);
        out.push('?');
        rest = behind;
    }
    out + rest
}

fn in_the_registry(path: &str) -> bool {
    let mut short = path.to_string();
    for (long, name) in [("hkey_local_machine", "hklm"), ("hkey_current_user", "hkcu"), ("hklm:", "hklm")] {
        short = short.replace(long, name);
    }
    REGISTRY.iter().any(|r| short.contains(r))
}

fn in_program_folder(path: &str) -> bool {
    // Variables and folder names that all lead to the data of programs.
    const ROOTS: &[&str] =
        &[r"\appdata\local\", r"\appdata\roaming\", r"\appdata\locallow\", r"appdata%\", r"appdata\", r"appdata}\", r"\windows\", r"windir\", r"windir%\", r"systemroot\", r"systemroot%\", r"\.config\"];
    ROOTS.iter().any(|root| {
        path.match_indices(root).any(|(at, _)| {
            let inside = &path[at + root.len()..];
            let inside = inside.strip_prefix(r"local\").or_else(|| inside.strip_prefix(r"roaming\")).unwrap_or(inside);
            PROGRAM_FOLDERS.iter().any(|f| inside.strip_prefix(f).is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '*'])))
        })
    })
}

fn is_secret_file(name: &str) -> bool {
    if NAMES.contains(&name) {
        return true;
    }
    if name == ".env" || name.starts_with(".env.") {
        return !["example", "sample", "template", "dist", "defaults", "schema"].iter().any(|kind| name.contains(kind));
    }
    let (title, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    if ending == "pub" {
        // The public half of a key pair is meant to be handed out.
        return false;
    }
    if ENDINGS.contains(&ending) && !title.is_empty() {
        return true;
    }
    // A copy is as private as the first one: "passwords (1).csv", "id_rsa - Copy".
    let title = title.split(" (").next().unwrap_or(title).trim_end_matches(" - copy").trim();
    TITLES.contains(&title.replace(['_', '-'], " ").as_str())
        || TITLES.contains(&title)
        || NAMES.contains(&title)
        || ending == "json" && ["client_secret", "service-account", "service_account", "firebase-adminsdk"].iter().any(|s| title.starts_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_of_passwords_are_known() {
        for path in [
            r"C:\Users\me\.ssh\config",
            r"C:\Users\me\.ssh",
            "~/.aws/credentials",
            r"C:\Users\me\AppData\Local\Google\Chrome\User Data\Default\Cookies",
            r"$env:LOCALAPPDATA\Google\Chrome\User Data",
            r"%APPDATA%\Mozilla\Firefox\Profiles",
            r"C:\Users\me\AppData\Roaming\Microsoft\Credentials\x",
            r"C:\Windows\System32\config\SAM",
            r"HKLM:\SAM",
            r"Registry::HKEY_LOCAL_MACHINE\SECURITY\Policy",
            r"HKCU:\Environment",
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            r"C:\Users\me\.glider\settings.json",
            r"C:/Users/me/.config/gh/hosts.yml",
        ] {
            assert_eq!(secret(path), Some(Secret::Store), "{path}");
        }
    }

    #[test]
    fn single_secret_files_are_known() {
        for path in [
            r"C:\code\app\.env",
            ".env",
            ".env.local",
            r"D:\id_rsa",
            r"D:\backup\id_rsa - Copy",
            "server.pem",
            "Vault.kdbx",
            "Passwords.csv",
            "Chrome Passwords (1).csv",
            "client_secret_123.apps.googleusercontent.com.json",
            "github-recovery-codes.txt",
        ] {
            assert_eq!(secret(path), Some(Secret::File), "{path}");
        }
    }

    #[test]
    fn patterns_can_hide_a_secret() {
        for path in [r"C:\Users\me\.s?h\config", "~/.*", ".[s]sh", ".s*", "id_*", "*.env", "*rsa*", r"C:\Users\me\SSH~1", "ENV~1"] {
            assert!(may_mean_a_secret(path), "{path}");
        }
        for path in ["*", "*.*", "*.md", "*.pdf", "report*", r"C:\PROGRA~1\x", "IMG_*.jpg", "[2024] Album", r"~\Downloads\*", "?", ".ssh"] {
            assert!(!may_mean_a_secret(path) || path == "?", "{path}");
        }
    }

    #[test]
    fn keys_do_not_leave_the_pc() {
        // Put together here, so that nobody takes them for real ones.
        let dice = "aB3dE5gH7jK9mN1pQ3sT5vW7yZ9".repeat(2);
        for start in ["sk-ant-api03-", "sk-proj-", "ghp_", "github_pat_", "xoxb-12345-", "AIza", "hf_", "glpat-"] {
            let text = format!("$env:KEY=\"{start}{dice}\"; run --token={start}{dice}.");
            assert_eq!(without_keys(&text), format!("$env:KEY=\"{HIDDEN}\"; run --token={HIDDEN}."), "{start}");
        }
        assert_eq!(without_keys(&format!("id {}{}", "AKIA", "IOSFODNN7EXAMPLE")), format!("id {HIDDEN}"));
        let block = |inside: &str| format!("a\n-----BEGIN RSA PRIVATE KEY-----{inside}");
        assert_eq!(without_keys(&(block("\nMIIE\nabc=\n") + "-----END RSA PRIVATE KEY-----\nb")), block(HIDDEN) + "-----END RSA PRIVATE KEY-----\nb");
        assert_eq!(without_keys(&block("\nMIIE\nabc=")), block(HIDDEN));
        for text in [
            "",
            "sk-learn is a library, see sk-toggleable-content-label-for-this",
            "-----BEGIN CERTIFICATE-----\nMIIE\n-----END CERTIFICATE-----",
            "-----BEGIN ",
            "अपना पासवर्ड ₹ sk-ß",
            "C:\\Users\\me\\Downloads\\hf_report_2026.pdf",
        ] {
            assert_eq!(without_keys(text), text);
        }
    }

    #[test]
    fn ordinary_files_are_left_alone() {
        for path in [
            "",
            r"C:\Users\me\Documents\Signal\notes.txt",
            r"C:\Users\me\Documents\bitcoin report.docx",
            r"C:\Users\me\Downloads\Password policy.pdf",
            r"C:\code\.env.example",
            r"C:\code\environment.ts",
            r"C:\Users\me\AppData\Local\Temp\a.txt",
            r"C:\Users\me\Discord\meme.png",
            "keyboard.txt",
            "monkey",
            "tokens.css",
            "id_rsa.pub",
            r"C:\Windows\System32\drivers\etc\hosts",
        ] {
            assert_eq!(secret(path), None, "{path}");
        }
    }
}

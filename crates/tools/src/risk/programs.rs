//! What is known about programs that are started from a command line, such as `git`
//! and `winget`. Only calls that are known to read are harmless, and the same goes for
//! their options, because many a listing can also write a log or start another program.

use glider_core::Risk::{self, Command, Delete, Install, Security, Send};

/// Tools that are often asked for their version, and nothing else is safe to assume.
const ASK_VERSION: &[&str] = &[
    "node", "npm", "npx", "pnpm", "yarn", "bun", "deno", "python", "python3", "py", "pip", "pip3", "uv", "conda", "cargo", "rustc", "rustup", "go", "java",
    "javac", "dotnet", "docker", "code", "cursor", "adb", "ffmpeg", "ffprobe", "flutter", "dart", "php", "ruby", "perl", "gcc", "g++", "clang", "cmake",
    "make", "mvn", "gradle", "kubectl", "terraform", "aws", "az", "gcloud", "psql", "mysql", "sqlite3", "ssh", "tar", "curl", "git", "gh", "winget",
    "pwsh", "claude", "codex", "ollama", "wsl", "nvidia-smi", "7z",
];

/// Unix tools that come with Git for Windows and can only read.
const UNIX_READERS: &[&str] = &["grep", "head", "tail", "wc", "cut", "md5sum", "sha1sum", "sha256sum", "du", "df", "uname", "basename", "dirname"];

/// True if this call only reads. `args` are the words as they will reach the program.
pub fn only_reads(name: &str, args: &[&str]) -> bool {
    let small: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
    let small: Vec<&str> = small.iter().map(String::as_str).collect();
    match small[..] {
        ["--version" | "-version" | "-v" | "--help" | "-h" | "/?" | "-?"] if ASK_VERSION.contains(&name) => return true,
        // For others this word is the name of a script: `node version` runs one.
        ["version"] if matches!(name, "go" | "docker" | "kubectl" | "terraform" | "git" | "gh") => return true,
        _ => {}
    }
    let (first, rest) = small.split_first().map_or(("", &small[..]), |(first, rest)| (*first, rest));
    match name {
        "hostname" | "date" | "quser" | "clip" => small.is_empty(),
        // The missing /s, /u and /p ask another computer, under another name.
        "whoami" | "systeminfo" | "getmac" | "driverquery" | "tasklist" => {
            options_are(&small, "fo nh v fi m svc apps si user groups priv all claims logonid upn fqdn")
        }
        "schtasks" => first == "/query" && options_are(rest, "fo nh v tn xml"),
        "where" | "findstr" | "tree" | "fc" | "more" => true,
        // Git brings Unix programs with these two names, and those can write and delete.
        "find" => options_are(&small, "name iname type maxdepth mindepth size mtime mmin newer path ipath print print0 empty not o a prune v c n i"),
        "sort" => options_are(&small, "r n u h f k nr rn hr rh"),
        "chcp" => small.len() <= 1 && first.chars().all(|c| c.is_ascii_digit()),
        "ipconfig" => small.iter().all(|a| matches!(*a, "/all" | "/displaydns" | "/allcompartments" | "/?")),
        "netstat" => small.iter().all(|a| a.starts_with('-') || a.chars().all(|c| c.is_ascii_digit())),
        "arp" => matches!(first, "" | "-a" | "-g") && options_are(rest, ""),
        "route" => first == "print" && options_are(rest, "4 6"),
        "ping" | "tracert" | "pathping" | "nslookup" => small.iter().all(|a| is_plain_host_or_switch(a)),
        "certutil" => first == "-hashfile" && rest.len() <= 2 && options_are(rest, ""),
        "powercfg" => {
            const LISTS: &str = "list l query q getactivescheme a availablesleepstates devicequery requests lastwake waketimers aliases";
            first.starts_with(['/', '-']) && options_are(&[first], LISTS) && options_are(rest, "")
        }
        "sc" => matches!(first, "query" | "queryex" | "qc" | "qdescription" | "qfailure" | "qtriggerinfo" | "enumdepend" | "getdisplayname" | "getkeyname"),
        "reg" => first == "query",
        "net" => net_only_reads(&small),
        "netsh" => netsh_only_reads(&small),
        "wmic" => wmic_only_reads(&small),
        "fsutil" => first == "fsinfo" || small.starts_with(&["volume", "diskfree"]) || small.starts_with(&["volume", "volumeinfo"]),
        "nvidia-smi" => options_are(&small, "l i q d query-gpu query-compute-apps format id list-gpus query display"),
        "winget" => winget_only_reads(&small),
        "git" => git_only_reads(args),
        "gh" => gh_only_reads(&small),
        "docker" => docker_only_reads(&small),
        "npm" | "pnpm" => {
            matches!(first, "list" | "ls" | "outdated" | "view" | "root" | "prefix" | "search")
                && options_are(rest, "g global depth json long l all a parseable p prod dev")
        }
        "pip" | "pip3" => {
            matches!(first, "list" | "show" | "freeze" | "check")
                && options_are(rest, "o outdated u uptodate e editable l local user format not-required f files v verbose all pre disable-pip-version-check")
        }
        "dotnet" => matches!(small[..], ["--info" | "--list-sdks" | "--list-runtimes"]),
        "code" | "cursor" => matches!(small[..], ["--list-extensions" | "--status"]),
        "adb" => first == "devices" && options_are(rest, "l"),
        "rustup" => matches!(small[..], ["show"] | ["toolchain" | "target", "list"]),
        "tar" => {
            let letters = first.trim_start_matches('-');
            letters.contains('t') && letters.chars().all(|c| "tvfzj".contains(c)) && options_are(rest, "")
        }
        "7z" => first == "l" && options_are(rest, "slt ba r"),
        "ffprobe" => {
            let shows = "i v loglevel hide_banner show_format show_streams show_entries show_chapters show_error of print_format select_streams pretty sexagesimal";
            options_are(&small, shows) && !small.iter().any(|a| a.contains("://"))
        }
        "wsl" => matches!(first, "--list" | "-l" | "--status") && options_are(rest, "v verbose q quiet running all online o"),
        "ollama" => matches!(first, "list" | "ls" | "ps" | "show") && options_are(rest, "license modelfile parameters system template v verbose"),
        name => UNIX_READERS.contains(&name),
    }
}

/// True if every option is on the list, which has them without dashes. What stands
/// behind `=` or `:` does not matter.
fn options_are(args: &[&str], fine: &str) -> bool {
    let is_fine = |option: &str| option.is_empty() || fine.split(' ').any(|f| f == option);
    let mut options = args.iter().filter(|a| a.starts_with(['-', '/']));
    options.all(|a| is_fine(a.trim_start_matches(['-', '/']).split(['=', ':']).next().unwrap_or_default()))
}

/// True for programs that have at least one use that only reads.
#[cfg(test)]
pub fn may_only_read(name: &str) -> bool {
    const TRIES: &[&[&str]] = &[
        &[], &["--version"], &["query"], &["print"], &["/query"], &["/list"], &["list"], &["status"], &["user"], &["-hashfile"], &["wlan", "show"], &["get"],
        &["fsinfo"], &["tf"], &["l"], &["devices"], &["--list"], &["show"], &["ps"], &["--info"],
    ];
    TRIES.iter().any(|args| only_reads(name, args))
}

/// A question to a name server leaves the PC, and a long made-up name could carry
/// something private with it.
fn is_plain_host_or_switch(word: &str) -> bool {
    let switch = word.starts_with(['-', '/']) || word.chars().all(|c| c.is_ascii_digit());
    let host = word.len() <= 40 && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) && word.split('.').all(|p| p.len() <= 20);
    switch && word.len() <= 20 || host
}

/// `net user` lists, `net user bob` shows, `net user bob secret` changes a password.
fn net_only_reads(args: &[&str]) -> bool {
    match args {
        [what] => matches!(*what, "user" | "localgroup" | "share" | "view" | "accounts" | "start" | "statistics" | "use" | "session" | "file" | "config" | "help"),
        [what, name] => matches!(*what, "user" | "localgroup" | "share" | "statistics" | "help") && !name.starts_with('/') && *name != "*" && !name.contains('='),
        _ => false,
    }
}

/// `netsh wlan show interfaces`, `netsh interface ipv4 show config`
fn netsh_only_reads(args: &[&str]) -> bool {
    let shows = match args {
        [_, "show", ..] => true,
        [_, part, "show", ..] => matches!(*part, "ipv4" | "ipv6" | "ip" | "tcp" | "udp" | "portproxy" | "firewall" | "monitor"),
        _ => false,
    };
    let area = args.first().is_some_and(|a| matches!(*a, "wlan" | "interface" | "int" | "lan" | "advfirewall" | "winhttp" | "http" | "mbn"));
    // `key=clear` prints the password of a network.
    shows && area && !args.iter().any(|a| a.contains("clear"))
}

fn wmic_only_reads(args: &[&str]) -> bool {
    let changes = args.iter().any(|a| matches!(*a, "call" | "delete" | "set" | "create" | "product"));
    args.iter().any(|a| matches!(*a, "get" | "list")) && !changes && options_are(args, "value all")
}

fn winget_only_reads(args: &[&str]) -> bool {
    const NARROWS: &str = "id name q query e exact s source n count moniker tag cmd command scope versions upgrade-available pinned disable-interactivity nowarn";
    match args {
        ["list" | "ls" | "search" | "find" | "show" | "view", rest @ ..] | ["source", "list", rest @ ..] => options_are(rest, NARROWS),
        ["--info" | "features"] => true,
        // Without a name this only lists what could be updated.
        ["upgrade" | "update"] | ["upgrade" | "update", "--include-unknown"] => true,
        _ => false,
    }
}

fn gh_only_reads(args: &[&str]) -> bool {
    let lists = match args {
        ["auth", "status"] | ["status"] | ["search", ..] => true,
        // Other first words may be programs that were added to it.
        [thing, "list" | "ls" | "view" | "status" | "diff" | "checks", ..] => {
            matches!(*thing, "repo" | "pr" | "issue" | "run" | "release" | "workflow" | "gist" | "label" | "project" | "cache" | "org")
        }
        _ => false,
    };
    let opens_browser = |a: &&str| a.starts_with("--web") || a.starts_with('-') && !a.starts_with("--") && a.contains('w');
    lists && !args.iter().any(opens_browser)
}

fn docker_only_reads(args: &[&str]) -> bool {
    match args {
        ["ps" | "images" | "info" | "logs" | "inspect" | "top" | "port", ..] => true,
        [thing, "ls" | "ps" | "list" | "inspect", ..] => matches!(*thing, "container" | "image" | "network" | "volume" | "context" | "compose"),
        _ => false,
    }
}

/// `args` keep their capitals, because `git branch -d` and `-D` are different.
fn git_only_reads(args: &[&str]) -> bool {
    // These write a file or start another program. Git also takes any clear beginning
    // of a long name, such as `--outp=x`.
    const HARMFUL: &[&str] = &["--ou", "--ext", "--textc", "--op", "--show-si", "--config", "-O", "-o"];
    let is_harmful = |a: &&str| *a == "-c" || HARMFUL.iter().any(|h| a.starts_with(h)) && !a.starts_with("--extended");
    if args.iter().any(is_harmful) {
        return false;
    }
    let mut rest = args;
    // `git -C folder status` looks at another folder.
    while let ["-C", _, more @ ..] | ["--no-pager", more @ ..] = rest {
        rest = more;
    }
    let Some((what, rest)) = rest.split_first() else { return true };
    let only = |list: &[&str]| rest.iter().all(|a| list.contains(a));
    match *what {
        "status" | "log" | "show" | "diff" | "rev-parse" | "ls-files" | "ls-tree" | "describe" | "blame" | "shortlog" | "rev-list" | "grep" | "merge-base"
        | "show-ref" | "check-ignore" | "count-objects" => true,
        "branch" => only(&["-a", "-r", "-v", "-vv", "--all", "--list", "--show-current", "--remotes", "--verbose"]),
        "tag" => only(&["-l", "--list", "-n"]),
        "remote" => only(&["-v", "--verbose"]) || matches!(rest, ["show", _] | ["get-url", _]),
        "stash" => matches!(rest, ["list" | "show", ..]),
        "worktree" => rest == ["list"],
        "reflog" => rest.is_empty() || matches!(rest, ["show", ..]),
        "config" => matches!(rest, ["--get" | "--list" | "-l" | "get" | "list", ..] | ["--global" | "--local", "--get" | "--list" | "-l", ..]),
        "submodule" => rest == ["status"],
        _ => false,
    }
}

/// Says what a program could do that is not known to be harmless. `line` holds its
/// words in small letters.
pub fn harm(name: &str, line: &[&str]) -> Risk {
    let first = line.first().copied().unwrap_or_default();
    let has = |words: &[&str]| line.iter().any(|a| words.contains(a));
    let mentions = |words: &[&str]| line.iter().any(|a| words.iter().any(|w| a.contains(w)));
    match name {
        "del" | "erase" | "rd" | "rmdir" | "rm" | "format" | "diskpart" | "sdelete" | "shred" | "cipher" | "wevtutil" => Delete,
        "vssadmin" | "wbadmin" if has(&["delete"]) => Delete,
        "robocopy" if has(&["/mir", "/purge", "/move", "/mov"]) => Delete,
        "git" if has(&["clean", "rm", "--hard", "-d", "drop", "--delete"]) || line.starts_with(&["checkout", "--"]) || first == "restore" => Delete,
        "git" if has(&["push", "send-email"]) => Send,
        "docker" | "kubectl" if has(&["rm", "rmi", "prune", "delete", "down"]) => Delete,
        "docker" if has(&["push"]) => Send,
        "gh" if has(&["create", "merge", "comment", "close", "edit", "review", "api", "upload"]) => Send,
        "gh" if has(&["delete"]) => Delete,
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "twine" | "gem" if has(&["publish", "upload"]) => Send,
        "scp" | "sftp" | "ftp" | "rsync" | "rclone" => Send,
        "curl" if line.iter().any(|a| ["-d", "-f", "-t", "--data", "--form", "--upload", "--json", "-x"].iter().any(|w| a.starts_with(w))) => Send,
        "winget" | "choco" | "scoop" | "msiexec" | "npx" | "conda" | "dism" | "wusa" | "gem" => Install,
        "npm" | "pnpm" | "yarn" | "bun" | "pip" | "pip3" | "uv" | "cargo" | "go" | "dotnet"
            if has(&["install", "i", "add", "uninstall", "remove", "update", "upgrade", "tool", "ci", "sync"]) =>
        {
            Install
        }
        "python" | "python3" | "py" if mentions(&["pip"]) => Install,
        "rustup" | "nvm" => Install,
        "icacls" | "cacls" | "takeown" | "runas" | "bcdedit" | "manage-bde" | "secedit" | "auditpol" | "cmdkey" | "certutil" | "vaultcmd" | "psexec" => Security,
        "net" | "net1" if matches!(first, "user" | "localgroup" | "accounts" | "group") => Security,
        "netsh" if mentions(&["firewall", "clear"]) => Security,
        "sc" | "net" | "net1" if mentions(&["windefend", "mpssvc", "wscsvc", "wuauserv", "sense"]) => Security,
        "reg" if mentions(&["policies", "defender", r"\run", "winlogon", "enablelua", "firewall"]) => Security,
        "setx" => Command,
        name if name.contains("setup") || name.contains("install") => Install,
        _ => Command,
    }
}

/// Reads the text behind `cmd /c`. Only single, plain commands are understood.
pub fn cmd_only_reads(text: &str) -> bool {
    if text.contains(['&', '|', '<', '>', '^', '%', '!', '(', ')', '\n', '\r', '"', ';', '`']) {
        return false;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let Some((name, args)) = words.split_first() else { return true };
    match name.to_lowercase().as_str() {
        "dir" | "type" | "ver" | "vol" | "echo" | "cd" => true,
        // Alone it lists every variable, and some of them are secrets.
        "set" => false,
        name => {
            // Unlike PowerShell, cmd also starts programs from the current folder, so
            // only the ones that Windows brings are safe to assume.
            const FROM_WINDOWS: &[&str] = &[
                "hostname", "whoami", "systeminfo", "tasklist", "ipconfig", "netstat", "where", "findstr", "find", "tree", "sort", "chcp", "ping", "tracert",
                "nslookup", "driverquery", "getmac", "reg", "sc", "net", "schtasks", "powercfg", "fc", "more",
            ];
            let name = name.trim_end_matches(".exe");
            FROM_WINDOWS.contains(&name) && only_reads(name, args)
        }
    }
}

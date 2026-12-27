//! What is known about PowerShell's own words: which commands only read, what the
//! short names stand for, and what the dangerous ones do.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use glider_core::Risk::{self, Command, Delete, Install, Security, Send};

/// Commands that read or calculate and change nothing on the PC.
static READ_ONLY: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "get-childitem get-item get-content get-itemproperty get-itempropertyvalue get-location get-psdrive get-psprovider get-process get-service \
     get-date get-timezone get-culture get-uiculture get-computerinfo get-hotfix get-eventlog get-winevent get-netadapter get-netadapterstatistics \
     get-netipaddress get-netipconfiguration get-netipinterface get-nettcpconnection get-netudpendpoint get-netroute get-netneighbor \
     get-netconnectionprofile get-dnsclient get-dnsclientserveraddress get-dnsclientcache get-volume get-disk get-physicaldisk get-partition \
     get-storagereliabilitycounter get-pnpdevice get-pnpdeviceproperty get-printer get-printjob get-printerport get-printerdriver get-scheduledtask \
     get-scheduledtaskinfo get-appxpackage get-appxpackagemanifest get-package get-packageprovider get-packagesource get-module get-command get-alias \
     get-help get-member get-variable get-host get-history get-job get-random get-unique get-verb get-formatdata get-typedata get-counter \
     get-filehash get-authenticodesignature get-acl get-localuser get-localgroup get-localgroupmember get-executionpolicy get-mpcomputerstatus \
     get-mppreference get-mpthreat get-mpthreatdetection get-netfirewallprofile get-netfirewallrule get-netfirewallsetting get-netfirewallportfilter \
     get-netfirewallapplicationfilter get-windowsoptionalfeature get-windowscapability get-ciminstance get-cimclass get-wmiobject get-smbshare \
     get-smbmapping get-smbconnection get-vpnconnection get-startapps get-winuserlanguagelist get-winsystemlocale get-winhomelocation get-tpm \
     confirm-securebootuefi get-runspace get-uptime get-event get-eventsubscriber \
     get-odbcdsn get-odbcdriver get-installedmodule \
     where-object foreach-object select-object sort-object group-object measure-object compare-object select-string select-xml format-table \
     format-list format-wide format-custom format-hex out-string out-null out-default out-host convertto-json convertfrom-json convertto-csv \
     convertfrom-csv convertto-html convertto-xml convertfrom-stringdata convert-path resolve-path join-path split-path test-path new-timespan \
     new-guid write-output write-host write-verbose write-warning write-error write-debug write-information write-progress start-sleep \
     measure-command set-location push-location pop-location test-connection resolve-dnsname test-netconnection set-strictmode import-csv \
     clear-host set-clipboard wait-process more help oss"
        .split_whitespace()
        .collect()
});

/// The short names that every Windows PowerShell knows.
static SHORT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    "% foreach-object ? where-object ac add-content cat get-content cd set-location chdir set-location clc clear-content clear clear-host \
     cli clear-item clp clear-itemproperty cls clear-host clv clear-variable compare compare-object copy copy-item cp copy-item cpi copy-item \
     cpp copy-itemproperty curl invoke-webrequest cvpa convert-path del remove-item diff compare-object dir get-childitem echo write-output \
     epal export-alias epcsv export-csv erase remove-item fc format-custom fhx format-hex fl format-list foreach foreach-object ft format-table \
     fw format-wide gal get-alias gc get-content gcb get-clipboard gci get-childitem gcm get-command gdr get-psdrive ghy get-history gi get-item \
     gin get-computerinfo gjb get-job gl get-location gm get-member gmo get-module gp get-itemproperty gps get-process gpv get-itempropertyvalue \
     group group-object gsv get-service gtz get-timezone gu get-unique gv get-variable gwmi get-wmiobject h get-history history get-history \
     icm invoke-command iex invoke-expression ihy invoke-history ii invoke-item ipcsv import-csv ipmo import-module irm invoke-restmethod \
     iwmi invoke-wmimethod iwr invoke-webrequest kill stop-process lp out-printer ls get-childitem man help md new-item measure measure-object \
     mi move-item mkdir new-item mount new-psdrive move move-item mp move-itemproperty mv move-item nal new-alias ndr new-psdrive ni new-item \
     nmo new-module nv new-variable ogv out-gridview oh out-host popd pop-location ps get-process pushd push-location pwd get-location \
     r invoke-history rd remove-item rdr remove-psdrive ren rename-item ri remove-item rjb remove-job rm remove-item rmdir remove-item \
     rmo remove-module rni rename-item rnp rename-itemproperty rp remove-itemproperty rv remove-variable rvpa resolve-path rwmi remove-wmiobject \
     sajb start-job sal set-alias saps start-process sasv start-service sbp set-psbreakpoint sc set-content scb set-clipboard select select-object \
     set set-variable si set-item sl set-location sleep start-sleep sls select-string sort sort-object sp set-itemproperty spjb stop-job \
     spps stop-process spsv stop-service start start-process stz set-timezone sv set-variable swmi set-wmiinstance tee tee-object \
     type get-content wget invoke-webrequest where where-object wjb wait-job write write-output"
        .split_whitespace()
        .collect::<Vec<_>>()
        .as_chunks()
        .0
        .iter()
        .map(|[short, long]| (*short, *long))
        .collect()
});

/// Methods that only calculate, or read from an object in memory.
static METHODS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "split trim trimstart trimend substring startswith endswith contains tolower toupper tolowerinvariant toupperinvariant padleft padright indexof \
     lastindexof indexofany tochararray normalize equals compareto tostring gettype gethashcode insert remove removeat add addrange \
     adddays addhours addminutes addseconds addmilliseconds addmonths addyears addticks subtract tolocaltime touniversaltime toshortdatestring \
     tolongdatestring toshorttimestring tolongtimestring isdaylightsavingtime tofiletime tounixtimeseconds containskey containsvalue getenumerator \
     toarray count reverse sort item get_item getvalue getvaluenames getsubkeynames getvaluekind matches match ismatch getfiles getdirectories \
     enumeratefiles enumeratedirectories getfilesysteminfos getaccesscontrol getstring getbytes where foreach append appendline"
        .split_whitespace()
        .collect()
});

/// Properties of files and processes that people list with `% Name`.
static PROPERTIES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "name fullname basename extension length count id processname path version displayname lastwritetime creationtime lastaccesstime directoryname \
     directory mainwindowtitle value key line definition matches groups status sum average maximum minimum"
        .split_whitespace()
        .collect()
});

/// Properties and methods that give text, so that `.Replace` on them cannot be the
/// one that replaces a file on disk.
static TEXT_MEMBERS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "name fullname basename extension directoryname path title displayname commandline description line value version substring trim trimstart trimend \
     tolower toupper tostring padleft padright replace toshortdatestring tolongdatestring processname mainwindowtitle definition"
        .split_whitespace()
        .collect()
});

/// Types whose names may stand in a command, without `System.` in front.
static TYPES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "math string char int int16 int32 int64 uint16 uint32 uint64 long short byte sbyte single float double decimal bool boolean switch object array \
     void datetime datetimeoffset timespan guid version regex text.regularexpressions.regex text.regularexpressions.regexoptions uri xml hashtable \
     ordered pscustomobject psobject management.automation.pscustomobject convert bigint numerics.biginteger ipaddress net.ipaddress \
     io.path io.file io.directory io.driveinfo io.fileinfo io.directoryinfo io.searchoption environment environment+specialfolder \
     diagnostics.process diagnostics.stopwatch globalization.cultureinfo cultureinfo timezoneinfo stringcomparison dayofweek \
     text.encoding text.stringbuilder console consolecolor enum net.dns security.principal.windowsidentity bitconverter \
     collections.arraylist collections.hashtable windows.forms.screen windows.forms.systeminformation runtime.interopservices.runtimeinformation"
        .split_whitespace()
        .collect()
});

/// `[type]::Method()` calls that change nothing. `*` allows them all.
static STATIC_METHODS: LazyLock<HashMap<&str, HashSet<&str>>> = LazyLock::new(|| {
    [
        ("math", "*"),
        ("string", "*"),
        ("char", "*"),
        ("datetime", "*"),
        ("datetimeoffset", "*"),
        ("timespan", "*"),
        ("guid", "*"),
        ("convert", "*"),
        ("bitconverter", "*"),
        ("version", "*"),
        ("regex", "*"),
        ("text.regularexpressions.regex", "*"),
        ("timezoneinfo", "*"),
        ("numerics.biginteger", "*"),
        ("bigint", "*"),
        ("uri", "escapedatastring unescapedatastring iswellformeduristring new"),
        ("int", "parse"),
        ("int32", "parse"),
        ("int64", "parse"),
        ("long", "parse"),
        ("double", "parse isnan"),
        ("decimal", "parse round"),
        ("bool", "parse"),
        ("array", "indexof reverse sort"),
        (
            "io.path",
            "combine getfilename getfilenamewithoutextension getextension getdirectoryname getfullpath getpathroot gettemppath changeextension \
             ispathrooted hasextension getinvalidfilenamechars getinvalidpathchars",
        ),
        (
            "io.file",
            "exists readalltext readalllines readlines getlastwritetime getlastwritetimeutc getcreationtime getcreationtimeutc getlastaccesstime \
             getattributes",
        ),
        (
            "io.directory",
            "exists getfiles getdirectories getfilesystementries enumeratefiles enumeratedirectories enumeratefilesystementries getcurrentdirectory \
             getlastwritetime getcreationtime getparent getlogicaldrives",
        ),
        ("io.driveinfo", "getdrives new"),
        ("io.fileinfo", "new"),
        ("io.directoryinfo", "new"),
        ("environment", "getfolderpath getcommandlineargs getlogicaldrives"),
        ("diagnostics.process", "getprocesses getprocessesbyname getprocessbyid getcurrentprocess"),
        ("diagnostics.stopwatch", "startnew gettimestamp new"),
        ("globalization.cultureinfo", "getcultureinfo getcultures"),
        ("cultureinfo", "getcultureinfo getcultures"),
        ("text.encoding", "getencoding getencodings"),
        ("text.stringbuilder", "new"),
        ("collections.arraylist", "new"),
        ("collections.hashtable", "new"),
        ("console", "write writeline"),
        ("enum", "getvalues getnames parse isdefined"),
        ("net.dns", "gethostname"),
        ("security.principal.windowsidentity", "getcurrent"),
    ]
    .into_iter()
    .map(|(name, methods)| (name, methods.split_whitespace().collect()))
    .collect()
});

/// Environment variables that say where things are and nothing private.
const ENVIRONMENT: &[&str] = &[
    "userprofile", "username", "computername", "appdata", "localappdata", "temp", "tmp", "path", "pathext", "programfiles", "programfiles(x86)",
    "programw6432", "programdata", "commonprogramfiles", "commonprogramfiles(x86)", "systemroot", "windir", "systemdrive", "homedrive", "homepath",
    "public", "os", "number_of_processors", "processor_architecture", "processor_identifier", "onedrive", "onedriveconsumer", "onedrivecommercial",
    "psmodulepath", "comspec", "userdomain", "sessionname", "logonserver", "allusersprofile", "java_home", "lang", "home",
];

/// Variables that steer PowerShell itself. Setting one could change what later
/// commands do.
const STEERING: &[&str] = &[
    "psdefaultparametervalues", "psmoduleautoloadingpreference", "executioncontext", "psmodulepath", "ofs", "home", "pshome", "profile", "pwd", "host",
    "error", "input", "args", "this", "psscriptroot", "pscommandpath", "myinvocation", "psboundparameters", "psculture", "pid", "true", "false",
    "null", "shellid", "stacktrace", "transcript", "psemailserver", "pssessionoption", "pssessionapplicationname", "pssessionconfigurationname",
];

pub fn full_name(name: &str) -> &str {
    SHORT.get(name).copied().unwrap_or(name)
}

pub fn only_reads(command: &str) -> bool {
    READ_ONLY.contains(command)
}

pub fn harmless_method(name: &str) -> bool {
    METHODS.contains(name)
}

pub fn harmless_member(name: &str) -> bool {
    PROPERTIES.contains(name) || METHODS.contains(name)
}

pub fn gives_text(member: &str) -> bool {
    TEXT_MEMBERS.contains(member)
}

/// A type name without its extras: `[System.Collections.Generic.List[string]]` gives
/// `collections.generic.list`.
pub fn type_name(raw: &str) -> String {
    let small: String = raw.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let name = small.split(['[', '`']).next().unwrap_or_default();
    name.strip_prefix("system.").unwrap_or(name).to_string()
}

pub fn harmless_type(name: &str) -> bool {
    TYPES.contains(name) || name.starts_with("collections.generic.")
}

pub fn harmless_static(of: &str, method: &str) -> bool {
    if of.starts_with("collections.generic.") {
        return method == "new";
    }
    STATIC_METHODS.get(of).is_some_and(|m| m.contains("*") || m.contains(method))
}

#[cfg(test)]
pub fn harmless_static_anywhere(method: &str) -> bool {
    STATIC_METHODS.values().any(|m| m.contains("*") || m.contains(method))
}

pub fn harmless_environment(name: &str) -> bool {
    ENVIRONMENT.contains(&name)
}

pub fn may_be_set(variable: &str) -> bool {
    let quiet = matches!(variable, "erroractionpreference" | "progresspreference" | "warningpreference" | "informationpreference" | "verbosepreference");
    quiet || !variable.ends_with("preference") && !STEERING.contains(&variable)
}

/// Says what kind of harm a command could do that is not known to be harmless.
/// The first match counts.
pub fn harm(command: &str) -> Risk {
    const GUARDS: &[&str] = &[
        "mppreference", "firewall", "localuser", "localgroup", "bitlocker", "credential", "certificate", "executionpolicy", "acl", "securestring",
        "unblock-file", "adaccount", "aduser", "computerrestore", "vpnconnection", "tpm", "secureboot", "secret",
    ];
    const PROGRAMS: &[&str] = &[
        "install-", "uninstall-", "appx", "update-module", "windowsoptionalfeature", "windowscapability", "windowspackage", "register-psrepository",
    ];
    // These verbs often clean up after themselves without touching any file.
    const IN_MEMORY: &[&str] =
        &["remove-variable", "clear-variable", "remove-module", "remove-pssession", "remove-job", "remove-event", "remove-psdrive", "remove-psbreakpoint"];
    let has = |list: &[&str]| list.iter().any(|part| command.contains(part));
    if has(PROGRAMS) {
        Install
    } else if has(GUARDS) {
        Security
    } else if IN_MEMORY.contains(&command) {
        Command
    } else if command.starts_with("remove-") || command.starts_with("clear-") || command == "format-volume" || command == "initialize-disk" {
        Delete
    } else if command.starts_with("send-") || command.starts_with("publish-") {
        Send
    } else {
        Command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_lead_to_real_commands() {
        assert_eq!(full_name("ls"), "get-childitem");
        assert_eq!(full_name("sc"), "set-content");
        assert_eq!(full_name("%"), "foreach-object");
        assert_eq!(full_name("get-item"), "get-item");
        // Every pair was split where it should be: the long form always has a dash.
        assert!(SHORT.iter().all(|(short, long)| !short.contains('-') && (long.contains('-') || *long == "help")), "{:?}", *SHORT);
    }

    #[test]
    fn nothing_that_changes_things_is_on_the_list() {
        for verb in ["set-", "new-", "remove-", "stop-", "start-", "restart-", "invoke-", "add-", "copy-", "move-", "rename-", "export-", "install-", "enable-"] {
            let wrong: Vec<_> = READ_ONLY.iter().filter(|c| c.starts_with(verb)).collect();
            let fine = ["set-location", "set-strictmode", "set-clipboard", "new-timespan", "new-guid", "start-sleep"];
            assert!(wrong.iter().all(|c| fine.contains(c)), "{wrong:?}");
        }
    }
}

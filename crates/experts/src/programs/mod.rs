//! The hard programs Glider knows. It can drive all of them by script but one: Autodesk Fusion
//! has its own server for that, and the table only says how to reach it.

pub mod find;
mod table;

pub use find::{Found, find, locate};
pub use table::PROGRAMS;

/// One program: where it is, how to talk to it, and what a model must know first.
pub struct Program {
    /// Short name that a model uses.
    pub id: &'static str,
    pub name: &'static str,
    /// How the program calls itself in the list of installed programs of Windows.
    pub listed_as: &'static [&'static str],
    /// Where it usually is. `%NAME%` is a folder of Windows, `*` is any part of a name,
    /// and `@` stands for the folder that Windows has noted down for it.
    pub places: &'static [&'static str],
    /// Runs a script on its own, without anybody watching.
    pub alone: Option<Way>,
    /// Talks to the program that is already open.
    pub open: Option<Way>,
    /// Files it can make that the judge or other programs understand.
    pub makes: &'static str,
    /// What a model gets wrong without being told.
    pub tips: &'static str,
}

/// How a script gets into a program.
pub struct Way {
    pub script: Script,
    /// Another program than the main one that takes the script. Same rules as `places`.
    pub through: &'static [&'static str],
    /// Groups of arguments. A group is left out if it needs a `{file}` that was not
    /// given, and repeated for every `{out}`.
    pub arguments: &'static [&'static [&'static str]],
    /// Extra names for its surroundings. `{home}` is a folder that only Glider uses, so
    /// that the settings and add-ons of the user are neither read nor changed.
    pub surroundings: &'static [(&'static str, &'static str)],
    /// What the user will notice.
    pub shows: &'static str,
    /// `file` must be given, and what it is.
    pub needs: Option<&'static str>,
    /// The process that has to be running already. Without this check some programs would
    /// start hidden and wait forever for somebody to close them.
    pub waits_for: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// A file with this ending, and what a model has to write into it.
    File { ending: &'static str, language: &'static str },
    /// Python that is started by a few lines of ours, because the program itself does
    /// not report a failed script.
    WatchedPython,
    /// No file: the script is the rest of the command line.
    Arguments(&'static str),
    /// PowerShell that has the program as `$app`.
    Com(Com),
    /// A script in the language of the program, handed over through COM.
    ComFile { com: Com, ending: &'static str, language: &'static str },
    /// A file that must lie inside the project (`{file}`) while it runs.
    InProject { place: &'static str, language: &'static str },
}

/// The door Windows programs open for others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Com {
    pub name: &'static str,
    /// The process it runs as, so that Stop can also end a program that Windows started for us.
    pub process: &'static str,
    /// Which process it is, in its own words: `process` or `window` and the number. Only needed
    /// for a copy of our own. Without it nobody could tell that copy from one of the user.
    pub says: &'static str,
    /// Runs right after the start, before the script.
    pub first: &'static str,
    pub quit: &'static str,
    /// Runs instead of `quit` if the user has started to work in our copy. Puts back what `first`
    /// has changed.
    pub leave: &'static str,
}

impl Script {
    pub fn language(&self) -> &'static str {
        match self {
            Script::File { language, .. } | Script::ComFile { language, .. } | Script::InProject { language, .. } | Script::Arguments(language) => language,
            Script::WatchedPython => "Python",
            Script::Com(_) => "PowerShell 5.1 with the program as $app",
        }
    }
}

impl Program {
    /// Whether a script can be run in it at all. Fusion only listens to its own server.
    pub fn takes_scripts(&self) -> bool {
        self.alone.is_some() || self.open.is_some()
    }
}

/// Finds a program by what a model calls it: "freecad", "KiCad 10", "after effects".
pub fn named(name: &str) -> Option<&'static Program> {
    let plain = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    let asked = plain(name);
    PROGRAMS
        .iter()
        .find(|p| plain(p.id) == asked || plain(p.name) == asked)
        .or_else(|| PROGRAMS.iter().find(|p| asked.len() > 3 && (asked.contains(&plain(p.id)) || plain(p.name).contains(&asked))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_names_find_the_program() {
        for (name, id) in [("Blender 4.2", "blender"), ("after effects", "aftereffects"), ("DaVinci", "resolve"), ("Autodesk Fusion", "fusion"), ("ffmpeg", "ffmpeg"), ("Unreal Engine", "unreal")] {
            assert_eq!(named(name).map(|p| p.id), Some(id), "{name}");
        }
        assert!(named("notepad").is_none() && named("").is_none());
    }

    #[test]
    fn the_table_is_complete_and_consistent() {
        for id in [
            "freecad", "openscad", "blender", "kicad", "autocad", "solidworks", "fusion", "rhino", "inkscape", "gimp", "photoshop", "illustrator", "excel",
            "libreoffice", "ffmpeg", "resolve", "aftereffects", "unity", "unreal",
        ] {
            assert!(PROGRAMS.iter().any(|p| p.id == id), "{id}");
        }
        // Whoever says how many programs Glider can drive has to say this number.
        let silent: Vec<_> = PROGRAMS.iter().filter(|p| !p.takes_scripts()).map(|p| p.id).collect();
        assert_eq!((PROGRAMS.len() - silent.len(), silent), (19, vec!["fusion"]));
        for p in PROGRAMS {
            // A copy of our own has to be able to say which process it is.
            if let Some(Way { script: Script::Com(com), .. }) = &p.alone {
                assert!(com.says.starts_with("window $(") || com.says.starts_with("process $("), "{}", p.id);
                assert!(!com.first.contains("DisplayAlerts") || com.leave.contains("DisplayAlerts"), "{}", p.id);
            }
            assert!(!p.places.is_empty() && !p.tips.is_empty() && !p.makes.is_empty(), "{}", p.id);
            // Read by a model on every use, so they have to stay short.
            assert!(p.tips.len() < 900, "{} {}", p.id, p.tips.len());
            for way in [&p.alone, &p.open].into_iter().flatten() {
                let takes = |what: &str| way.arguments.iter().flat_map(|g| g.iter()).any(|a| a.contains(what));
                let is_com = matches!(way.script, Script::Com(_) | Script::ComFile { .. });
                assert!(is_com || takes("{script}") || takes("{words}") || matches!(way.script, Script::InProject { .. }), "{}", p.id);
                assert!(way.needs.is_none() || takes("{file}"), "{}", p.id);
            }
        }
    }
}

//! Reads a script before it runs and says in plain words what it seems to do, for the
//! moment when the user has to agree. It helps a person to decide. It is no proof: a
//! script can hide what it does. Only one that keeps to a short list of building words is not asked about.

/// Words in a script, and what they mean for the user.
const SIGNS: &[(&str, &[&str])] = &[
    ("deletes files", &["os.remove", "os.unlink", "os.rmdir", ".unlink(", "rmtree", "remove-item", "file.delete", "assetdatabase.deleteasset", "vl-file-delete"]),
    ("moves or renames files", &["os.rename", "os.replace", "shutil.move", "move-item", "rename-item"]),
    ("starts other programs", &["subprocess", "os.system", "os.popen", "os.startfile", "start-process", "invoke-expression", "system.callsystem", "startapp", "process.start", "(shell", "_.shell"]),
    ("uses the internet", &["urllib", "requests.", "http.client", "socket", "invoke-webrequest", "invoke-restmethod", "system.net", "new socket", "http://", "https://", "rtmp://"]),
    ("installs something", &["pip install", "ensurepip", "extensions.package_install", "addon_install", "install-module"]),
    ("changes the settings of Windows", &["winreg", "set-itemproperty", "hklm:", "hkcu:", "setx "]),
    ("replaces files that exist", &["-y ", "overwrite=true"]),
    ("reaches into folders above its own", &["../", "..\\"]),
];

/// What the script seems to do beyond making something new.
pub fn signs(script: &str) -> Vec<&'static str> {
    let text = format!("{} ", script.to_lowercase());
    // "remove-item" also ends with "move-item", so a word has to begin where it is found.
    let begins = |at: usize, word: &str| !word.starts_with(char::is_alphabetic) || !text[..at].ends_with(char::is_alphanumeric);
    let has = |word: &&str| text.match_indices(*word).any(|(at, _)| begins(at, word));
    SIGNS.iter().filter(|(_, words)| words.iter().any(|w| has(w))).map(|(meaning, _)| *meaning).collect()
}

/// All that a script needs to build something and to take a picture of it.
const BUILDS: &[&str] = &["bpy", "bmesh", "math", "cmath", "mathutils", "random", "itertools", "functools", "collections", "numpy", "pcbnew", "FreeCAD", "Part", "Mesh", "MeshPart", "matplotlib", "scipy", "fractions", "statistics", "dataclasses", "typing", "openpyxl", "docx", "pptx"];
/// Python's and Blender's ways out: to files, other programs, the internet, settings, and to code that is put together
/// while it runs. Many are harmless in most scripts. Then there is a question more, and nothing worse.
const WAYS_OUT: &[&str] = &[
    "os", "sys", "io", "subprocess", "shutil", "pathlib", "ctypes", "socket", "importlib", "builtins", "open", "exec", "eval", "compile", "getattr", "setattr",
    "delattr", "globals", "locals", "vars", "dir", "input", "breakpoint", "chr", "ord", "bytes", "bytearray", "decode", "fromhex", "translate", "repr", "ascii",
    "app", "utils", "path", "preferences", "extensions", "texts", "text", "script", "console", "drivers", "driver", "driver_add", "expression", "handlers",
    "timers", "libraries", "url_open", "path_open", "path_open_generic", "tempdir", "file", "fromfile", "tofile", "memmap", "f2py", "distutils", "testing",
    "save_userpref", "save_homefile", "external_operation", "open_mainfile", "recover_last_session", "autoexec", "use_scripts", "abspath", "expanduser",
];

/// True if the script only builds something in the folder it runs in: known words of the program, plain file names, and
/// nothing of `WAYS_OUT`. Anything unclear counts as a no.
pub fn only_builds(script: &str) -> bool {
    // A line that goes on in the next one could tear a word apart. Other letters in the code may look like the ones here.
    let Some((code, texts)) = apart(script) else { return false };
    if !code.is_ascii() || code.contains('\\') {
        return false;
    }
    let knows = code.lines().all(|line| {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("import ").or(line.strip_prefix("from ")) else { return is_calm(line) && words(line).all(|w| w != "import") };
        // "import a, b as c" and "from a import b": all modules that are named have to be known.
        let named: Vec<&str> = if line.starts_with("import ") { rest.split(',').collect() } else { rest.split(" import ").take(1).collect() };
        let fits = |m: &&str| m.trim().split([' ', '.']).next().is_some_and(|m| BUILDS.contains(&m));
        !line.contains(';') && named.iter().all(fits) && is_calm(rest)
    });
    knows && texts.iter().all(Text::is_plain)
}

fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty())
}

/// "_" alone is a name for what nobody needs. Two of them lead into the inside of Python.
fn is_calm(code: &str) -> bool {
    words(code).all(|w| !WAYS_OUT.contains(&w) && (w == "_" || !w.starts_with('_')))
}

/// Something between quotes.
struct Text {
    raw: bool,
    /// It has code between { and }.
    filled: bool,
    text: String,
}

impl Text {
    /// It is a label or a plain file name, not a place outside of the folder, and no part of one.
    fn is_plain(&self) -> bool {
        let t = &self.text;
        let next = |at: usize| t[at + 1..].chars().next();
        // "Slit: 5 mm" is a label and "{n:02d}" a number. "C:" and "C:/a" are places, and "{58:c}" would write a colon.
        let number = |at: usize| t[..at].contains('{') && t[at + 1..].split_once('}').is_some_and(|(how, _)| how.chars().all(|c| c.is_ascii_digit() || ".,+dfge%".contains(c)));
        let colons = t.match_indices(':').all(|(at, _)| next(at) == Some(' ') || self.filled && number(at) || t[at..].starts_with(":}") || t[at..].starts_with(":.") && number(at));
        // "50 %" is a label, "%c" writes any letter.
        let percents = t.match_indices('%').all(|(at, _)| next(at).is_none_or(|c| c == ' ' || c == ')' || c == '}'));
        // A new line, or mathematics like r"$\lambda$".
        let slashes = match self.raw {
            true => t.starts_with(|c| c != '\\') && !t.contains("\\\\") && !t.contains("}\\") && t.contains('$') || !t.contains('\\'),
            false => !t.replace("\\n", "").contains('\\'),
        };
        let place = t.starts_with('/') || ["..", "//", "}/", "~", "__", "%("].iter().any(|odd| t.contains(odd));
        // "=SUM(B2:B4)" in a table. Only what counts and adds up, nothing that fetches or starts something.
        let formula = t.strip_prefix('=').is_some_and(|f| {
            const COUNTS: &[&str] = &["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA", "IF", "ROUND", "SUMIF", "COUNTIF", "PRODUCT", "ABS"];
            let is_cell = |w: &str| w.chars().all(|c| c.is_ascii_digit()) || w.len() < 7 && w.trim_start_matches(|c: char| c.is_ascii_uppercase()).chars().all(|c| c.is_ascii_digit());
            !self.filled && f.chars().all(|c| c.is_ascii_alphanumeric() || "+-*/(),.:$ <>=".contains(c)) && words(&f.replace('$', "")).all(|w| COUNTS.contains(&w) || is_cell(w) && w.ends_with(|c: char| c.is_ascii_digit()))
        });
        if formula || t.starts_with('=') && t.len() > 1 {
            return formula;
        }
        colons && percents && slashes && !place && (!self.filled || is_calm(t))
    }
}

/// The code without its texts and comments, and the texts. None if a quote has no end.
fn apart(script: &str) -> Option<(String, Vec<Text>)> {
    let (mut code, mut texts, mut rest) = (String::new(), Vec::new(), script);
    while let Some(at) = rest.find(['"', '\'', '#']) {
        code.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('#') {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
            continue;
        }
        let one = &rest[..1];
        let three = one.repeat(3);
        let mark = if rest.starts_with(&three) { three.as_str() } else { one };
        let inside = &rest[mark.len()..];
        let end = inside.find(mark)?;
        let text = &inside[..end];
        // An escaped quote would end somewhere else than it seems here.
        if text.ends_with('\\') || mark.len() == 1 && text.contains('\n') {
            return None;
        }
        // The letters right before a quote say what kind of text it is. "in" and "or" are words of the code.
        let kind = code[code.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |at| at + 1)..].to_lowercase();
        let is_kind = ["r", "f", "b", "u", "rf", "fr", "rb", "br"].contains(&kind.as_str());
        texts.push(Text { raw: is_kind && kind.contains('r'), filled: is_kind && kind.contains('f'), text: text.into() });
        code.push_str(" 0 ");
        rest = &inside[end + mark.len()..];
    }
    code.push_str(rest);
    Some((code, texts))
}

/// Full paths that the script mentions, outside of `folder`.
pub fn paths(script: &str, folder: &str) -> Vec<String> {
    let bytes = script.as_bytes();
    let own = format!("{}/", folder.replace('\\', "/").to_lowercase().trim_end_matches('/'));
    // "C:/runs/77" only begins like "C:/runs/7", and "C:/runs/7/../../x" leaves it again.
    let is_inside = |path: &str| {
        let path = format!("{}/", path.replace('\\', "/").to_lowercase());
        path.starts_with(&own) && !path.contains("/../")
    };
    let mut out: Vec<String> = Vec::new();
    for (i, _) in script.match_indices(':') {
        let is_drive = i > 0 && bytes[i - 1].is_ascii_alphabetic() && (i == 1 || !bytes[i - 2].is_ascii_alphanumeric()) && matches!(bytes.get(i + 1), Some(b'/' | b'\\'));
        if !is_drive {
            continue;
        }
        let rest = &script[i - 1..];
        // A quote before the path tells where it ends. Else the next blank does.
        let quote = (i > 1).then(|| bytes[i - 2]).filter(|b| matches!(b, b'"' | b'\'')).map(char::from);
        let end = rest.find(|c: char| if let Some(q) = quote { c == q || c == '\n' } else { c.is_whitespace() || "\"'();,".contains(c) }).unwrap_or(rest.len());
        let path = rest[..end].replace("\\\\", "\\");
        let is_new = !out.contains(&path) && !is_inside(&path);
        if is_new && path.len() > 3 {
            out.push(path);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_scripts_are_described() {
        let script = "import shutil, urllib.request\nshutil.rmtree('C:/Users/a b/x')\nurllib.request.urlopen('https://x.org')";
        assert_eq!(signs(script), ["deletes files", "uses the internet"]);
        assert_eq!(paths(script, "C:/runs"), ["C:/Users/a b/x"]);
        assert_eq!(signs("-i in.mov -y out.mp4"), ["replaces files that exist"]);
        assert!(signs("cube([1,2,3]);").is_empty());
    }

    #[test]
    fn a_script_that_only_builds_is_known() {
        assert!(only_builds(include_str!("../../tests/scripts/plate.py")), "the motor plate");
        for fine in [
            "import bpy, math\nfrom mathutils import Vector  # for places\nbpy.context.scene.render.filepath = 'flange.png'",
            "import bpy\nfor _ in range(3):\n    print(f\"hole {3.14159:.2f} mm\\n\")\nbpy.ops.wm.save_as_mainfile(filepath=\"part.blend\")",
            "import pcbnew\npcbnew.SaveBoard('board.kicad_pcb', b)",
            "import numpy as np, matplotlib.pyplot as plt\nax.set_title('Double slit: open path, 50 % µm')\nax.set_xlabel(r'$\\lambda$ in nm')\nplt.savefig('a.png')",
            "print(f'{x:.3f} mm at {y}')\nif a in 'xyz' or 'b': pass",
            "from openpyxl import Workbook\nfrom openpyxl.styles import Font\nws.append(['Total', '=SUM(B2:B4)'])\nws['B6'] = '=IF(B5>100,B5*2,$B$1)'\nwb.save('Budget.xlsx')",
        ] {
            let texts = apart(fine).map(|(_, t)| t.into_iter().filter(|t| !t.is_plain()).map(|t| t.text).collect::<Vec<_>>());
            assert!(only_builds(fine), "{fine}\n{texts:?}");
        }
        for asks in [
            "import os", "import bpy, os", "from os import remove", "import bpy; import os", "x = 1; import os", "from bpy import app", "import numpy as np\nnp.os.remove('a')",
            "open('a.txt', 'w')", "eval('1')", "().__class__", "bpy.app.tempdir", "bpy.ops.wm.save_as_mainfile(filepath='C:/Users/me/a.blend')", "f('../a')", "f('/a')",
            "f('\\x43')", "f('C' + ':' + 'a')", "f('%c' % 58)", "f(f'{58:c}')", "f(f'{a}/b')", "f(f\"{open('x')}\")", "f('C:')", "f('%5c' % 58)", "f(r'\\\\pc\\a$')", "'{0.__class__}'.format(a)", "f(rf'{a}\\b$')", "f(f'{a:{b}}')", "f('~/a')", "f('https://x.org')", "bpy.ops.script.python_file_run(filepath='a.py')",
            "ws['A1'] = '=WEBSERVICE(A2)'", "ws['A1'] = '=cmd|x!A1'", "ws['A1'] = '=HYPERLINK(A1)'", "wb.save('C:/a.xlsx')",
            "imp\\\nort os", "f('a", "bpy.ops.wm.url_open(url='x')", "\u{ff4f}s.remove('a')", "from . import x", "getattr(bpy, 'x')",
        ] {
            assert!(!only_builds(asks), "{asks}");
        }
    }

    #[test]
    fn no_place_hides_behind_the_own_folder() {
        let script = r#"open("C:/runs/77/a"); open("C:/runs/7/../../b"); open("C:/runs/7/c"); open("C:/runs/7")"#;
        assert_eq!(paths(script, r"C:\runs\7"), ["C:/runs/77/a", "C:/runs/7/../../b"]);
        assert_eq!(signs(r"open('..\..\b')"), ["reaches into folders above its own"]);
    }

    #[test]
    fn paths_are_found_in_every_writing() {
        let script = r#"open(r'D:\a\b.txt'); load("C:\\x\\y.png") -i E:/v.mp4 'c:/runs/7/own.stl' ₹:/ "#;
        assert_eq!(paths(script, r"C:\runs\7"), [r"D:\a\b.txt", r"C:\x\y.png", "E:/v.mp4"]);
    }
}

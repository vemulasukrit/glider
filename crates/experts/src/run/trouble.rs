//! Turns the output of a failed script into words that a model can act on: which line,
//! which error, and what usually helps.

/// Words that only failed runs print, and what usually helps.
const HINTS: &[(&str, &str)] = &[
    ("context is incorrect", "Blender needs an active, selected object for this: bpy.context.view_layer.objects.active = obj, obj.select_set(True). Better use bmesh or bpy.data directly."),
    ("already exists. exiting", "Add -y if the file may be replaced, or choose another name."),
    ("height not divisible by 2", "Add -vf \"scale=trunc(iw/2)*2:trunc(ih/2)*2\"."),
    ("permission denied", "The file may be open in another program, or the folder is protected. Choose another name or folder."),
    ("no such file or directory", "Check the path. Plain names are looked up in the folder of this run, so give the full path of files from elsewhere."),
    ("no module named", "Only the program's own Python is used, without the packages of the user. Do it with the standard library or with the program's functions."),
    ("codecannot", "Write files with encoding='utf-8'."),
    ("current top level object is empty", "The script draws nothing at the top level."),
    ("another unity instance is running", "The project is open in the Unity editor. The user has to close it first."),
];

/// Says why a run failed. `script` is the file that the model wrote.
pub fn explain(lines: &[&str], script: &str, source: &str, code: u32) -> String {
    let mut out = python(lines, script, source).unwrap_or_else(|| complaints(lines));
    // Numbers above this are crashes, not answers of the program.
    if code >= 0xC000_0000 {
        out.insert(0, format!("The program crashed (0x{code:08X})."));
    }
    let all = lines.join("\n").to_lowercase();
    out.extend(HINTS.iter().filter(|(word, _)| all.contains(word)).take(2).map(|(_, hint)| format!("Hint: {hint}")));
    out.join("\n")
}

pub fn has_traceback(lines: &[&str]) -> bool {
    lines.iter().any(|l| l.contains("Traceback (most recent call last)"))
}

/// The last Python error, with the line of the script where it began.
fn python(lines: &[&str], script: &str, source: &str) -> Option<Vec<String>> {
    let start = lines.iter().rposition(|l| l.contains("Traceback (most recent call last)"));
    let is_syntax = |l: &&str| l.trim_start().starts_with("SyntaxError:") || l.trim_start().starts_with("IndentationError:") || l.trim_start().starts_with("TabError:");
    let start = start.or_else(|| lines.iter().position(|l| is_syntax(l)).map(|at| at.saturating_sub(6)))?;
    let block = &lines[start..];
    // The first line without a space in front that is not the heading ends the block.
    let error = block.iter().skip(1).find(|l| !l.starts_with(' ') && l.split([':', ' ']).next().is_some_and(is_error_name))?;
    let place = |l: &&str| {
        let rest = l.trim_start().strip_prefix("File \"")?;
        let (file, rest) = rest.split_once('"')?;
        let line: usize = rest.trim_start_matches(", line ").split([',', ' ']).next()?.parse().ok()?;
        Some((file.replace('\\', "/"), line))
    };
    let places: Vec<(String, usize)> = block.iter().filter_map(place).collect();
    let script = script.replace('\\', "/").to_lowercase();
    let ours = places.iter().rev().find(|(file, _)| file.to_lowercase() == script).map(|(_, line)| *line);
    let Some(line) = ours else { return Some(vec![(*error).to_string()]) };
    let text = source.lines().nth(line.saturating_sub(1)).unwrap_or_default().trim();
    let mut out = vec![format!("{error}\nLine {line} of the script: {text}")];
    if let Some((file, line)) = places.last().filter(|(file, _)| file.to_lowercase() != script) {
        out.push(format!("It happened inside {}, line {line}.", file.rsplit('/').next().unwrap_or(file)));
    }
    Some(out)
}

fn is_error_name(word: &str) -> bool {
    let last = word.rsplit('.').next().unwrap_or(word);
    last.ends_with("Error") || last.ends_with("Exception") || ["KeyboardInterrupt", "StopIteration", "SystemExit"].contains(&last)
}

/// Lines that sound like trouble, or else the last ones.
fn complaints(lines: &[&str]) -> Vec<String> {
    const WORDS: &[&str] = &["error", "exception", "fail", "cannot", "can't", "could not", "invalid", "unknown", "not found", "no such", "warning", "denied", "unable", " of the script: "];
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let low = line.to_lowercase();
        if WORDS.iter().any(|w| low.contains(w)) && !out.iter().any(|o| o == line) {
            out.push((*line).to_string());
        }
    }
    if out.is_empty() {
        out = lines.iter().map(|l| (*l).to_string()).collect();
    }
    // The first complaint is the cause more often, and the last one the summary.
    if out.len() > 14 {
        out.drain(8..out.len() - 6);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_python_error_names_the_line_of_the_script() {
        let printed = r#"some output
Traceback (most recent call last):
  File "C:\g\blender-3\script.py", line 2, in <module>
    bpy.ops.object.join()
  File "C:\Program Files\Blender\scripts\modules\bpy\ops.py", line 109, in __call__
    ret = _op_call(self.idname_py(), kw)
RuntimeError: Operator bpy.ops.object.join.poll() failed, context is incorrect
Blender 4.2.16"#;
        let lines: Vec<&str> = printed.lines().collect();
        let said = explain(&lines, r"C:\g\blender-3\script.py", "import bpy\nbpy.ops.object.join()", 1);
        assert!(said.starts_with("RuntimeError: Operator bpy.ops.object.join.poll() failed, context is incorrect\nLine 2 of the script: bpy.ops.object.join()\nIt happened inside ops.py, line 109."), "{said}");
        assert!(said.contains("Hint: Blender needs an active"));
    }

    #[test]
    fn a_script_that_cannot_be_read_is_explained() {
        let lines = ["  File \"C:/g/s.py\", line 1", "    if x", "        ^", "SyntaxError: expected ':'"];
        assert_eq!(explain(&lines, "C:/g/s.py", "if x", 1), "SyntaxError: expected ':'\nLine 1 of the script: if x");
    }

    #[test]
    fn other_programs_are_quoted() {
        let lines = ["Compiling design", "WARNING: Ignoring unknown variable 'r' in file s.scad, line 3", "Rendering", "WARNING: Ignoring unknown variable 'r' in file s.scad, line 3"];
        assert_eq!(explain(&lines, "s.scad", "", 1), lines[1]);
        assert_eq!(explain(&["abc", "def"], "", "", 3), "abc\ndef");
        assert!(explain(&[], "", "", 0xC000_0005).contains("crashed"));
        assert!(explain(&["File 'a.mp4' already exists. Exiting."], "", "", 1).contains("Add -y"));
    }
}

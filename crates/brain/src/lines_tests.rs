use super::*;

/// One of every form, the way it is written back.
const FORMS: [&str; 77] = [
    "press 14", "press \"Save\"", "press button \"Save\"", "press \"Save\"#2 right", "press @734,144 double", "press @734,144 \"Send\"", "press @734,144 \"Send\" right with ctrl", "press 3 middle", "press 3 triple with ctrl+shift",
    "press link \"Next\"#1", "press it", "point 14", "set 14 \"a \\\"b\\\"\\nc\"", "set edit \"To\" \"Priya\"", "type \"hello\"", "key ctrl+s", "key tab x3",
    "choose 14 \"3 mm\"", "toggle 4", "toggle 4 on", "toggle checkbox \"Dark mode\" off", "drag 4 5", "drag @1,2 @3,4 @5,6 with shift", "scroll down 5",
    "scroll 14 up 3", "scroll right 2", "scroll left 2", "open \"notepad\"", "window \"Notepad\" front", "window \"Notepad\" min", "window \"Notepad\" max",
    "window \"Notepad\" restore", "window \"Notepad\" close", "window \"Notepad\" left", "window \"Notepad\" right", "use files {\"do\":\"list\",\"paths\":[\"Desktop\"]}",
    "help files", "expect 14 = \"3 mm\"", "expect 14 on", "expect 14 off", "expect 14 open", "expect 14 closed", "expect 14 enabled", "expect \"Busy\" gone",
    "expect 14 there", "until window \"Save as\"", "until text \"Saved\"", "until changed 14", "until changed @1,2,3,4", "until still do scroll down 5",
    "when color #2a6cff in @1,2,3,4 do press 14", "when after 5s do look", "when at 18:30 do wake \"time\"", "always when clap do key pagedown", "when snap do !press \"Send\"",
    "until user 14", "each \"Remove\" do press it", "look", "look 14", "look @1,2,3,4", "find \"words\"", "arrow 14 \"here\"", "circle 14", "underline 14", "spotlight 14",
    "step 2 14 \"Then this\"", "bubble \"Hi\" 14", "clear", "style bubble \"#202020\" ink \"white\" size 1.5", "say \"Hello.\"", "ask \"Which?\" \"a\" \"b\"",
    "remember \"metric units\"", "heard \"open the Gmail tab\"", "hard \"too small\"", "skip", "done \"Mail is ready\"", "!press button \"Send\"",
];

#[test]
fn every_form_reads_and_writes_the_same() {
    for form in FORMS {
        let line = read_line(form).unwrap_or_else(|e| panic!("{form}: {e:?}"));
        assert_eq!(line.to_string(), form);
        assert_eq!(read_line(&line.to_string()).as_ref(), Ok(&line));
    }
}

#[test]
fn small_differences_in_writing_are_fine() {
    for (loose, strict) in [
        ("click \"Save\"", "press \"Save\""),
        ("press [14]", "press 14"),
        ("done Mail is ready", "done \"Mail is ready\""),
        ("open notepad", "open \"notepad\""),
        ("every 5m do look", "always when after 300s do look"),
        ("press “Save”", "press \"Save\""),
        ("open \"C:\\Users\\me\"", "open \"C:\\\\Users\\\\me\""),
        ("until after 2h", "until after 7200s"),
        ("when at 6:30pm do wake \"x\"", "when at 18:30 do wake \"x\""),
        ("toggle \"Dark mode\"  on", "toggle \"Dark mode\" on"),
    ] {
        assert_eq!(read_line(loose).map(|l| l.to_string()), Ok(strict.to_string()), "{loose}");
    }
}

#[test]
fn a_broken_line_comes_back_with_an_example() {
    for (line, part) in [
        ("pres 14", "press 14"),
        ("press", "number, name or place"),
        ("set 14 text", "set 14 \"text\""),
        ("set 14 \"text", "no end"),
        ("use files {\"do\":}", "does not read"),
        ("I will press the button now.", "no line \"i\""),
        ("press 14 now please", "too much"),
        ("when text \"a\" do until still", "one rule cannot hold another"),
        ("draw 5", "draw @100,100,600,400"),
    ] {
        let broken = read_line(line).unwrap_err();
        assert!(broken.why.contains(part), "{line}: {}", broken.why);
    }
}

const ANSWER: &str = "press \"New\"\nset \"To\" \"Priya “P” Rao\"\nset \"Body\" <<\nDear Priya,\n\nsee you > at 4 >> sharp.\n>>\n```\nuse files {\n \"do\": \"write\",\n \"text\": \"a } b\"\n}\n\
draw @10,20,300,200 pencil <<\n<svg viewBox=\"0 0 30 20\">\n<defs><g id=\"a\"/></defs>\n<!-- a > b -->\n<path d=\"M0 0L9 9\"/>\n<g><rect x=\"1\" y='>'/><g/></g>\n<text>x</text></svg>\n>>\n\
use expert {\"program\":\"FreeCAD\"} script <<\nimport Part\nbox = Part.makeBox(1, 2, 3)\n>>\npres 9\ndone \"Ready\"";

fn read_in(pieces: &[&str]) -> Vec<Read> {
    let mut reader = Reader::default();
    let mut out: Vec<Read> = pieces.iter().flat_map(|p| reader.push(p)).collect();
    out.extend(reader.finish());
    out
}

/// A drawing may come in several parts. Together they must hold the same.
fn told(lines: &[Read]) -> (Vec<String>, String) {
    let mut drawn = String::new();
    let mut rest = Vec::new();
    for line in lines {
        match line {
            Ok(Line::Draw { svg, .. }) => drawn += svg.split_once("<defs><g id=\"a\"/></defs>").map_or(svg.as_str(), |(_, s)| s).trim_end_matches("</svg>"),
            Ok(line) => rest.push(line.to_string()),
            Err(b) => rest.push(format!("BROKEN {} {}", b.line, b.why)),
        }
    }
    (rest, drawn)
}

#[test]
fn blocks_are_read_whole() {
    let (lines, drawn) = told(&read_in(&[ANSWER]));
    assert_eq!(lines[2], "set \"Body\" \"Dear Priya,\\n\\nsee you > at 4 >> sharp.\"");
    assert_eq!(lines[3], "use files {\"do\":\"write\",\"text\":\"a } b\"}");
    assert_eq!(lines[4], "use expert {\"program\":\"FreeCAD\",\"script\":\"import Part\\nbox = Part.makeBox(1, 2, 3)\"}");
    assert!(lines[5].starts_with("BROKEN pres 9") && lines[6] == "done \"Ready\"" && lines.len() == 7, "{lines:#?}");
    assert_eq!(drawn, "<path d=\"M0 0L9 9\"/><g><rect x=\"1\" y='>'/><g/></g><text>x</text>");
}

#[test]
fn ten_thousand_ways_to_cut_the_stream_give_the_same_lines() {
    let whole = told(&read_in(&[ANSWER]));
    let ends: Vec<usize> = ANSWER.char_indices().map(|(at, _)| at).skip(1).collect();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut dice = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most as u64) as usize
    };
    for _ in 0..10_000 {
        let mut cuts: Vec<usize> = (0..dice(40)).map(|_| ends[dice(ends.len())]).collect();
        cuts.sort_unstable();
        let (mut pieces, mut from) = (Vec::new(), 0);
        for at in cuts {
            pieces.push(&ANSWER[from..at]);
            from = at;
        }
        pieces.push(&ANSWER[from..]);
        assert_eq!(told(&read_in(&pieces)), whole, "{pieces:?}");
    }
}

#[test]
fn a_drawing_starts_before_it_is_finished() {
    let mut reader = Reader::default();
    assert!(reader.push("draw pen <<\n<svg viewBox=\"0 0 9 9\"><path d=\"M0").is_empty());
    let first = reader.push(" 0L1 1\"/><circle");
    assert!(matches!(&first[..], [Ok(Line::Draw { svg, .. })] if svg == "<svg viewBox=\"0 0 9 9\"><path d=\"M0 0L1 1\"/></svg>"), "{first:?}");
    let mut brush = Reader::default();
    assert!(brush.push("draw brush <<\n<svg viewBox=\"0 0 9 9\"><rect/>").is_empty(), "a painting needs all its light first");
    assert_eq!(brush.push("</svg>\n>>\n").len(), 1);
}

#[test]
fn an_answer_that_was_cut_off_is_broken_at_the_end() {
    for text in ["set 1 <<\nhello", "use files {\"do\":", "draw brush <<\n<svg>", "type \"hel"] {
        assert!(matches!(read_in(&[text]).last(), Some(Err(_))), "{text}");
    }
}

#[test]
fn only_what_does_no_harm_counts_as_harmless() {
    let reach_of = |text: &str, kind| reach(&read_line(text).unwrap(), kind);
    for text in ["point 1", "scroll down 5", "open \"notepad\"", "look", "key pagedown", "window \"a\" min", "arrow 1", "expect still", "say \"a\"", "open \"https://a.exe.example\""] {
        assert_eq!(reach_of(text, None), Reach::Harmless, "{text}");
    }
    for text in ["set 1 \"a\"", "toggle 1", "choose 1 \"a\""] {
        assert_eq!(reach_of(text, None), Reach::Undoable, "{text}");
    }
    for text in ["press 1", "press 1 right", "type \"a\"", "key enter", "key ctrl+w", "window \"a\" close", "use files {}", "drag 1 2", "open \"C:\\Downloads\\setup.exe\"", "!point 1"] {
        assert_eq!(reach_of(text, None), Reach::Lasting, "{text}");
    }
    assert_eq!(reach_of("press 1", Some(Kind::Tab)), Reach::Harmless);
    assert_eq!(reach_of("press 1", Some(Kind::Button)), Reach::Lasting);
    assert_eq!(reach_of("until still do press 1", None), Reach::Lasting);
}

#[test]
fn scripts_arrive_in_every_way_that_models_write_them() {
    let script = "import bpy\nprint(\"a >> b\")\nx = {'a': 1}";
    let quoted = serde_json::to_string(script).unwrap();
    let raw = script.replace('"', "\\\"");
    for answer in [
        format!("use expert {{\"program\":\"blender\"}} script <<\n{script}\n>>"),
        format!("use expert {{\"program\":\"blender\"}} <<\n{script}\n>>"),
        format!("expert {{\"program\":\"blender\"}} script <<\n{script}\n>>"),
        format!("use expert {{\"program\":\"blender\",\"script\": <<\n{script}\n>>}}"),
        format!("use expert {{\"program\":\"blender\", \"script\":<< {script}\n>>\"}}"),
        format!("use expert {{\"program\":\"blender\"}} script <<\n```python\n{script}\n```\n>>"),
        format!("use expert {{\"program\":\"blender\",\"script\":{quoted}}}"),
        format!("use expert {{\"program\":\"blender\",\"script\":\"{raw}\"}}"),
    ] {
        let mut reader = Reader::default();
        let mut lines = reader.push(&format!("{answer}\ndone \"ok\"\n"));
        lines.extend(reader.finish());
        let Ok(Line::Use { tool, input }) = &lines[0] else { panic!("{answer}\n{:?}", lines[0]) };
        assert_eq!((tool.as_str(), input["program"].as_str(), input["script"].as_str()), ("expert", Some("blender"), Some(script)), "{answer}");
        assert!(lines.len() == 2 && matches!(lines[1], Ok(Line::Done { .. })), "{answer}\n{lines:?}");
    }
    let Err(e) = read_line("use expert {\"program\":}") else { panic!() };
    assert!(e.why.contains("use expert {") && !e.why.contains("files"), "{}", e.why);
}

#[test]
fn a_text_may_go_on_in_the_next_line() {
    let mut r = Reader::default();
    let mut all = r.push("set 13 \"Hi Maya,\n\nI'll be late.\n");
    assert!(all.is_empty());
    all.extend(r.push("See you\"\ndone \"Ready now\"\n"));
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.iter().all(Result::is_ok), "{all:?}");
    assert!(format!("{:?}", all[0]).contains("Hi Maya,\\n\\nI'll be late.\\nSee you"), "{all:?}");
    // A quote that never ends does not swallow what follows.
    let mut r = Reader::default();
    assert!(r.push("say \"Hello\ndone \"Ready\"\n").len() + r.finish().len() >= 1);
}

#[test]
fn an_equals_sign_too_many_does_no_harm() {
    assert_eq!(read_line("set \"To\" = \"Maya\"").unwrap(), read_line("set \"To\" \"Maya\"").unwrap());
    assert_eq!(read_line("expect \"New message\" = gone").unwrap(), read_line("expect \"New message\" gone").unwrap());
}

#[test]
fn pictures_are_made_studied_and_changed() {
    let svg = |line: &str| match read_line(line).unwrap() {
        Line::Draw { svg, at, with: DrawWith::Brush } => (svg, at),
        other => panic!("{other:?}"),
    };
    let (new, at) = svg("paint \"R8\" \"a green Audi R8 on a mountain road\" like \"Audi R8\"");
    assert!(new.contains("\"like\":\"Audi R8\"") && new.contains("mountain road") && at.is_none(), "{new}");
    let (part, at) = svg("repaint @10,20,300,200 \"a full moon\"");
    assert!(part.contains("\"change\":true") && at == Some(Part { x: 10, y: 20, w: 300, h: 200 }), "{part}");
    let (other, _) = svg("repaint \"make the wall blue\" from @5,5,100,100");
    assert!(other.contains("\"from\":\"@5,5,100,100\""), "{other}");
    // Half a sentence must not cost a picture.
    assert_eq!(reach(&read_line("paint \"cat\" \"a cat\"").unwrap(), None), Reach::Undoable);
}

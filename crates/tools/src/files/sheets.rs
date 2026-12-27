//! Text out of Excel files: every row with its number, cells separated by tabs, and
//! numbers the way Excel shows them, so that 45992 reads as the date that it is.

use super::office::{MOST, main_part};
use super::xml::{Piece, Tag, pieces};
use super::zip::Zip;
use crate::win::{date_of, day_number};

/// How a number is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Look {
    #[default]
    Plain,
    Percent,
    Date,
    Time,
    DateAndTime,
    /// Hours that go on after 24, as in a time sheet.
    Hours,
}

/// What the sheets share.
#[derive(Default)]
struct Book {
    words: Vec<String>,
    /// The look for every style number.
    looks: Vec<Look>,
    /// Old files from a Mac count the days from 1904.
    from_1904: bool,
}

pub fn excel(zip: &mut Zip) -> Result<String, String> {
    let (list, links) = main_part(zip)?;
    let words = shared_words(&links.read(zip, "sharedStrings").unwrap_or_default());
    let mut book = Book { words, looks: looks(&links.read(zip, "styles").unwrap_or_default()), from_1904: false };
    let mut out = String::new();
    for piece in pieces(&list) {
        let Piece::Open(tag) = piece else { continue };
        if tag.name == "workbookPr" {
            book.from_1904 = matches!(tag.get("date1904").as_deref(), Some("1" | "true"));
        }
        if tag.name != "sheet" {
            continue;
        }
        let hidden = if tag.get("state").is_some_and(|s| s != "visible") { ", hidden" } else { "" };
        out.push_str(&format!("[sheet {}{hidden}]\n", tag.get("name").unwrap_or_default()));
        let file = tag.link().and_then(|id| links.target(&id));
        match file.and_then(|name| zip.text(name)) {
            Some(Ok(xml)) => book.write_sheet(&xml, &mut out),
            _ => out.push_str("(could not be read)\n"),
        }
        if out.len() > MOST {
            break;
        }
    }
    Ok(out)
}

/// Words are kept in one list, and cells only name their place in it.
fn shared_words(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_words = false;
    let mut all = pieces(xml);
    while let Some(piece) = all.next() {
        match piece {
            Piece::Open(tag) => match tag.name {
                "si" => out.push(String::new()),
                // How Japanese names are pronounced.
                "rPh" => all.leave("rPh"),
                "t" => in_words = true,
                _ => {}
            },
            Piece::Close("t") => in_words = false,
            Piece::Text(words) if in_words => {
                if let Some(last) = out.last_mut() {
                    last.push_str(&words);
                }
            }
            _ => {}
        }
    }
    out
}

fn looks(styles: &str) -> Vec<Look> {
    let mut own: Vec<(u32, Look)> = Vec::new();
    let mut out = Vec::new();
    let mut in_cells = false;
    for piece in pieces(styles) {
        match piece {
            Piece::Open(tag) => match tag.name {
                "numFmt" => {
                    if let (Some(id), Some(code)) = (number_of(&tag, "numFmtId"), tag.get("formatCode")) {
                        own.push((id, look_of(&code)));
                    }
                }
                "cellXfs" => in_cells = true,
                "xf" if in_cells => {
                    let id = number_of(&tag, "numFmtId").unwrap_or(0);
                    out.push(own.iter().find(|(known, _)| *known == id).map_or_else(|| built_in_look(id), |(_, look)| *look));
                }
                _ => {}
            },
            Piece::Close("cellXfs") => in_cells = false,
            _ => {}
        }
    }
    out
}

fn number_of(tag: &Tag, name: &str) -> Option<u32> {
    tag.get(name)?.parse().ok()
}

/// Formats that every copy of Excel knows by number.
fn built_in_look(id: u32) -> Look {
    match id {
        9 | 10 => Look::Percent,
        14..=17 | 27..=31 | 34..=36 | 50..=58 => Look::Date,
        18..=21 | 32 | 33 | 45 | 47 => Look::Time,
        22 => Look::DateAndTime,
        46 => Look::Hours,
        _ => Look::Plain,
    }
}

/// Reads a format such as `dd/mm/yyyy` or `"Rs" #,##0`.
fn look_of(code: &str) -> Look {
    let mut letters = String::new();
    let mut is_sum = false;
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            // Words in quotes, colours in brackets, and single letters behind a slash
            // are shown as they are. `[h]` counts on after 24 hours, though.
            '"' => while chars.next().is_some_and(|c| c != '"') {},
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                is_sum |= matches!(inside.to_lowercase().as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss");
            }
            ';' => break,
            c => letters.extend(c.to_lowercase()),
        }
    }
    if is_sum {
        return Look::Hours;
    }
    if letters.contains("general") {
        return Look::Plain;
    }
    let date = letters.contains(['y', 'd']);
    let time = letters.contains(['h', 's']);
    match (date, time) {
        (true, true) => Look::DateAndTime,
        (true, false) => Look::Date,
        (false, true) => Look::Time,
        // "mmm" alone is a month.
        _ if letters.contains('m') => Look::Date,
        _ if letters.contains('%') => Look::Percent,
        _ => Look::Plain,
    }
}

/// The cell that is being read.
#[derive(Default)]
struct Cell {
    kind: String,
    look: Look,
    words: String,
    formula: String,
}

impl Book {
    fn write_sheet(&self, xml: &str, out: &mut String) {
        let (mut row, mut column) = (0u32, 0usize);
        let mut cells: Vec<String> = Vec::new();
        let mut cell = Cell::default();
        let (mut in_words, mut in_formula) = (false, false);
        let start = out.len();
        let mut widest = 0;
        let mut all = pieces(xml);
        while let Some(piece) = all.next() {
            match piece {
                Piece::Open(tag) => match tag.name {
                    "row" => {
                        row = number_of(&tag, "r").unwrap_or(row.saturating_add(1));
                        (column, cells) = (0, Vec::new());
                    }
                    "c" => {
                        column = tag.get("r").and_then(|r| column_of(&r)).unwrap_or(column + 1);
                        let look = number_of(&tag, "s").and_then(|s| self.looks.get(s as usize).copied()).unwrap_or_default();
                        cell = Cell { kind: tag.get("t").unwrap_or_default().into_owned(), look, ..Cell::default() };
                    }
                    "v" | "t" => in_words = true,
                    "f" => in_formula = true,
                    "rPh" => all.leave("rPh"),
                    _ => {}
                },
                Piece::Close(name) => match name {
                    "v" | "t" => in_words = false,
                    "f" => in_formula = false,
                    "c" => {
                        let shown = self.show(&cell);
                        if !shown.is_empty() {
                            // The empty cells before it are not in the file.
                            cells.resize(column.max(cells.len()), String::new());
                            if let Some(place) = cells.get_mut(column - 1) {
                                *place = shown;
                            }
                        }
                    }
                    "row" if !cells.is_empty() => {
                        widest = widest.max(cells.len());
                        out.push_str(&format!("{row}: {}\n", cells.join("\t")));
                        cells.clear();
                    }
                    "sheetData" => break,
                    _ => {}
                },
                Piece::Text(words) if in_words => cell.words.push_str(&words),
                Piece::Text(words) if in_formula => cell.formula.push_str(&words),
                Piece::Text(_) => {}
            }
            if out.len() > MOST {
                break;
            }
        }
        // The names of the columns make it easy to point at one cell.
        let names: Vec<String> = (1..=widest).map(name_of).collect();
        out.insert_str(start, &if widest == 0 { "(empty)\n".to_string() } else { format!("row: {}\n", names.join("\t")) });
    }

    fn show(&self, cell: &Cell) -> String {
        let words = cell.words.trim();
        if words.is_empty() && !cell.formula.is_empty() {
            return format!("={}", cell.formula);
        }
        let shown = match cell.kind.as_str() {
            "s" => words.parse().ok().and_then(|n: usize| self.words.get(n).cloned()).unwrap_or("…".into()),
            "b" => if words == "1" { "TRUE" } else { "FALSE" }.into(),
            "str" | "inlineStr" | "e" | "d" => words.to_string(),
            _ => match words.parse::<f64>() {
                Ok(number) => self.show_number(number, cell.look),
                Err(_) => words.to_string(),
            },
        };
        shown.replace(['\n', '\r', '\t'], " ")
    }

    fn show_number(&self, number: f64, look: Look) -> String {
        let is_date = (0.0..2_958_466.0).contains(&number);
        match look {
            Look::Percent => format!("{}%", short(number * 100.0)),
            Look::Date if is_date => self.date(number),
            Look::Time if is_date => time(number),
            Look::DateAndTime if is_date => format!("{} {}", self.date(number), time(number)),
            Look::Hours if is_date => clock((number * DAY).round() as u64),
            _ => short(number),
        }
    }

    fn date(&self, number: f64) -> String {
        let day = number.floor() as i64;
        let start = match self.from_1904 {
            true => day_number(1904, 1, 1),
            // Excel believes that 1900 was a leap year.
            false if day < 60 => day_number(1899, 12, 31),
            false => day_number(1899, 12, 30),
        };
        let (year, month, day) = date_of(start + day);
        format!("{year}-{month:02}-{day:02}")
    }
}

/// Seconds in a day.
const DAY: f64 = 86_400.0;

fn time(number: f64) -> String {
    clock((number.fract() * DAY).round() as u64 % 86_400)
}

fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if seconds == 0 { format!("{hours:02}:{minutes:02}") } else { format!("{hours:02}:{minutes:02}:{seconds:02}") }
}

/// Excel shows 15 digits. Without this, 0.3 may read 0.30000000000000004.
fn short(number: f64) -> String {
    let rounded: f64 = format!("{number:.14e}").parse().unwrap_or(number);
    rounded.to_string()
}

/// 28 for "AB12".
fn column_of(name: &str) -> Option<usize> {
    let letters = name.bytes().take_while(u8::is_ascii_alphabetic);
    let column = letters.take(4).fold(0, |sum, b| sum * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1);
    (1..=16_384).contains(&column).then_some(column)
}

fn name_of(mut column: usize) -> String {
    let mut letters = Vec::new();
    while column > 0 {
        letters.push(b'A' + ((column - 1) % 26) as u8);
        column = (column - 1) / 26;
    }
    letters.iter().rev().map(|b| char::from(*b)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::office::text;
    use super::super::zip::pack;
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_sheet_reads_like_in_excel() {
        let temp = Folder::new();
        let file = temp.file(
            "a.xlsx",
            pack(&[
                ("_rels/.rels", r#"<Relationships><Relationship Id="rId1" Type="http://x/officeDocument" Target="/xl/workbook.xml"/></Relationships>"#),
                (
                    "xl/workbook.xml",
                    r#"<workbook><workbookPr/><sheets><sheet name="Sales &amp; more" sheetId="1" r:id="rId1"/><sheet name="Old" state="hidden" r:id="rId9"/></sheets></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<Relationships><Relationship Id="rId1" Type="http://x/worksheet" Target="worksheets/sheet1.xml"/>
                    <Relationship Id="rId2" Type="http://x/styles" Target="styles.xml"/><Relationship Id="rId3" Type="http://x/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#,
                ),
                (
                    "xl/sharedStrings.xml",
                    r#"<sst><si><t>Date</t></si><si><r><t>Am</t></r><r><t>ount</t></r></si><si><t>two
lines</t><rPh><t>x</t></rPh></si></sst>"#,
                ),
                (
                    "xl/styles.xml",
                    r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="dd/mm/yyyy\ hh:mm"/></numFmts><cellStyleXfs><xf numFmtId="9"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="10"/><xf numFmtId="164"/></cellXfs></styleSheet>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
                    <row r="2"/>
                    <row r="5"><c r="A5" s="1"><v>45992</v></c><c r="B5" s="2"><v>0.125</v></c><c r="C5"><v>0.30000000000000004</v></c><c r="D5" t="b"><v>1</v></c><c r="E5" t="inlineStr"><is><t>in</t></is></c></row>
                    <row><c s="3"><v>45992.5</v></c><c t="s"><v>2</v></c><c><f>SUM(A1:A2)</f></c><c><f>1+1</f><v>2</v></c><c t="s"><v>99</v></c></row></sheetData></worksheet>"#,
                ),
            ]),
        );
        assert_eq!(
            text(&file, "xlsx").unwrap().0,
            "[sheet Sales & more]\nrow: A\tB\tC\tD\tE\n1: Date\t\tAmount\n5: 2025-12-01\t12.5%\t0.3\tTRUE\tin\n6: 2025-12-01 12:00\ttwo lines\t=SUM(A1:A2)\t2\t…\n[sheet Old, hidden]\n(could not be read)\n"
        );
    }

    #[test]
    fn formats_say_what_a_number_is() {
        for (code, look) in [
            ("dd/mm/yyyy", Look::Date),
            ("[$-409]mmm\\-yy;@", Look::Date),
            ("mmmm", Look::Date),
            ("h:mm AM/PM", Look::Time),
            ("[h]:mm:ss", Look::Hours),
            ("mm:ss.0", Look::Time),
            ("yyyy-mm-dd hh:mm", Look::DateAndTime),
            ("0.0%", Look::Percent),
            ("General", Look::Plain),
            ("\"Rs\" #,##0.00", Look::Plain),
            ("[Red]-#,##0", Look::Plain),
            ("#,##0 \\d\\a\\y\\s", Look::Plain),
            ("_(* #,##0_)", Look::Plain),
        ] {
            assert_eq!(look_of(code), look, "{code}");
        }
    }

    #[test]
    fn dates_match_excel() {
        let book = Book::default();
        assert_eq!(book.date(1.0), "1900-01-01");
        assert_eq!(book.date(59.0), "1900-02-28");
        assert_eq!(book.date(61.0), "1900-03-01");
        assert_eq!(book.date(36526.0), "2000-01-01");
        assert_eq!(Book { from_1904: true, ..Book::default() }.date(0.0), "1904-01-01");
        assert_eq!(time(0.75), "18:00");
        assert_eq!(time(0.999_999_99), "00:00");
        assert_eq!((book.show_number(1.5, Look::Hours), book.show_number(1.5, Look::Time)), ("36:00".into(), "12:00".into()));
        assert_eq!(book.show_number(-0.5, Look::Hours), "-0.5");
    }

    #[test]
    fn columns_have_names() {
        for (name, number) in [("A", 1), ("Z", 26), ("AA", 27), ("XFD", 16_384)] {
            assert_eq!(column_of(&format!("{name}7")), Some(number));
            assert_eq!(name_of(number), name);
        }
        assert_eq!(column_of("7"), None);
        assert_eq!(column_of("ZZZZZZZ1"), None);
    }
}

//! Text out of Word, PowerPoint and LibreOffice files. Headings, lists and tables stay
//! recognisable, because a model answers better when it sees how a page is built.

use std::collections::HashMap;
use std::path::Path;

use super::sheets;
use super::xml::{Piece, pieces};
use super::zip::{DAMAGED, LOCKED, Zip};

/// Long enough for a thick book, short enough for the memory.
pub const MOST: usize = 4 << 20;

/// `ending` is the file's ending in small letters. Also tells if the file is so long
/// that a part of it was left out.
pub fn text(path: &Path, ending: &str) -> Result<(String, bool), String> {
    let mut zip = Zip::open(path)?;
    let text = match ending {
        "docx" | "docm" | "dotx" => word(&mut zip)?,
        "xlsx" | "xlsm" | "xltx" => sheets::excel(&mut zip)?,
        "pptx" | "pptm" | "ppsx" => slides(&mut zip)?,
        _ => open_document(&mut zip)?,
    };
    let is_part = zip.was_cut || text.len() >= MOST;
    Ok((text, is_part))
}

/// The other files that a file inside the archive points to.
pub struct Links(Vec<Link>);

struct Link {
    id: String,
    /// "styles", "slide", "notesSlide" and so on.
    kind: String,
    target: String,
}

impl Links {
    /// Reads the list that lies next to `name`. The archive itself has the name "".
    pub fn of(zip: &mut Zip, name: &str) -> Links {
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let list = zip.text(&from_here(folder, &format!("_rels/{file}.rels"))).and_then(Result::ok).unwrap_or_default();
        let links = pieces(&list).filter_map(|piece| {
            let Piece::Open(tag) = piece else { return None };
            // The kind is the last word of a long web address.
            let kind = tag.get("Type")?.rsplit('/').next()?.to_string();
            Some(Link { id: tag.get("Id")?.into_owned(), kind, target: from_here(folder, &tag.get("Target")?) })
        });
        Links(links.collect())
    }

    pub fn target(&self, id: &str) -> Option<&str> {
        self.0.iter().find(|link| link.id == id).map(|link| link.target.as_str())
    }

    /// The text of the first file of this kind.
    pub fn read(&self, zip: &mut Zip, kind: &str) -> Option<String> {
        let link = self.0.iter().find(|link| link.kind == kind)?;
        zip.text(&link.target)?.ok()
    }
}

/// The text of the main file inside, and what it points to. Its name is not always the
/// same, so the archive has to tell it.
pub fn main_part(zip: &mut Zip) -> Result<(String, Links), String> {
    let all = Links::of(zip, "");
    let main = all.0.iter().find(|link| link.kind == "officeDocument").ok_or(DAMAGED)?;
    let text = zip.text(&main.target).ok_or(DAMAGED)??;
    Ok((text, Links::of(zip, &main.target)))
}

/// `../notes/n1.xml` seen from `ppt/slides` is `ppt/notes/n1.xml`.
fn from_here(folder: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_string();
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for part in target.split('/') {
        match part {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Collects paragraphs and the rows of tables, line by line.
#[derive(Default)]
struct Page {
    out: String,
    line: String,
    /// "# " or "- ", put in front of the next words.
    mark: String,
    /// The finished cells of the current row.
    row: Vec<String>,
    /// How many tables the current words are nested in.
    depth: usize,
}

impl Page {
    /// A line break inside a table would tear the row apart.
    fn break_line(&mut self) {
        self.line.push(if self.depth > 0 { ' ' } else { '\n' });
    }

    fn end_paragraph(&mut self) {
        if self.depth > 0 {
            self.line.push(' ');
        } else {
            self.end_line();
        }
    }

    fn end_line(&mut self) {
        let words = self.line.trim_end();
        if !words.is_empty() {
            self.out.push_str(&self.mark);
            self.out.push_str(words);
            self.out.push('\n');
        } else if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
        self.line.clear();
        self.mark.clear();
    }

    fn start_cell(&mut self) {
        self.depth += 1;
    }

    /// `times` is more than one where a file says "the same again" to save room.
    fn end_cell(&mut self, times: usize) {
        self.depth = self.depth.saturating_sub(1);
        // A table inside a cell becomes a part of that cell.
        if self.depth == 0 {
            let words = self.line.split_whitespace().collect::<Vec<_>>().join(" ");
            let room = 500usize.saturating_sub(self.row.len());
            self.row.extend(std::iter::repeat_n(words, times.min(room)));
            self.line.clear();
        }
    }

    fn end_row(&mut self) {
        if self.depth > 0 {
            return;
        }
        let used = self.row.iter().rposition(|cell| !cell.is_empty()).map_or(0, |last| last + 1);
        // An empty row says nothing.
        if used > 0 {
            self.out.push_str(&self.row[..used].join(" | "));
            self.out.push('\n');
        }
        self.row.clear();
        self.mark.clear();
    }

    fn is_full(&self) -> bool {
        self.out.len() > MOST
    }

    fn finish(mut self) -> String {
        if !self.line.trim().is_empty() {
            self.end_line();
        }
        self.out.truncate(self.out.trim_end().len());
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out
    }
}

fn word(zip: &mut Zip) -> Result<String, String> {
    let (document, links) = main_part(zip)?;
    let marks = marks(&links.read(zip, "styles").unwrap_or_default());
    let mut out = word_part(&document, &marks);
    for (title, kind) in [("Footnotes", "footnotes"), ("Endnotes", "endnotes"), ("Comments", "comments")] {
        let words = word_part(&links.read(zip, kind).unwrap_or_default(), &marks);
        if !words.is_empty() {
            out.push_str(&format!("\n[{title}]\n{words}"));
        }
    }
    Ok(out)
}

/// What to put in front of a paragraph for each style of headings and lists. The ids
/// differ from language to language, but the name behind an id is always English.
fn marks(styles: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut id = String::new();
    for piece in pieces(styles) {
        let Piece::Open(tag) = piece else { continue };
        match tag.name {
            "style" => id = tag.get("styleId").unwrap_or_default().into_owned(),
            "name" => {
                let name = tag.get("val").unwrap_or_default().to_lowercase();
                let level = name.strip_prefix("heading ").and_then(|n| n.parse().ok()).or((name == "title").then_some(1usize));
                if let Some(level) = level {
                    out.insert(id.clone(), format!("{} ", "#".repeat(level.clamp(1, 6))));
                }
            }
            // Comes after the name. Headings with numbers stay headings.
            "numId" if tag.is_on() => {
                out.entry(id.clone()).or_insert_with(|| "- ".into());
            }
            _ => {}
        }
    }
    out
}

fn word_part(xml: &str, marks: &HashMap<String, String>) -> String {
    let mut page = Page::default();
    let (mut in_words, mut in_run) = (false, false);
    let mut all = pieces(xml);
    while let Some(piece) = all.next() {
        match piece {
            Piece::Open(tag) => match tag.name {
                // A second, older version of the same drawing.
                "Fallback" => all.leave("Fallback"),
                // Words that were moved are still there in their old place, too.
                "moveFrom" => all.leave("moveFrom"),
                "t" => in_words = true,
                "r" => in_run = true,
                "tab" if in_run => page.line.push('\t'),
                "br" | "cr" => page.break_line(),
                "noBreakHyphen" => page.line.push('-'),
                "tc" => page.start_cell(),
                "comment" => page.line.push_str(&format!("{}: ", tag.get("author").unwrap_or_default())),
                "pStyle" => page.mark = tag.get("val").and_then(|style| marks.get(style.as_ref()).cloned()).unwrap_or_default(),
                // How deep the list is, and then which list it is.
                "ilvl" if !page.mark.starts_with('#') => page.mark = "  ".repeat(tag.get("val").and_then(|v| v.parse().ok()).unwrap_or(0).min(8)),
                "numId" if tag.is_on() && !page.mark.ends_with("# ") && !page.mark.ends_with("- ") => page.mark.push_str("- "),
                _ => {}
            },
            Piece::Close(name) => match name {
                "t" => in_words = false,
                "r" => in_run = false,
                "p" => page.end_paragraph(),
                "tc" => page.end_cell(1),
                "tr" => page.end_row(),
                _ => {}
            },
            Piece::Text(words) if in_words => page.line.push_str(&words),
            Piece::Text(_) => {}
        }
        if page.is_full() {
            break;
        }
    }
    page.finish()
}

fn slides(zip: &mut Zip) -> Result<String, String> {
    let (list, links) = main_part(zip)?;
    let mut out = String::new();
    let ids = pieces(&list).filter_map(|p| match p {
        Piece::Open(tag) if tag.name == "sldId" => tag.link().map(|id| id.into_owned()),
        _ => None,
    });
    for (n, id) in ids.enumerate() {
        let Some(name) = links.target(&id) else { continue };
        let Some(Ok(slide)) = zip.text(name) else { continue };
        out.push_str(&format!("[slide {}]\n{}\n", n + 1, slide_part(&slide, false).trim_end()));
        let notes = Links::of(zip, name).read(zip, "notesSlide").unwrap_or_default();
        let words = slide_part(&notes, true);
        if !words.trim().is_empty() {
            out.push_str(&format!("Notes: {}\n", words.trim()));
        }
        out.push('\n');
        if out.len() > MOST {
            break;
        }
    }
    Ok(out)
}

/// `only_body` leaves out the page number and the small picture on a page of notes.
fn slide_part(xml: &str, only_body: bool) -> String {
    let mut page = Page::default();
    let (mut in_words, mut title, mut wanted) = (false, false, !only_body);
    let mut all = pieces(xml);
    while let Some(piece) = all.next() {
        match piece {
            Piece::Open(tag) => match tag.name {
                "Fallback" => all.leave("Fallback"),
                // Page numbers and dates.
                "fld" => all.leave("fld"),
                "sp" => (title, wanted) = (false, !only_body),
                "ph" => {
                    let kind = tag.get("type").unwrap_or_default();
                    title = matches!(kind.as_ref(), "title" | "ctrTitle");
                    wanted |= kind == "body";
                }
                "t" => in_words = wanted,
                "br" => page.break_line(),
                "tc" => page.start_cell(),
                _ => {}
            },
            Piece::Close(name) => match name {
                "t" => in_words = false,
                "p" => {
                    if title && !only_body && !page.line.trim().is_empty() {
                        page.mark = "# ".into();
                    }
                    page.end_paragraph();
                }
                "tc" => page.end_cell(1),
                "tr" => page.end_row(),
                _ => {}
            },
            Piece::Text(words) if in_words => page.line.push_str(&words),
            Piece::Text(_) => {}
        }
    }
    // Empty boxes would leave holes everywhere.
    page.finish().lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{l}\n")).collect()
}

/// LibreOffice files: odt, ods and odp all look alike inside.
fn open_document(zip: &mut Zip) -> Result<String, String> {
    let list = zip.text("META-INF/manifest.xml").and_then(Result::ok).unwrap_or_default();
    if list.contains("encryption-data") {
        return Err(LOCKED.into());
    }
    let xml = zip.text("content.xml").ok_or(DAMAGED)??;
    let mut page = Page::default();
    let (mut depth, mut slide, mut repeat) = (0usize, 0, 1);
    let mut all = pieces(&xml);
    while let Some(piece) = all.next() {
        match piece {
            Piece::Open(tag) => match tag.name {
                // Comments, and what was deleted while changes were being tracked.
                "annotation" => all.leave("annotation"),
                "tracked-changes" => all.leave("tracked-changes"),
                "h" => {
                    let level = tag.get("outline-level").and_then(|l| l.parse().ok()).unwrap_or(1usize);
                    page.mark = format!("{} ", "#".repeat(level.clamp(1, 6)));
                    depth += 1;
                }
                "p" => depth += 1,
                "s" => page.line.push_str(&" ".repeat(tag.get("c").and_then(|c| c.parse().ok()).unwrap_or(1).min(100))),
                "tab" => page.line.push('\t'),
                "line-break" => page.break_line(),
                "table-cell" | "covered-table-cell" => {
                    page.start_cell();
                    repeat = tag.get("number-columns-repeated").and_then(|n| n.parse().ok()).unwrap_or(1);
                }
                "table" => {
                    if let Some(name) = tag.get("name") {
                        page.out.push_str(&format!("[{name}]\n"));
                    }
                }
                "page" => {
                    slide += 1;
                    page.out.push_str(&format!("\n[slide {slide}]\n"));
                }
                _ => {}
            },
            Piece::Close(name) => match name {
                "p" | "h" => {
                    depth = depth.saturating_sub(1);
                    page.end_paragraph();
                }
                "table-cell" | "covered-table-cell" => page.end_cell(repeat),
                "table-row" => page.end_row(),
                _ => {}
            },
            Piece::Text(words) if depth > 0 => page.line.push_str(&words),
            Piece::Text(_) => {}
        }
        if page.is_full() {
            break;
        }
    }
    Ok(page.finish().trim_start().to_string())
}

#[cfg(test)]
mod tests {
    use super::super::zip::pack;
    use super::*;
    use crate::testing::Folder;

    fn read(ending: &str, files: &[(&str, &str)]) -> Result<String, String> {
        let temp = Folder::new();
        text(&temp.file(&format!("a.{ending}"), pack(files)), ending).map(|(text, _)| text)
    }

    /// The list of links next to a file: id, kind and target.
    fn rels(links: &[(&str, &str, &str)]) -> String {
        let link = |(id, kind, target): &(&str, &str, &str)| format!(r#"<Relationship Id="{id}" Type="http://x/2006/relationships/{kind}" Target="{target}"/>"#);
        format!("<Relationships>{}</Relationships>", links.iter().map(link).collect::<String>())
    }

    #[test]
    fn word_files_keep_their_shape() {
        let document = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:pPr><w:pStyle w:val="berschrift1"/><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>Report</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Sales went </w:t></w:r><w:ins><w:r><w:t>up &amp; up</w:t></w:r></w:ins><w:del><w:r><w:delText>down</w:delText></w:r></w:del><w:r><w:tab/><w:t>!</w:t></w:r></w:p>
            <w:p/><w:p/><w:p/>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>first</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>deeper</w:t></w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="Liste"/></w:pPr><w:r><w:t>by style</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Amount</w:t></w:r></w:p><w:p><w:r><w:t>in ₹</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p/></w:tc><w:tc><w:p><w:r><w:t>499</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:moveFrom><w:r><w:t>moved</w:t></w:r></w:moveFrom><w:r><mc:AlternateContent><mc:Choice><w:t>box</w:t></mc:Choice><mc:Fallback><w:t>box again</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p>
            </w:body></w:document>"#;
        let styles = r#"<w:styles><w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>
            <w:style w:type="paragraph" w:styleId="Liste"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style></w:styles>"#;
        let comments = r#"<w:comments><w:comment w:id="0" w:author="Sam"><w:p><w:r><w:t>Check this</w:t></w:r></w:p></w:comment></w:comments>"#;
        let text = read(
            "docx",
            &[
                ("_rels/.rels", &rels(&[("rId1", "extended-properties", "docProps/app.xml"), ("rId2", "officeDocument", "word/document2.xml")])),
                ("word/_rels/document2.xml.rels", &rels(&[("rId1", "styles", "styles2.xml"), ("rId2", "comments", "comments.xml")])),
                ("word/document2.xml", document),
                ("word/styles2.xml", styles),
                ("word/comments.xml", comments),
            ],
        )
        .unwrap();
        assert_eq!(
            text,
            "# Report\nSales went up & up\t!\n\n- first\n  - deeper\n- by style\nName | Amount in ₹\n | 499\nbox\n\n[Comments]\nSam: Check this\n"
        );
    }

    #[test]
    fn slides_come_in_the_order_of_the_show() {
        let slide = |title: &str, words: &str| {
            format!(
                r#"<p:sld><p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>{title}</a:t></a:r></a:p></p:txBody></p:sp>
                <p:sp><p:txBody><a:p><a:r><a:t>{words}</a:t></a:r></a:p><a:p/><a:p><a:fld type="slidenum"><a:t>9</a:t></a:fld></a:p></p:txBody></p:sp></p:sld>"#
            )
        };
        let notes = r#"<p:notes><p:sp><p:nvPr><p:ph type="body"/></p:nvPr><p:txBody><a:p><a:r><a:t>Say hello</a:t></a:r></a:p></p:txBody></p:sp>
            <p:sp><p:nvPr><p:ph type="sldNum"/></p:nvPr><p:txBody><a:p><a:r><a:t>1</a:t></a:r></a:p></p:txBody></p:sp></p:notes>"#;
        let text = read(
            "pptx",
            &[
                ("_rels/.rels", &rels(&[("rId1", "officeDocument", "ppt/presentation.xml")])),
                ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId1"/></p:sldIdLst></p:presentation>"#),
                ("ppt/_rels/presentation.xml.rels", &rels(&[("rId1", "slide", "slides/slide1.xml"), ("rId2", "slide", "/ppt/slides/slide2.xml")])),
                ("ppt/slides/slide1.xml", &slide("End", "Bye")),
                ("ppt/slides/slide2.xml", &slide("Start", "Hi &lt;all&gt;")),
                ("ppt/slides/_rels/slide2.xml.rels", &rels(&[("rId1", "notesSlide", "../notesSlides/notesSlide1.xml")])),
                ("ppt/notesSlides/notesSlide1.xml", notes),
            ],
        );
        assert_eq!(text.unwrap(), "[slide 1]\n# Start\nHi <all>\nNotes: Say hello\n\n[slide 2]\n# End\nBye\n\n");
    }

    #[test]
    fn libre_office_files_are_read() {
        let xml = r#"<office:document-content><text:h text:outline-level="2">Plan</text:h><text:p>one<text:s text:c="2"/>two<text:tab/><text:span>three</text:span></text:p>
            <table:table table:name="Costs"><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell table:number-columns-repeated="2"/><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1000"/></table:table-row></table:table></office:document-content>"#;
        assert_eq!(read("odt", &[("content.xml", xml)]).unwrap(), "## Plan\none  two\tthree\n[Costs]\na |  |  | b\n");
    }

    #[test]
    fn wrong_files_get_a_plain_answer() {
        assert!(read("docx", &[("something.txt", "x")]).unwrap_err().contains("damaged"));
        assert!(read("odt", &[("something.txt", "x")]).unwrap_err().contains("damaged"));
        let locked = [("content.xml", "\u{1}\u{2}\u{3}"), ("META-INF/manifest.xml", "<file-entry><encryption-data/></file-entry>")];
        assert!(read("odt", &locked).unwrap_err().contains("password"));
        let temp = Folder::new();
        assert!(text(&temp.file("a.docx", "just words"), "docx").unwrap_err().contains("damaged"));
    }
}

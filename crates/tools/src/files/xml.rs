//! Walks through XML piece by piece. Only as much as Office files need: it does not
//! check the rules of XML, and it never fails, it just stops at the end.

use std::borrow::Cow;

#[derive(Debug, PartialEq)]
pub enum Piece<'a> {
    Open(Tag<'a>),
    /// The name without its prefix. Also comes after a tag that closes itself.
    Close(&'a str),
    Text(Cow<'a, str>),
}

#[derive(Debug, PartialEq)]
pub struct Tag<'a> {
    /// `p` for `<w:p>`. The prefix is free to choose, so it says nothing.
    pub name: &'a str,
    /// Everything after the name.
    rest: &'a str,
}

impl<'a> Tag<'a> {
    /// The value of an attribute, by its name without a prefix.
    pub fn get(&self, wanted: &str) -> Option<Cow<'a, str>> {
        self.attributes().find(|(name, _)| without_prefix(name) == wanted).map(|(_, value)| readable(value))
    }

    /// The `r:id` that names another file. Some tags also have a plain `id`.
    pub fn link(&self) -> Option<Cow<'a, str>> {
        self.attributes().find(|(name, _)| name.ends_with(":id")).map(|(_, value)| readable(value))
    }

    fn attributes(&self) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let mut rest = self.rest;
        std::iter::from_fn(move || {
            let (name, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            let (value, next) = after[1..].split_once(quote)?;
            rest = next;
            Some((name.trim(), value))
        })
    }

    /// True for `<w:b/>` and `<w:b w:val="1"/>`, false for `<w:b w:val="0"/>`.
    pub fn is_on(&self) -> bool {
        !matches!(self.get("val").as_deref(), Some("0" | "false" | "none" | "off"))
    }
}

pub struct Pieces<'a> {
    rest: &'a str,
    /// The name of a tag that closes itself, still to be reported as closed.
    closing: Option<&'a str>,
}

pub fn pieces(xml: &str) -> Pieces<'_> {
    Pieces { rest: xml, closing: None }
}

impl<'a> Pieces<'a> {
    /// Skips everything up to the end of the tag that was just opened.
    pub fn leave(&mut self, name: &str) {
        let mut depth = 1;
        while depth > 0 {
            match self.next() {
                Some(Piece::Open(tag)) if tag.name == name => depth += 1,
                Some(Piece::Close(closed)) if closed == name => depth -= 1,
                Some(_) => {}
                None => return,
            }
        }
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        if let Some(name) = self.closing.take() {
            return Some(Piece::Close(name));
        }
        loop {
            let Some(inside) = self.rest.strip_prefix('<') else {
                if self.rest.is_empty() {
                    return None;
                }
                let end = self.rest.find('<').unwrap_or(self.rest.len());
                let (text, rest) = self.rest.split_at(end);
                self.rest = rest;
                return Some(Piece::Text(readable(text)));
            };
            if let Some(data) = inside.strip_prefix("![CDATA[") {
                let (text, rest) = data.split_once("]]>").unwrap_or((data, ""));
                self.rest = rest;
                return Some(Piece::Text(Cow::Borrowed(text)));
            }
            if let Some(comment) = inside.strip_prefix("!--") {
                self.rest = comment.split_once("-->").map_or("", |(_, rest)| rest);
                continue;
            }
            let end = end_of_tag(inside);
            let tag = &inside[..end];
            self.rest = inside.get(end + 1..).unwrap_or("");
            // `<?xml …?>` and `<!DOCTYPE …>` hold no text.
            if tag.starts_with(['?', '!']) {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                return Some(Piece::Close(without_prefix(name.trim())));
            }
            let closes_itself = tag.ends_with('/');
            let tag = tag.trim_end_matches('/');
            let (name, rest) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
            let name = without_prefix(name);
            self.closing = closes_itself.then_some(name);
            return Some(Piece::Open(Tag { name, rest }));
        }
    }
}

/// Finds the `>`, but not one inside quotes.
fn end_of_tag(text: &str) -> usize {
    let mut quote = None;
    for (at, b) in text.bytes().enumerate() {
        match (quote, b) {
            (None, b'>') => return at,
            (None, b'"' | b'\'') => quote = Some(b),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    text.len()
}

fn without_prefix(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, name)| name)
}

/// Turns `&lt;` and its friends back into letters.
fn readable(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(11).position(|b| b == b';');
        match end.and_then(|end| letter(&rest[1..end])) {
            Some(c) => {
                out.push(c);
                rest = &rest[end.unwrap_or(0) + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn letter(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(xml: &str) -> String {
        pieces(xml)
            .map(|p| match p {
                Piece::Open(t) => format!("<{}>", t.name),
                Piece::Close(name) => format!("</{name}>"),
                Piece::Text(text) => text.into_owned(),
            })
            .collect()
    }

    #[test]
    fn everything_is_found_in_order() {
        let xml = "<?xml version=\"1.0\"?><!-- <x> --><w:p a=\"1>2\"><w:t>a &lt;b&gt; &#65;&#x42; &nope; &</w:t><w:br/></w:p><![CDATA[<raw>]]>";
        assert_eq!(told(xml), "<p><t>a <b> AB &nope; &</t><br></br></p><raw>");
    }

    #[test]
    fn attributes_are_found_by_name() {
        let Some(Piece::Open(tag)) = pieces("<c r='B2' x:s = \"5\" t=\"a &amp; b\"/>").next() else { panic!() };
        assert_eq!(tag.get("r").as_deref(), Some("B2"));
        assert_eq!(tag.get("s").as_deref(), Some("5"));
        assert_eq!(tag.get("t").as_deref(), Some("a & b"));
        assert_eq!(tag.get("q"), None);
        assert!(tag.is_on());
        let Some(Piece::Open(slide)) = pieces("<sldId id=\"256\" r:id=\"rId2\"/>").next() else { panic!() };
        assert_eq!((slide.get("id").as_deref(), slide.link().as_deref()), (Some("256"), Some("rId2")));
        let Some(Piece::Open(off)) = pieces("<b val='0'/>").next() else { panic!() };
        assert!(!off.is_on());
    }

    #[test]
    fn a_part_can_be_skipped() {
        let mut p = pieces("<a><f><f>no</f>no</f>yes</a>");
        p.next();
        p.next();
        p.leave("f");
        assert_eq!(p.next(), Some(Piece::Text("yes".into())));
    }

    #[test]
    fn broken_input_ends_quietly() {
        for xml in ["<", "<a", "<a b='", "</", "<!--", "<![CDATA[x", "&", "<a>&#xFFFFFFFF;</a>", "<>", "</>", "<é ü='1'>ж</é>"] {
            let _ = told(xml);
        }
    }
}

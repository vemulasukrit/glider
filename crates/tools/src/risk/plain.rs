//! Makes two ways of writing the same words equal, so labels can be compared.

/// Small letters, no accents, no punctuation, one space between words.
/// "&Löschen…" becomes "loschen", "Don’t save (Ctrl+N)" becomes "dont save ctrl and n".
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = ' ';
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            // Invisible marks, accents that stand on their own, and Indian spelling marks
            // that many people leave out.
            '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' => continue,
            '\u{0300}'..='\u{036F}' | '\u{093C}' | '\u{0C3C}' => continue,
            '\'' | '’' | '‘' | '`' | '´' | 'ʼ' => continue,
            '&' if joins(before, rest.peek().copied()) => out.push_str(" and "),
            // A single & only marks the letter to press together with Alt.
            '&' => continue,
            '+' => out.push_str(" and "),
            '\u{1F5D1}' => out.push_str(" delete "),
            c if spelled(c) => push_folded(&mut out, c),
            _ => out.push(' '),
        }
        before = c;
    }
    let out = out.replace("ायें", "ाएं").replace("ाये", "ाए");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Save & send" and "Save&Send" join two words. "&Send" and "Sa&ve" do not.
fn joins(before: char, after: Option<char>) -> bool {
    match after {
        Some(after) => before.is_whitespace() == after.is_whitespace() && (before.is_whitespace() || before.is_lowercase() && after.is_uppercase()),
        None => false,
    }
}

/// Letters and digits, plus the vowel signs of Indian scripts, which are not
/// letters of their own but belong to the word.
pub fn spelled(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\u{0900}'..='\u{0DFF}') && !matches!(c, '\u{0964}' | '\u{0965}' | '\u{0970}')
}

/// Adds a letter in small and without its accent.
pub fn push_folded(out: &mut String, c: char) {
    for c in c.to_lowercase() {
        match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ď' | 'đ' => out.push('d'),
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'ğ' => out.push('g'),
            'ì'..='ï' | 'ī' | 'į' | 'ı' => out.push('i'),
            'ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ř' => out.push('r'),
            'ś' | 'š' | 'ş' | 'ș' => out.push('s'),
            'ß' => out.push_str("ss"),
            'ť' | 'ț' | 'ţ' => out.push('t'),
            'ù'..='ü' | 'ū' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            // Hindi: the moon dot is often typed as a plain dot, and the letters with
            // a dot below are often typed without it.
            '\u{0901}' => out.push('\u{0902}'),
            '\u{0958}' => out.push('\u{0915}'),
            '\u{0959}' => out.push('\u{0916}'),
            '\u{095A}' => out.push('\u{0917}'),
            '\u{095B}' => out.push('\u{091C}'),
            '\u{095C}' => out.push('\u{0921}'),
            '\u{095D}' => out.push('\u{0922}'),
            '\u{095E}' => out.push('\u{092B}'),
            '\u{095F}' => out.push('\u{092F}'),
            '\u{0307}' => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_differences_disappear() {
        for (raw, wanted) in [
            ("Send", "send"),
            ("&Send", "send"),
            ("Sa&ve", "save"),
            ("Save & Send", "save and send"),
            ("Save&Send", "save and send"),
            ("Q&A", "qa"),
            ("Don’t save", "dont save"),
            ("  Löschen… ", "loschen"),
            ("LO\u{0308}SCHEN", "loschen"),
            ("Désinstaller l'application", "desinstaller lapplication"),
            ("Send \u{202A}(Ctrl-Enter)\u{202C}", "send ctrl enter"),
            ("हटाएँ", "हटाएं"),
            ("हटायें", "हटाएं"),
            ("फ़ाइल", "फाइल"),
            ("फ़ाइल", "फाइल"),
            ("ట్రాష్\u{200C}కు", "ట్రాష్కు"),
            ("🗑️", "delete"),
            ("İPTAL", "iptal"),
            ("", ""),
            ("&", ""),
        ] {
            assert_eq!(plain(raw), wanted, "{raw}");
        }
    }
}

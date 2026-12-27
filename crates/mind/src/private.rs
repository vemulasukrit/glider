//! What may never be written down (MIND.md 2.7). Every text goes through [`clean`] before it reaches a
//! file of the mind. Pure.
//!
//! In doubt a harmless number is hidden: a log with a gap is still a log, and a card number on the disk
//! cannot be taken back.

use std::ops::Range;

type Found = (Range<usize>, &'static str);

const CARD: &str = "card number";
const BANK: &str = "bank account";
const AADHAAR: &str = "Aadhaar number";
const PAN: &str = "PAN";
const CODE: &str = "one-time code";
const KEY: &str = "key";
const PASSWORD: &str = "password";

/// What a text holds that must not be stored: "card number", "key". None = nothing found.
pub fn found(text: &str) -> Option<&'static str> {
    all(text).first().map(|(_, what)| *what)
}

/// The same text with `[card number]` and so on in place of what is private.
pub fn clean(text: &str) -> String {
    let found = all(text);
    if found.is_empty() {
        return text.to_string();
    }
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    for (range, what) in found {
        out += &text[at..range.start];
        out += &format!("[{what}]");
        at = range.end;
    }
    out + &text[at..]
}

/// Health, belief, politics, sex life, crime, immigration. A word list, so it misses some.
pub fn is_sensitive(text: &str) -> bool {
    const WORDS: &[&str] = &[
        // health
        "diagnosis", "diagnosed", "disease", "illness", "cancer", "tumour", "tumor", "diabetes", "diabetic", "hiv", "depression", "depressed",
        "anxiety disorder", "bipolar", "schizophrenia", "adhd", "autism", "autistic", "epilepsy", "asthma", "pregnant", "pregnancy", "miscarriage", "abortion",
        "therapist", "psychiatrist", "medication", "antidepressant", "insulin", "chemotherapy", "surgery", "disability", "disabled", "addiction", "alcoholic",
        "blood pressure", "blood group", "suicide", "suicidal", "overdose", "infertility", "std",
        // belief
        "religion", "religious", "hindu", "muslim", "islam", "a christian", "christianity", "catholic", "protestant", "sikh", "buddhist", "jewish", "judaism",
        "atheist", "caste", "dalit", "brahmin",
        // politics
        "voted for", "votes for", "political party", "political view", "political views", "bjp", "republican", "democrat", "communist", "trade union", "labour union",
        // sex life
        "gay", "lesbian", "bisexual", "transgender", "homosexual", "heterosexual", "sexual", "sexuality", "sex life", "affair with",
        // crime and immigration
        "arrested", "convicted", "conviction", "criminal record", "prison", "jail", "on bail", "parole", "asylum", "refugee", "undocumented", "deported",
        "deportation", "immigration status", "visa status", "overstayed",
    ];
    let small = text.to_ascii_lowercase();
    WORDS.iter().any(|word| word_at(&small, word).is_some())
}

/// Everything private in a text, from left to right, without overlaps.
fn all(text: &str) -> Vec<Found> {
    // Only ASCII letters are made small, so that every place in it is the same as in the text.
    let small = text.to_ascii_lowercase();
    let mut out: Vec<Found> = Vec::new();
    key_blocks(text, &mut out);
    if text.chars().any(|c| digit(c).is_some()) {
        let groups = digit_groups(text);
        cards(&groups, &mut out);
        numbers(text, &small, &groups, &mut out);
        ibans(text, &mut out);
        pans(text, &small, &mut out);
    }
    named_secrets(text, &small, &mut out);
    keys(text, &mut out);
    without_overlaps(out)
}

/// Where two finds share a place, the one that was looked for first gives the name, and both are hidden.
fn without_overlaps(mut found: Vec<Found>) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    found.sort_by_key(|(range, _)| range.start);
    for (range, what) in found {
        match out.last_mut().filter(|(last, _)| range.start < last.end) {
            Some((last, _)) => last.end = last.end.max(range.end),
            None => out.push((range, what)),
        }
    }
    out
}

// ---------------------------------------------------------------- places in a text

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where a word stands on its own. Both have small letters.
fn word_at(small: &str, word: &str) -> Option<usize> {
    small.match_indices(word).map(|(at, _)| at).find(|at| {
        let before = small[..*at].chars().next_back();
        let after = small[at + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// Up to so many bytes before a place, starting at a whole letter.
fn before(text: &str, at: usize, most: usize) -> &str {
    let mut start = at.saturating_sub(most);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..at]
}

fn after(text: &str, at: usize, most: usize) -> &str {
    let mut end = (at + most).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[at..end]
}

fn has_word(small: &str, words: &[&str]) -> bool {
    words.iter().any(|word| word_at(small, word).is_some())
}

/// The value of a digit, also of Indian, Arabic and wide ones.
fn digit(c: char) -> Option<u8> {
    let zero = match u32::from(c) {
        n @ 0x30..=0x39 => return Some((n - 0x30) as u8),
        0x0660..=0x0669 => 0x0660,
        0x06f0..=0x06f9 => 0x06f0,
        0x0966..=0x096f => 0x0966,
        0x09e6..=0x09ef => 0x09e6,
        0xff10..=0xff19 => 0xff10,
        _ => return None,
    };
    Some((u32::from(c) - zero) as u8)
}

struct Digits {
    at: Range<usize>,
    digits: Vec<u8>,
    /// Letters touch it, as in `INV4711`.
    glued: bool,
    /// Only a space, a dash or a dot stands between this one and the next.
    joins_next: bool,
}

fn digit_groups(text: &str) -> Vec<Digits> {
    let mut out: Vec<Digits> = Vec::new();
    let mut before: Option<char> = None;
    for (at, c) in text.char_indices() {
        if let Some(d) = digit(c) {
            let end = at + c.len_utf8();
            match out.last_mut().filter(|last| last.at.end == at) {
                Some(last) => {
                    last.at.end = end;
                    last.digits.push(d);
                }
                None => out.push(Digits { at: at..end, digits: vec![d], glued: before.is_some_and(is_word), joins_next: false }),
            }
        } else if is_word(c)
            && let Some(last) = out.last_mut().filter(|last| last.at.end == at)
        {
            last.glued = true;
        }
        before = Some(c);
    }
    let ends: Vec<usize> = out.iter().skip(1).map(|g| g.at.start).collect();
    for (group, next) in out.iter_mut().zip(ends) {
        let between = &text[group.at.end..next];
        group.joins_next = between.chars().count() <= 3 && between.chars().all(|c| c.is_whitespace() || matches!(c, '-' | '–' | '.'));
    }
    out
}

// ---------------------------------------------------------------- numbers

/// Payment cards: the usual lengths and beginnings, and the check digit fits.
fn cards(groups: &[Digits], out: &mut Vec<Found>) {
    let mut n = 0;
    while n < groups.len() {
        let mut digits: Vec<u8> = Vec::new();
        let mut found = None;
        for (m, group) in groups.iter().enumerate().skip(n) {
            digits.extend(&group.digits);
            if digits.len() > 19 {
                break;
            }
            if !groups[n].glued && !group.glued && is_card(&digits) {
                found = Some(m);
            }
            if !group.joins_next {
                break;
            }
        }
        if let Some(last) = found {
            out.push((groups[n].at.start..groups[last].at.end, CARD));
        }
        n = found.unwrap_or(n) + 1;
    }
}

fn is_card(digits: &[u8]) -> bool {
    let fits = match digits.first() {
        Some(4) => matches!(digits.len(), 13 | 16 | 19),
        Some(2 | 5) => digits.len() == 16,
        Some(3) => (14..=16).contains(&digits.len()),
        Some(6) => (16..=19).contains(&digits.len()),
        _ => false,
    };
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(n, d)| match (n % 2, u32::from(*d) * 2) {
            (0, _) => u32::from(*d),
            (_, double) => double / 10 + double % 10,
        })
        .sum();
    fits && sum % 10 == 0
}

/// Numbers that only the words around them, or their form, give away.
fn numbers(text: &str, small: &str, groups: &[Digits], out: &mut Vec<Found>) {
    const BANKS: &[&str] = &["account", "acct", "a/c", "acc no", "acc", "routing", "sort code", "ifsc", "bank", "konto", "upi"];
    let mut n = 0;
    while n < groups.len() {
        // Joined groups are read as one number.
        let mut last = n;
        while groups[last].joins_next && last + 1 < groups.len() {
            last += 1;
        }
        let run = &groups[n..=last];
        let digits: Vec<u8> = run.iter().flat_map(|g| g.digits.iter().copied()).collect();
        let at = run[0].at.start..run[run.len() - 1].at.end;
        let earlier = before(small, at.start, 40);
        let glued = run.iter().any(|g| g.glued);
        if digits.len() == 12 && !glued && is_aadhaar(run, &digits, earlier) {
            out.push((at, AADHAAR));
        } else if (8..=18).contains(&digits.len()) && !glued && has_word(earlier, BANKS) {
            out.push((at, BANK));
        } else if (4..=8).contains(&digits.len()) && !glued && is_code(text, small, &at, digits.len()) {
            out.push((at, CODE));
        }
        n = last + 1;
    }
}

/// Four, four and four digits with the right check digit, or twelve digits behind its name.
fn is_aadhaar(groups: &[Digits], digits: &[u8], earlier: &str) -> bool {
    let is_named = has_word(earlier, &["aadhaar", "aadhar", "adhar", "adhaar", "uidai"]);
    let looks_like_one = groups.len() == 3 && groups.iter().all(|g| g.digits.len() == 4);
    is_named || (looks_like_one && digits[0] >= 2 && verhoeff(digits))
}

/// The check digit of Aadhaar numbers.
fn verhoeff(digits: &[u8]) -> bool {
    const TURN: [[u8; 10]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
        [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
        [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
        [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
        [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
        [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
        [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
        [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
    ];
    const MIX: [[u8; 10]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
        [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
        [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
        [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
        [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
        [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
        [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
    ];
    digits.iter().rev().enumerate().fold(0, |now, (n, d)| TURN[usize::from(now)][usize::from(MIX[n % 8][usize::from(*d)])]) == 0
}

/// "482913 is your verification code", "G-482913", "the PIN is 1234".
fn is_code(text: &str, small: &str, at: &Range<usize>, digits: usize) -> bool {
    const NAMES: &[&str] = &[
        "otp", "one-time", "one time", "verification code", "security code", "login code", "sign-in code", "access code", "confirmation code", "passcode", "2fa",
        "authenticator", "cvv", "cvc", "your code", "code is", "the code", "pin", "mpin",
    ];
    // An Indian PIN code is only the name of a post office.
    const HARMLESS: &[&str] = &["pin code", "pincode", "postal", "zip", "error code", "area code", "country code", "exit code", "promo code"];
    let sentence_end = |c: char| matches!(c, '!' | '?' | '\n');
    let earlier = before(small, at.start, 48).rsplit(sentence_end).next().unwrap_or_default();
    let later = after(small, at.end, 40).split(sentence_end).next().unwrap_or_default();
    let is_harmless = has_word(earlier, HARMLESS) || has_word(later, HARMLESS);
    let is_google = text[..at.start].ends_with("G-") && digits == 6;
    is_google || (!is_harmless && (has_word(earlier, NAMES) || has_word(later, NAMES)))
}

/// Account numbers that begin with a country: their remainder by 97 is 1.
fn ibans(text: &str, out: &mut Vec<Found>) {
    let bytes = text.as_bytes();
    let starts = (0..bytes.len().saturating_sub(14)).filter(|n| {
        let free = *n == 0 || !bytes[n - 1].is_ascii_alphanumeric();
        free && bytes[*n].is_ascii_alphabetic() && bytes[n + 1].is_ascii_alphabetic() && bytes[n + 2].is_ascii_digit() && bytes[n + 3].is_ascii_digit()
    });
    for start in starts {
        let (mut signs, mut best) = (Vec::new(), None);
        let mut at = start;
        while at < bytes.len() && signs.len() < 34 {
            match bytes[at] {
                b if b.is_ascii_alphanumeric() => signs.push(b.to_ascii_uppercase()),
                b' ' | b'-' if at + 1 < bytes.len() && bytes[at + 1].is_ascii_alphanumeric() => {}
                _ => break,
            }
            at += 1;
            let ends_here = bytes.get(at).is_none_or(|b| !b.is_ascii_alphanumeric());
            if ends_here && signs.len() >= 15 && is_iban(&signs) {
                best = Some(at);
            }
        }
        if let Some(end) = best {
            out.push((start..end, BANK));
        }
    }
}

fn is_iban(signs: &[u8]) -> bool {
    let (first, rest) = signs.split_at(4);
    let left = rest.iter().chain(first).fold(0_u32, |left, sign| match sign {
        b'0'..=b'9' => (left * 10 + u32::from(sign - b'0')) % 97,
        _ => (left * 100 + u32::from(sign - b'A') + 10) % 97,
    });
    left == 1
}

/// The Indian tax number: five letters, four digits, one letter. The fourth letter says who has it.
fn pans(text: &str, small: &str, out: &mut Vec<Found>) {
    for (at, word) in words(text) {
        let b = word.as_bytes();
        let form = b.len() == 10 && b[..5].iter().all(u8::is_ascii_alphabetic) && b[5..9].iter().all(u8::is_ascii_digit) && b[9].is_ascii_alphabetic();
        if form && b"ABCFGHJLPTK".contains(&b[3].to_ascii_uppercase()) {
            let is_big = !word.bytes().any(|b| b.is_ascii_lowercase());
            if is_big || has_word(before(small, at, 40), &["pan"]) {
                out.push((at..at + word.len(), PAN));
            }
        }
    }
}

fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(|w| (w.as_ptr() as usize - text.as_ptr() as usize, w))
}

// ---------------------------------------------------------------- passwords and keys

/// "my password is …", `--token …`, `?api_key=…`, `Bearer …`, `https://name:password@host`.
fn named_secrets(text: &str, small: &str, out: &mut Vec<Found>) {
    const PASSWORDS: &[&str] = &["password", "passwort", "passphrase", "passwd", "pwd", "passcode"];
    const KEYS: &[&str] = &["api key", "api-key", "api_key", "apikey", "access token", "access_token", "auth token", "token", "secret", "secret key", "client_secret", "private key", "signature"];
    for (names, what) in [(PASSWORDS, PASSWORD), (KEYS, KEY)] {
        for name in names {
            for (at, _) in small.match_indices(name) {
                let joined = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                let end = at + name.len();
                if joined(small[..at].chars().next_back()) || joined(small[end..].chars().next()) {
                    continue;
                }
                let as_option = small[..at].ends_with('-') || small[..at].ends_with('/');
                if let Some(range) = value_after(text, small, end, as_option) {
                    out.push((range, what));
                }
            }
        }
    }
    for (at, _) in small.match_indices("bearer ") {
        let range = word_from(text, at + 7);
        if range.len() >= 12 {
            out.push((range, KEY));
        }
    }
    for (at, _) in small.match_indices("://") {
        let host = &text[at + 3..];
        let host = &host[..host.find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '?')).unwrap_or(host.len())];
        if let Some((login, _)) = host.rsplit_once('@')
            && let Some((name, _)) = login.split_once(':')
        {
            out.push((at + 3 + name.len() + 1..at + 3 + login.len(), PASSWORD));
        }
    }
}

/// The value behind the name of a secret. "The password is wrong" names none.
fn value_after(text: &str, small: &str, from: usize, as_option: bool) -> Option<Range<usize>> {
    const SAYS: [&str; 8] = [" is now ", " is ", " was ", " to ", ": ", ":", " = ", "="];
    const NO_VALUE: &[&str] = &[
        "wrong", "missing", "required", "empty", "incorrect", "not", "the", "a", "an", "needed", "correct", "too", "invalid", "saved", "changed", "reset", "protected",
        "expired", "hidden", "in", "be", "my", "your", "asked", "set", "on", "stored", "weak", "strong", "access", "use", "get", "see", "this", "that", "it", "null",
        "none", "true", "false",
    ];
    // "my wifi password for the office is x": a few words may stand between.
    let rest = small[from..].trim_start_matches(['"', '\'', '”']);
    let from = small.len() - rest.len();
    let direct = SAYS.iter().find(|says| rest.starts_with(*says)).map(|says| from + says.len());
    let start = match direct {
        Some(start) => start,
        None if as_option && rest.starts_with(' ') => from + 1,
        None => {
            let near = after(small, from, 40);
            let near = &near[..near.find(['.', ',', ';', '\n', '?']).unwrap_or(near.len())];
            from + near.find(" is ")? + 4
        }
    };
    let range = word_from(text, start);
    let value = small.get(range.clone())?;
    // `[password]` stands there when the text was cleaned before.
    (value.chars().count() >= 3 && !value.starts_with('[') && !NO_VALUE.contains(&value)).then_some(range)
}

/// The next piece without a space, quotes left out.
fn word_from(text: &str, start: usize) -> Range<usize> {
    let rest = text.get(start..).unwrap_or_default();
    let skip = rest.len() - rest.trim_start_matches([' ', '"', '\'', '“', '`']).len();
    let rest = &rest[skip..];
    let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '”' | '`' | '&' | ',' | ';' | '}')).unwrap_or(rest.len());
    let word = rest[..end].trim_end_matches(['.', '!', '?', ')']);
    start + skip..start + skip + word.len()
}

/// `-----BEGIN PRIVATE KEY-----` and what follows.
fn key_blocks(text: &str, out: &mut Vec<Found>) {
    for (at, _) in text.match_indices("-----BEGIN ") {
        let kind = text[at + 11..].split("-----").next().unwrap_or_default();
        if kind.contains("PRIVATE KEY") {
            // The end is missing if the text was cut off.
            let end = text[at..].find("-----END").map_or(text.len(), |end| at + end);
            out.push((at..end, KEY));
        }
    }
}

/// Keys of well-known services, and long strings that look like thrown dice.
fn keys(text: &str, out: &mut Vec<Found>) {
    let is_inner = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '=');
    for word in text.split(|c| !is_inner(c)).filter(|w| w.len() >= 16) {
        if is_known_key(word) || is_dice(word) {
            let at = word.as_ptr() as usize - text.as_ptr() as usize;
            out.push((at..at + word.len(), KEY));
        }
    }
}

fn is_known_key(word: &str) -> bool {
    const STARTS: &[(&str, usize)] = &[
        ("sk-", 20), ("sk_live_", 20), ("sk_test_", 20), ("rk_live_", 20), ("pk_live_", 20), ("ghp_", 30), ("gho_", 30), ("ghu_", 30), ("ghs_", 30), ("ghr_", 30),
        ("github_pat_", 30), ("glpat-", 20), ("xoxb-", 20), ("xoxp-", 20), ("xoxa-", 20), ("xapp-", 20), ("hf_", 30), ("npm_", 30), ("AIza", 30), ("AKIA", 20),
        ("ASIA", 20), ("ya29", 20), ("whsec_", 20), ("eyJ", 20), ("rzp_live_", 20), ("rzp_test_", 20),
    ];
    let has = |f: fn(&char) -> bool| word.chars().any(|c| f(&c));
    // "sk-toggleable-content-label" is the name of a style and no key.
    STARTS.iter().any(|(start, least)| word.starts_with(start) && word.len() >= *least) && has(char::is_ascii_digit) && (has(char::is_ascii_uppercase) || word.len() >= 32)
}

/// Kinds of letters change all the time in a random string, and rarely in names, words and dates.
fn is_dice(word: &str) -> bool {
    let word = word.trim_matches(['-', '=', '+', '_']);
    let kind = |c: char| match c {
        'a'..='z' => 0,
        'A'..='Z' => 1,
        '0'..='9' => 2,
        _ => 3,
    };
    let kinds: Vec<u8> = word.chars().map(kind).collect();
    let share = |k: u8| kinds.iter().filter(|n| **n == k).count();
    let changes = kinds.windows(2).filter(|w| w[0] != w[1]).count();
    let often = |least: f64| changes as f64 >= least * kinds.len() as f64;
    let mixed = kinds.len() >= 20 && share(0) > 0 && share(1) > 0 && share(2) > 0 && share(3) <= 3 && often(0.42);
    // Keys in small letters or in hexadecimal numbers.
    let plain = kinds.len() >= 32 && share(3) == 0 && share(2) >= 6 && share(2) < kinds.len() && often(0.30);
    mixed || plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_things_are_hidden_and_the_rest_stays() {
        for (text, wanted) in [
            // Numbers of nobody, made to pass the checks.
            ("pay with 4111 1111 1111 1111 123 now", "pay with [card number] 123 now"),
            ("4111-1111-1111-1111", "[card number]"),
            ("card 378282246310005.", "card [card number]."),
            ("४१११ ११११ ११११ ११११", "[card number]"),
            ("DE89 3704 0044 0532 0130 00 is mine", "[bank account] is mine"),
            ("my account number is 50100234567890", "my account number is [bank account]"),
            ("id 2341 2341 2346 ok", "id [Aadhaar number] ok"),
            ("my aadhar is 234123412340", "my aadhar is [Aadhaar number]"),
            ("PAN ABCPE1234F, thanks", "PAN [PAN], thanks"),
            ("482913 is your verification code", "[one-time code] is your verification code"),
            ("G-482913 came", "G-[one-time code] came"),
            ("OTP: 48 29 13", "OTP: [one-time code]"),
            ("the PIN is 1234", "the PIN is [one-time code]"),
            ("my wifi password is Sunny123!", "my wifi password is [password]!"),
            ("the password for the office wifi is blue-42-door", "the password for the office wifi is [password]"),
            ("curl --password hunter22 -u x", "curl --password [password] -u x"),
            ("https://ann:geheim@example.com/a", "https://ann:[password]@example.com/a"),
            ("?user=1&api_key=abcd1234efgh&x=2", "?user=1&api_key=[key]&x=2"),
            ("Authorization: Bearer abc.def-ghi_jkl", "Authorization: Bearer [key]"),
            ("use sk-ant-a1B2c3D4e5F6g7H8 here", "use [key] here"),
            ("d41d8cd98f00b204e9800998ecf8427e", "[key]"),
            ("x aZ3kP9qLm2Xv7RtB5nWc x", "x [key] x"),
            ("-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----", "[key]-----END RSA PRIVATE KEY-----"),
        ] {
            assert_eq!(clean(text), wanted);
            assert!(found(text).is_some(), "{text}");
            assert_eq!(clean(wanted), wanted, "cleaning twice changes nothing");
        }
    }

    #[test]
    fn ordinary_words_and_numbers_stay() {
        for text in [
            "Priya's mail is priya@example.com",
            "call +91 98765 43210",
            "D:\\Invoices\\2026-12-24\\INV-2026-000123.pdf",
            "file C:\\Users\\sam\\Desktop\\GetUserPreferenceStringValue8.txt",
            "at 1798086600123 ms, 389 rows, total 1,249.50",
            "the password is wrong",
            "password required",
            "my pin code is 560001",
            "error code 4711",
            "ship 500 pieces in 2026",
            "tasks/2026-12-09-003-notes/log.jsonl#58",
            "sk-toggleable-content-label",
            "rows in \"D:\\Invoices\\all.xlsx\" = 389",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "",
            "ąę€ प्रिया 😀",
        ] {
            assert_eq!((clean(text).as_str(), found(text)), (text, None));
        }
    }

    #[test]
    fn only_right_check_digits_count() {
        assert_eq!(clean("4111 1111 1111 1112"), "4111 1111 1111 1112");
        assert_eq!(clean("DE89 3704 0044 0532 0130 01"), "DE89 3704 0044 0532 0130 01");
        assert_eq!(clean("2341 2341 2345"), "2341 2341 2345");
    }

    #[test]
    fn sensitive_topics_are_words_and_not_parts_of_words() {
        for text in ["Maya was diagnosed with diabetes", "Tom is a Muslim", "He voted for them", "her visa status"] {
            assert!(is_sensitive(text), "{text}");
        }
        for text in ["send the invoice", "Hebrew coffee", "a gayle song", "standard size", "the jailbreak app"] {
            assert!(!is_sensitive(text), "{text}");
        }
    }
}

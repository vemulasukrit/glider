//! Finding tasks, dead ends, facts, rules, recipes and guides by words, without vectors (MIND.md 2.4).
//! Pure: the time is handed in.
//!
//! Round one looks for the words as they were given. If that finds little, round two adds words that are
//! written or heard almost the same, and a few rare words of the first hits.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;
use std::time::SystemTime;

use crate::tuning::cut;

// The numbers of MIND.md 2.4. The first two are the usual ones for BM25, the others are guesses.
const K1: f64 = 1.2;
const B: f64 = 0.75;
const WEIGHTS: [f32; 4] = [4.0, 3.0, 2.0, 1.0];
const CHECKED: f64 = 1.5;
/// An old document is worth half of a new one, reached after so many days.
const OLD_DAYS: f64 = 180.0;
/// A best hit that holds less than this share of what was asked for is weak.
const WEAK: f64 = 0.6;
/// What a word counts that only looks or sounds alike, and one that came from the first hits.
const ALIKE: f64 = 0.6;
const BORROWED: f64 = 0.2;
/// Hits under this share of the best one are only noise.
const NOISE: f64 = 0.15;
/// Shown so often without any use, an item stays silent.
const IGNORED: u32 = 5;
/// Most letters of a line for the model.
const LINE: usize = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocKind {
    Task,
    DeadEnd,
    Fact,
    Rule,
    Recipe,
    Guide,
}

impl DocKind {
    pub const fn word(self) -> &'static str {
        match self {
            DocKind::Task => "task",
            DocKind::DeadEnd => "dead end",
            DocKind::Fact => "fact",
            DocKind::Rule => "rule",
            DocKind::Recipe => "recipe",
            DocKind::Guide => "guide",
        }
    }
}

/// One thing that can be found.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    /// The id of the card, or the folder name of the task.
    pub id: String,
    pub kind: DocKind,
    /// Weight 4: person, file, site.
    pub key: String,
    /// Weight 3: app, site, target, file name.
    pub place: String,
    /// Weight 2: words of the goal, the aim.
    pub aim: String,
    /// Weight 1.
    pub rest: String,
    pub at: SystemTime,
    /// Code has checked it.
    pub checked: bool,
}

impl Doc {
    const fn fields(&self) -> [&String; 4] {
        [&self.key, &self.place, &self.aim, &self.rest]
    }

    fn whole(&self) -> String {
        self.fields().map(String::as_str).join("\n")
    }

    /// One line for the model. The texts were written by code or by the user, but may hold names from a
    /// screen, so nothing in them can start a new line.
    fn line(&self) -> String {
        let parts = self.fields().into_iter().filter(|f| !f.trim().is_empty()).map(|f| f.split_whitespace().collect::<Vec<_>>().join(" "));
        cut(&format!("{} {}: {}", self.kind.word(), self.id, parts.collect::<Vec<_>>().join("; ")), LINE)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: String,
    pub kind: DocKind,
    pub score: f64,
    /// One line for the model.
    pub line: String,
}

type Term = u32;
type Slot = u32;

#[derive(Clone, Debug, Default)]
pub struct Index {
    docs: Vec<Option<Doc>>,
    /// Words of each document, all fields together.
    lengths: Vec<f32>,
    free: Vec<Slot>,
    by_id: HashMap<String, Slot>,
    words_in_all: f64,
    terms: HashMap<String, Term>,
    names: Vec<String>,
    /// For each term: where it stands, and with which weight.
    posts: Vec<Vec<(Slot, f32)>>,
    /// To find words that look or sound alike.
    triples: HashMap<[char; 3], Vec<Term>>,
    sounds: HashMap<String, Vec<Term>>,
    /// For each id: shown, used, wins and losses behind it (2.5).
    uses: HashMap<String, [u32; 4]>,
}

impl Index {
    /// Adds a document or replaces the one with the same id.
    pub fn put(&mut self, doc: Doc) {
        self.remove(&doc.id);
        let (weights, length) = self.weigh(&doc);
        let slot = self.free.pop().unwrap_or_else(|| {
            self.docs.push(None);
            self.lengths.push(0.0);
            (self.docs.len() - 1) as Slot
        });
        for (term, weight) in weights {
            self.posts[term as usize].push((slot, weight));
        }
        self.words_in_all += f64::from(length);
        self.lengths[slot as usize] = length;
        self.by_id.insert(doc.id.clone(), slot);
        self.docs[slot as usize] = Some(doc);
    }

    pub fn remove(&mut self, id: &str) {
        let Some(slot) = self.by_id.remove(id) else { return };
        let Some(doc) = self.docs[slot as usize].take() else { return };
        for term in self.weigh(&doc).0.into_keys() {
            self.posts[term as usize].retain(|(s, _)| *s != slot);
        }
        self.words_in_all -= f64::from(std::mem::take(&mut self.lengths[slot as usize]));
        self.free.push(slot);
    }

    /// Takes out everything that holds one of these words, also the words themselves.
    pub fn forget(&mut self, words: &[String]) {
        let gone: Vec<String> = self.docs.iter().flatten().filter(|d| words.iter().any(|w| mentions(&d.whole(), w))).map(|d| d.id.clone()).collect();
        for id in gone {
            self.remove(&id);
            self.uses.remove(&id);
        }
        // The list of known words would still hold a forgotten name, so it is made new.
        let docs: Vec<Doc> = std::mem::take(&mut self.docs).into_iter().flatten().collect();
        *self = Index { uses: std::mem::take(&mut self.uses), ..Index::default() };
        docs.into_iter().for_each(|doc| self.put(doc));
    }

    /// The best hits. Understands `+word`, `-word` and `"exact phrase"`. A weak first round gets a second one
    /// with letter triples and words of the first hits.
    pub fn find(&self, query: &str, now: SystemTime, most: usize) -> Vec<Hit> {
        let query = Query::read(query);
        let known = |word: &String| self.terms.get(word).filter(|t| !self.posts[**t as usize].is_empty()).map(|t| (*t, 1.0));
        let asked: Vec<Vec<(Term, f64)>> = query.words.iter().map(|word| known(word).into_iter().collect()).collect();
        let mut hits = self.rank(&query, &asked, &[], now);
        if hits.first().is_none_or(|best| best.cover < WEAK) {
            let wider: Vec<_> = query.words.iter().zip(&asked).map(|(word, known)| if known.is_empty() { self.alike(word) } else { known.clone() }).collect();
            let borrowed = self.rare_words_of(&hits, &query);
            hits = self.rank(&query, &wider, &borrowed, now);
        }
        let least = hits.first().map_or(0.0, |best| best.score * NOISE);
        hits.iter().take_while(|h| h.score >= least).take(most).filter_map(|h| self.hit(h)).collect()
    }

    /// Something nobody asked for: only if app, site or key fit exactly and two rare words fit too.
    pub fn offer(&self, place: &str, words: &str, now: SystemTime) -> Option<Hit> {
        let places: HashSet<String> = place.split([';', '\n']).flat_map(spellings).collect();
        let of_place: HashSet<String> = places.iter().flat_map(|p| search_words(p)).collect();
        let rare: HashSet<Term> = search_words(words)
            .iter()
            .filter(|w| !of_place.contains(*w) && !is_stop_word(w))
            .filter_map(|w| self.terms.get(w))
            .copied()
            .filter(|t| self.is_rare(*t))
            .collect();
        if places.is_empty() || rare.len() < 2 {
            return None;
        }
        let mut fits: HashMap<Slot, u32> = HashMap::new();
        for (slot, _) in rare.iter().flat_map(|t| &self.posts[*t as usize]) {
            *fits.entry(*slot).or_default() += 1;
        }
        let is_here = |doc: &Doc| spellings(&doc.place).chain(spellings(&doc.key)).any(|p| places.contains(&p));
        let mut found: Vec<Ranked> = fits
            .into_iter()
            .filter(|(_, words)| *words >= 2)
            .filter_map(|(slot, words)| Some((slot, words, self.docs[slot as usize].as_ref()?)))
            .filter(|(_, _, doc)| is_here(doc) && !self.is_silent(&doc.id))
            .map(|(slot, words, doc)| Ranked { slot, score: f64::from(words) * worth(doc, now), cover: 1.0 })
            .collect();
        self.sort(&mut found);
        found.first().and_then(|best| self.hit(best))
    }

    /// An item was shown without being asked for. After five times without any use it stays silent.
    pub fn shown(&mut self, id: &str) {
        self.uses.entry(id.into()).or_default()[0] += 1;
    }

    /// A later step matched a shown item, and it worked or not.
    pub fn used(&mut self, id: &str, worked: bool) {
        let counts = self.uses.entry(id.into()).or_default();
        counts[1] += 1;
        counts[if worked { 2 } else { 3 }] += 1;
    }

    /// How often an item was used, for the Memory page.
    pub fn times_used(&self, id: &str) -> u32 {
        self.uses.get(id).map_or(0, |counts| counts[1])
    }

    /// It was shown often and never used, or it was followed by more failures than wins.
    fn is_silent(&self, id: &str) -> bool {
        self.uses.get(id).is_some_and(|[shown, used, wins, losses]| (*shown >= IGNORED && *used == 0) || losses > wins)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    // ------------------------------------------------------------ inside

    /// The terms of a document with their weights, and how many words it has. New words get a number here.
    fn weigh(&mut self, doc: &Doc) -> (HashMap<Term, f32>, f32) {
        let mut out: HashMap<Term, f32> = HashMap::new();
        let mut length = 0.0;
        for (field, weight) in doc.fields().into_iter().zip(WEIGHTS) {
            for word in search_words(field) {
                *out.entry(self.term(word)).or_default() += weight;
                length += 1.0;
            }
        }
        (out, length)
    }

    fn term(&mut self, word: String) -> Term {
        if let Some(term) = self.terms.get(&word) {
            return *term;
        }
        let term = self.names.len() as Term;
        for triple in triples(&word) {
            self.triples.entry(triple).or_default().push(term);
        }
        self.sounds.entry(sound(&word)).or_default().push(term);
        self.names.push(word.clone());
        self.posts.push(Vec::new());
        self.terms.insert(word, term);
        term
    }

    /// How much a word tells: a rare one much, one that stands everywhere almost nothing.
    fn tells(&self, stands_in: usize) -> f64 {
        let (all, there) = (self.len() as f64, stands_in as f64);
        (1.0 + (all - there + 0.5) / (there + 0.5)).ln()
    }

    fn is_rare(&self, term: Term) -> bool {
        let there = self.posts[term as usize].len();
        there > 0 && there <= (self.len() / 20).max(3)
    }

    /// Adds what one term is worth to every document that holds it.
    fn add(&self, score: &mut [f64], term: Term, share: f64) {
        let usual = (self.words_in_all / self.len().max(1) as f64).max(1.0);
        let posts = &self.posts[term as usize];
        let tells = self.tells(posts.len());
        for (slot, weight) in posts {
            let (slot, weight) = (*slot as usize, f64::from(*weight));
            let long = 1.0 - B + B * f64::from(self.lengths[slot]) / usual;
            score[slot] += share * tells * weight * (K1 + 1.0) / (weight + K1 * long);
        }
    }

    /// `asked` = for each word of the query the terms that count for it. `borrowed` terms add to the score
    /// but do not count as found.
    fn rank(&self, query: &Query, asked: &[Vec<(Term, f64)>], borrowed: &[(Term, f64)], now: SystemTime) -> Vec<Ranked> {
        let mut score = vec![0.0_f64; self.docs.len()];
        let mut found = vec![0.0_f64; self.docs.len()];
        let mut all = 0.0;
        for terms in asked {
            // A word nobody knows tells as much as the rarest one: it was asked for and is missing.
            let known = terms.iter().map(|(t, _)| self.tells(self.posts[*t as usize].len())).reduce(f64::max);
            let tells = known.unwrap_or_else(|| self.tells(0));
            all += tells;
            // Two spellings of one word in one document are still one word.
            let mut counted: HashSet<Slot> = HashSet::new();
            for (term, share) in terms {
                self.add(&mut score, *term, *share);
                let new = self.posts[*term as usize].iter().filter(|(slot, _)| counted.insert(*slot));
                new.for_each(|(slot, _)| found[*slot as usize] += tells * share);
            }
        }
        for (term, share) in borrowed {
            self.add(&mut score, *term, *share);
        }
        let mut out: Vec<Ranked> = Vec::new();
        for (slot, score) in score.iter().enumerate().filter(|(_, score)| **score > 0.0) {
            if let Some(doc) = self.docs[slot].as_ref().filter(|doc| query.allows(doc)) {
                out.push(Ranked { slot: slot as Slot, score: score * worth(doc, now), cover: found[slot] / f64::max(all, 1e-9) });
            }
        }
        self.sort(&mut out);
        out
    }

    /// The best first. Equal ones: the newer one, then by name, so the same question has the same answer
    /// however the index was filled.
    fn sort(&self, hits: &mut [Ranked]) {
        let doc = |hit: &Ranked| self.docs[hit.slot as usize].as_ref();
        hits.sort_by(|a, b| {
            let newer = || doc(b).map(|d| d.at).cmp(&doc(a).map(|d| d.at));
            b.score.total_cmp(&a.score).then_with(newer).then_with(|| doc(a).map(|d| &d.id).cmp(&doc(b).map(|d| &d.id)))
        });
    }

    fn hit(&self, ranked: &Ranked) -> Option<Hit> {
        let doc = self.docs[ranked.slot as usize].as_ref()?;
        Some(Hit { id: doc.id.clone(), kind: doc.kind, score: ranked.score, line: doc.line() })
    }

    /// Known words that are written or heard almost like this one: "Maja" and "Maya".
    fn alike(&self, word: &str) -> Vec<(Term, f64)> {
        let letters = word.chars().count();
        if letters < 3 || word.chars().all(|c| c.is_ascii_digit()) {
            return Vec::new();
        }
        let close = |term: &&Term| {
            let name = &self.names[**term as usize];
            slips(word, name) <= if letters < 8 { 1 } else { 2 }
        };
        let seen: HashSet<Term> = triples(word).iter().filter_map(|t| self.triples.get(t)).flatten().copied().collect();
        let same_sound = self.sounds.get(&sound(word)).into_iter().flatten();
        let found: HashSet<Term> = seen.iter().filter(close).chain(same_sound).copied().collect();
        found.into_iter().filter(|t| !self.posts[*t as usize].is_empty()).map(|t| (t, ALIKE)).collect()
    }

    /// Up to five rare words from the names and aims of the first three hits.
    fn rare_words_of(&self, hits: &[Ranked], query: &Query) -> Vec<(Term, f64)> {
        let docs = hits.iter().take(3).filter_map(|h| self.docs[h.slot as usize].as_ref());
        let words: HashSet<String> = docs.flat_map(|d| [&d.key, &d.aim]).flat_map(|f| search_words(f)).collect();
        let new = words.iter().filter(|w| !query.words.contains(*w) && !is_stop_word(w));
        let mut terms: Vec<Term> = new.filter_map(|w| self.terms.get(w)).copied().collect();
        terms.sort_by_key(|t| (self.posts[*t as usize].len(), self.names[*t as usize].clone()));
        terms.into_iter().take(5).map(|t| (t, BORROWED)).collect()
    }
}

struct Ranked {
    slot: Slot,
    score: f64,
    /// How much of what was asked for stands in it, from 0 to 1.
    cover: f64,
}

/// What code has checked counts more, and what is old counts less.
fn worth(doc: &Doc, now: SystemTime) -> f64 {
    let days = now.duration_since(doc.at).map_or(0.0, |age| age.as_secs_f64() / 86_400.0);
    let fresh = 1.0 - 0.5 * (days / OLD_DAYS).min(1.0);
    if doc.checked { fresh * CHECKED } else { fresh }
}

#[derive(Debug, Default)]
struct Query {
    words: Vec<String>,
    /// `+word` and `"exact phrase"`: must be there.
    must: Vec<String>,
    /// `-word`: must not.
    not: Vec<String>,
}

impl Query {
    fn read(text: &str) -> Query {
        let mut out = Query::default();
        let mut wanted = Vec::new();
        // Every second piece stands between quotes.
        for (n, piece) in text.replace(['“', '”'], "\"").split('"').enumerate() {
            if n % 2 == 1 {
                wanted.extend(search_words(piece));
                out.must.push(piece.to_string());
                continue;
            }
            for word in piece.split_whitespace() {
                match (word.strip_prefix('+'), word.strip_prefix('-')) {
                    (Some(word), _) => {
                        wanted.extend(search_words(word));
                        out.must.push(word.to_string());
                    }
                    (_, Some(word)) => out.not.push(word.to_string()),
                    _ => wanted.extend(search_words(word)),
                }
            }
        }
        let empty = |w: &String| search_words(w).is_empty();
        out.must.retain(|w| !empty(w));
        out.not.retain(|w| !empty(w));
        // "What did I say about Priya" is a question about Priya.
        wanted.retain(|w| !is_stop_word(w));
        let mut seen = HashSet::new();
        wanted.retain(|w| seen.insert(w.clone()));
        out.words = wanted;
        out
    }

    fn allows(&self, doc: &Doc) -> bool {
        if self.must.is_empty() && self.not.is_empty() {
            return true;
        }
        let words = search_words(&doc.whole());
        let holds = |text: &String| {
            let phrase = search_words(text);
            words.windows(phrase.len()).any(|w| w == phrase)
        };
        self.must.iter().all(&holds) && !self.not.iter().any(holds)
    }
}

// ---------------------------------------------------------------- words

/// Letters and digits, and the signs that belong to a letter in Indian and other alphabets.
fn is_letter(c: char) -> bool {
    c.is_alphanumeric() || (matches!(u32::from(c), 0x0300..=0x036f | 0x0900..=0x0dff | 0x200c..=0x200d) && !matches!(c, '।' | '॥'))
}

/// Where the words of a text stand. `fine` also parts letters from digits, as in `Priya2026`.
fn pieces(text: &str, fine: bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut before: Option<char> = None;
    for (at, c) in text.char_indices() {
        if !is_letter(c) {
            before = None;
            continue;
        }
        let end = at + c.len_utf8();
        let joins = before.is_some_and(|b| !(b.is_lowercase() && c.is_uppercase()) && !(fine && b.is_ascii_digit() != c.is_ascii_digit()));
        match out.last_mut().filter(|_| joins) {
            Some(last) => last.end = end,
            None => out.push(at..end),
        }
        before = Some(c);
    }
    out
}

/// The words of a text as the index knows them: small letters, without the usual endings.
fn search_words(text: &str) -> Vec<String> {
    pieces(text, false).into_iter().map(|r| stem(&text[r].to_lowercase())).filter(|w| w != "s").collect()
}

/// The same without words that stand everywhere, to see whether two texts are about the same thing.
pub fn words_of(text: &str) -> Vec<String> {
    search_words(text).into_iter().filter(|w| !is_stop_word(w)).collect()
}

/// "invoices", "exported" and "saving" as "invoic", "export" and "sav". Both sides are cut the same way,
/// so it does not matter that this is no real word.
fn stem(word: &str) -> String {
    let long = |w: &str| w.chars().count() >= 3;
    if !word.is_ascii() || !long(word) {
        return word.to_string();
    }
    let word = word.strip_suffix('s').filter(|w| long(w) && !w.ends_with(['s', 'u', 'i'])).unwrap_or(word);
    let shorter = word.strip_suffix("ing").or_else(|| word.strip_suffix("ed")).filter(|w| long(w));
    let word = shorter.map_or(word, |w| {
        // "running": the last letter was doubled.
        let last = w.chars().last().unwrap_or_default();
        w.strip_suffix(last).filter(|shorter| shorter.ends_with(last) && !matches!(last, 'l' | 's')).unwrap_or(w)
    });
    word.strip_suffix('e').filter(|w| long(w)).unwrap_or(word).to_string()
}

/// Words that stand everywhere and mean nothing for a search. `word` is cut like all words of the index.
fn is_stop_word(word: &str) -> bool {
    static STOP: LazyLock<HashSet<String>> = LazyLock::new(|| {
        "a an the and or of to in into on at for with from by is are was were be it its this that these those i me my you your we our he she his her \
         they their what which who where when how why do does did can could will would should please about all any some say said tell know have has had \
         not no so as if then there"
            .split_whitespace()
            .map(stem)
            .collect()
    });
    STOP.contains(word)
}

/// Three letters in a row, with the start and the end of the word as letters of their own.
fn triples(word: &str) -> Vec<[char; 3]> {
    let letters: Vec<char> = std::iter::once(' ').chain(word.chars()).chain(std::iter::once(' ')).collect();
    letters.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

/// One spelling for what sounds the same: "Preeya" and "Priya", "Maja" and "Maya".
fn sound(word: &str) -> String {
    let mut text = word.to_string();
    for (from, to) in [("ph", "f"), ("ck", "k"), ("sh", "s"), ("th", "t"), ("ee", "i"), ("ea", "i"), ("ie", "i"), ("oo", "u"), ("ou", "u"), ("y", "i"), ("j", "i"), ("c", "k"), ("q", "k"), ("w", "v"), ("z", "s")] {
        text = text.replace(from, to);
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.ends_with(c) || (c == 'h' && !out.is_empty()) {
            continue;
        }
        out.push(c);
    }
    out
}

/// How many letters must be changed, added, left out or swapped to make one word the other.
fn slips(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 2 {
        return usize::MAX;
    }
    let mut rows = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            let mut least = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = least;
        }
    }
    rows[a.len()][b.len()]
}

/// A place as it may be written: "Excel 16.0" is also "excel", and `excel / budget.xlsx` is both.
fn spellings(place: &str) -> impl Iterator<Item = String> {
    place
        .split([';', '\n'])
        .flat_map(|p| p.split(" / "))
        .map(crate::fold::name)
        .flat_map(|p| {
            let without = p.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ' ')).to_string();
            [p, without]
        })
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .into_iter()
}

// ---------------------------------------------------------------- for "forget Priya"

/// Whether a text names this. Big and small letters are the same. "Ann" does not stand in "banana", but
/// "Priya" stands in `priya_sharma@example.com`, `D:\PriyaPhotos` and "Priya's".
pub fn mentions(text: &str, what: &str) -> bool {
    !places(text, what).is_empty()
}

/// The text without these words.
pub fn without(text: &str, words: &[String]) -> String {
    let mut gone: Vec<Range<usize>> = words.iter().flat_map(|w| places(text, w)).collect();
    gone.sort_by_key(|r| (r.start, r.end));
    let (mut out, mut at) = (String::new(), 0);
    for range in gone {
        if range.start >= at {
            out += &text[at..range.start];
            out += "[forgotten]";
        }
        at = at.max(range.end);
    }
    out + &text[at..]
}

fn places(text: &str, what: &str) -> Vec<Range<usize>> {
    let small = |text: &str, r: &Range<usize>| text[r.clone()].to_lowercase();
    let mut wanted: Vec<String> = pieces(what, true).iter().map(|r| small(what, r)).collect();
    if wanted.len() > 1 && wanted.last().is_some_and(|w| w == "s") {
        wanted.pop();
    }
    let all = pieces(text, true);
    let words: Vec<String> = all.iter().map(|r| small(text, r)).collect();
    if wanted.is_empty() || words.len() < wanted.len() {
        return Vec::new();
    }
    let mut out: Vec<Range<usize>> =
        words.windows(wanted.len()).enumerate().filter(|(_, w)| *w == wanted).map(|(n, _)| all[n].start..all[n + wanted.len() - 1].end).collect();
    // "priyasharma@example.com" is about Priya. In ordinary words a start alone proves nothing.
    if let [name] = &wanted[..]
        && name.chars().count() >= 5
    {
        let in_address = |r: &Range<usize>| {
            let start = text[..r.start].rfind(char::is_whitespace).map_or(0, |at| at + 1);
            let end = text[r.end..].find(char::is_whitespace).map_or(text.len(), |at| r.end + at);
            text[start..end].contains(['@', '\\', '/'])
        };
        out.extend(all.iter().zip(&words).filter(|(r, word)| *word != name && word.starts_with(name.as_str()) && in_address(r)).map(|(r, _)| r.clone()));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use super::*;

    const NOW: Duration = Duration::from_secs(1_798_086_600);

    fn doc(id: &str, kind: DocKind, fields: [&str; 4]) -> Doc {
        let [key, place, aim, rest] = fields.map(String::from);
        Doc { id: id.into(), kind, key, place, aim, rest, at: UNIX_EPOCH + NOW, checked: false }
    }

    fn library() -> Index {
        let mut index = Index::default();
        for d in [
            doc("f-1", DocKind::Fact, ["Priya email", "", "", "priya@example.com"]),
            doc("f-2", DocKind::Fact, ["Maya phone", "", "", "98765 43210"]),
            doc("d-1", DocKind::DeadEnd, ["C:\\Program Files", "notepad 11.2", "file is saved", "the folder cannot be written"]),
            doc("d-2", DocKind::DeadEnd, ["budget.xlsx", "excel 16.0", "export the sheet as pdf", "printer driver is missing"]),
            doc("t-1", DocKind::Task, ["", "excel", "put all invoices of 2026 into one sheet", "389 rows, saved as all.pdf"]),
            doc("c-1", DocKind::Recipe, ["", "excel", "export {sheet} as pdf", ""]),
        ] {
            index.put(d);
        }
        index
    }

    fn ids(index: &Index, query: &str) -> Vec<String> {
        index.find(query, UNIX_EPOCH + NOW, 5).into_iter().map(|h| h.id).collect()
    }

    #[test]
    fn the_right_thing_comes_first() {
        let index = library();
        for (query, first) in [
            ("Priya's email", "f-1"),
            ("what did I say about Maya", "f-2"),
            ("invoice sheet", "t-1"),
            ("exporting sheets", "c-1"),
            ("saving into program files", "d-1"),
            ("\"printer driver\"", "d-2"),
            ("export -recipe +budget", "d-2"),
            // Heard or typed wrong: the second round.
            ("Maja", "f-2"),
            ("Preeya email", "f-1"),
            ("pritner", "d-2"),
        ] {
            assert_eq!(ids(&index, query).first().map(String::as_str), Some(first), "{query}");
        }
        let line = &index.find("priya", UNIX_EPOCH + NOW, 1)[0].line;
        assert_eq!(line, "fact f-1: Priya email; priya@example.com");
    }

    #[test]
    fn nothing_is_a_normal_answer() {
        let index = library();
        for query in ["purple elephants", "", "\"\"", "-", "+", "+sheet +notepad", "\"sheet export\"", "the of and"] {
            assert_eq!(ids(&index, query), [""; 0], "{query}");
        }
        assert!(Index::default().find("anything", UNIX_EPOCH, 5).is_empty());
        assert!(!ids(&index, "sheet -budget").contains(&"d-2".to_string()));
    }

    #[test]
    fn checked_and_new_things_win() {
        let mut index = Index::default();
        let same = |id: &str, days: u64, checked| Doc { at: UNIX_EPOCH + NOW - Duration::from_secs(days * 86_400), checked, ..doc(id, DocKind::Task, ["", "", "make a video", ""]) };
        for d in [same("old", 400, false), same("new", 0, false), same("checked", 30, true)] {
            index.put(d);
        }
        assert_eq!(ids(&index, "video"), ["checked", "new", "old"]);
    }

    #[test]
    fn it_speaks_unasked_only_when_place_and_words_fit() {
        let mut index = library();
        let offer = |index: &Index, place: &str, words: &str| index.offer(place, words, UNIX_EPOCH + NOW).map(|h| h.id);
        assert_eq!(offer(&index, "excel 16.0", "export the budget as pdf, the printer hangs").as_deref(), Some("d-2"));
        assert_eq!(offer(&index, "excel", "make it blue"), None, "no word fits");
        assert_eq!(offer(&index, "excel", "excel printer"), None, "one word is not enough, and the name of the place is none");
        assert_eq!(offer(&index, "word", "printer driver missing"), None, "another program");
        assert_eq!(offer(&index, "", "printer driver missing"), None);
        for _ in 0..IGNORED {
            index.shown("d-2");
        }
        assert_eq!(offer(&index, "excel 16.0", "printer driver missing"), None, "shown five times and never used");
        assert_eq!(ids(&index, "printer driver").first().map(String::as_str), Some("d-2"), "but it can still be found");
        index.used("d-2", true);
        assert_eq!(offer(&index, "excel 16.0", "printer driver missing").as_deref(), Some("d-2"));
        (0..2).for_each(|_| index.used("d-2", false));
        assert_eq!((offer(&index, "excel 16.0", "printer driver missing"), index.times_used("d-2")), (None, 3), "it misleads");
    }

    #[test]
    fn an_index_that_changed_answers_like_a_new_one() {
        let mut index = library();
        for n in 0..50 {
            index.put(doc(&format!("x-{n}"), DocKind::Task, ["Priya", "excel", "noise to be removed", "invoice"]));
        }
        for n in 0..50 {
            index.remove(&format!("x-{n}"));
        }
        index.put(library().docs[0].clone().unwrap());
        for query in ["priya email", "excel sheet", "invoices 2026", "maja"] {
            let scores = |i: &Index| i.find(query, UNIX_EPOCH + NOW, 9).into_iter().map(|h| (h.id, (h.score * 1e6).round() as i64)).collect::<Vec<_>>();
            assert_eq!(scores(&index), scores(&library()), "{query}");
        }
        index.forget(&["priya".into()]);
        assert_eq!((index.len(), index.terms.keys().any(|t| t.contains("priya"))), (5, false));
        assert_eq!(ids(&index, "priya"), [""; 0]);
    }

    #[test]
    fn names_are_found_wherever_they_hide() {
        for text in ["Priya", "tell PRIYA now", "priya@example.com", "D:\\PriyaPhotos\\1.jpg", "Priya's", "priyasharma@x.in", "x_priya2026.pdf"] {
            assert!(mentions(text, "Priya") && mentions(text, "priya's"), "{text}");
            assert!(!mentions(&without(text, &["Priya".into()]), "Priya"), "{text}");
        }
        for (text, name) in [("a banana", "Ann"), ("Priyanka called", "Priya"), ("the annual plan", "Ann"), ("", "Priya"), ("Priya", "")] {
            assert!(!mentions(text, name), "{name} in {text}");
        }
        assert!(mentions("call 98765-43210 now", "98765 43210"));
        assert_eq!(without("mail Priya Sharma, then Priya", &["Priya Sharma".into(), "Priya".into()]), "mail [forgotten], then [forgotten]");
        assert!(mentions("आज प्रिया से बात", "प्रिया"));
    }

    #[test]
    fn many_documents_stay_quick() {
        // Not a measurement of the target of 10 ms: this build is not optimised and the PC is shared.
        // It only fails if something grows much faster than it should.
        let mut index = Index::default();
        for n in 0..3_000_u32 {
            let (a, b) = (n.wrapping_mul(2_654_435_761) % 977, n % 61);
            index.put(doc(&format!("t-{n}"), DocKind::Task, [&format!("person{a}"), "excel", &format!("report {b} for project{a}"), "saved and sent"]));
        }
        let start = Instant::now();
        assert!(!index.find("report for project12 saved", UNIX_EPOCH + NOW, 5).is_empty());
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    }

    /// Run by hand: `cargo test -p glider-mind --release find_time -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a rule: it needs an optimised build and a quiet PC"]
    fn find_time() {
        let mut index = Index::default();
        let start = Instant::now();
        for n in 0..50_000_u32 {
            let (a, b) = (n.wrapping_mul(2_654_435_761) % 9_973, n % 611);
            index.put(doc(&format!("t-{n}"), DocKind::Task, [&format!("person{a}"), "excel", &format!("report {b} for project{a}"), "saved and sent to the team"]));
        }
        println!("filled in {:?}", start.elapsed());
        for query in ["project12", "report for project12 saved", "projekt12 reprot"] {
            let start = Instant::now();
            let hits = index.find(query, UNIX_EPOCH + NOW, 5).len();
            println!("{query}: {hits} hits in {:?}", start.elapsed());
        }
    }
}

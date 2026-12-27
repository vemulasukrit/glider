//! Reads STL files, the text kind and the binary kind, as a heap of triangles.

use super::math::{V3, v3};

pub struct Soup {
    pub triangles: Vec<[V3; 3]>,
    /// How coarse the numbers in the file are: a point can be off by about this much
    /// only because of how it was written down. Everything that asks "is this the
    /// same place" is built on it.
    pub grain: f64,
}

pub fn read(bytes: &[u8]) -> Result<Soup, String> {
    let soup = if is_binary(bytes) { binary(bytes)? } else { text(&String::from_utf8_lossy(bytes))? };
    if soup.triangles.is_empty() {
        return Err("The STL file has no triangles in it. Nothing was exported: check that the object existed and was selected.".into());
    }
    if let Some(at) = soup.triangles.iter().position(|t| t.iter().any(|p| !p.dot(*p).is_finite())) {
        return Err(format!("Triangle {at} of the STL file has a number that is not a number."));
    }
    Ok(soup)
}

/// The first word is no proof: many programs start their binary files with "solid" too.
fn is_binary(bytes: &[u8]) -> bool {
    if declared(bytes).is_some_and(|n| 84 + 50 * n == bytes.len() as u64) {
        return true;
    }
    let start = &bytes[..bytes.len().min(2048)];
    let has = |word: &[u8]| start.windows(word.len()).any(|w| w.eq_ignore_ascii_case(word));
    !(start.trim_ascii_start().get(..5).is_some_and(|w| w.eq_ignore_ascii_case(b"solid")) && (has(b"facet") || has(b"endsolid")))
}

/// How many triangles a binary file says it has.
fn declared(bytes: &[u8]) -> Option<u64> {
    let count = bytes.get(80..84)?;
    Some(u32::from_le_bytes([count[0], count[1], count[2], count[3]]).into())
}

fn binary(bytes: &[u8]) -> Result<Soup, String> {
    let count = declared(bytes).ok_or("This is not an STL file: it is too short.")?;
    let there = (bytes.len() as u64 - 84) / 50;
    if there < count {
        return Err(format!("The STL file is cut off or is not an STL file: it says {count} triangles, but there is only room for {there}."));
    }
    let number = |b: &[u8]| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let point = |b: &[u8]| v3(number(&b[0..]), number(&b[4..]), number(&b[8..]));
    // Each triangle: its normal (not trusted, the order of the corners says the same),
    // three corners, and two spare bytes.
    let triangles: Vec<[V3; 3]> = bytes[84..].chunks_exact(50).take(count as usize).map(|t| [point(&t[12..]), point(&t[24..]), point(&t[36..])]).collect();
    let grain = reach(&triangles) * f64::from(f32::EPSILON);
    Ok(Soup { triangles, grain })
}

fn text(text: &str) -> Result<Soup, String> {
    let (mut triangles, mut corners) = (Vec::new(), Vec::new());
    let mut coarse = 0.0f64;
    let mut words = text.split_ascii_whitespace();
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("vertex") {
            let mut p = [0.0; 3];
            for number in &mut p {
                let word = words.next().unwrap_or("nothing");
                *number = word.parse().map_err(|_| format!("Triangle {} of the STL file has \"{word}\" where a number should be.", triangles.len()))?;
                coarse = coarse.max(last_place(word));
            }
            corners.push(v3(p[0], p[1], p[2]));
        } else if word.eq_ignore_ascii_case("endfacet") {
            let corner: [V3; 3] = corners
                .as_slice()
                .try_into()
                .map_err(|_| format!("Triangle {} of the STL file has {} corners instead of 3.", triangles.len(), corners.len()))?;
            triangles.push(corner);
            corners.clear();
        }
    }
    if !corners.is_empty() {
        return Err("The STL file is cut off in the middle of a triangle.".into());
    }
    let grain = coarse.max(reach(&triangles) * f64::from(f32::EPSILON));
    Ok(Soup { triangles, grain })
}

fn reach(triangles: &[[V3; 3]]) -> f64 {
    triangles.iter().flatten().fold(0.0, |most, p| most.max(p.reach()))
}

/// Half of the last written digit: "12.3456" can be off by 0.00005. Short numbers like
/// "15.5" are taken as exact, because longer ones next to them show the real limit.
fn last_place(word: &str) -> f64 {
    let (number, exponent) = match word.find(['e', 'E']) {
        Some(at) => (&word[..at], word[at + 1..].parse().unwrap_or(0)),
        None => (word, 0),
    };
    let digits = number.trim_start_matches(['-', '+', '0', '.']).chars().filter(char::is_ascii_digit).count();
    let decimals = number.split_once('.').map_or(0, |(_, d)| d.len() as i32);
    if digits < 5 { 0.0 } else { 0.5 * 10f64.powi(exponent - decimals) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "solid a\n facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 1.50000 0 0\n vertex 0 2.5e+01 0\n endloop\n endfacet\nendsolid a";

    fn as_binary(name: &[u8], triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
        let mut out = vec![0; 80];
        out[..name.len()].copy_from_slice(name);
        out.extend((triangles.len() as u32).to_le_bytes());
        for t in triangles {
            out.extend([0; 12]);
            out.extend(t.iter().flatten().flat_map(|n| n.to_le_bytes()));
            out.extend([0; 2]);
        }
        out
    }

    #[test]
    fn both_kinds_are_read() {
        let text = read(ONE.as_bytes()).unwrap();
        assert_eq!(text.triangles, [[v3(0.0, 0.0, 0.0), v3(1.5, 0.0, 0.0), v3(0.0, 25.0, 0.0)]]);
        // "solid facet" at the start of a binary file fools readers that only look there.
        let binary = as_binary(b"solid facet", &[[[0.0; 3], [1.5, 0.0, 0.0], [0.0, 25.0, 0.0]]]);
        assert_eq!(read(&binary).unwrap().triangles, text.triangles);
    }

    #[test]
    fn broken_files_say_what_is_wrong() {
        let error = |bytes: &[u8]| read(bytes).err().unwrap();
        let whole = as_binary(b"x", &[[[0.0; 3], [1.0; 3], [f32::NAN; 3]]]);
        assert!(error(&whole).contains("not a number"));
        assert!(error(&whole[..100]).contains("cut off"));
        assert!(error(b"hello").contains("too short"));
        assert!(error(b"solid a\nendsolid a").contains("no triangles"));
        assert!(error(ONE.replace("1.50000", "1,5").as_bytes()).contains("\"1,5\""));
        assert!(error(ONE.replace("vertex 0 0 0\n", "").as_bytes()).contains("2 corners"));
    }

    #[test]
    fn the_grain_follows_the_digits() {
        assert_eq!(last_place("15.5"), 0.0);
        assert!((last_place("12.3456") - 0.00005).abs() < 1e-15);
        assert!((last_place("-1.234560e+01") - 5e-6).abs() < 1e-15);
        assert_eq!(last_place("0.000000e+00"), 0.0);
    }
}

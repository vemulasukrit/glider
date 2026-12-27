//! A plain hand for signs and labels: every letter is a few strokes on a grid of 4 by 6.

/// Each pair of digits is a point, a space lifts the brush. The first digit is x (0 to 4), the second y (0 to 6).
const LETTERS: [(char, &str); 45] = [
    ('A', "002640 1232"),
    ('B', "00063645443303 3342413000"),
    ('C', "4536160501103041"),
    ('D', "00062645412000"),
    ('E', "46060040 0333"),
    ('F', "460600 0333"),
    ('G', "453616050110304143 2343"),
    ('H', "0006 4640 0343"),
    ('I', "2026 1636 1030"),
    ('J', "4641301001"),
    ('K', "0006 460340"),
    ('L', "060040"),
    ('M', "0006234640"),
    ('N', "00064046"),
    ('O', "163645413010010516"),
    ('P', "00063645443303"),
    ('Q', "163645413010010516 2240"),
    ('R', "00063645443303 2340"),
    ('S', "453616050413334241301001"),
    ('T', "0646 2620"),
    ('U', "060110304146"),
    ('V', "062046"),
    ('W', "0610233046"),
    ('X', "0046 0640"),
    ('Y', "0623 4623 2320"),
    ('Z', "06460040"),
    ('0', "163645413010010516"),
    ('1', "152620 1030"),
    ('2', "05163645440040"),
    ('3', "05163645443313 334241301001"),
    ('4', "30360242"),
    ('5', "460604334341301001"),
    ('6', "4536160501103041423303"),
    ('7', "064610"),
    ('8', "133344453616050413 133342413010010213"),
    ('9', "011030414536160504134344"),
    ('-', "1333"),
    ('.', "2021"),
    ('!', "2622 2120"),
    ('?', "05163645443322 2120"),
    ('&', "40051626150201102042"),
    ('\'', "2624"),
    (':', "2122 2425"),
    ('/', "0046"),
    ('+', "1333 2224"),
];

/// The strokes of a word around its own middle, in units of the height of a letter.
pub fn write(text: &str) -> Vec<Vec<[f32; 2]>> {
    let letters: Vec<char> = text.chars().flat_map(char::to_uppercase).take(48).collect();
    let step = 0.86;
    let start = -(letters.len() as f32 - 1.0) * step * 0.5 - 0.32;
    let mut out = Vec::new();
    for (i, c) in letters.iter().enumerate() {
        let Some((_, strokes)) = LETTERS.iter().find(|l| l.0 == *c) else { continue };
        for stroke in strokes.split(' ') {
            let d: Vec<f32> = stroke.chars().filter_map(|c| c.to_digit(10)).map(|x| x as f32).collect();
            let pts: Vec<[f32; 2]> = d.chunks_exact(2).map(|p| [start + i as f32 * step + p[0] * 0.16, p[1] / 6.0 - 0.5]).collect();
            if pts.len() > 1 {
                out.push(pts);
            }
        }
    }
    out
}

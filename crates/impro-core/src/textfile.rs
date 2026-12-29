//! Text files as bytes: the encodings impro opens, and files with two kinds of line ends.
//!
//! What is written back is what was read: the same encoding, and for every line that nobody
//! touched the same line end.
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// With a byte order mark in front.
    Utf8Bom,
    /// What `>` writes in Windows PowerShell.
    Utf16Le,
    Utf16Be,
    /// The one-byte encoding of older Windows programs in Western Europe and America.
    Windows1252,
}

/// Windows-1252 from 0x80 to 0x9F; the rest is the same as in Unicode. The five bytes without a
/// character stand for themselves, so that every file survives opening and saving.
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

fn to_1252(c: char) -> Option<u8> {
    match u32::from(c) {
        code @ (0..=0x7f | 0xa0..=0xff) => Some(code as u8),
        _ => WINDOWS_1252
            .iter()
            .position(|known| *known == c)
            .map(|at| 0x80 + at as u8),
    }
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
        }
    }

    /// The first character of `text` that this encoding does not have.
    pub fn lacks(self, text: &str) -> Option<char> {
        match self {
            Self::Windows1252 => text.chars().find(|c| to_1252(*c).is_none()),
            _ => None,
        }
    }

    /// `text` as bytes; a character that the encoding lacks becomes a question mark (see
    /// [`Self::lacks`]).
    pub fn encode(self, text: &str) -> Vec<u8> {
        let wide = |mark: [u8; 2], bytes: fn(u16) -> [u8; 2]| {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend(mark);
            out.extend(text.encode_utf16().flat_map(bytes));
            out
        };
        match self {
            Self::Utf8 => text.as_bytes().to_vec(),
            Self::Utf8Bom => [b"\xef\xbb\xbf", text.as_bytes()].concat(),
            Self::Utf16Le => wide([0xff, 0xfe], u16::to_le_bytes),
            Self::Utf16Be => wide([0xfe, 0xff], u16::to_be_bytes),
            Self::Windows1252 => text.chars().map(|c| to_1252(c).unwrap_or(b'?')).collect(),
        }
    }
}

fn wide(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
    char::decode_utf16(units)
        .map(|c| c.ok().filter(|c| *c != '\0'))
        .collect()
}

/// Whether bytes without a NUL are something else than text: data has control characters all over.
fn is_data(bytes: &[u8]) -> bool {
    let odd = |b: &&u8| matches!(b, 0..=7 | 0x0b | 0x0e..=0x19 | 0x1c..=0x1f | 0x7f);
    bytes.iter().filter(odd).count() * 50 > bytes.len()
}

/// The text of a file and its encoding, or `None` if it is not a text file.
pub fn decode(bytes: Vec<u8>) -> Option<(String, Encoding)> {
    if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        return Some((wide(rest, u16::from_le_bytes)?, Encoding::Utf16Le));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        return Some((wide(rest, u16::from_be_bytes)?, Encoding::Utf16Be));
    }
    if bytes.contains(&0) {
        return None;
    }
    if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        if let Ok(text) = std::str::from_utf8(rest) {
            return Some((text.to_owned(), Encoding::Utf8Bom));
        }
    }
    match String::from_utf8(bytes) {
        Ok(text) => Some((text, Encoding::Utf8)),
        Err(error) if is_data(error.as_bytes()) => None,
        Err(error) => {
            let text = error.as_bytes().iter().map(|b| match b {
                0x80..=0x9f => WINDOWS_1252[usize::from(b - 0x80)],
                b => char::from(*b),
            });
            Some((text.collect(), Encoding::Windows1252))
        }
    }
}

/// Which line ends of `text` are CR LF, one entry for each, if there are both kinds.
pub fn mixed_line_ends(text: &str) -> Option<Vec<bool>> {
    let bytes = text.as_bytes();
    let ends: Vec<bool> = (0..bytes.len())
        .filter(|at| bytes[*at] == b'\n')
        .map(|at| at > 0 && bytes[at - 1] == b'\r')
        .collect();
    (ends.contains(&true) && ends.contains(&false)).then_some(ends)
}

/// `text`, which has only LF, with the line ends `ends`.
pub fn with_line_ends(text: &str, ends: &[bool]) -> String {
    let mut out = String::with_capacity(text.len() + ends.len());
    let mut ends = ends.iter();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push_str(if ends.next() == Some(&true) {
                "\r\n"
            } else {
                "\n"
            });
        }
        out.push_str(line);
    }
    out
}

/// The line ends for `new`, made from `old` with its line ends `ends`: lines that are still there
/// keep theirs, also when their text changed, and a new line gets that of the line before it.
pub fn keep_line_ends(old: &str, ends: &[bool], new: &str) -> Vec<bool> {
    let lines = |text: &'_ str| text.matches('\n').count();
    let was: Vec<&str> = old.split('\n').take(ends.len()).collect();
    let is: Vec<&str> = new.split('\n').take(lines(new)).collect();
    let mut found: Vec<Option<bool>> = vec![None; is.len()];
    let mut open = vec![(0..was.len(), 0..is.len())];
    while let Some((mut a, mut b)) = open.pop() {
        while !a.is_empty() && !b.is_empty() && was[a.start] == is[b.start] {
            found[b.start] = Some(ends[a.start]);
            a.start += 1;
            b.start += 1;
        }
        while !a.is_empty() && !b.is_empty() && was[a.end - 1] == is[b.end - 1] {
            a.end -= 1;
            b.end -= 1;
            found[b.end] = Some(ends[a.end]);
        }
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let mut from = (a.start, b.start);
        for (at, to) in anchors(&was, a.clone(), &is, b.clone()) {
            found[to] = Some(ends[at]);
            open.push((from.0..at, from.1..to));
            from = (at + 1, to + 1);
        }
        if from != (a.start, b.start) {
            open.push((from.0..a.end, from.1..b.end));
        } else if a.len() == b.len() {
            // The same lines with other text.
            for (at, to) in a.zip(b) {
                found[to] = Some(ends[at]);
            }
        }
    }
    let crlf = ends.iter().filter(|crlf| **crlf).count() * 2 > ends.len();
    let mut last = found.iter().flatten().next().copied().unwrap_or(crlf);
    found
        .into_iter()
        .map(|end| {
            last = end.unwrap_or(last);
            last
        })
        .collect()
}

/// Lines that both ranges have exactly once, in the same order in both (the longest such row).
fn anchors(
    was: &[&str],
    a: std::ops::Range<usize>,
    is: &[&str],
    b: std::ops::Range<usize>,
) -> Vec<(usize, usize)> {
    // Line -> where it is in each range; `None` when it is there more than once.
    let mut seen: HashMap<&str, [Option<usize>; 2]> = HashMap::new();
    let mut twice: HashMap<&str, [bool; 2]> = HashMap::new();
    for (side, (lines, range)) in [(was, a), (is, b.clone())].into_iter().enumerate() {
        for at in range {
            let place = &mut seen.entry(lines[at]).or_default()[side];
            if place.replace(at).is_some() {
                twice.entry(lines[at]).or_default()[side] = true;
            }
        }
    }
    // Longest increasing subsequence: the end of the best row of each length.
    let mut rows: Vec<usize> = Vec::new();
    let mut pairs: Vec<(usize, usize, Option<usize>)> = Vec::new();
    for to in b {
        let Some([Some(at), Some(_)]) = seen.get(is[to]).copied() else {
            continue;
        };
        if twice.contains_key(is[to]) {
            continue;
        }
        let length = rows.partition_point(|row| pairs[*row].0 < at);
        let before = length.checked_sub(1).map(|row| rows[row]);
        pairs.push((at, to, before));
        if length < rows.len() {
            rows[length] = pairs.len() - 1;
        } else {
            rows.push(pairs.len() - 1);
        }
    }
    let mut out = Vec::new();
    let mut next = rows.last().copied();
    while let Some(index) = next {
        let (at, to, before) = pairs[index];
        out.push((at, to));
        next = before;
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_comes_back_as_it_was() {
        let text = "na\u{ef}ve \u{20ac}5 \u{201c}x\u{201d}\n";
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Windows1252,
        ] {
            assert_eq!(encoding.lacks(text), None);
            let bytes = encoding.encode(text);
            assert_eq!(decode(bytes), Some((text.to_owned(), encoding)));
        }
        let every: Vec<u8> = (0x20..=0xff).collect();
        let (text, encoding) = decode(every.clone()).unwrap();
        assert_eq!(encoding, Encoding::Windows1252);
        assert_eq!(encoding.encode(&text), every);
        assert_eq!(encoding.lacks("a\u{2192}b"), Some('\u{2192}'));
        assert_eq!(decode(Vec::new()), Some((String::new(), Encoding::Utf8)));
    }

    #[test]
    fn data_is_not_text() {
        for bytes in [
            b"a\0b".to_vec(),
            // Half a character, a lone surrogate, a NUL.
            b"\xff\xfea\0b".to_vec(),
            b"\xff\xfe\x00\xd8".to_vec(),
            b"\xff\xfea\0\0\0".to_vec(),
            // The start of a compressed file.
            b"\x1f\x8b\x08\x08\x5a\xf1\x02\x65\x02\x03x\x9c\xcb\x48".to_vec(),
        ] {
            assert_eq!(decode(bytes.clone()), None, "{bytes:?}");
        }
    }

    #[test]
    fn lines_keep_their_ends() {
        // "|" stands for CR LF and "/" for LF.
        let split = |text: &str| -> (String, Vec<bool>) {
            let ends = text.chars().filter(|c| "|/".contains(*c));
            let ends = ends.map(|c| c == '|').collect();
            (text.replace(['|', '/'], "\n"), ends)
        };
        for (old, new, expected) in [
            ("a|b/c|", "a\nb\nc\n", "a|b/c|"),
            // Changed, added and removed lines leave the others alone.
            ("a|b/c|d/", "a\nB\nc\nd\n", "a|B/c|d/"),
            ("a|b/c|d/", "a\nb\nnew\nc\nd\n", "a|b/new/c|d/"),
            ("a|b/c|d/", "new\na\nb\nc\nd\n", "new|a|b/c|d/"),
            ("a|b/c|d/", "a\nd\n", "a|d/"),
            ("a|b/c|d/", "", ""),
            // Changes in two places: what lies between them is not touched.
            (
                "1|2/3|4/5|6/7|8/",
                "1\nx\n3\n4\n5\n6\ny\n8\n",
                "1|x/3|4/5|6/y|8/",
            ),
            // Lines that are there twice.
            ("{|}/{|}/x|", "{\n}\n{\nin\n}\nx\n", "{|}/{|in|}/x|"),
            ("a|b/", "a\nb\nc", "a|b/c"),
        ] {
            let (was, ends) = split(old);
            let kept = keep_line_ends(&was, &ends, new);
            let shown = with_line_ends(new, &kept)
                .replace("\r\n", "|")
                .replace('\n', "/");
            assert_eq!(shown, expected, "{old} -> {new:?}");
        }
        assert_eq!(mixed_line_ends("a\r\nb\n"), Some(vec![true, false]));
        assert_eq!(mixed_line_ends("a\r\nb\r\n"), None);
        assert_eq!(mixed_line_ends("a\nb\n"), None);
    }

    #[test]
    fn moved_lines_find_the_longest_common_row() {
        let old = "a\nb\nc\nd\ne\n";
        let ends = [true, false, true, false, true];
        // "e" went to the top: a to d keep theirs.
        assert_eq!(
            keep_line_ends(old, &ends, "e\na\nb\nc\nd\n")[1..],
            [true, false, true, false]
        );
        // "a" went to the end: b to e keep theirs.
        assert_eq!(
            keep_line_ends(old, &ends, "b\nc\nd\ne\na\n")[..4],
            [false, true, false, true]
        );
    }
}

//! Unicode text rules matching the source application's casefold/printable checks.
use unicode_casefold::UnicodeCaseFold;
use unicode_general_category::{get_general_category, GeneralCategory as C};
pub fn casefold(value: &str) -> String {
    value.case_fold().collect()
}
pub fn is_printable(c: char) -> bool {
    c == ' '
        || !matches!(
            get_general_category(c),
            C::Control
                | C::Format
                | C::Surrogate
                | C::PrivateUse
                | C::Unassigned
                | C::LineSeparator
                | C::ParagraphSeparator
                | C::SpaceSeparator
        )
}
/// A number with the word for the things it counts: "1 result", "2 results".
pub fn count(number: usize, one: &str) -> String {
    let more = if number == 1 { "" } else { "s" };
    format!("{number} {one}{more}")
}
/// `text` for a label that wraps: a path in it can break behind its separators, and not right behind
/// the drive (`C:`). The marks that say so are invisible.
pub fn wrappable(text: &str) -> String {
    const JOIN: char = '\u{2060}';
    const BREAK: char = '\u{200b}';
    let mut out = String::with_capacity(text.len() + 16);
    let mut before = [' '; 2];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        let next = chars.peek().copied().unwrap_or(' ');
        let separator = |c: char| matches!(c, '/' | '\\');
        let drive = before[1].is_ascii_alphabetic() && !before[0].is_alphanumeric();
        if c == ':' && drive && separator(next) {
            out.push(JOIN);
        } else if separator(c) && !separator(next) && !next.is_whitespace() && before[1] != ':' {
            out.push(BREAK);
        }
        before = [before[1], c];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{count, wrappable};

    #[test]
    fn one_thing_has_no_plural() {
        assert_eq!(count(0, "file"), "0 files");
        assert_eq!(count(1, "file"), "1 file");
        assert_eq!(count(2, "file name result"), "2 file name results");
    }

    #[test]
    fn paths_break_behind_separators_and_not_behind_the_drive() {
        let shown = |text: &str| {
            wrappable(text)
                .replace('\u{2060}', "+")
                .replace('\u{200b}', "|")
        };
        assert_eq!(
            shown(r"Cannot save C:\Users\me\a.txt: no"),
            r"Cannot save C:+\Users\|me\|a.txt: no"
        );
        assert_eq!(shown("/home/me/a b"), "/|home/|me/|a b");
        assert_eq!(shown(r"\\server\share"), r"\\|server\|share");
        assert_eq!(shown("Note: this / that"), "Note: this / that");
    }
}

//! Ctrl+/: how comments look in each language, and lines that become comments and back.
use std::path::Path;

/// What stands before and behind a commented line, or `None` for a file without comments.
pub(crate) fn marks(language: &str, path: &Path) -> Option<(&'static str, &'static str)> {
    let lower = |part: Option<&std::ffi::OsStr>| {
        part.map(|p| p.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let (name, extension) = (lower(path.file_name()), lower(path.extension()));
    Some(match language {
        "Python" | "Shell Script" | "TOML" | "YAML" | "Ruby" | "Perl" | "Dockerfile"
        | "Makefile" | "CMake" => ("#", ""),
        "Rust" | "JavaScript" | "TypeScript" | "JavaScript React" | "TypeScript React" | "SCSS"
        | "Sass" | "C" | "C++" | "Go" | "Java" | "PHP" => ("//", ""),
        "SQL" | "Lua" => ("--", ""),
        "CSS" => ("/*", "*/"),
        "HTML" | "XML" | "Markdown" => ("<!--", "-->"),
        "INI" if extension == "ini" => (";", ""),
        "INI" => ("#", ""),
        // Plain JSON has none; these files are read by programs that allow them.
        "JSON" if extension == "jsonc" || name.starts_with("tsconfig") => ("//", ""),
        "JSON" => return None,
        _ => match extension.as_str() {
            "cs" | "swift" | "kt" | "kts" | "scala" | "dart" | "m" | "mm" | "groovy" | "gradle"
            | "zig" | "proto" | "less" | "fs" | "fsx" | "glsl" | "hlsl" | "wgsl" | "json5" => {
                ("//", "")
            }
            "ps1" | "psm1" | "psd1" | "r" | "jl" | "nix" | "tf" | "graphql" | "gql" | "awk"
            | "tcl" | "ex" | "exs" | "cr" | "nim" | "coffee" | "properties" | "desktop"
            | "service" => ("#", ""),
            "hs" | "elm" | "ada" | "adb" | "ads" | "vhd" | "vhdl" => ("--", ""),
            "bat" | "cmd" => ("rem", ""),
            "vb" | "vbs" | "bas" => ("'", ""),
            "tex" | "sty" | "cls" | "bib" | "erl" | "hrl" => ("%", ""),
            "clj" | "cljs" | "edn" | "el" | "lisp" | "scm" | "asm" | "s" | "reg" => (";", ""),
            "vue" | "svelte" => ("<!--", "-->"),
            _ if [
                ".gitignore",
                ".gitattributes",
                ".dockerignore",
                ".editorconfig",
            ]
            .contains(&name.as_str()) =>
            {
                ("#", "")
            }
            _ => return None,
        },
    })
}

/// Why nothing happens in such a file.
pub(crate) fn missing(language: &str, path: &Path) -> String {
    if language == "JSON" {
        return "JSON has no comments.".into();
    }
    match path.extension() {
        Some(extension)
            if !["txt", "log"]
                .iter()
                .any(|e| extension.eq_ignore_ascii_case(e)) =>
        {
            format!(
                "impro does not know how comments look in .{} files.",
                extension.to_string_lossy()
            )
        }
        _ => "Plain text has no comments.".into(),
    }
}

/// Make every line that is not blank a comment, or plain text again if they all are comments.
/// Also returns how many characters more the lines have at their ends (fewer, if negative).
pub(crate) fn toggle(text: &str, open: &str, close: &str) -> (String, isize) {
    let tail = if close.is_empty() {
        0
    } else {
        close.chars().count() as isize + 1
    };
    // "rem" is a word: "remove" does not start with one.
    let word = open.ends_with(char::is_alphabetic);
    let opened = |line: &str| {
        let head = line.get(..open.len())?;
        let rest = &line[open.len()..];
        (head.eq_ignore_ascii_case(open) && !(word && rest.starts_with(char::is_alphanumeric)))
            .then(|| rest.to_owned())
    };
    let is_comment = |line: &str| {
        let line = line.trim();
        opened(line).is_some_and(|rest| rest.ends_with(close))
    };
    let mut filled = text.split('\n').filter(|line| !line.trim().is_empty());
    let uncomment = text.split('\n').any(|line| !line.trim().is_empty()) && filled.all(is_comment);
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let prefix = crate::file::leading_whitespace(line);
            let body = &line[prefix.len()..];
            if body.trim().is_empty() {
                return line.to_owned();
            }
            if uncomment {
                let rest = opened(body).unwrap_or_default();
                let rest = rest.strip_prefix(' ').unwrap_or(&rest);
                let rest = if close.is_empty() {
                    rest
                } else {
                    let rest = rest.trim_end();
                    let rest = rest.strip_suffix(close).unwrap_or(rest);
                    rest.strip_suffix(' ').unwrap_or(rest)
                };
                format!("{prefix}{rest}")
            } else if close.is_empty() {
                format!("{prefix}{open} {body}")
            } else {
                format!("{prefix}{open} {body} {close}")
            }
        })
        .collect();
    (lines.join("\n"), if uncomment { -tail } else { tail })
}

/// Make lines Python comments or plain text again.
pub fn toggle_comments(text: &str) -> String {
    toggle(text, "#", "").0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_comments_and_come_back() {
        for (open, close, plain, commented) in [
            ("#", "", "a\n\n  b", "# a\n\n  # b"),
            ("//", "", "\tlet a;", "\t// let a;"),
            ("--", "", "select 1", "-- select 1"),
            ("/*", "*/", "a {}\n  b {}", "/* a {} */\n  /* b {} */"),
            ("<!--", "-->", "<p>x</p>", "<!-- <p>x</p> -->"),
            ("rem", "", "echo hi\nremove x", "rem echo hi\nrem remove x"),
        ] {
            let (text, tail) = toggle(plain, open, close);
            assert_eq!(text, commented);
            let (back, less) = toggle(&text, open, close);
            assert_eq!((back.as_str(), less), (plain, -tail));
        }
        // One line that is no comment: all become comments.
        assert_eq!(toggle("// a\nb", "//", "").0, "// // a\n// b");
        assert_eq!(toggle("//a\n  //b", "//", "").0, "a\n  b");
        assert_eq!(toggle("REM a", "rem", "").0, "a");
        assert_eq!(toggle("remove", "rem", "").0, "rem remove");
        assert_eq!(toggle("\n", "//", "").0, "\n");
    }

    #[test]
    fn languages_have_their_own_marks() {
        for (path, expected) in [
            ("a.js", Some("//")),
            ("a.rs", Some("//")),
            ("a.py", Some("#")),
            ("Dockerfile", Some("#")),
            ("a.sql", Some("--")),
            ("a.css", Some("/*")),
            ("a.html", Some("<!--")),
            ("a.cs", Some("//")),
            ("a.ps1", Some("#")),
            ("a.bat", Some("rem")),
            ("setup.ini", Some(";")),
            ("nginx.conf", Some("#")),
            (".gitignore", Some("#")),
            ("tsconfig.json", Some("//")),
            ("package.json", None),
            ("a.txt", None),
            ("a.xyz", None),
        ] {
            let language = crate::highlight::language_name(path, "");
            let marks = marks(language, Path::new(path));
            assert_eq!(marks.map(|m| m.0), expected, "{path}");
        }
    }
}

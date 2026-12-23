//! impro is drawn as flat boxes. This reads the complete stylesheet, every crate's part of it
//! included, so a rounded corner or a soft shadow cannot slip back in through one of them.
mod common;
use common::*;
use impro_core::themes;

/// The declarations of a stylesheet, as (selector, property, value).
fn declarations(css: &str) -> Vec<(String, String, String)> {
    let mut text = String::new();
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        text.push_str(&rest[..start]);
        rest = rest[start..].split_once("*/").map_or("", |(_, tail)| tail);
    }
    text.push_str(rest);
    let mut found = Vec::new();
    for rule in text.split('}') {
        let Some((selector, body)) = rule.split_once('{') else {
            continue;
        };
        for declaration in body.split(';') {
            if let Some((property, value)) = declaration.split_once(':') {
                let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
                found.push((words(selector), words(property), words(value)));
            }
        }
    }
    found
}
/// Split at the commas outside parentheses.
fn list(value: &str) -> Vec<String> {
    let (mut parts, mut depth) = (vec![String::new()], 0);
    for c in value.chars() {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if c == ',' && depth == 0 {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts.iter().map(|part| part.trim().to_owned()).collect()
}
/// The blur of one shadow: its third length.
fn blur(shadow: &str) -> f64 {
    let lengths: Vec<f64> = shadow
        .split_whitespace()
        .filter_map(|word| word.trim_end_matches("px").parse().ok())
        .collect();
    lengths.get(2).copied().unwrap_or(0.0)
}

#[test]
fn test_no_stylesheet_rounds_a_corner_or_softens_a_shadow() {
    run(|| {
        impro::style::init();
        impro::welcome::init();
        for theme in themes::themes() {
            let css = declarations(&impro_ui::style::build_css(theme));
            assert!(css.len() > 500, "the whole stylesheet was read");
            for (selector, property, value) in &css {
                let rule = format!("{}: {selector} {{ {property}: {value} }}", theme.id);
                if property.ends_with("radius") && selector != "radio" {
                    assert_eq!(value.trim_end_matches("px"), "0", "{rule}");
                }
                if property.ends_with("shadow") {
                    assert!(list(value).iter().all(|s| blur(s) == 0.0), "{rule}");
                }
                // A gradient of one colour is a flat tint over the background.
                if let Some((_, stops)) = value.split_once("linear-gradient(") {
                    let stops = list(stops.trim_end_matches(')'));
                    assert!(
                        stops
                            .iter()
                            .all(|s| s.trim_end_matches(')') == stops[0].trim_end_matches(')')),
                        "{rule}"
                    );
                }
            }
        }
    });
}

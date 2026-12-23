#!/usr/bin/env python3
"""Copies the colours of the IDE's themes into the website.

    python scripts/website-themes.py            writes website/themes.js
    python scripts/website-themes.py --check    fails when it is out of date

The website looks like the IDE because it uses the same colours: run this after a change to
crates/impro-core/src/themes.json. The colours that website/style.css starts with are those of
impro Dark, and are checked as well.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Name of the CSS variable -> where the theme has it.
UI = {
    "bg": "bg", "side": "sidebar_bg", "panel": "panel_bg", "line": "border", "fg": "foreground",
    "muted": "muted", "faint": "faint", "accent": "accent", "accent-text": "accent_text",
    "accent-fg": "accent_fg", "over": "overlay", "warn": "warning", "danger": "danger",
    "new": "git_new", "mod": "git_modified", "efg": "editor_fg", "sel": "editor_selection",
    "cursor": "cursor",
}
CHROME = {"gutter": "gutter_fg", "gutter-on": "gutter_fg_active", "here": "current_line_bg"}
SYNTAX = ["comment", "doc", "string", "number", "keyword", "constant", "class", "function",
          "property", "heading", "link"]
ANSI = {"red": 1, "green": 2, "yellow": 3, "blue": 4}
# impro's own themes come first on the page, then the others as the IDE lists them.
FIRST = ["impro-dark", "impro-light", "impro-midnight", "impro-ember", "impro-paper", "one-dark"]


def colours(theme):
    found = {name: theme["ui"][key] for name, key in UI.items()}
    found.update({name: theme["chrome"][key] for name, key in CHROME.items()})
    found.update({f"t-{name}": theme["syntax"][name][0] for name in SYNTAX})
    found.update({name: theme["terminal"]["ansi"][index] for name, index in ANSI.items()})
    return {name: colour.lower() for name, colour in found.items()}


def table(themes):
    order = {theme: place for place, theme in enumerate(FIRST)}
    rows = []
    for theme in sorted(themes, key=lambda t: order.get(t["id"], len(order))):
        values = " ".join(colour.lstrip("#") for colour in colours(theme).values())
        rows.append(f'    ["{theme["id"]}", "{theme["name"]}", {int(theme["dark"])}, "{values}"],\n')
    names = " ".join(colours(themes[0]))
    return f'const THEME_COLOURS = "{names}".split(" ");\nconst THEMES = [\n{"".join(rows)}].map('


def main():
    themes = json.loads((ROOT / "crates/impro-core/src/themes.json").read_text(encoding="utf-8"))
    script = ROOT / "website/themes.js"
    before = script.read_text(encoding="utf-8")
    after = re.sub(r"const THEME_COLOURS = .*?\n\]\.map\(", lambda _: table(themes), before, flags=re.S)
    css = (ROOT / "website/style.css").read_text(encoding="utf-8")
    dark = colours(next(theme for theme in themes if theme["id"] == FIRST[0]))
    wrong = [name for name, colour in dark.items() if f"--{name}: {colour};" not in css]
    if wrong:
        sys.exit(f"website/style.css: not the colours of impro Dark: {', '.join(wrong)}")
    if "--check" in sys.argv[1:]:
        if before != after:
            sys.exit("website/themes.js is out of date: run scripts/website-themes.py")
    elif before != after:
        script.write_text(after, encoding="utf-8", newline="\n")
        print("website/themes.js written")
    print(f"{len(themes)} themes up to date")


if __name__ == "__main__":
    main()

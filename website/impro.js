// The Impro window of this page: the IDE's interface rebuilt for the browser, over the small project in
// orbit.js. The project's code really runs, in a worker. Nothing is sent anywhere; only the update icon
// asks GitHub for the newest version, as it does in the IDE.
"use strict";
(() => {
const win = document.getElementById("impro");
if (!win) return;
// The version that this page offers, from its download link.
const VERSION = (/impro-(.+)-x64-setup\.exe$/.exec(document.querySelector('a[href$="-x64-setup.exe"]')?.href) || ["", "1.0.1"])[1];
const SVG = "http://www.w3.org/2000/svg";
const calm = matchMedia("(prefers-reduced-motion: reduce)");
// Where a finger points, text fields are not focused unasked: that would open the keyboard.
const touch = matchMedia("(pointer: coarse)");
const narrow = () => win.clientWidth <= 860;
const roomy = () => win.clientWidth > 1080; // for the graph beside the code
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** An element: el("button.row", { title: "x", onclick: f }, "text", child). */
function el(spec, props, ...children) {
    const [tag, ...classes] = spec.split(".");
    const node = document.createElement(tag);
    if (classes.length) node.className = classes.join(" ");
    if (tag === "button") node.type = "button";
    for (const [key, value] of Object.entries(props || {})) {
        if (value === undefined || value === null || value === false) continue;
        if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
        else node.setAttribute(key, value === true ? "" : value);
    }
    node.append(...children.filter((child) => child !== null && child !== undefined));
    return node;
}
function svg(tag, props, ...children) {
    const node = document.createElementNS(SVG, tag);
    for (const [key, value] of Object.entries(props || {})) node.setAttribute(key, value);
    node.append(...children);
    return node;
}
const icon = (name) => svg("svg", { class: "i", "aria-hidden": "true" }, svg("use", { href: "#i-" + name }));
const iconButton = (name, label, onclick, spec = "button") => el(spec, { title: label, "aria-label": label, onclick }, icon(name));

// --- The files ------------------------------------------------------------------------------------

/** path -> its text in the editor, as saved, and in the last commit (null for a new file). */
const files = new Map();
for (const [path, text] of Object.entries(ORBIT.files)) {
    files.set(path, { text, saved: text, head: path in ORBIT.head ? ORBIT.head[path] : text });
}
const nameOf = (path) => path.slice(path.lastIndexOf("/") + 1);
const folderOf = (path) => path.slice(0, Math.max(0, path.lastIndexOf("/")));
const bare = (path) => nameOf(path).replace(/(.)\.[^.]+$/, "$1");
const isMarkdown = (path) => path.endsWith(".md");
const byName = (a, b) => a.localeCompare(b, "en", { sensitivity: "base" });
const NOTES = ".impro/Notes";

/** Against the last commit: "new", "mod" or "", which are also the classes that colour a name. */
function gitStatus(path) {
    const file = files.get(path);
    return file.head === null ? "new" : file.saved !== file.head ? "mod" : "";
}
/** The path that `to` means in the file `from`. */
function resolve(from, to) {
    const parts = folderOf(from) ? folderOf(from).split("/") : [];
    for (const part of to.split("/")) {
        if (part === "..") parts.pop();
        else if (part !== "." && part !== "") parts.push(part);
    }
    return parts.join("/");
}
/** The file that a [[wikilink]] means: by its whole name, else a note without its ending. */
function findNote(link) {
    const wanted = link.split("|")[0].split("#")[0].trim().toLowerCase();
    const all = [...files.keys()];
    return all.find((path) => nameOf(path).toLowerCase() === wanted) || all.find((path) => isMarkdown(path) && bare(path).toLowerCase() === wanted);
}
/** The files that a file links to or imports. */
function linksOf(path) {
    const { text } = files.get(path);
    const found = new Set();
    const add = (target) => files.has(target) && target !== path && found.add(target);
    if (isMarkdown(path)) {
        const prose = text.replace(/```[\s\S]*?```/g, "");
        for (const [, name] of prose.matchAll(/\[\[([^\]\n]+)\]\]/g)) add(findNote(name));
        for (const [, href] of prose.matchAll(/\]\(([^)\s]+)\)/g)) if (!/^[a-z]+:/i.test(href)) add(resolve(path, href));
    } else if (path.endsWith(".js")) {
        for (const [, , to] of text.matchAll(/\b(?:from|import)\s*\(?\s*(["'])(\.[^"'\n]+)\1/g)) add(resolve(path, to));
    }
    return [...found];
}

// --- Colours for code -----------------------------------------------------------------------------

const GRAMMARS = {
    js: {
        kinds: ["doc", "comment", "string", "keyword", "constant", "class", "number", "function"],
        rule: /(\/\*\*[\s\S]*?(?:\*\/|$))|(\/\*[\s\S]*?(?:\*\/|$)|\/\/[^\n]*)|("(?:\\.|[^"\\\n])*"?|'(?:\\.|[^'\\\n])*'?|`(?:\\.|[^`\\])*`?)|\b(import|export|from|for|of|if|else|return|while|do|switch|case|break|continue|new|throw|try|catch|finally|await|async|in|typeof|const|let|var|function|class|extends|default)\b|\b(true|false|null|undefined)\b|\b(Math|console|Number|String|Object|Array|JSON|Date|Map|Set|Promise)\b|\b(\d+(?:\.\d+)?)\b|([A-Za-z_$][\w$]*)(?=\s*\()/g,
    },
    json: { kinds: ["property", "string", "constant", "number"], rule: /("(?:\\.|[^"\\\n])*")(?=\s*:)|("(?:\\.|[^"\\\n])*"?)|\b(true|false|null)\b|(-?\b\d+(?:\.\d+)?)\b/g },
    md: { kinds: ["heading", "string", "link", "keyword", "comment"], rule: /^(#{1,6} .*)$|(`[^`\n]+`|^```[\s\S]*?^```)|(\[\[[^\]\n]+\]\]|\[[^\]\n]+\]\([^)\n]+\))|^(\s*- (?:\[[ x]\] )?)|(\|)/gm },
    sh: { kinds: ["comment", "string"], rule: /(#[^\n]*)|("[^"\n]*"?|'[^'\n]*'?)/g },
};
/** `text` with its words in the colours of the theme. */
function highlight(text, language) {
    const grammar = GRAMMARS[language];
    const out = document.createDocumentFragment();
    let done = 0;
    for (const match of grammar ? text.matchAll(grammar.rule) : []) {
        const kind = match.slice(1).findIndex((part) => part !== undefined);
        if (kind < 0 || !match[0]) continue;
        out.append(text.slice(done, match.index), el("span.t-" + grammar.kinds[kind], null, match[0]));
        done = match.index + match[0].length;
    }
    out.append(text.slice(done));
    return out;
}
const languageOf = (path) => path.slice(path.lastIndexOf(".") + 1);

// --- The frame ------------------------------------------------------------------------------------

const shown = { side: true, terminal: true, git: false, graph: true };
let full = null; // the pane that covers the others
const side = el("div.side");
const tabBar = el("div.tabs", { role: "group", "aria-label": "Open files" });
const page = el("div.page");
const dock = el("div.dock");
const mid = el("div.mid", null, tabBar, page, dock);
const panes = {};

function pane(key, title, spec, body) {
    const grow = iconButton("expand", "Fullscreen", () => { full = full === key ? null : key; layout(); });
    const node = el(spec, { "aria-label": title, role: "group" },
        el("div.pane-head", null, el("span", null, title), grow, iconButton("close-ring", "Close", () => show(key, false))), body);
    panes[key] = node;
    return node;
}
/** Open or close the explorer ("side") or a pane. */
function show(key, on = true) {
    shown[key] = on;
    if (!on && full === key) full = null;
    layout();
}
function layout() {
    side.hidden = !shown.side;
    dock.hidden = !shown.terminal && !shown.git;
    for (const [key, node] of Object.entries(panes)) {
        node.hidden = !shown[key];
        node.classList.toggle("full", full === key);
    }
    graph.wake();
}

// --- Boxes that lie over the window: menus, palette, updates -----------------------------------------

let box = null; // { node, from }
function closeBox(giveBack = false) {
    if (!box) return;
    const { node, from } = box;
    box = null;
    if (from) from.setAttribute("aria-expanded", "false");
    node.remove();
    if (giveBack && from) from.focus({ preventScroll: true });
}
function openBox(node, from) {
    const same = box && from && box.from === from;
    closeBox();
    if (same) return false;
    box = { node, from };
    if (from) from.setAttribute("aria-expanded", "true");
    win.append(node);
    return true;
}
document.addEventListener("pointerdown", (event) => {
    if (box && !box.node.contains(event.target) && !(box.from && box.from.contains(event.target))) closeBox();
});

const MENUS = {
    File: () => [["Quick Switcher…", "Ctrl+P", () => palette("files")], ["Save", "Ctrl+S", () => save()], ["Save All", "Shift+Ctrl+S", saveAll]],
    View: () => [
        ["Command Palette…", "Shift+Ctrl+P", () => palette("commands")],
        ["Terminal Below", "Ctrl+`", () => show("terminal", !shown.terminal)],
        ["Toggle Terminal Fullscreen", "Shift+Ctrl+F11", fullTerminal],
        ["Toggle Explorer Sidebar", "Ctrl+B", () => show("side", !shown.side)],
        ["Search in Files", "Shift+Ctrl+F", () => startSearch()],
        ["Graph view", "Ctrl+Shift+G", () => show("graph", !shown.graph)],
        ["Git graph", "Ctrl+Alt+H", () => showGit(!shown.git)],
    ],
    Notes: () => [["New note", "", newNote], [notesOpen ? "Hide notes" : "Show notes", "", () => { notesOpen = !notesOpen; show("side"); renderSide(); }]],
};
const menuBar = el("div.menus", null, ...Object.keys(MENUS).map((name) => el("button", { "aria-haspopup": "true", "aria-expanded": "false", onclick: (e) => openMenu(name, e.currentTarget),
    onpointerenter: (e) => { if (box && box.from && menuBar.contains(box.from) && box.from !== e.currentTarget) openMenu(name, e.currentTarget); } }, name)));
function openMenu(name, from) {
    const list = el("div.menu", { "aria-label": name, onkeydown: (event) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (!step) return;
        event.preventDefault();
        const all = [...list.children];
        all[(all.indexOf(document.activeElement) + step + all.length) % all.length].focus();
    } }, ...MENUS[name]().map(([label, keys, run]) => el("button", { onclick: () => { closeBox(); run(); } }, label, el("span", null, keys))));
    if (!openBox(list, from)) return;
    list.style.left = from.offsetLeft + "px";
    list.style.top = "31px";
    list.firstChild.focus({ preventScroll: true });
}

const COMMANDS = [
    ["File: Quick Switcher", "Ctrl+P", () => palette("files")], ["File: Save", "Ctrl+S", () => save()], ["File: Save All", "Ctrl+Shift+S", saveAll],
    ["View: Terminal Below", "Ctrl+`", () => show("terminal", !shown.terminal)], ["View: Toggle Terminal Fullscreen", "Ctrl+Shift+F11", fullTerminal],
    ["View: Toggle Explorer Sidebar", "Ctrl+B", () => show("side", !shown.side)], ["View: Search in Files", "Ctrl+Shift+F", () => startSearch()],
    ["Graph view: Open graph view", "Ctrl+Shift+G", () => show("graph")], ["Git graph: Open git graph", "Ctrl+Alt+H", () => showGit(true)],
    ["Markdown: Toggle Markdown preview", "", () => toggleSource()], ["Theme: Next theme", "", () => chooseTheme(THEMES[(THEMES.indexOf(theme) + 1) % THEMES.length].id)],
    ["Updates: Check for updates", "", () => updates()],
];
/** The letters of `query` in `text`, in order, as a label with those letters bold; null when they are not there. */
function fuzzy(text, query) {
    const label = el("span");
    let from = 0;
    for (const letter of query.toLowerCase().replace(/\s/g, "")) {
        const at = text.toLowerCase().indexOf(letter, from);
        if (at < 0) return null;
        label.append(text.slice(from, at), el("b", null, text[at]));
        from = at + 1;
    }
    label.append(text.slice(from));
    return label;
}
function palette(kind) {
    const choices = kind === "files" ? [...files.keys()].map((path) => [path, "", () => open(path, { pin: true, focus: true })]) : COMMANDS;
    let at = 0;
    let hits = [];
    const list = el("ul", { role: "listbox", id: "palette-list", "aria-label": "Matches" });
    const choose = (index) => { const hit = hits[index]; closeBox(); if (hit) hit[2](); };
    const mark = () => [...list.children].forEach((item, i) => {
        item.setAttribute("aria-selected", String(i === at));
        if (i === at) { list.scrollTop = Math.min(item.offsetTop - list.offsetTop, Math.max(list.scrollTop, item.offsetTop - list.offsetTop + item.offsetHeight - list.clientHeight)); input.setAttribute("aria-activedescendant", item.id); }
    });
    const fill = () => {
        hits = [];
        const items = [];
        for (const choice of choices) {
            const label = fuzzy(choice[0], input.value);
            if (!label) continue;
            const index = hits.push(choice) - 1;
            items.push(el("li", { role: "option", id: "palette-" + index, onclick: () => choose(index), onpointermove: () => { if (at !== index) { at = index; mark(); } } }, label, choice[1] ? el("span", null, choice[1]) : null));
        }
        list.replaceChildren(...items);
        at = 0;
        mark();
    };
    const input = el("input", { placeholder: kind === "files" ? "Find a file…" : "Select a command…", "aria-label": kind === "files" ? "Quick Switcher" : "Command Palette", role: "combobox", "aria-controls": "palette-list", "aria-expanded": "true", autocomplete: "off", spellcheck: "false", oninput: fill,
        onkeydown: (event) => {
            const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
            if (step && hits.length) { event.preventDefault(); at = (at + step + hits.length) % hits.length; mark(); }
            else if (event.key === "Enter") { event.preventDefault(); choose(at); }
        } });
    openBox(el("div.palette", { role: "dialog", "aria-label": kind === "files" ? "Quick Switcher" : "Command Palette" }, input, list, el("p", null, "↑↓ to navigate   ↵ to use   esc to dismiss")));
    fill();
    input.focus({ preventScroll: true });
}

// The update icon asks GitHub, as the IDE does when it is clicked.
const RELEASES = "https://github.com/LesToqz/impro/releases/latest";
function newer(version, than) {
    const parse = (text) => { const m = /^(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.?(\d+))?$/.exec(text); return m && [+m[1], +m[2], +m[3], m[4] ? ["alpha", "beta", "rc"].indexOf(m[4]) : 3, +(m[5] || 0)]; };
    const [a, b] = [parse(version), parse(than)];
    if (!a || !b) return false;
    const i = a.findIndex((n, at) => n !== b[at]);
    return i >= 0 && a[i] > b[i];
}
const updateButton = iconButton("refresh", "Check for updates", () => updates());
function updates() {
    const heading = el("span");
    const text = el("p", { "aria-live": "polite" });
    const again = el("button", { onclick: ask }, "Try again");
    const close = iconButton("close", "Close", () => closeBox(true));
    const node = el("div.update", { role: "dialog", "aria-label": "Updates" }, el("div", null, el("h3", null, heading, close), text),
        el("footer", null, el("a", { href: RELEASES, target: "_blank", rel: "noopener" }, icon("share"), "What's new"), again));
    async function ask() {
        heading.textContent = "Checking for updates";
        text.className = "";
        text.textContent = "Asking GitHub for the newest version…";
        again.disabled = true;
        try {
            const answer = await fetch("https://api.github.com/repos/LesToqz/impro/releases/latest", { signal: AbortSignal.timeout(15000) });
            if (!answer.ok) throw new Error(String(answer.status));
            const version = String((await answer.json()).tag_name).replace(/^v/, "");
            if (newer(version, VERSION)) {
                heading.textContent = `impro ${version} is available`;
                text.textContent = `This page shows ${VERSION}. The newest version is on GitHub.`;
                updateButton.classList.add("lit");
                updateButton.firstChild.firstChild.setAttribute("href", "#i-download");
            } else {
                heading.textContent = "You're up to date";
                text.replaceChildren("No new updates found.", el("b", null, "Version " + VERSION));
            }
        } catch {
            heading.textContent = "Could not check for updates";
            text.className = "wrong";
            text.textContent = "GitHub did not answer. Check the internet connection and try again.";
        }
        again.disabled = false;
    }
    if (openBox(node, updateButton)) ask();
}

function maximise() {
    const max = win.classList.toggle("max");
    document.documentElement.style.overflow = max ? "hidden" : "";
    maxButton.replaceChildren(icon(max ? "window-restore" : "window-maximize"));
    maxButton.title = max ? "Restore" : "Maximize";
    maxButton.setAttribute("aria-label", maxButton.title);
    graph.wake();
}
const maxButton = iconButton("window-maximize", "Maximize", maximise);
const bar = el("div.bar", { ondblclick: (e) => { if (!e.target.closest("button")) maximise(); } }, menuBar,
    el("div.buttons", null, updateButton, el("span", { "aria-hidden": "true" }, icon("window-minimize")), maxButton, el("span", { "aria-hidden": "true" }, icon("window-close"))));

// --- Explorer, notes and search -----------------------------------------------------------------------

const openFolders = new Set(["src"]);
let notesOpen = true;
const search = { on: false, matchCase: false, regex: false };

function childrenOf(folder) {
    const folders = new Set();
    const own = [];
    for (const path of files.keys()) {
        if (folder && !path.startsWith(folder + "/")) continue;
        const rest = folder ? path.slice(folder.length + 1) : path;
        const slash = rest.indexOf("/");
        if (slash < 0) own.push(path);
        else folders.add((folder ? folder + "/" : "") + rest.slice(0, slash));
    }
    return { folders: [...folders].sort(byName), own: own.sort(byName) };
}
/** A folder has the colour of the strongest change in it. */
function folderStatus(folder) {
    const all = [...files.keys()].filter((path) => !folder || path.startsWith(folder + "/")).map(gitStatus);
    return all.includes("mod") ? "mod" : all.includes("new") ? "new" : "";
}
const GLYPHS = { js: "js", json: "braces", md: "book", gitignore: "git" };
function rows(folder, depth) {
    const { folders, own } = childrenOf(folder);
    const out = [];
    for (let path of folders) {
        // A folder that holds only one folder shares its row.
        for (let inner = childrenOf(path); inner.folders.length === 1 && !inner.own.length; inner = childrenOf(path)) path = inner.folders[0];
        const on = openFolders.has(path);
        out.push(el("button.row", { style: `--d:${depth}`, "aria-expanded": String(on), onclick: () => { if (!openFolders.delete(path)) openFolders.add(path); renderSide(); } },
            icon(on ? "folder-open" : "folder"), el("span", { class: folderStatus(path) }, folder ? path.slice(folder.length + 1) : path)));
        if (on) out.push(...rows(path, depth + 1));
    }
    for (const path of own) {
        out.push(el("button.row", { style: `--d:${depth}`, "aria-current": active && active.path === path ? "true" : null, onclick: () => open(path), ondblclick: () => open(path, { pin: true, focus: true }) },
            icon(GLYPHS[languageOf(path)] || "file"), el("span", { class: gitStatus(path) }, nameOf(path))));
    }
    return out;
}

const findInput = el("input", { placeholder: "Search in files", "aria-label": "Search in files", autocomplete: "off", spellcheck: "false", oninput: () => renderFound() });
const caseButton = el("button.first", { title: "Match case", "aria-pressed": "false", onclick: () => flip("matchCase", caseButton) }, "Aa");
const regexButton = el("button", { title: "Regular expression", "aria-pressed": "false", onclick: () => flip("regex", regexButton) }, ".*");
const findBar = el("div.find", null, iconButton("search", "Close the search", () => stopSearch()), findInput, caseButton, regexButton);
const treeBox = el("div.tree");
function flip(key, button) {
    search[key] = !search[key];
    button.setAttribute("aria-pressed", String(search[key]));
    renderFound();
}
function startSearch(query) {
    search.on = true;
    if (query !== undefined) findInput.value = query;
    show("side");
    renderSide();
    if (query !== undefined && touch.matches) return;
    findInput.focus({ preventScroll: true });
    findInput.select();
}
function stopSearch() {
    search.on = false;
    findInput.value = "";
    renderSide();
}
function renderSide() {
    const name = el("span", { class: folderStatus("") }, "orbit");
    const head = search.on ? el("div.side-head", null, findBar) : el("div.side-head", null, icon("folder-open"), name, iconButton("search", "Search in files", () => startSearch()));
    if (search.on) renderFound();
    else { treeBox.className = "tree"; const at = treeBox.scrollTop; treeBox.replaceChildren(...rows("", 0)); treeBox.scrollTop = at; }
    const notes = [...files.keys()].filter((path) => folderOf(path) === NOTES).sort(byName);
    const focused = document.activeElement === findInput;
    side.replaceChildren(head, treeBox,
        el("div.notes-head", null, el("button", { "aria-expanded": String(notesOpen), onclick: () => { notesOpen = !notesOpen; renderSide(); } }, icon(notesOpen ? "chevron-down" : "chevron-right"), "Notes", el("span", null, String(notes.length))),
            el("button", { title: "New note", "aria-label": "New note", style: "margin-left:auto", onclick: newNote }, icon("plus"))),
        notesOpen ? el("div.notes-list", null, ...notes.map((path) => el("button", { "aria-current": active && active.path === path ? "true" : null, onclick: () => open(path) }, icon("note"), bare(path)))) : null || "");
    if (focused) findInput.focus({ preventScroll: true });
}
function renderFound() {
    treeBox.className = "tree found";
    const query = findInput.value;
    if (!query) return treeBox.replaceChildren(el("p", null, "Type to search every file."));
    let rule;
    try {
        rule = new RegExp(search.regex ? query : query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), search.matchCase ? "g" : "gi");
    } catch {
        return treeBox.replaceChildren(el("p", null, "This is not a valid pattern."));
    }
    const out = [];
    let count = 0;
    let hits = 0;
    const paths = [...files.keys()].sort(byName);
    if (active && active.path) paths.unshift(...paths.splice(paths.indexOf(active.path), 1));
    for (const path of paths) {
        const lines = files.get(path).text.split("\n");
        const found = [];
        lines.forEach((line, number) => {
            for (const match of line.matchAll(rule)) {
                if (!match[0]) continue;
                const before = line.slice(0, match.index).trimStart();
                found.push(el("button", { onclick: () => open(path, { line: number, select: [match.index, match.index + match[0].length] }) }, el("i", null, String(number + 1)),
                    before.length > 14 ? "…" + before.slice(-12) : before, el("mark", null, match[0]), line.slice(match.index + match[0].length)));
            }
        });
        if (!found.length) continue;
        count += found.length;
        hits += 1;
        out.push(el("div", null, icon(GLYPHS[languageOf(path)] || "file"), nameOf(path), el("span", null, String(found.length) + (active && active.path === path ? " · current file" : folderOf(path) ? " " + folderOf(path) : ""))), ...found);
    }
    treeBox.replaceChildren(el("p", { role: "status" }, count ? `${count} ${count === 1 ? "result" : "results"} in ${hits} ${hits === 1 ? "file" : "files"}` : "No results"), ...out);
}
function newNote() {
    let name = "Untitled";
    for (let i = 2; files.has(`${NOTES}/${name}.md`); i++) name = `Untitled ${i}`;
    files.set(`${NOTES}/${name}.md`, { text: `# ${name}\n\n`, saved: `# ${name}\n\n`, head: null });
    notesOpen = true;
    open(`${NOTES}/${name}.md`, { pin: true, line: 2 });
    graph.read();
    git.render();
}

// --- Tabs and pages ---------------------------------------------------------------------------------

let tabs = []; // { path, pinned, source, scroll } or { commit, scroll }
let active = null;

/** Open a file. Without `pin` it takes the place of the last file that was only looked at. */
function open(path, { pin = false, line, select, focus = false } = {}) {
    if (!files.has(path)) return;
    let tab = tabs.find((t) => t.path === path);
    if (!tab) {
        tab = { path, pinned: pin, source: false };
        const looked = tabs.findIndex((t) => t.path && !t.pinned);
        if (looked >= 0 && !pin) tabs[looked] = tab;
        else tabs.push(tab);
    }
    tab.pinned ||= pin;
    if (line !== undefined) tab.source = true;
    if (narrow()) { shown.side = false; shown.graph = false; layout(); }
    activate(tab);
    const input = page.querySelector("textarea");
    if (line !== undefined && input) {
        const start = files.get(path).text.split("\n").slice(0, line).join("\n").length + (line ? 1 : 0);
        input.setSelectionRange(start + (select ? select[0] : 0), start + (select ? select[1] : 0));
        if (!touch.matches) input.focus({ preventScroll: true });
        page.firstChild.scrollTop = Math.max(0, line * 19.2 - page.clientHeight / 2 + 20);
    } else if (focus && input && !touch.matches) input.focus({ preventScroll: true });
}
function openCommit(id) {
    let tab = tabs.find((t) => t.commit === id);
    if (!tab) tabs.push(tab = { commit: id, pinned: true });
    if (full === "git") full = null;
    layout();
    activate(tab);
}
function activate(tab) {
    if (active && page.firstChild) active.scroll = page.firstChild.scrollTop;
    active = tab;
    renderTabs();
    renderPage();
    renderSide();
    graph.draw();
    git.render();
}
function closeTab(tab) {
    const at = tabs.indexOf(tab);
    tabs.splice(at, 1);
    if (active === tab) { page.replaceChildren(); activate(tabs[at] || tabs[at - 1] || null); } else renderTabs();
}
function renderTabs() {
    tabBar.replaceChildren(...tabs.map((tab) => {
        const file = tab.path && files.get(tab.path);
        const node = el("div.tab", null, el("button", { "aria-current": tab === active ? "true" : null, title: tab.path || "Commit " + tab.commit, onclick: () => activate(tab), ondblclick: () => { tab.pinned = true; renderTabs(); } },
            tab.commit ? icon("clock") : null, tab.commit || nameOf(tab.path)), iconButton("close", "Close " + (tab.commit || nameOf(tab.path)), () => closeTab(tab), "button.shut"));
        node.classList.toggle("open", tab === active);
        node.classList.toggle("preview", !tab.pinned);
        node.classList.toggle("unsaved", Boolean(file) && file.text !== file.saved);
        if (tab === active) requestAnimationFrame(() => { const end = node.offsetLeft + node.offsetWidth - tabBar.offsetLeft; if (end > tabBar.scrollLeft + tabBar.clientWidth) tabBar.scrollLeft = end - tabBar.clientWidth; else tabBar.scrollLeft = Math.min(tabBar.scrollLeft, node.offsetLeft - tabBar.offsetLeft); });
        return node;
    }));
}
function renderPage() {
    if (!active) return page.replaceChildren(startPage());
    if (active.commit) page.replaceChildren(commitPage(active.commit));
    else if (isMarkdown(active.path)) {
        const label = active.source ? "Show the preview" : "Show the source";
        page.replaceChildren(active.source ? editor(active) : markdown(active), iconButton(active.source ? "code" : "eye", label, () => toggleSource(), "button.toggle"));
    } else page.replaceChildren(editor(active));
    page.firstChild.scrollTop = active.scroll || 0;
}
function toggleSource() {
    if (!active || !active.path || !isMarkdown(active.path)) return;
    active.source = !active.source;
    active.scroll = 0;
    renderPage();
}
function startPage() {
    const entry = (label, keys, run) => el("button", { onclick: run, style: "display:flex;justify-content:space-between;width:300px;padding:5px 0;font-size:14px" }, label, el("span", { style: "color:var(--muted)" }, keys));
    return el("div", { style: "display:grid;place-content:center" }, el("p", { style: "margin-bottom:10px;color:var(--muted)" }, "Start"), entry("Quick Switcher", "Ctrl+P", () => palette("files")), entry("Command Palette", "Ctrl+Shift+P", () => palette("commands")), entry("New Note", "", newNote));
}

function save(path = active && active.path) {
    const file = path && files.get(path);
    if (!file || file.text === file.saved) return;
    file.saved = file.text;
    renderTabs();
    renderSide();
    git.render();
}
function saveAll() {
    for (const path of files.keys()) save(path);
}
let later = 0;
/** The text of a file was edited. The graph follows a moment later, as in the IDE. */
function edited(tab) {
    tab.pinned = true;
    renderTabs();
    clearTimeout(later);
    later = setTimeout(() => graph.read(), 400);
}

function editor(tab) {
    const file = files.get(tab.path);
    const numbers = el("div.ed-lines", { "aria-hidden": "true" });
    const paper = el("pre", { "aria-hidden": "true" });
    const here = el("div.ed-here");
    const input = el("textarea", { wrap: "off", spellcheck: "false", autocapitalize: "off", autocomplete: "off", autocorrect: "off", "aria-label": tab.path, "aria-describedby": "leave-editor" });
    input.value = file.text;
    let line = -1;
    let leaving = false;
    const mark = () => {
        const now = input.value.slice(0, input.selectionStart).split("\n").length - 1;
        if (now === line) return;
        numbers.children[line]?.classList.remove("on");
        numbers.children[now]?.classList.add("on");
        line = now;
        here.style.setProperty("--at", now);
    };
    const paint = () => {
        paper.replaceChildren(highlight(input.value, languageOf(tab.path)), "\n");
        const count = input.value.split("\n").length;
        while (numbers.children.length > count) numbers.lastChild.remove();
        while (numbers.children.length < count) numbers.append(el("div", null, String(numbers.children.length + 1)));
        mark();
    };
    const insert = (text) => { if (!document.execCommand("insertText", false, text)) { input.setRangeText(text, input.selectionStart, input.selectionEnd, "end"); input.dispatchEvent(new Event("input")); } };
    input.addEventListener("input", () => { file.text = input.value; paint(); edited(tab); });
    for (const type of ["keyup", "click", "focus", "select"]) input.addEventListener(type, mark);
    input.addEventListener("keydown", (event) => {
        // Tab indents. Escape before it lets Tab leave the editor, for everyone who works by keyboard.
        if (event.key === "Escape") { leaving = true; return; }
        if (event.key === "Tab" && !leaving && !event.shiftKey && !event.ctrlKey && !event.altKey) { event.preventDefault(); insert("    "); }
        else if (event.key === "Enter" && !event.ctrlKey) {
            const before = input.value.slice(0, input.selectionStart);
            const indent = /^ */.exec(before.slice(before.lastIndexOf("\n") + 1))[0] + (/[{([]\s*$/.test(before) ? "    " : "");
            if (indent) { event.preventDefault(); insert("\n" + indent); }
        }
        if (event.key !== "Tab" && event.key !== "Shift") leaving = false;
    });
    paint();
    return el("div.ed", null, el("span.unseen", { id: "leave-editor" }, "Tab indents. To leave the editor, press Escape, then Tab."), numbers, el("div.ed-body", null, here, paper, input));
}

// --- Markdown ---------------------------------------------------------------------------------------

function inline(text, from) {
    const out = [];
    let done = 0;
    for (const match of text.matchAll(/`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*|\[\[([^\]]+)\]\]|\[([^\]]+)\]\(([^)\s]+)\)/g)) {
        out.push(text.slice(done, match.index));
        done = match.index + match[0].length;
        const [, code, bold, slanted, wiki, label, href] = match;
        if (code) out.push(el("code", null, code));
        else if (bold) out.push(el("b", null, bold));
        else if (slanted) out.push(el("em", null, slanted));
        else if (wiki) out.push(link(wiki.split("|").pop(), findNote(wiki)));
        else if (/^https?:/.test(href)) out.push(el("a", { href, target: "_blank", rel: "noopener" }, label));
        else out.push(link(label, resolve(from, href)));
    }
    out.push(text.slice(done));
    return out;
}
const link = (label, path) => files.has(path) ? el("button.link", { title: path, onclick: () => open(path) }, label) : el("span", null, label);

/** The finished page of a Markdown file. Ticking a to-do changes the file. */
function markdown(tab) {
    const file = files.get(tab.path);
    const lines = file.text.split("\n");
    const out = el("div.md", { tabindex: "0", role: "document", "aria-label": nameOf(tab.path) });
    const cells = (line) => line.trim().replace(/^\||\|$/g, "").split("|").map((cell) => cell.trim());
    for (let i = 0; i < lines.length; i++) {
        const line = lines[i];
        const heading = /^(#{1,6}) (.*)/.exec(line);
        if (!line.trim()) continue;
        if (heading) out.append(el("h" + Math.min(6, heading[1].length + 2), null, // below the page's own headings
             ...inline(heading[2], tab.path)));
        else if (line.startsWith("```")) {
            const language = line.slice(3).trim();
            const code = [];
            for (i++; i < lines.length && !lines[i].startsWith("```"); i++) code.push(lines[i]);
            out.append(el("pre", null, el("span", null, language || "text"), highlight(code.join("\n"), language)));
        } else if (line.trim().startsWith("|") && /^\s*\|[\s:|-]+$/.test(lines[i + 1] || "")) {
            const table = el("table", null, el("tr", null, ...cells(line).map((cell) => el("th", null, ...inline(cell, tab.path)))));
            for (i += 2; i < lines.length && lines[i].trim().startsWith("|"); i++) table.append(el("tr", null, ...cells(lines[i]).map((cell) => el("td", null, ...inline(cell, tab.path)))));
            i--;
            out.append(table);
        } else if (/^- /.test(line)) {
            const list = el("ul");
            for (; i < lines.length && /^- /.test(lines[i]); i++) {
                const task = /^- \[([ x])\] (.*)/.exec(lines[i]);
                if (!task) { list.append(el("li", null, ...inline(lines[i].slice(2), tab.path))); continue; }
                const [at, done] = [i, task[1] === "x"];
                list.className = "tasks";
                const tick = el("button", { role: "checkbox", "aria-checked": String(done), "aria-label": task[2].replace(/[[\]*`]/g, ""), onclick: () => {
                    lines[at] = lines[at].replace(/\[[ x]\]/, done ? "[ ]" : "[x]");
                    file.text = lines.join("\n");
                    active.scroll = out.scrollTop;
                    renderPage();
                    edited(tab);
                    page.querySelectorAll(".tasks button[role=checkbox]")[[...out.querySelectorAll("[role=checkbox]")].indexOf(tick)]?.focus({ preventScroll: true });
                } }, done ? icon("check") : null);
                list.append(el(done ? "li.done" : "li", null, tick, el("span", null, ...inline(task[2], tab.path))));
            }
            i--;
            out.append(list);
        } else {
            // This line in any case, then the ones after it until something else begins.
            const text = el("p", null, ...inline(line, tab.path));
            while (i + 1 < lines.length && lines[i + 1].trim() && !/^(#{1,6} |- |```|\s*\|)/.test(lines[i + 1])) text.append(el("br"), ...inline(lines[++i], tab.path));
            out.append(text);
        }
    }
    return out;
}

// --- Running the project ------------------------------------------------------------------------------

/** A module as the body of a function: it takes its imports with `take` and returns its exports. */
function asFunction(path) {
    const needs = []; // [path, as written]
    const out = [];
    const pairs = (list) => list.split(",").map((one) => one.trim().split(/\s+as\s+/)).filter(([name]) => name);
    const lines = (text) => "\n".repeat(text.split("\n").length - 1); // so that the others keep their numbers
    const code = files.get(path).saved
        .replace(/^[ \t]*import\b\s*(?:(\w+)\s*,?\s*)?(?:\*\s*as\s+(\w+)|\{([^}]*)\})?\s*(?:from\s*)?(["'])([^"'\n]+)\4;?/gm, (whole, one, all, some, quote, to) => {
            const from = resolve(path, to);
            needs.push([from, to]);
            const wanted = [...(one ? [["default", one]] : []), ...pairs(some || "")];
            const taken = `take(${JSON.stringify([from, to, wanted.map(([name]) => name)])})`;
            const names = `{ ${wanted.map(([name, as = name]) => `${name}: ${as}`).join(", ")} }`;
            return (all ? `const ${all} = ${taken};` : wanted.length ? `const ${names} = ${taken};` : "") + lines(whole);
        })
        .replace(/^([ \t]*)export\s+default\s+/gm, (whole, space) => { out.push(["_default", "default"]); return space + "const _default = "; })
        .replace(/^([ \t]*)export\s+((?:async\s+)?function\*?|class|const|let|var)(\s+)([\w$]+)/gm, (whole, space, kind, gap, name) => { out.push([name]); return space + kind + gap + name; })
        .replace(/^[ \t]*export\s*\{([^}]*)\};?/gm, (whole, list) => { out.push(...pairs(list)); return lines(whole); });
    return [`"use strict";${code}\n;return { ${out.map(([name, as = name]) => `${as}: ${name}`).join(", ")} };`, needs];
}
// What the worker does with the modules, which come in the order they have to run.
const WORKER = `const text = (v) => typeof v === "string" ? v : v instanceof Error ? String(v) : typeof v === "object" ? JSON.stringify(v) : String(v);
let lines = 0; // counted here: code that prints without end would flood the page before it could stop it
for (const name of ["log", "info", "warn", "error"]) console[name] = (...all) => {
    if (++lines <= 400) postMessage({ line: all.map(text).join(" "), wrong: name === "error" });
    else if (lines === 401) postMessage({ end: true, problem: "Stopped after 400 lines." });
};
onmessage = async ({ data }) => {
    const Module = (async () => {}).constructor;
    const made = {};
    const take = ([from, to, names]) => {
        const lost = names.find((name) => !(name in made[from]));
        if (lost) throw new SyntaxError("The module '" + to + "' does not provide an export named '" + lost + "'");
        return made[from];
    };
    let at = "";
    try {
        for (const [path, code] of data) { at = path; made[path] = await new Module("take", code)(take); }
        postMessage({ end: true });
    } catch (error) {
        postMessage({ end: true, problem: at + ": " + error });
    }
};`;
/** Run a file of the project, with what it imports, in a worker. Calls `print` for every line. */
function run(path, print) {
    const modules = [];
    const state = new Map();
    const add = (file, written, from) => {
        if (state.get(file) === "added") return;
        if (!files.has(file)) throw new Error(`Cannot find module '${written}'${from ? ` imported from ${from}` : ""}`);
        if (state.has(file)) throw new Error(`${file} imports itself, which this page cannot run`);
        state.set(file, "open");
        const [code, needs] = asFunction(file);
        for (const [to, as] of needs) add(to, as, file);
        state.set(file, "added");
        modules.push([file, code]);
    };
    return new Promise((done) => {
        let worker;
        let timer = 0;
        const end = (problem) => {
            clearTimeout(timer);
            if (worker) { worker.onmessage = null; worker.terminate(); }
            if (problem) print(problem, "red");
            done(!problem);
        };
        try {
            add(path, path);
            const url = URL.createObjectURL(new Blob([WORKER], { type: "text/javascript" }));
            worker = new Worker(url);
            URL.revokeObjectURL(url);
        } catch (error) {
            return end("Error: " + error.message);
        }
        worker.onmessage = ({ data }) => {
            if (data.end) end(data.problem);
            else print(data.line, data.wrong ? "red" : "");
        };
        worker.onerror = (event) => end(event.message || "This browser cannot run the project.");
        worker.postMessage(modules);
        timer = setTimeout(() => end("Stopped after 3 seconds."), 3000);
    });
}

// --- Terminal -----------------------------------------------------------------------------------------

/** The lines that differ between two texts, as [mark, line] with mark " ", "-" or "+". */
function compare(before, after) {
    const [a, b] = [before.split("\n"), after.split("\n")];
    const best = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
    for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) best[i][j] = a[i] === b[j] ? best[i + 1][j + 1] + 1 : Math.max(best[i + 1][j], best[i][j + 1]);
    const out = [];
    let [i, j] = [0, 0];
    while (i < a.length || j < b.length) {
        if (i < a.length && j < b.length && a[i] === b[j]) { out.push([" ", a[i]]); i++; j++; }
        else if (j >= b.length || (i < a.length && best[i + 1][j] >= best[i][j + 1])) out.push(["-", a[i++]]);
        else out.push(["+", b[j++]]);
    }
    return out;
}

const terminal = (() => {
    const out = el("div.term-out", { role: "log", "aria-label": "Terminal output" });
    const prompt = () => [el("span.blue", null, "orbit"), " $ "];
    const input = el("input", { "aria-label": "Terminal, type a command such as npm start", autocomplete: "off", autocapitalize: "off", spellcheck: "false" });
    const form = el("form", { onsubmit: (event) => { event.preventDefault(); const line = input.value; input.value = ""; enter(line); } }, el("label", null, ...prompt()), input);
    const body = el("div.term", { onclick: () => { if (!String(getSelection())) input.focus({ preventScroll: true }); } }, out, form);
    const past = [];
    let at = 0;
    let turn = 0; // the tour's typing gives way to the person's

    const print = (text = "", colour = "") => {
        out.append(colour ? el("span." + colour, null, text) : text, "\n");
        while (out.childNodes.length > 1200) out.firstChild.remove();
        body.scrollTop = body.scrollHeight;
    };
    const find = (name) => files.has(resolve("", name)) ? resolve("", name) : null;
    const node = async (args) => {
        if (!args.length) return print("Name a file to run: node src/main.js");
        const path = find(args[0]) || find(args[0] + ".js");
        if (!path) return print(`Error: Cannot find module '${args[0]}'`, "red");
        saveAll();
        await run(path, print);
    };
    const npm = async (args) => {
        const name = args[0] === "run" ? args[1] : args[0];
        let scripts = {};
        try { scripts = JSON.parse(files.get("package.json").saved).scripts || {}; } catch { return print("npm error: package.json is not valid JSON", "red"); }
        if (!name || !scripts[name]) return print(`npm knows: ${Object.keys(scripts).map((s) => "npm " + (s === "start" || s === "test" ? "" : "run ") + s).join(", ")}`);
        print(`\n> orbit ${name}\n> ${scripts[name]}\n`);
        await enter(scripts[name], true);
    };
    const gitCommand = (args) => {
        const changed = [...files.keys()].filter((path) => gitStatus(path) === "mod");
        const fresh = [...files.keys()].filter((path) => gitStatus(path) === "new");
        if (args[0] === "status") {
            print("On branch main");
            if (changed.length) { print("Changes not staged for commit:"); for (const path of changed) print("        modified:   " + path, "red"); }
            if (fresh.length) { print("Untracked files:"); for (const path of fresh) print("        " + path, "red"); }
            if (!changed.length && !fresh.length) print("nothing to commit, working tree clean");
        } else if (args[0] === "log") {
            for (const c of ORBIT.commits.filter((c) => c.branch !== "any-planet").reverse()) out.append(el("span.yellow", null, c.id), " " + c.subject, "\n");
            body.scrollTop = body.scrollHeight;
        } else if (args[0] === "diff") {
            for (const path of changed) {
                print(path, "yellow");
                compare(files.get(path).head, files.get(path).saved).forEach(([mark, line], i, all) => { if (all.slice(Math.max(0, i - 2), i + 3).some(([m]) => m !== " ")) print(mark + line, mark === "+" ? "green" : mark === "-" ? "red" : ""); });
            }
        } else if (args[0] === "show") {
            const commit = ORBIT.commits.find((c) => args[1] && c.id.startsWith(args[1])) || ORBIT.commits.find((c) => c.id === ORBIT.at);
            openCommit(commit.id);
        } else print("Try git status, git log, git diff or git show " + ORBIT.commits[4].id);
    };
    const commands = {
        help: () => print("This terminal knows:\n  npm start, npm test    run the project\n  node <file>            run one file\n  ls, cat <file>         look around\n  git status | log | diff | show <commit>\n  impro <file>           open a file in the editor\n  clear"),
        ls: (args) => {
            const { folders, own } = childrenOf(resolve("", args.find((a) => !a.startsWith("-")) || ""));
            const all = args.some((a) => /^-\w*a/.test(a));
            const names = [...folders.map((f) => [nameOf(f), "blue"]), ...own.map((p) => [nameOf(p), ""])].filter(([name]) => all || !name.startsWith("."));
            names.forEach(([name, colour], i) => out.append(colour ? el("span." + colour, null, name) : name, i < names.length - 1 ? "  " : "\n"));
            body.scrollTop = body.scrollHeight;
        },
        cat: (args) => { const path = args[0] && find(args.join(" ")); if (path) print(files.get(path).saved.replace(/\n$/, "")); else print(`cat: ${args.join(" ") || "name a file"}: No such file`, "red"); },
        node, npm, git: gitCommand,
        impro: (args) => { const path = args[0] && find(args.join(" ")); if (path) open(path, { pin: true }); else print(args[0] ? `impro: ${args.join(" ")}: No such file` : `impro ${VERSION}`, args[0] ? "red" : ""); },
        echo: (args) => print(args.join(" ")), pwd: () => print("/projects/orbit"), clear: () => out.replaceChildren(),
    };
    async function enter(line, quiet = false) {
        const words = (line.match(/"[^"]*"|'[^']*'|\S+/g) || []).map((word) => word.replace(/^(["'])(.*)\1$/, "$2"));
        if (!quiet) {
            out.append(...prompt(), line, "\n");
            form.hidden = true;
            if (line.trim()) { past.push(line); at = past.length; }
        }
        const [name, ...args] = words;
        if (name && !Object.hasOwn(commands, name)) print(`bash: ${name}: command not found. Type help to see what this one knows.`);
        else if (name) await commands[name](args);
        if (!quiet) {
            const had = document.activeElement === document.body || form.contains(document.activeElement);
            form.hidden = false;
            body.scrollTop = body.scrollHeight;
            if (had && turn === 0 && !touch.matches) input.focus({ preventScroll: true });
        }
    }
    input.addEventListener("keydown", (event) => {
        turn = 0;
        if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            at = Math.max(0, Math.min(past.length, at + (event.key === "ArrowUp" ? -1 : 1)));
            input.value = past[at] || "";
        } else if (event.key === "Tab" && input.value && !event.shiftKey) {
            const [, start, word] = /^(.*?)(\S*)$/.exec(input.value);
            const pool = start ? [...files.keys()] : Object.keys(commands);
            const hits = pool.filter((one) => word && one.startsWith(word));
            if (hits.length) {
                event.preventDefault();
                let same = hits[0];
                for (const hit of hits) while (!hit.startsWith(same)) same = same.slice(0, -1);
                input.value = start + same + (hits.length === 1 ? " " : "");
            }
        }
    });
    /** Type a command as a person would, then run it. */
    async function type(line) {
        const mine = turn = Date.now();
        input.value = "";
        if (!calm.matches) for (const letter of line) {
            await wait(38);
            if (turn !== mine) return;
            input.value += letter;
        }
        if (!calm.matches) await wait(160);
        if (turn !== mine) return;
        input.value = "";
        await enter(line);
        turn = 0;
    }
    return { body, type, focus: () => input.focus({ preventScroll: true }) };
})();
function fullTerminal() {
    shown.terminal = true;
    full = full === "terminal" ? null : "terminal";
    layout();
    terminal.focus();
}

// --- Project graph --------------------------------------------------------------------------------------

const graph = (() => {
    const canvas = el("canvas.graph", { role: "img", "aria-label": "The files of the project as dots, joined where one links to or imports another" });
    const pen = canvas.getContext("2d");
    const view = { x: 0, y: 0, zoom: 1 };
    let nodes = [];
    let links = [];
    let heat = 0;
    let frame = 0;
    let over = null;
    let held = null; // { node } or { x, y } while the pointer is down
    let colours = {};

    function read() {
        const before = new Map(nodes.map((n) => [n.path, n]));
        const paths = [...files.keys()].filter((path) => !nameOf(path).startsWith("."));
        nodes = paths.map((path, i) => before.get(path) || { path, label: bare(path), note: isMarkdown(path), x: Math.cos(i * 2.4) * (24 + i * 9), y: Math.sin(i * 2.4) * (24 + i * 9), vx: 0, vy: 0 });
        const at = new Map(nodes.map((n) => [n.path, n]));
        links = nodes.flatMap((from) => linksOf(from.path).map((path) => ({ from, to: at.get(path) })).filter((l) => l.to));
        for (const n of nodes) n.r = 4.6 + 1.7 * Math.sqrt(links.filter((l) => l.from === n || l.to === n).length);
        const first = !before.size;
        heat = Math.max(heat, 0.6);
        if (first || calm.matches) for (let i = 0; i < 420; i++) step();
        wake();
    }
    function step() {
        for (let i = 0; i < nodes.length; i++) {
            const a = nodes[i];
            for (let j = i + 1; j < nodes.length; j++) {
                const b = nodes[j];
                const [dx, dy] = [b.x - a.x || 0.1, b.y - a.y || 0.1];
                const push = (heat * 5200) / Math.max(dx * dx + dy * dy, 160);
                const far = Math.hypot(dx, dy);
                a.vx -= (dx / far) * push; a.vy -= (dy / far) * push;
                b.vx += (dx / far) * push; b.vy += (dy / far) * push;
            }
            a.vx -= a.x * 0.022 * heat; a.vy -= a.y * 0.013 * heat; // the pane is taller than wide
        }
        for (const { from, to } of links) {
            const [dx, dy] = [to.x - from.x, to.y - from.y];
            const far = Math.hypot(dx, dy) || 1;
            const pull = ((far - 88) / far) * 0.09 * heat;
            from.vx += dx * pull; from.vy += dy * pull;
            to.vx -= dx * pull; to.vy -= dy * pull;
        }
        for (const n of nodes) {
            if (held && held.node === n) { n.vx = n.vy = 0; continue; }
            n.vx *= 0.62; n.vy *= 0.62;
            n.x += n.vx; n.y += n.vy;
        }
        heat *= 0.985;
    }
    function draw() {
        const { clientWidth: w, clientHeight: h } = canvas;
        if (!w || !h) return;
        const ratio = Math.min(devicePixelRatio || 1, 3);
        if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) { canvas.width = Math.round(w * ratio); canvas.height = Math.round(h * ratio); }
        const near = over && new Set([over, ...links.flatMap((l) => (l.from === over ? [l.to] : l.to === over ? [l.from] : []))]);
        pen.setTransform(ratio * view.zoom, 0, 0, ratio * view.zoom, ratio * (w / 2 + view.x), ratio * (h / 2 + view.y));
        pen.clearRect(-w * 4, -h * 4, w * 8, h * 8);
        for (const { from, to } of links) {
            const lit = over && (from === over || to === over);
            const far = Math.hypot(to.x - from.x, to.y - from.y) || 1;
            const [ux, uy] = [(to.x - from.x) / far, (to.y - from.y) / far];
            const [ex, ey] = [to.x - ux * (to.r + 1), to.y - uy * (to.r + 1)];
            pen.globalAlpha = over && !lit ? 0.18 : lit ? 1 : 0.55;
            pen.strokeStyle = pen.fillStyle = lit ? colours.accent : colours.muted;
            pen.lineWidth = 0.8;
            pen.beginPath();
            pen.moveTo(from.x + ux * from.r, from.y + uy * from.r);
            pen.lineTo(ex, ey);
            pen.stroke();
            pen.beginPath();
            pen.moveTo(ex, ey);
            pen.lineTo(ex - ux * 6 - uy * 3, ey - uy * 6 + ux * 3);
            pen.lineTo(ex - ux * 4.4, ey - uy * 4.4);
            pen.lineTo(ex - ux * 6 + uy * 3, ey - uy * 6 - ux * 3);
            pen.fill();
        }
        pen.textAlign = "center";
        pen.textBaseline = "top";
        pen.font = `10.5px ${colours.font}`;
        for (const n of nodes) {
            const on = active && active.path === n.path;
            pen.globalAlpha = near && !near.has(n) ? 0.25 : 1;
            pen.fillStyle = on || n === over ? colours.accent : n.note ? colours.muted : colours.code;
            pen.beginPath();
            pen.arc(n.x, n.y, n.r, 0, Math.PI * 2);
            pen.fill();
            pen.fillStyle = colours.fg;
            pen.fillText(n.label, n.x, n.y + n.r + 4);
        }
        pen.globalAlpha = 1;
    }
    function tick() {
        frame = 0;
        if (!canvas.clientWidth) return;
        if (heat > 0.012) { step(); step(); }
        draw();
        if (heat > 0.012 || held) frame = requestAnimationFrame(tick);
    }
    const wake = () => { if (!frame) frame = requestAnimationFrame(tick); };
    function recolour() {
        const style = getComputedStyle(document.documentElement);
        const get = (name) => style.getPropertyValue(name).trim();
        colours = { fg: get("--fg"), muted: get("--muted"), accent: get("--accent"), code: theme.dark ? "#3b82f6" : "#2563eb", font: get("--ui") };
        draw();
    }
    const where = (event) => {
        const frameBox = canvas.getBoundingClientRect();
        return { x: (event.clientX - frameBox.left - frameBox.width / 2 - view.x) / view.zoom, y: (event.clientY - frameBox.top - frameBox.height / 2 - view.y) / view.zoom };
    };
    const hit = (point, more) => nodes.filter((n) => Math.hypot(n.x - point.x, n.y - point.y) < n.r + more).sort((a, b) => Math.hypot(a.x - point.x, a.y - point.y) - Math.hypot(b.x - point.x, b.y - point.y))[0] || null;
    canvas.addEventListener("pointerdown", (event) => {
        const node = hit(where(event), event.pointerType === "mouse" ? 5 : 14);
        held = { node, x: event.clientX, y: event.clientY, moved: 0 };
        try { canvas.setPointerCapture(event.pointerId); } catch { /* the pointer is gone already */ }
    });
    canvas.addEventListener("pointermove", (event) => {
        if (held) {
            held.moved += Math.abs(event.clientX - held.x) + Math.abs(event.clientY - held.y);
            if (held.node) { const point = where(event); if (held.moved > 4) { held.node.x = point.x; held.node.y = point.y; heat = Math.max(heat, 0.35); } }
            else { view.x += event.clientX - held.x; view.y += event.clientY - held.y; }
            held.x = event.clientX; held.y = event.clientY;
            return wake();
        }
        const now = hit(where(event), 5);
        if (now !== over) { over = now; canvas.style.cursor = over ? "pointer" : "grab"; canvas.title = over ? over.path : ""; wake(); }
    });
    canvas.addEventListener("pointerup", () => { const was = held; held = null; if (was && was.node && was.moved <= 4) open(was.node.path); wake(); });
    canvas.addEventListener("pointercancel", () => { held = null; });
    canvas.addEventListener("pointerleave", () => { if (over) { over = null; wake(); } });
    canvas.addEventListener("wheel", (event) => {
        // Only with Ctrl, or a pinch: the wheel alone belongs to the page.
        if (!event.ctrlKey) return;
        event.preventDefault();
        view.zoom = Math.min(3, Math.max(0.4, view.zoom * Math.exp(-event.deltaY * 0.004)));
        wake();
    }, { passive: false });
    new ResizeObserver(wake).observe(canvas);
    return { canvas, read, draw, wake, recolour, shake: () => { heat = 1; for (const n of nodes) { n.x *= 0.25; n.y *= 0.25; } if (calm.matches) for (let i = 0; i < 420; i++) step(); wake(); } };
})();

// --- Git graph and commits -------------------------------------------------------------------------------

const LANES = { kepler: "#48b86b", table: "#adc535", notes: "#e79a39", "any-planet": "#e45c68" };
const git = (() => {
    const body = el("div.gg");
    const X = (c) => 34 + c * 46;
    const Y = (lane) => 104 + lane * 43;
    const laneOf = (c) => ORBIT.lanes[c.branch] || 0;
    const colourOf = (c) => LANES[c.branch] || "var(--accent)";
    let drawn = false;
    function render() {
        const width = X(12) + 20;
        const old = body.scrollLeft;
        const byId = new Map(ORBIT.commits.map((c) => [c.id, c]));
        const lines = [];
        const dots = [];
        const labels = [];
        const chip = (x, y, text, colour, mark = "git") => {
            const w = text.length * 6 + 26;
            labels.push(svg("g", null, svg("rect", { x, y, width: w, height: 17, fill: `color-mix(in srgb, ${colour} 22%, var(--bg))`, stroke: colour }),
                svg("use", { href: "#i-" + mark, x: x + 5, y: y + 3.5, width: 10, height: 10, fill: "none", stroke: colour, "stroke-width": 2.4 }), svg("text", { x: x + 19, y: y + 12.3, fill: colour }, text)));
        };
        const quietWidth = (text) => text.length * 4.9 + 12;
        const quiet = (x, y, text, mark) => {
            const w = quietWidth(text) + (mark ? 10 : 0);
            labels.push(svg("g", { "font-weight": 400, "font-size": 9.5 }, svg("rect", { x, y, width: w, height: 14, fill: "color-mix(in srgb, var(--bg), var(--over) 5%)", stroke: "var(--line)" }), ...(mark ? [svg("use", { href: "#i-tag", x: x + 4, y: y + 3, width: 8, height: 8, fill: "none", stroke: "var(--muted)", "stroke-width": 2 })] : []),
                svg("text", { x: x + (mark ? 15 : 6), y: y + 10.4, fill: "var(--muted)" }, text)));
        };
        for (const c of ORBIT.commits) {
            for (const id of c.parents) {
                const p = byId.get(id);
                const [x0, y0, x1, y1] = [X(p.col), Y(laneOf(p)), X(c.col), Y(laneOf(c))];
                const branch = laneOf(c) ? c : p;
                const bend = laneOf(c) ? x0 : x1 - 47; // it leaves its lane at once, and comes back in the last column
                const d = y0 === y1 ? `M${x0} ${y0}H${x1}` : `M${x0} ${y0}H${bend}C${bend + 26} ${y0} ${bend + 21} ${y1} ${bend + 47} ${y1}H${x1}`;
                lines.push(svg("path", { d, fill: "none", stroke: y0 === y1 ? colourOf(c) : colourOf(branch), "stroke-width": 2 }));
            }
            const [x, y, colour] = [X(c.col), Y(laneOf(c)), colourOf(c)];
            const tip = !ORBIT.commits.some((o) => o.parents.includes(c.id) && o.branch === c.branch);
            const ringed = c.parents.length > 1 || (tip && c.branch !== "main");
            const at = c.id === ORBIT.at;
            const dot = svg("g", { role: "button", tabindex: 0, "aria-label": `Commit ${c.id}: ${c.subject}`, class: active && active.commit === c.id ? "open" : "" }, svg("title", null, `${c.id}  ${c.subject}\n${c.who}`),
                svg("circle", { cx: x, cy: y, r: 13, fill: "transparent" }), svg("circle", { class: "ring", cx: x, cy: y, r: 10, fill: "none", stroke: colour, "stroke-width": 1.4 }),
                ...(at ? [svg("circle", { cx: x, cy: y, r: 10.5, fill: "var(--bg)", stroke: colour, "stroke-width": 1.4 })] : []),
                svg("circle", { cx: x, cy: y, r: at ? 7 : ringed ? 5.6 : 5, fill: ringed ? "var(--bg)" : colour, stroke: colour, "stroke-width": 2 }),
                ...(ringed ? [svg("circle", { cx: x, cy: y, r: at ? 4.4 : 3, fill: `color-mix(in srgb, ${colour}, var(--over) 25%)` })] : []));
            dot.addEventListener("click", () => openCommit(c.id));
            dot.addEventListener("keydown", (event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); openCommit(c.id); } });
            dots.push(dot);
            if (tip && c.branch !== "main") {
                const first = ORBIT.commits.find((o) => o.branch === c.branch);
                const up = laneOf(c) < 0;
                const fx = X(first.col);
                lines.push(svg("path", { d: `M${fx} ${y + (up ? -6 : 6)}C${fx} ${y + (up ? -22 : 22)} ${fx + 4} ${y + (up ? -22 : 22)} ${fx + 14} ${y + (up ? -22 : 22)}`, fill: "none", stroke: colour, "stroke-width": 1, opacity: .6 }));
                chip(fx + 14, y + (up ? -31 : 14), c.branch, colour);
            }
            // A merge says so beside its dot: away from the lane it came from, and off the next label.
            if (c.parents.length > 1) quiet(at ? x - 10 : x - quietWidth(c.subject) + 10, laneOf(byId.get(c.parents[1])) < 0 && !at ? y + 17 : y - 40, c.subject);
            if (ORBIT.tags[c.id]) quiet(at ? x - 72 : x + 5, at ? y + 10 : y - 23, ORBIT.tags[c.id], true);
        }
        chip(X(0) - 8, Y(0) - 36, "main", "var(--accent)");
        const here = byId.get(ORBIT.at);
        const count = [...files.keys()].filter(gitStatus).length;
        const [hx, hy] = [X(here.col), Y(0)];
        lines.push(svg("path", { d: `M${hx + 12} ${hy}H${X(11.8) - 7}`, stroke: "var(--muted)", "stroke-width": 1.4, "stroke-dasharray": "4 4" }));
        labels.push(svg("g", null, svg("title", null, `${count} changed ${count === 1 ? "file" : "files"}, not committed`), svg("circle", { cx: X(11.8), cy: hy, r: 6, fill: "var(--bg)", stroke: "#e9973f", "stroke-width": 1.6, "stroke-dasharray": "3 2.300" }),
            ...(count ? [svg("rect", { x: X(11.8) + 4, y: hy - 16, width: 13, height: 12, fill: "#e9973f" }), svg("text", { x: X(11.8) + 10.5, y: hy - 6.4, "text-anchor": "middle", fill: "#1a1a1a", "font-size": 9.5 }, String(count))] : [])));
        labels.push(svg("rect", { x: hx - 18, y: hy + 17, width: 36, height: 14, fill: "var(--accent)" }), svg("text", { x: hx, y: hy + 27.6, "text-anchor": "middle", fill: "var(--accent-fg)", "font-weight": 700, "font-size": 9.5 }, "HEAD"));
        body.replaceChildren(svg("svg", { width, height: 210, viewBox: `0 0 ${width} 210` }, ...lines, ...labels, ...dots));
        if (body.clientWidth) { body.scrollLeft = drawn ? old : width; drawn = true; }
    }
    // Drag to pan, as in the IDE. A press that does not move stays a click on a commit.
    let from = null;
    body.addEventListener("pointerdown", (event) => { from = event.pointerType === "mouse" ? { x: event.clientX, left: body.scrollLeft } : null; });
    body.addEventListener("pointermove", (event) => { if (from && event.buttons) body.scrollLeft = from.left + from.x - event.clientX; else from = null; });
    return { body, render };
})();
function showGit(on) {
    show("git", on);
    git.render();
}
function ago(hours) {
    return new Date(Date.now() - hours * 3600000).toLocaleString("en", { month: "short", day: "numeric", year: "numeric", hour: "numeric", minute: "2-digit" });
}
function commitPage(id) {
    const c = ORBIT.commits.find((one) => one.id === id);
    const counts = (text) => [text.split("\n").filter((l) => l[0] === "+").length, text.split("\n").filter((l) => l[0] === "-").length];
    const total = c.files.reduce(([a, b], [, , text]) => { const [plus, minus] = counts(text); return [a + plus, b + minus]; }, [0, 0]);
    return el("div.commit", { tabindex: "0", role: "document", "aria-label": "Commit " + id },
        el("div.commit-top", null, el("span", null, el("span.plus", null, "+" + total[0]), " ", el("span.minus", null, "−" + total[1])), `${c.files.length} ${c.files.length === 1 ? "file" : "files"} changed`),
        el("div.commit-head", null, el("b", { "aria-hidden": "true", style: c.who === ORBIT.commits[0].who ? null : "background:var(--danger)" }, c.who.split(" ").map((part) => part[0]).join("")), el("div", null, el("strong", null, c.who), el("small", null, ago(c.ago))),
            el("h3", null, c.subject), el("p", null, ...c.parents.map((parent) => el("button", { onclick: () => openCommit(parent) }, "Parent " + parent)))),
        ...c.files.map(([path, kind, text]) => {
            const [plus, minus] = counts(text);
            const diff = el("div.diff");
            let [a, b, first] = [0, 0, true];
            const language = languageOf(path);
            for (const line of text.split("\n")) {
                const jump = /^@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(line);
                if (jump) { [a, b] = [+jump[1], +jump[2]]; if (!first || a > 1) diff.append(el("div.gap", null, `Line ${b}`)); first = false; continue; }
                if (line.startsWith("\\")) continue;
                const mark = line[0] || " ";
                diff.append(el(mark === "+" ? "div.add" : mark === "-" ? "div.cut" : "div", null, el("i", null, mark === "+" ? "" : String(a++)), el("i", null, mark === "-" ? "" : String(b++)), el("i", null, mark === " " ? "" : mark === "-" ? "−" : "+"), el("code", null, highlight(line.slice(1), language === "md" ? "" : language))));
            }
            const head = el("button", { "aria-expanded": "true", onclick: () => { diff.hidden = !diff.hidden; head.setAttribute("aria-expanded", String(!diff.hidden)); } }, icon("chevron-down"), el("b", { class: kind }, nameOf(path)), el("span", null, folderOf(path) && folderOf(path) + "/"),
                el("em", null, el("span.plus", null, "+" + plus), " ", el("span.minus", null, "−" + minus)));
            return el("div.change", null, head, diff);
        }));
}

// --- The keyboard -------------------------------------------------------------------------------------------

win.addEventListener("keydown", (event) => {
    const key = event.key.toLowerCase();
    if (key === "escape") {
        if (box) { event.preventDefault(); closeBox(true); }
        else if (search.on && side.contains(document.activeElement)) stopSearch();
        else if (full) { full = null; layout(); }
        return;
    }
    if (!event.ctrlKey && !event.metaKey) return;
    const combo = (event.altKey ? "alt+" : "") + (event.shiftKey ? "shift+" : "") + key;
    const run = { p: () => palette("files"), o: () => palette("files"), "shift+p": () => palette("commands"), s: () => save(), "shift+s": saveAll, b: () => show("side", !shown.side), "`": () => show("terminal", !shown.terminal),
        "shift+f": () => startSearch(), "alt+g": () => show("graph", !shown.graph), "alt+h": () => showGit(!shown.git), "shift+f11": fullTerminal }[combo];
    if (run) { event.preventDefault(); run(); }
});

// --- Things to try --------------------------------------------------------------------------------------------

const tour = document.getElementById("tour");
const steps = {
    run() {
        Object.assign(shown, { side: !narrow(), terminal: true, git: false, graph: roomy() });
        full = null;
        stopSearch();
        layout();
        const line = files.get("src/moons.js").text.split("\n").findIndex((l) => l.includes('"Io"'));
        const digits = line >= 0 && /distance: *(\d+)/.exec(files.get("src/moons.js").text.split("\n")[line]);
        const start = digits ? digits.index + digits[0].length - digits[1].length : 0;
        open("src/moons.js", line >= 0 ? { pin: true, line, select: [start, start + (digits ? digits[1].length : 0)] } : { pin: true });
        terminal.type("npm start");
    },
    notes() {
        Object.assign(shown, { side: !narrow(), terminal: true, git: false, graph: roomy() });
        full = null;
        stopSearch();
        openFolders.add(NOTES);
        layout();
        open(`${NOTES}/Orbit plan.md`, { pin: true });
        if (active.source) toggleSource();
    },
    search() {
        Object.assign(shown, { side: true, terminal: true, git: false, graph: roomy() });
        full = null;
        layout();
        startSearch("period");
    },
    graph() {
        Object.assign(shown, { side: !narrow(), terminal: true, git: false, graph: true });
        full = null;
        stopSearch();
        layout();
        graph.shake();
    },
    git() {
        Object.assign(shown, { side: !narrow(), terminal: !narrow(), git: true, graph: false });
        full = null;
        stopSearch();
        layout();
        openCommit(ORBIT.commits.find((c) => c.branch === "kepler" && c.parents.some((p) => ORBIT.commits.find((o) => o.id === p).branch === "kepler")).id);
    },
};
if (tour) {
    tour.addEventListener("click", (event) => {
        const button = event.target.closest("button");
        if (!button) return;
        for (const other of tour.children) other.setAttribute("aria-pressed", String(other === button));
        button.scrollIntoView({ block: "nearest", inline: "nearest" });
        steps[button.dataset.step]();
    });
    for (const button of tour.children) button.setAttribute("aria-pressed", String(button.dataset.step === "run"));
}

// --- Themes ---------------------------------------------------------------------------------------------------

const themeBar = document.getElementById("themes");
function chooseTheme(id) {
    setTheme(id);
    try { localStorage.setItem("impro-theme", id); } catch { /* it lasts for this visit */ }
}
if (themeBar) {
    const at = (name) => THEME_COLOURS.indexOf(name);
    for (const one of THEMES) {
        const c = (name) => one.colours[at(name)];
        const strip = (x, y, w, name) => svg("rect", { x, y, width: w, height: 2.4, fill: c(name) });
        themeBar.append(el("button", { "data-theme": one.id, onclick: () => chooseTheme(one.id) }, svg("svg", { viewBox: "0 0 76 46", "aria-hidden": "true" }, svg("rect", { width: 76, height: 46, fill: c("bg") }), svg("rect", { y: 7, width: 21, height: 39, fill: c("side") }),
            svg("path", { d: "M0 6.500H76M21.500 7V46M22 34.500H76", stroke: c("line"), "stroke-width": 1 }), strip(4, 12, 11, "fg"), strip(4, 17, 9, "mod"), strip(4, 22, 12, "new"), strip(4, 27, 8, "fg"),
            strip(27, 12, 9, "t-keyword"), strip(38, 12, 13, "t-function"), strip(31, 17, 7, "t-keyword"), strip(40, 17, 10, "fg"), strip(52, 17, 14, "t-string"), strip(31, 22, 18, "fg"), strip(51, 22, 8, "t-number"), strip(27, 27, 22, "t-comment"), strip(27, 39, 10, "accent"), strip(39, 39, 20, "fg")), one.name));
    }
    const mark = () => { for (const button of themeBar.children) button.setAttribute("aria-pressed", String(button.dataset.theme === theme.id)); };
    document.addEventListener("themechange", mark);
    mark();
}
document.addEventListener("themechange", () => graph.recolour());

// --- Commands on the page that can be copied ---------------------------------------------------------------------

if (navigator.clipboard) for (const block of document.querySelectorAll("pre[data-copy]")) {
    const button = iconButton("copy", "Copy", async () => {
        try { await navigator.clipboard.writeText(block.textContent); } catch { return; }
        button.classList.add("done");
        button.replaceChildren(icon("check"));
        setTimeout(() => { button.classList.remove("done"); button.replaceChildren(icon("copy")); }, 1600);
    });
    const frame = el("div.copy");
    block.replaceWith(frame);
    frame.append(block, button);
}

// --- Start ----------------------------------------------------------------------------------------------------------

shown.side = !narrow();
shown.graph = roomy();
mid.addEventListener("pointerdown", () => { if (narrow() && shown.side) show("side", false); });
dock.append(pane("terminal", "bash", "div.pane", terminal.body), pane("git", "Git graph", "div.pane", git.body));
win.append(bar, side, mid, pane("graph", "Graph View", "div.pane.right", graph.canvas));
layout();
graph.recolour();
graph.read();
open("src/main.js", { pin: true });
open("src/kepler.js", { pin: true });
open("src/moons.js", { pin: true });
// The first run waits until the window can be seen.
const eye = new IntersectionObserver((seen) => {
    if (!seen.some((one) => one.isIntersecting)) return;
    eye.disconnect();
    terminal.type("npm start");
}, { threshold: 0.35 });
eye.observe(win);
})();

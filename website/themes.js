// The 14 themes of Impro, with the colours of crates/impro-core/src/themes.json. This file runs before
// the page is drawn, so a theme chosen earlier is there from the start.
"use strict";
const THEME_COLOURS = "bg side panel line fg muted faint accent accent-text accent-fg over warn danger new mod efg sel cursor gutter gutter-on here t-comment t-doc t-string t-number t-keyword t-constant t-class t-function t-property t-heading t-link red green yellow blue".split(" ");
const THEMES = [
    ["impro-dark", "impro Dark", 1, "282c34 21252b 2c313a 4b5059 c8ccd4 828997 646b77 61afef 61afef 111111 ffffff e5c07b e06c75 98c379 dbca91 c8ccd4 3e4451 c8ccd4 646b77 828997 2c313a 5c6370 98c379 98c379 d19a66 c678dd d19a66 e5c07b 61afef e06c75 61afef 56b6c2 e06c75 98c379 e5c07b 61afef"],
    ["impro-light", "impro Light", 0, "f4f7f5 e9efec dfe8e3 b3c4bb 20352e 526a60 6a8175 356e60 356e60 ffffff 000000 75622a 9b424c 3a684a 6e5c27 20352e d0ddd9 20352e 526a60 20352e dfe8e3 60766c 3e7050 3e7050 865b32 77548c 865b32 3d6293 75622a 9b424c 3d6293 316c75 9b424c 3e7050 75622a 3d6293"],
    ["impro-midnight", "impro Midnight", 1, "081521 0b1c2b 102638 1b3c50 d5f1fa 7299ab 7299ab 25d9e8 25d9e8 111111 ffffff ffbb7b c42b1c 9dca9a dbca91 d5f1fa 16495e d5f1fa 7299ab d5f1fa 102638 587e91 7ce3b2 7ce3b2 ffbb7b c5a0ff ffbb7b 78b8ff f6df8e ff7597 78b8ff 5fe4e9 ff7597 7ce3b2 f6df8e 78b8ff"],
    ["impro-ember", "impro Ember", 1, "241b18 2d211c 382820 513a2d f7e5cf b09887 b09887 ef9b45 ef9b45 111111 ffffff ef9b45 c42b1c 9dca9a dbca91 f7e5cf 63402c f7e5cf b09887 f7e5cf 382820 987c69 becb83 becb83 ef9b45 d7a5bf ef9b45 9bbbd4 efcc7d f47b67 9bbbd4 8ac5bb f47b67 becb83 efcc7d 9bbbd4"],
    ["impro-paper", "impro Paper", 0, "f8f4ea eee8da e7e0cf cfc9b8 283e3b 6b766a 6b766a 176b62 176b62 ffffff 000000 a55d28 c42b1c 386548 6c5a27 283e3b c5ded1 283e3b 6b766a 283e3b e7e0cf 8a9380 4e702e 4e702e a55d28 875b88 a55d28 396b93 856017 aa413c 396b93 23736b aa413c 4e702e 856017 396b93"],
    ["one-dark", "One Dark", 1, "282c34 21252b 2c313a 3e4451 c8ccd4 828997 828997 61afef 61afef 111111 ffffff d19a66 c42b1c 9dca9a dbca91 c8ccd4 3e4451 c8ccd4 828997 c8ccd4 2c313a 5c6370 98c379 98c379 d19a66 c678dd d19a66 e5c07b 61afef e06c75 61afef 56b6c2 e06c75 98c379 e5c07b 61afef"],
    ["dark-plus", "Dark+", 1, "1e1e1e 252526 1e1e1e 2b2b2b cccccc 858585 858585 007acc 007acc ffffff ffffff cca700 c42b1c 9dca9a dbca91 d4d4d4 264f78 ffffff 858585 c6c6c6 282828 6a9955 ce9178 ce9178 b5cea8 569cd6 569cd6 4ec9b0 dcdcaa 9cdcfe 569cd6 3794ff cd3131 0dbc79 e5e510 2472c8"],
    ["light-plus", "Light+", 0, "ffffff f3f3f3 eeeeee d4d4d4 333333 616161 616161 007acc 007acc ffffff 000000 b06000 c42b1c 3b6a4c 736029 333333 add6ff 333333 616161 333333 eeeeee 008000 a31515 a31515 098658 0000ff b06000 0000ff 795e26 a31515 0000ff 267f99 cd3131 008000 795e26 0451a5"],
    ["monokai", "Monokai", 1, "272822 22231e 30312a 49483e f8f8f2 909084 909084 a6e22e a6e22e 111111 ffffff fd971f c42b1c 9dca9a dbca91 f8f8f2 49483e f8f8f2 909084 f8f8f2 30312a 75715e e6db74 e6db74 ae81ff f92672 fd971f 66d9ef a6e22e f92672 66d9ef 66d9ef f92672 a6e22e e6db74 66d9ef"],
    ["dracula", "Dracula", 1, "282a36 21222c 343746 44475a f8f8f2 8b93b6 8b93b6 bd93f9 bd93f9 111111 ffffff ffb86c c42b1c 9dca9a dbca91 f8f8f2 44475a f8f8f2 8b93b6 f8f8f2 343746 6272a4 f1fa8c f1fa8c bd93f9 ff79c6 ffb86c 8be9fd 50fa7b f8f8f2 8be9fd 8be9fd ff5555 50fa7b f1fa8c 8be9fd"],
    ["solarized-dark", "Solarized Dark", 1, "002b36 073642 073642 164956 eee8d5 839496 839496 268bd2 268bd2 111111 ffffff ce5422 c42b1c 9dca9a dbca91 eee8d5 164956 eee8d5 839496 eee8d5 073642 586e75 859900 859900 cb4b16 6c71c4 cb4b16 268bd2 b58900 dc322f 268bd2 2aa198 dc322f 859900 b58900 268bd2"],
    ["solarized-light", "Solarized Light", 0, "fdf6e3 eee8d5 eee8d5 d5cdb6 073642 657b83 657b83 268bd2 268bd2 111111 000000 cb4b16 c42b1c 376447 6a5926 073642 d5e5dc 073642 657b83 073642 eee8d5 93a1a1 849700 849700 cb4b16 6c71c4 cb4b16 268bd2 b38800 dc322f 268bd2 299e95 dc322f 859900 b58900 268bd2"],
    ["nord", "Nord", 1, "2e3440 272d38 3b4252 434c5e eceff4 8793a8 8793a8 88c0d0 88c0d0 111111 ffffff d08770 c42b1c 9dca9a dbca91 eceff4 434c5e eceff4 8793a8 eceff4 3b4252 616e88 a3be8c a3be8c b48ead 81a1c1 d08770 81a1c1 88c0d0 d8dee9 81a1c1 8fbcbb bf616a a3be8c ebcb8b 81a1c1"],
    ["github-dark", "GitHub Dark", 1, "0d1117 010409 161b22 30363d e6edf3 8b949e 8b949e 2f81f7 2f81f7 111111 ffffff ffa657 c42b1c 9dca9a dbca91 e6edf3 264f78 e6edf3 8b949e e6edf3 161b22 8b949e a5d6ff a5d6ff ffa657 ff7b72 ffa657 79c0ff d2a8ff ff7b72 79c0ff 79c0ff ff7b72 a5d6ff d2a8ff 79c0ff"],
].map(([id, name, dark, colours]) => ({ id, name, dark: dark === 1, colours: colours.split(" ").map((c) => "#" + c) }));

let theme = THEMES[0];

/** Colour the page as the IDE looks in theme `id`. */
function setTheme(id) {
    theme = THEMES.find((t) => t.id === id) || THEMES[0];
    const root = document.documentElement;
    theme.colours.forEach((colour, i) => root.style.setProperty("--" + THEME_COLOURS[i], colour));
    root.style.colorScheme = theme.dark ? "dark" : "light";
    document.querySelector('meta[name="theme-color"]').content = theme.colours[0];
    document.dispatchEvent(new Event("themechange"));
}

try {
    const saved = localStorage.getItem("impro-theme");
    if (saved) setTheme(saved);
} catch {
    // Storage is switched off: every visit starts with impro Dark.
}

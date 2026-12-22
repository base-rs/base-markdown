// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Deterministic source corpora shared by the round-trip fuzz, the contract tests and the
//! `Buffer` tests.

/// A corpus: what makes each of its inputs from a generator's state.
pub type Generator = fn(&mut Random) -> String;

/// The corpora that the contract tests and the `Buffer` tests sample, each with its name and
/// the seed its inputs start from.
pub const CORPORA: [(&str, u64, Generator); 7] = [
    ("realistic", 1, realistic),
    ("soup", 2, soup),
    ("edge", 3, edge),
    ("strike", 4, strike),
    ("blocky", 5, blocky),
    ("html", 6, html),
    ("html blocks", 7, html_blocks),
];

/// The first `samples` inputs of each corpus, with its name, in order.
pub fn inputs(samples: usize) -> Vec<(&'static str, String)> {
    let mut inputs = Vec::with_capacity(CORPORA.len() * samples);
    for (name, seed, generate) in CORPORA {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        inputs.extend((0..samples).map(|_| (name, generate(&mut random))));
    }
    inputs
}

/// A xorshift generator: deterministic, portable and dependency free.
pub struct Random(pub u64);

impl Random {
    /// Keep the same source documents and extension choices for each seed. The corpus
    /// originally drew 31 flags per document; slots 0–8 and 16–26 were core constructs, slot 12,
    /// once the footnote call switch, is unbound references, and slot 30 is single-tilde
    /// strikethrough, which counts only where slot 13 turns it on.
    pub fn parse_options(&mut self) -> base_markdown::ParseOptions {
        let flags: [bool; 31] = std::array::from_fn(|_| self.below(2) == 0);
        base_markdown::ParseOptions {
            frontmatter: flags[9],
            autolink_literal: flags[10],
            footnote: flags[11],
            unbound_references: flags[12],
            strikethrough: match (flags[13], flags[30]) {
                (false, _) => base_markdown::Strikethrough::Off,
                (true, false) => base_markdown::Strikethrough::Double,
                (true, true) => base_markdown::Strikethrough::SingleOrDouble,
            },
            inline_code_info: flags[27],
            html_block_blank_lines: flags[28],
            html_tag_namespaces: flags[29],
            table: flags[14],
            task_list_item: flags[15],
        }
    }

    pub fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    pub fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    pub fn concatenate(&mut self, items: &[&str], most: usize) -> String {
        let mut value = String::new();
        for _ in 0..1 + self.below(most) {
            value.push_str(self.pick(items));
        }
        value
    }
}

/// Prose-like pieces: words, markers, escapes, references, links, code, block starts, tables and literal autolinks.
pub const REALISTIC: &[&str] = &[
    "a",
    "foo",
    "bar",
    " ",
    " ",
    " ",
    "x",
    "5 min",
    "~",
    "~",
    "~~",
    "~5",
    "~/path",
    "\\~",
    "\\\\",
    "*",
    "_",
    "**",
    "`c~d`",
    "`",
    "[t](u)",
    "[t~](u~ \"t~\")",
    "[",
    "](u)",
    "\n",
    "\n- ",
    "\n> ",
    "\n| a | b |\n| - | - |\n| ",
    " | ",
    "&#x20;",
    "&#126;",
    "&amp;",
    "# ",
    "1. ",
    ".",
    ",",
    ":",
    "(",
    ")",
    "!",
    "$",
    "~~del~~",
    "~x~",
    "\\",
    "  \n",
    "<b>",
    "www.a.b",
    "x@y.z",
    "é",
    "\u{a0}",
];

/// Characters of attention, strikethrough, escapes, punctuation and line endings, one at a time.
pub const SOUP: &[&str] = &["*", "_", "~", "a", ".", " ", "\n", "\\"];

/// Markers next to encoded whitespace, encoded letters and escaped markers.
pub const EDGE: &[&str] = &[
    "*", "**", "_", "__", "~", "~", "~~", "\\~", "&#x20;", "&#xA;", "&#x9;", "&#x61;", "&#x62;",
    "a", "b", " ", "(", ".", "\\", "\u{a0}", "|", "x ~a ",
];

/// Block starts for the edge corpus, so edges also meet headings, table cells, items and quotes.
pub const EDGE_BLOCK: &[&str] = &["# ", "| ", "- ", "> "];

/// Tilde runs of every length among letters, digits, attention, escapes, code and links.
pub const STRIKE: &[&str] = &[
    "~", "~", "~~", "~~", "~~~", "a", "b", "5", " ", " ", "*", "_", "(", ")", ".", "\\~", "del",
    "\n", "&#x20;", "[t](u)", "`~`",
];

/// Attention markers, literal autolinks, inline code with and without a language, and the
/// characters that decide where a literal or a language starts and ends, under the default
/// options, which read languages: emails before `_` and references, literals that attention
/// closes before a language, what may come before them, such as `\`, `/` and `é`, and emails
/// that start with or hold `_`, which attention next to them could join, and `www.` after a
/// complete tag and an encoded line ending, which no `www.` literal starts after (#531).
pub const LANGUAGE: &[&str] = &[
    "*",
    "**",
    "~~",
    "_",
    "__",
    "*",
    "**",
    "~~",
    "www.a.b",
    "WWW.a.b",
    "https://a.b",
    "http://a.b/c",
    "a@b.c",
    "mailto:a@b.c",
    "xmpp:a@b.c/r",
    "www.a.b/(x)",
    "_a@b.c",
    "a._b@c.d",
    "https://a.b/c_",
    "www.a.b_",
    "k:`c`",
    "rust:`v`",
    "x-y:``c``",
    "www.d:`e`",
    "`c`",
    "x",
    " ",
    "(",
    ")",
    "[",
    "]",
    ".",
    "!",
    "\\",
    "\\\\",
    "é",
    "/",
    "&#x61;",
    "a",
    "_",
    ":",
    "-",
    "\n",
    "<b>&#xA;",
    "www.",
];

/// Block starts, list and task markers, definitions and footnotes, which make copies, and blank lines, for the block shapes that normalizing rewrites.
pub const BLOCKY: &[&str] = &[
    "- ",
    "* ",
    "  ",
    "    ",
    "> ",
    "1. ",
    "2) ",
    "[ ] ",
    "[x] ",
    "[^a]",
    "[^b]",
    "[^a]: ",
    "[^b]: ",
    "[a]: /u\n",
    "[b]: /v\n",
    "[a]",
    "[b][a]",
    "\n",
    "\n",
    "\n\n",
    "# ",
    "Setext\n---\n",
    "```\n",
    "~~~",
    "<div>",
    "<b>",
    "| a |\n| - |\n",
    "a",
    "b c",
    "*b*",
    "\t",
    "***",
    "<!-- x -->",
    "  \n",
    "\\",
];

/// Pieces of raw HTML, whole and partial, among line endings, container starts, escapes and the characters that end or break a tag, for inline HTML values.
pub const HTML: &[&str] = &[
    "<",
    ">",
    "/>",
    "<b",
    "</b",
    "<a:b",
    "</a:b",
    " ",
    "\t",
    "\n",
    "\r\n",
    "\r",
    "\n\n",
    "  ",
    "x",
    " c",
    "=",
    "\"",
    "'",
    "`",
    "&amp;",
    "\\",
    "\0",
    "<!--",
    "-->",
    "-",
    "<?",
    "?>",
    "<!X",
    "<![CDATA[",
    "]]>",
    "]",
    "> ",
    "- ",
    "1. ",
    "    ",
    "# ",
    "---\n",
    "| a |\n| - |\n| ",
    "*",
    "[",
    "](",
    ")",
    "`",
    "<div>",
    "<b c=\"d\">",
    "<b\nc='d'>",
];

/// Raw HTML pieces of one to sixteen, so most inputs hold inline HTML.
pub fn html(random: &mut Random) -> String {
    random.concatenate(HTML, 16)
}

/// Container starts, including those that take part of a tab, for HTML block lines.
const HTML_BLOCK_CONTAINERS: &[&str] = &[
    "", "", "> ", ">", ">\t", "- ", "-\t", "1. ", "1.\t", "  ", "   ",
];

/// Indentation, of spaces and tabs, before an HTML block line.
const HTML_BLOCK_INDENTS: &[&str] = &[
    "", "", " ", "  ", "   ", "\t", " \t", "  \t", "   \t", "\t\t", "    ", "      ",
];

/// What follows the indentation: block starts of each kind, their end conditions, and text.
const HTML_BLOCK_CONTENT: &[&str] = &[
    "<div>",
    "</div>",
    "<pre>",
    "</pre>",
    "<!--",
    "-->",
    "<?",
    "?>",
    "<!X",
    ">",
    "<![CDATA[",
    "]]>",
    "<b>",
    "<a:b>",
    "<b> x",
    "x",
    "a b",
    "",
    "",
    "<script>",
    "</script>",
    "<style>",
    "</style>",
    "<textarea>",
    "</textarea>",
    "<PRE>",
    "</SCRIPT>",
    "<DIV>",
    "<div class=\"a\">",
    "<pre lang='x'>",
    "<b c=d>",
    "<a:b c=\"d\">",
];

/// Lines of HTML blocks, whole and partial, in and out of containers, with blank lines and tabs
/// that a container takes part of, for HTML block values under every parse option.
pub fn html_blocks(random: &mut Random) -> String {
    let mut source = String::new();
    for _ in 0..=random.below(8) {
        for _ in 0..random.below(3) {
            source.push_str(random.pick(HTML_BLOCK_CONTAINERS));
        }
        source.push_str(random.pick(HTML_BLOCK_INDENTS));
        source.push_str(random.pick(HTML_BLOCK_CONTENT));
        if random.below(3) == 0 {
            source.push_str(random.pick(HTML_BLOCK_CONTENT));
        }
        source.push('\n');
    }
    if random.below(2) == 0 {
        source.pop();
    }
    source
}

/// Prose-like Markdown of one to twelve realistic pieces.
pub fn realistic(random: &mut Random) -> String {
    random.concatenate(REALISTIC, 12)
}

/// Attention, escapes and line endings, one character at a time.
pub fn soup(random: &mut Random) -> String {
    random.concatenate(SOUP, 12)
}

/// Markers next to encoded whitespace and letters, sometimes after a block start.
pub fn edge(random: &mut Random) -> String {
    let mut source = String::new();
    if random.below(4) == 0 {
        source.push_str(random.pick(EDGE_BLOCK));
    }
    source.push_str(&random.concatenate(EDGE, 12));
    if source.starts_with("| ") {
        source.push_str(" |\n| - |");
    }
    source
}

/// Emphasis and strong nested three deep around punctuation, which no run of their own spells,
/// with encoded whitespace, escaped markers and line endings next to them, nested in attention
/// and links and side by side.
const ATTENTION_CORE: &[&str] = &[
    "***|*~*",
    "***.*",
    "***.**",
    "___|_~_",
    "*__._*",
    "**_._**",
    "***|*",
    "*_*.*_*",
    "___.___",
    "**.*b._~_**",
    "*___._._*",
    "_*_._*_",
];
const ATTENTION_EDGE: &[&str] = &[
    "&#x20;", "\\*", "\\_", " ", "&#xA;", "\\*.", ".\\_", "a\\*", "\\_a", "", "", "(", "|",
    "&#x9;", "\n",
];
const ATTENTION_BETWEEN: &[&str] = &["", " ", "a", ".", "\\*", "\\_", "&#x20;", "\\* ", " \\_"];
const ATTENTION_BLOCK: &[&str] = &["", "", "", "# ", "| ", "> ", "- "];

fn attention_item(random: &mut Random, depth: usize) -> String {
    let inner = if depth == 0 || random.below(3) == 0 {
        let edge = random.pick(ATTENTION_EDGE);
        let core = random.pick(ATTENTION_CORE);
        format!("{edge}{core}{}", random.pick(ATTENTION_EDGE))
    } else {
        attention_sequence(random, depth - 1)
    };
    match random.below(9) {
        0 => format!("~~{inner}~~"),
        1 => format!("_{inner}_"),
        2 => format!("**{inner}**"),
        3 => format!("[{inner}](u)"),
        4 => format!("*a {inner}*"),
        5 => format!("__{inner} b__"),
        6 => format!("*{inner}*"),
        _ => inner,
    }
}

fn attention_sequence(random: &mut Random, depth: usize) -> String {
    let mut source = attention_item(random, depth);
    for _ in 0..random.below(3) {
        source.push_str(random.pick(ATTENTION_BETWEEN));
        source.push_str(&attention_item(random, depth));
    }
    source
}

/// Attention without a spelling of its own runs, next to whitespace, escaped markers and line
/// endings, sometimes after a block start.
pub fn attention(random: &mut Random) -> String {
    let mut source = String::from(random.pick(ATTENTION_BLOCK));
    source.push_str(&attention_sequence(random, 2));
    if source.starts_with("| ") {
        source.push_str(" |\n| - |");
    }
    source
}

/// Tilde runs among letters, attention, escapes, code and links.
pub fn strike(random: &mut Random) -> String {
    random.concatenate(STRIKE, 10)
}

/// Attention, literals and languages, of one to eight pieces.
pub fn language(random: &mut Random) -> String {
    random.concatenate(LANGUAGE, 8)
}

/// Block structure of one to fourteen pieces.
pub fn blocky(random: &mut Random) -> String {
    random.concatenate(BLOCKY, 14)
}

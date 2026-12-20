// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2025, by Titus Wormer.
// Copyright, 2023, by cel.
// Copyright, 2025, by Ophir Lojkine.
// Copyright, 2026, by Samuel Williams.

use crate::util::line_ending::LineEnding;
use alloc::string::String;
use core::convert::TryFrom;
use core::str::FromStr;

/// Configuration that describes how to parse from markdown.
///
/// The `CommonMark` core is always enabled, and each field selects an
/// extension. See [`Options::commonmark`] for the scheme restriction on
/// angle-bracket autolinks.
///
/// In most cases, you will want to use the default trait, or the `gfm` or
/// `commonmark` method. [`Options`] lists what each preset enables.
///
/// A [`Document`](crate::Document) records the options it was parsed with as its
/// [`Document::parse_options`](crate::Document::parse_options), and holds only what a parse with
/// them could produce. Serialized, as in [`Options`]' `parse` field or a document's `options` field,
/// the options have one camel-case key for each field, such as `{"table": true}`, and a missing key
/// takes its default.
///
/// ## Examples
///
/// ```
/// use base_markdown::ParseOptions;
/// # fn main() {
///
/// // Use the default trait to parse `CommonMark` with the common extensions:
/// let default = ParseOptions::default();
///
/// // Use the `commonmark` method to parse markdown according to `CommonMark`:
/// let commonmark = ParseOptions::commonmark();
///
/// // Use the `gfm` method to parse markdown according to GFM:
/// let gfm = ParseOptions::gfm();
///
/// // Or, mix and match, here `CommonMark` with tables only:
/// let custom = ParseOptions {
///   table: true,
///   ..ParseOptions::commonmark()
/// };
/// # }
/// ```
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(default, rename_all = "camelCase")
)]
pub struct ParseOptions {
    /// Frontmatter with an unindented opening fence on the first document line,
    /// outside list items and blockquotes, and a matching closing fence.
    ///
    /// Frontmatter is language-agnostic, following [Markly](https://github.com/socketry/markly) and [cmarkly](https://github.com/socketry/cmarkly). It opens with exactly `---` or `+++` and closes with the same three characters on a line of its own, optionally followed by spaces or tabs, and is stored as the body on the root [`Tag::Document`][crate::stream::Tag::Document], whose syntax is [`NodeSyntax::Frontmatter`][crate::NodeSyntax::Frontmatter]. Untagged `---` and `+++` imply YAML and TOML, with an empty info string, and a format hint after the opening fence (such as `--- json` or `---yaml`) supplies an explicit language. The parser preserves the raw body and the full authored info string without parsing the named format; [`Document::frontmatter`][crate::Document::frontmatter] returns the body, the lines between the fences, each with its line ending. HTML omits the frontmatter. A backtick or tilde code fence is never frontmatter, even at the start of a document, and fences later in a document and unclosed fences remain ordinary Markdown.
    ///
    /// Markdown serialization retains the stored info string and body while normalizing spacing around the info string. It writes `+++` instead of `---`, or `---` instead of `+++`, when an edited body has a line that would close the fence, writing the implied language explicitly when the info has none. A body is valid only in the form the parser stores it: its line endings are LF, and one that is not empty ends in one, so its last line ends before the closing fence; a body with a CR, or that does not end in LF, is rejected with [`StreamError::InvalidValue`][crate::stream::StreamError::InvalidValue]. A frontmatter node whose syntax has another fence character, such as one built by hand with a backtick or tilde code fence, is written as `---` followed by its info as the language hint; with empty info that is plain `---`, which implies YAML. A body with both a `---` and a `+++` line cannot be written. Round trips preserve the body and effective language.
    ///
    /// ````
    /// use base_markdown::{Document, NodeSyntax, ParseOptions};
    ///
    /// let options = ParseOptions::default();
    /// let document = Document::parse("--- json title=example\n{\"draft\": true}\n---\n\n# Hello", &options).unwrap();
    /// let Some(NodeSyntax::Frontmatter { info, .. }) = document.syntax(document.root()) else { panic!() };
    /// assert_eq!(info.resolve(document.source()).unwrap(), "json title=example");
    /// assert_eq!(document.frontmatter(), Some("{\"draft\": true}\n"));
    /// ````
    ///
    /// ````markdown
    /// > | ---
    ///     ^^^
    /// > | title: Neptune
    ///     ^^^^^^^^^^^^^^
    /// > | ---
    ///     ^^^
    /// ````
    pub frontmatter: bool,
    /// Autolink literal.
    ///
    /// ```markdown
    /// > | https://example.com
    ///     ^^^^^^^^^^^^^^^^^^^
    /// ```
    ///
    /// `http`, `https`, `ftp`, `sftp`, `ssh`, `irc` and `ircs` followed by `://` and a domain, `mailto:` and `xmpp:` followed by an email address (`xmpp:` also with an optional `/resource`), `www.` domains and email addresses form links, with schemes in any case. `tel:` and `sms:` link only in angle brackets. A `www.` literal links to `https://`, so `www.example.com` links to `https://www.example.com`, and an email address to `mailto:`.
    ///
    /// Domains must be RFC 952 and RFC 1123 host names, which is stricter than GitHub: see [`Options::gfm`](crate::Options::gfm).
    pub autolink_literal: bool,
    /// Footnotes: definitions and the calls that refer to them.
    ///
    /// ```markdown
    /// > | a[^b]
    ///      ^^^^
    /// > |
    /// > | [^b]: c
    ///     ^^^^^^^
    /// ```
    ///
    /// Without footnotes, `[^b]: c` is a link reference definition whose
    /// label starts with `^`, and `a[^b]` refers to it.
    pub footnote: bool,
    /// Unbound references: every reference is one whether or not its label is defined, and one
    /// that no definition binds renders as its text.
    ///
    /// ```markdown
    /// > | [a] and [b][c], [^d]
    ///     ^^^     ^^^^^^  ^^^^
    /// ```
    ///
    /// A shortcut `[t]`, a collapsed reference `[t][]` and a full one `[t][l]` are references to
    /// their labels, and, with [`ParseOptions::footnote`], `[^d]` is a footnote call where `d`
    /// holds no whitespace but at its ends. One that no definition binds is unbound: a
    /// [`Document`](crate::Document) keeps it by name, so a definition added later binds it, and it
    /// renders as its text, so `[a]` alone renders `[a]`, as without this option.
    ///
    /// Definitions then decide only where a link leads, never how text is read, so reading text
    /// never depends on them: a fragment that
    /// [`Resolution::parse_children`](crate::Resolution::parse_children) reads, text read before
    /// the definitions that follow it, and definitions supplied from outside the document all
    /// leave the same text read the same way, bound by name afterwards. Without this option,
    /// `CommonMark` reads brackets as a reference only where a definition anywhere in the document
    /// binds the label, and that changes what emphasis pairs with and which brackets are text.
    ///
    /// An inline link `[t](d)` still wins where it is one. A reference inside the text of another
    /// link is text, so only an inline link, or a footnote call, keeps the brackets around it
    /// from being a link: `[[Bug #17268]](https://bugs.ruby-lang.org/issues/17268)` is a link
    /// whose text is `[Bug #17268]`, where `CommonMark` reads that text as a reference when
    /// `Bug #17268` is defined. `design/unbound-references.md` gives the rule and what it changes.
    ///
    /// [`ParseOptions::default`] turns this on; [`ParseOptions::commonmark`] and
    /// [`ParseOptions::gfm`] keep it off, as the `CommonMark` spec and GitHub read brackets as a
    /// reference only where its label is defined.
    pub unbound_references: bool,
    /// Strikethrough, and which runs of tildes form it.
    ///
    /// ```markdown
    /// > | a ~~b~~ c.
    ///       ^^^^^
    /// ```
    ///
    /// [`Strikethrough::Double`] lets two tildes form strikethrough, and
    /// [`Strikethrough::SingleOrDouble`] also one, as on GitHub. Serialized, it is
    /// `"off"`, `"double"` or `"singleOrDouble"`.
    ///
    /// ```
    /// use base_markdown::{to_html, to_html_with_options, Options, ParseOptions, Strikethrough};
    ///
    /// // A single tilde is text by default:
    /// assert_eq!(to_html("~a~ ~~b~~"), "<p>~a~ <del>b</del></p>");
    ///
    /// // `SingleOrDouble`, as GFM uses, turns it on:
    /// let options = Options {
    ///     parse: ParseOptions { strikethrough: Strikethrough::SingleOrDouble, ..ParseOptions::default() },
    ///     ..Options::default()
    /// };
    /// assert_eq!(to_html_with_options("~a~ ~~b~~", &options), "<p><del>a</del> <del>b</del></p>");
    /// ```
    pub strikethrough: Strikethrough,
    /// Inline code language: a language prefix, such as `rust:`, directly
    /// before inline code.
    ///
    /// ```markdown
    /// > | Call rust:`main()`.
    ///          ^^^^^^^^^^^^^
    /// ```
    ///
    /// The prefix is removed from the surrounding text and stored as the
    /// inline code's `language`, and HTML rendering emits a `language-*`
    /// class. A language is ASCII: it starts with a letter or digit, followed
    /// by any number of letters, digits, `_`, `-`, `+`, `#` and `.`. It is the
    /// longest such run that ends at a `:` directly before the opening
    /// backtick, so `xrust:` names `xrust`; a run that starts with another
    /// character, such as `-rust:`, is text. As `_` is a language character,
    /// the prefix can take underscores that would otherwise delimit emphasis:
    /// ``a-_b_:`x` `` is code in the language `a-_b_`, where without the
    /// extension `_b_` is emphasis.
    ///
    /// The language belongs to the code, so a literal autolink
    /// ([`ParseOptions::autolink_literal`]) ends before it: ``www.a.b:`c` `` is
    /// code in the language `www.a.b`, not a link. Otherwise a literal runs
    /// across code spans, as on GitHub: ``www.a.b`c` `` is one link, and so
    /// is ``www.a.b:`c` `` without this extension. A literal left with no
    /// domain before the language is text: ``https://a.b:`x` `` is `https://`
    /// and code in the language `a.b`.
    ///
    /// This changes how `CommonMark` reads a word, a `:` and code with no space
    /// before the backtick, such as ``word:`code` ``: without it, `word:` is
    /// text. A space before the backtick, as in ``word: `code` ``, keeps it
    /// text. [`ParseOptions::default`] enables it, and [`ParseOptions::gfm`] and
    /// [`ParseOptions::commonmark`] do not, as GitHub and `CommonMark` read the
    /// prefix as text.
    ///
    /// ```
    /// use base_markdown::{to_html, to_html_with_options, Options};
    ///
    /// assert_eq!(
    ///     to_html("Call rust:`main()`."),
    ///     "<p>Call <code class=\"language-rust\">main()</code>.</p>"
    /// );
    ///
    /// // GFM and CommonMark read the prefix as text:
    /// assert_eq!(
    ///     to_html_with_options("Call rust:`main()`.", &Options::gfm()),
    ///     "<p>Call rust:<code>main()</code>.</p>"
    /// );
    /// ```
    pub inline_code_info: bool,
    /// HTML blocks that continue across blank lines before more HTML.
    ///
    /// `CommonMark` ends an HTML block that starts with a block-level tag, such
    /// as `<div>`, `<table>` or `<details>` (its kind 6), or with any other
    /// complete tag alone on its line (kind 7), at the first blank line, and a
    /// line indented four columns or more after it is indented code. HTML with
    /// blank lines between nested elements, as agents and formatters often
    /// write it, then falls apart: in
    ///
    /// ```html
    /// <div class="card">
    ///   <div class="body">
    ///     <p>a</p>
    ///
    ///     <p>b</p>
    ///   </div>
    /// </div>
    /// ```
    ///
    /// `    <p>b</p>` is indented code, and a `<table>` with a blank line
    /// between its cells breaks the same way.
    ///
    /// The rule: HTML that starts a line after blank lines inside an HTML
    /// block of kind 6 or 7 continues the block, at any indentation, and the
    /// blank lines are part of it. A comment, `<pre>`, `<script>` or similar
    /// (kinds 1–5) runs to its own end condition, as in `CommonMark`, over
    /// blank lines in it, and the block goes on after it; one that no line
    /// closes runs to the end of its container, as an unclosed one at the
    /// margin does, where `CommonMark` would show it as indented code. Anything else after a blank
    /// line, Markdown included, ends the block there, exactly as in
    /// `CommonMark`.
    ///
    /// In detail: the line must continue every container the block is in. A
    /// comment, `<pre>`, `<script>` or similar indented less than four
    /// columns, counted as for indented code, with tabs to their true columns,
    /// is a block of its own, as in `CommonMark`, so that a line of text
    /// right after its end is Markdown: it continues the block only where
    /// `CommonMark` would read indented code.
    ///
    /// The HTML so differs from `CommonMark`'s in three ways. HTML indented
    /// four columns or more after a blank line in an HTML block stays HTML,
    /// rather than becoming indented code. A line of kind 6 or 7 indented
    /// less, which `CommonMark` reads as an HTML block of its own, joins the
    /// block before it, which differs only by the blank line between them.
    /// And a blank line kept inside a block, like one inside fenced code, does
    /// not make a list loose. Text after a blank line is Markdown, as in
    /// `CommonMark`, however far it is indented: text, not tags, indented four
    /// columns or more is still indented code. GitHub's pattern of Markdown
    /// inside `<details>` reads as it does in `CommonMark`.
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options};
    ///
    /// let options = Options {
    ///     compile: CompileOptions { allow_dangerous_html: true, ..CompileOptions::default() },
    ///     ..Options::default()
    /// };
    /// let card = "<div class=\"card\">\n  <div class=\"body\">\n    <p>a</p>\n\n    <p>b</p>\n  </div>\n</div>";
    /// // One HTML block, as written:
    /// assert_eq!(to_html_with_options(card, &options), card);
    /// // `CommonMark` reads `<p>b</p>` as indented code:
    /// let commonmark = Options { parse: Options::commonmark().parse, compile: options.compile.clone() };
    /// assert_eq!(
    ///     to_html_with_options(card, &commonmark),
    ///     "<div class=\"card\">\n  <div class=\"body\">\n    <p>a</p>\n<pre><code>&lt;p&gt;b&lt;/p&gt;\n</code></pre>\n  </div>\n</div>"
    /// );
    ///
    /// // Markdown after a blank line is Markdown, as in `CommonMark`:
    /// let details = "<details>\n<summary>More</summary>\n\n**bold**\n\n</details>";
    /// let expected = "<details>\n<summary>More</summary>\n<p><strong>bold</strong></p>\n</details>";
    /// assert_eq!(to_html_with_options(details, &options), expected);
    /// assert_eq!(to_html_with_options(details, &commonmark), expected);
    /// ```
    ///
    /// [`ParseOptions::default`] enables it, and [`ParseOptions::gfm`] and
    /// [`ParseOptions::commonmark`] do not.
    pub html_block_blank_lines: bool,
    /// Namespace prefixes in HTML tag names, such as `<svg:circle/>`.
    ///
    /// A `CommonMark` tag name is an ASCII letter followed by ASCII letters,
    /// digits and `-`, so `<svg:circle/>` and `</m:math>` are text. With this
    /// extension a tag name may also be a prefix and a local name divided by
    /// one `:`, each following that rule, in open and closing tags, in HTML
    /// blocks and inline HTML. So `<svg:circle/>`, `</m:math>` and
    /// `<a-b:c-d1>` are tags, and `<a::b>`, `<a:>`, `<:a>`, `<a:1>` and
    /// `<a:b:c>` are not. A namespaced tag starts an HTML block only alone on
    /// its line (kind 7), so it never interrupts a paragraph.
    ///
    /// No angle-bracket autolink is a namespaced tag, as a `tel:` or `sms:`
    /// target starts with `+` or a digit, a host scheme needs `//` and
    /// `mailto:` and `xmpp:` need `@`, so `<tel:1>` and
    /// `<mailto:a@example.com>` are links under every preset.
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options};
    ///
    /// let options = Options {
    ///     compile: CompileOptions { allow_dangerous_html: true, ..CompileOptions::default() },
    ///     ..Options::default()
    /// };
    /// assert_eq!(to_html_with_options("a <svg:circle/> b", &options), "<p>a <svg:circle/> b</p>");
    /// assert_eq!(to_html_with_options("a <a:1> b", &options), "<p>a &lt;a:1&gt; b</p>");
    /// // `CommonMark` reads the namespaced tag as text:
    /// let commonmark = Options { parse: Options::commonmark().parse, compile: options.compile.clone() };
    /// assert_eq!(
    ///     to_html_with_options("a <svg:circle/> b", &commonmark),
    ///     "<p>a &lt;svg:circle/&gt; b</p>"
    /// );
    /// ```
    ///
    /// [`ParseOptions::default`] enables it, and [`ParseOptions::gfm`] and
    /// [`ParseOptions::commonmark`] do not.
    pub html_tag_namespaces: bool,
    /// Table.
    ///
    /// ```markdown
    /// > | | a |
    ///     ^^^^^
    /// > | | - |
    ///     ^^^^^
    /// > | | b |
    ///     ^^^^^
    /// ```
    ///
    /// A row holds the cells written in it, as many as the head has, fewer or more, in the
    /// events and in a [`Document`](crate::Document) ([`Tag::Table`](crate::stream::Tag::Table)).
    /// A line of only a pipe holds none, so, as in cmark-gfm, it is no row: it ends the table and
    /// is read as whatever it starts.
    /// The HTML gives a row an empty cell for each column of the head it lacks and leaves out its
    /// cells after the last column, as GFM requires. Once the rows of a table lack more than
    /// 16,384 cells in all, the next line ends the table and is read as whatever it starts,
    /// usually a paragraph, so that the HTML stays linear in the source. cmark-gfm has the same
    /// rule with a limit of 524,288 ([`Options::gfm`]).
    ///
    /// ```
    /// use base_markdown::to_html;
    ///
    /// // Rows of one cell under a head of 129 columns each lack 128 cells: the 129th row crosses
    /// // 16,384 and is still padded, and the 130th ends the table.
    /// let head = "|a".repeat(129) + "\n" + &"|-".repeat(129) + "\n";
    /// let html = to_html(&(head + &"b\n".repeat(129) + "c\nd\n"));
    /// assert_eq!(html.matches("<tr>").count(), 1 + 129);
    /// assert!(html.ends_with("</table>\n<p>c\nd</p>\n"));
    /// ```
    pub table: bool,
    /// Task list item.
    ///
    /// ```markdown
    /// > | * [x] y.
    ///       ^^^
    /// ```
    pub task_list_item: bool,
}

impl Default for ParseOptions {
    /// `CommonMark` with the extensions most documents expect: tables, task
    /// list items, footnotes, strikethrough with two tildes, literal
    /// autolinks, frontmatter, inline code languages, HTML blocks that
    /// continue across blank lines before more HTML, with namespaced tag
    /// names, and unbound references. Single-tilde strikethrough is off.
    ///
    /// [`Options`] lists what each preset enables.
    fn default() -> Self {
        Self {
            frontmatter: true,
            strikethrough: Strikethrough::Double,
            inline_code_info: true,
            html_block_blank_lines: true,
            html_tag_namespaces: true,
            unbound_references: true,
            ..Self::gfm()
        }
    }
}

/// Which runs of tildes form strikethrough, if any: [`ParseOptions::strikethrough`].
///
/// A run of three or more tildes never forms strikethrough, and an opening run
/// pairs only with a closing run of the same length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub enum Strikethrough {
    /// No strikethrough, as in `CommonMark`: `~~a~~` and `~a~` are text.
    Off,
    /// Two tildes form strikethrough and one is text: `~~a~~` is struck
    /// through, and `~a~` is text. [`ParseOptions::default`] uses this, as `~`
    /// often means "approximately", as in `~5 min` or `~3 GB`.
    Double,
    /// One or two tildes form strikethrough: `~~a~~` and `~a~` are both
    /// struck through, as on GitHub and in the GFM specification.
    /// [`ParseOptions::gfm`] uses this.
    SingleOrDouble,
}

impl ParseOptions {
    /// `CommonMark`, with no extensions.
    ///
    /// `CommonMark` is a relatively strong specification of how markdown
    /// works.
    /// Most markdown parsers try to follow it.
    ///
    /// For more information, see the `CommonMark` specification:
    /// <https://spec.commonmark.org>.
    ///
    /// This is the default of earlier releases.
    ///
    /// Parsing differs from `CommonMark` in one deliberate way, which
    /// [`Options::commonmark`](crate::Options::commonmark) describes.
    pub fn commonmark() -> Self {
        Self {
            frontmatter: false,
            autolink_literal: false,
            footnote: false,
            strikethrough: Strikethrough::Off,
            inline_code_info: false,
            html_block_blank_lines: false,
            html_tag_namespaces: false,
            unbound_references: false,
            table: false,
            task_list_item: false,
        }
    }

    /// GFM.
    ///
    /// GFM stands for **GitHub flavored markdown**.
    /// GFM extends `CommonMark` and adds support for autolink literals,
    /// footnotes, strikethrough, tables, and tasklists. Strikethrough forms
    /// with one or two tildes, as on GitHub.
    ///
    /// For more information, see the GFM specification:
    /// <https://github.github.com/gfm/>.
    ///
    /// Parsing differs from GitHub in a few deliberate ways, which
    /// [`Options::gfm`](crate::Options::gfm) lists.
    pub fn gfm() -> Self {
        Self {
            autolink_literal: true,
            footnote: true,
            strikethrough: Strikethrough::SingleOrDouble,
            inline_code_info: false,
            html_block_blank_lines: false,
            html_tag_namespaces: false,
            unbound_references: false,
            table: true,
            task_list_item: true,
            frontmatter: false,
        }
    }
}

/// Configuration that describes how to compile to HTML.
///
/// You likely either want to turn on the dangerous options
/// (`allow_dangerous_html`, `allow_dangerous_protocol`) when dealing with
/// input you trust, or want to customize how footnotes are compiled
/// (typically because the input markdown is not in English).
///
/// ## Examples
///
/// ```
/// use base_markdown::CompileOptions;
/// # fn main() {
///
/// // Use the default trait to get safe defaults:
/// let safe = CompileOptions::default();
///
/// // Live dangerously / trust the author:
/// let danger = CompileOptions {
///   allow_dangerous_html: true,
///   allow_dangerous_protocol: true,
///   ..CompileOptions::default()
/// };
///
/// // In French:
/// let enFrançais = CompileOptions {
///   footnote_back_label: Some("Arrière".into()),
///   footnote_label: Some("Notes de bas de page".into()),
///   ..CompileOptions::default()
/// };
/// # }
/// ```
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(default, rename_all = "camelCase")
)]
pub struct CompileOptions {
    /// Whether to allow all values in images.
    ///
    /// The default is `false`,
    /// which lets `allow_dangerous_protocol` control protocol safety for
    /// both links and images.
    ///
    /// Pass `true` to allow all values as `src` on images,
    /// regardless of `allow_dangerous_protocol`.
    /// This is safe because the
    /// [HTML specification][whatwg-html-image-processing]
    /// does not allow executable code in images.
    ///
    /// [whatwg-html-image-processing]: https://html.spec.whatwg.org/multipage/images.html#images-processing-model
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options};
    ///
    /// // By default, some protocols in image sources are dropped:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "![](data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==)",
    ///         &Options::default()
    ///     ),
    ///     "<p><img src=\"\" alt=\"\" /></p>"
    /// );
    ///
    /// // Turn `allow_any_img_src` on to allow all values as `src` on images.
    /// // This is safe because browsers do not execute code in images.
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "![](javascript:alert(1))",
    ///         &Options {
    ///             compile: CompileOptions {
    ///               allow_any_img_src: true,
    ///               ..CompileOptions::default()
    ///             },
    ///             ..Options::default()
    ///         }
    ///     ),
    ///     "<p><img src=\"javascript:alert(1)\" alt=\"\" /></p>"
    /// );
    /// ```
    pub allow_any_img_src: bool,

    /// Whether to allow (dangerous) HTML.
    ///
    /// The default is `false`, which still parses the HTML according to
    /// `CommonMark` but shows the HTML as text instead of as elements.
    ///
    /// Pass `true` for trusted content to get actual HTML elements.
    ///
    /// HTML in an image's alternative text is escaped either way, as that text is plain text in
    /// the `alt` attribute, where a line ending is a space, as in cmark-gfm.
    ///
    /// When using GFM, make sure to also turn off `tagfilter`.
    /// Otherwise, some dangerous HTML is still ignored.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html, to_html_with_options, CompileOptions, Options};
    ///
    /// // `markdown-rs` is safe by default:
    /// assert_eq!(
    ///     to_html("Hi, <i>venus</i>!"),
    ///     "<p>Hi, &lt;i&gt;venus&lt;/i&gt;!</p>"
    /// );
    ///
    /// // Turn `allow_dangerous_html` on to allow potentially dangerous HTML:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "Hi, <i>venus</i>!",
    ///         &Options {
    ///             compile: CompileOptions {
    ///               allow_dangerous_html: true,
    ///               ..CompileOptions::default()
    ///             },
    ///             ..Options::default()
    ///         }
    ///     ),
    ///     "<p>Hi, <i>venus</i>!</p>"
    /// );
    /// ```
    pub allow_dangerous_html: bool,

    /// Whether to allow dangerous protocols in links and images.
    ///
    /// The default is `false`, which drops URLs in links and images that use
    /// dangerous protocols.
    ///
    /// Pass `true` for trusted content to support all protocols.
    ///
    /// URLs that have no protocol (which means it’s relative to the current
    /// page, such as `./some/page.html`) and URLs that have a safe protocol
    /// (for images: `http`, `https`; for links: the autolink schemes, `http`,
    /// `https`, `ftp`, `sftp`, `ssh`, `irc`, `ircs`, `mailto`, `xmpp`, `tel`
    /// and `sms`), are safe.
    /// All other URLs are dangerous and dropped.
    ///
    /// When the option `allow_all_protocols_in_img` is enabled,
    /// `allow_dangerous_protocol` only applies to links.
    ///
    /// This is safe because the
    /// [HTML specification][whatwg-html-image-processing]
    /// does not allow executable code in images.
    /// All modern browsers respect this.
    ///
    /// [whatwg-html-image-processing]: https://html.spec.whatwg.org/multipage/images.html#images-processing-model
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html, to_html_with_options, CompileOptions, Options};
    ///
    /// // `markdown-rs` is safe by default:
    /// assert_eq!(
    ///     to_html("[a](javascript:alert(1))"),
    ///     "<p><a href=\"\">a</a></p>"
    /// );
    ///
    /// // Turn `allow_dangerous_protocol` on to allow potentially dangerous protocols:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[a](javascript:alert(1))",
    ///         &Options {
    ///             compile: CompileOptions {
    ///               allow_dangerous_protocol: true,
    ///               ..CompileOptions::default()
    ///             },
    ///             ..Options::default()
    ///         }
    ///     ),
    ///     "<p><a href=\"javascript:alert(1)\">a</a></p>"
    /// );
    /// ```
    pub allow_dangerous_protocol: bool,

    // To do: `doc_markdown` is broken.
    #[allow(clippy::doc_markdown)]
    /// Default line ending to use when compiling to HTML, for line endings not
    /// in `value`.
    ///
    /// Parsed values store every line ending as `\n`, whether the document
    /// uses `\n`, `\r\n` or `\r`, so line endings in content and between
    /// blocks are compiled as `\n`.
    /// In some cases, such as `> a`, CommonMark requires that extra line
    /// endings are added: `<blockquote>\n<p>a</p>\n</blockquote>`.
    ///
    /// Those are `\n` too when the document has a line ending.
    /// If there is no line ending, `default_line_ending` is used.
    /// If that isn’t configured, `\n` is used.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html, to_html_with_options, CompileOptions, LineEnding, Options};
    ///
    /// // `markdown-rs` uses `\n` by default:
    /// assert_eq!(
    ///     to_html("> a"),
    ///     "<blockquote>\n<p>a</p>\n</blockquote>"
    /// );
    ///
    /// // Define `default_line_ending` to configure the default:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "> a",
    ///         &Options {
    ///             compile: CompileOptions {
    ///               default_line_ending: LineEnding::CarriageReturnLineFeed,
    ///               ..CompileOptions::default()
    ///             },
    ///             ..Options::default()
    ///         }
    ///     ),
    ///     "<blockquote>\r\n<p>a</p>\r\n</blockquote>"
    /// );
    /// ```
    pub default_line_ending: LineEnding,

    /// Textual label to describe the backreference back to footnote calls.
    ///
    /// The default value is `"Back to content"`.
    /// Change it when the markdown is not in English.
    ///
    /// This label is used in the `aria-label` attribute on each backreference
    /// (the `↩` links).
    /// It affects users of assistive technology.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options, ParseOptions};
    ///
    /// // `"Back to content"` is used by default:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options::gfm()
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    ///
    /// // Pass `footnote_back_label` to use something else:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               footnote_back_label: Some("Arrière".into()),
    ///               ..CompileOptions::gfm()
    ///             }
    ///         }
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Arrière\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    /// ```
    pub footnote_back_label: Option<String>,

    /// Prefix to use before the `id` attribute on footnotes to prevent them
    /// from *clobbering*.
    ///
    /// The default is `"user-content-"`.
    /// Pass `Some("".into())` for trusted markdown and when you are careful
    /// with polyfilling.
    /// You could pass a different prefix.
    ///
    /// DOM clobbering is this:
    ///
    /// ```html
    /// <p id="x"></p>
    /// <script>alert(x) // `x` now refers to the `p#x` DOM element</script>
    /// ```
    ///
    /// The above example shows that elements are made available by browsers,
    /// by their ID, on the `window` object.
    /// This is a security risk because you might be expecting some other
    /// variable at that place.
    /// It can also break polyfills.
    /// Using a prefix solves these problems.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options, ParseOptions};
    ///
    /// // `"user-content-"` is used by default:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options::gfm()
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    ///
    /// // Pass `footnote_clobber_prefix` to use something else:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               footnote_clobber_prefix: Some("".into()),
    ///               ..CompileOptions::gfm()
    ///             }
    ///         }
    ///     ),
    ///     "<p><sup><a href=\"#fn-a\" id=\"fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"fn-a\">\n<p>b <a href=\"#fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    /// ```
    pub footnote_clobber_prefix: Option<String>,

    /// Attributes to use on the footnote label.
    ///
    /// The default value is `"class=\"sr-only\""`.
    /// Change it to show the label and add other attributes.
    ///
    /// This label is typically hidden visually (assuming a `sr-only` CSS class
    /// is defined that does that), and thus affects screen readers only.
    /// If you do have such a class, but want to show this section to everyone,
    /// pass an empty string.
    /// You can also add different attributes.
    ///
    /// > 👉 **Note**: `id="footnote-label"` is always added, because footnote
    /// > calls use it with `aria-describedby` to provide an accessible label.
    ///
    /// > ⚠️ **Security**: the value is written into the tag as it is, unescaped,
    /// > so it is trusted input from the integrator: it can add any attribute,
    /// > such as an event handler, or end the tag. Never take it from document
    /// > authors, tenants or anyone else whose HTML you would not write as is.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options, ParseOptions};
    ///
    /// // `"class=\"sr-only\""` is used by default:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options::gfm()
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    ///
    /// // Pass `footnote_label_attributes` to use something else:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               footnote_label_attributes: Some("class=\"footnote-heading\"".into()),
    ///               ..CompileOptions::gfm()
    ///             }
    ///         }
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"footnote-heading\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    /// ```
    pub footnote_label_attributes: Option<String>,

    /// HTML tag name to use for the footnote label element.
    ///
    /// The default value is `"h2"`.
    /// Change it to match your document structure.
    ///
    /// An [`HtmlTagName`] holds only a name, so it adds no attributes.
    ///
    /// > ⚠️ **Security**: the name is still trusted input from the integrator.
    /// > Any element passes, including raw text elements such as `script`,
    /// > `style`, `textarea` and `title`, which change how a browser reads the
    /// > footnotes after them. Never take it from document authors or tenants.
    ///
    /// This label is typically hidden visually (assuming a `sr-only` CSS class
    /// is defined that does that), and thus affects screen readers only.
    /// If you do have such a class, but want to show this section to everyone,
    /// pass different attributes with the `footnote_label_attributes`
    /// option.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, HtmlTagName, Options, ParseOptions};
    ///
    /// // `"h2"` is used by default:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options::gfm()
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    ///
    /// // Pass `footnote_label_tag_name` to use something else, a name that
    /// // `HtmlTagName::new` checks:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               footnote_label_tag_name: Some(HtmlTagName::new("h1").unwrap()),
    ///               ..CompileOptions::gfm()
    ///             }
    ///         }
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h1 id=\"footnote-label\" class=\"sr-only\">Footnotes</h1>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    /// ```
    pub footnote_label_tag_name: Option<HtmlTagName>,

    /// Textual label to use for the footnotes section.
    ///
    /// The default value is `"Footnotes"`.
    /// Change it when the markdown is not in English.
    ///
    /// This label is typically hidden visually (assuming a `sr-only` CSS class
    /// is defined that does that), and thus affects screen readers only.
    /// If you do have such a class, but want to show this section to everyone,
    /// pass different attributes with the `footnote_label_attributes`
    /// option.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options, ParseOptions};
    ///
    /// // `"Footnotes"` is used by default:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options::gfm()
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    ///
    /// // Pass `footnote_label` to use something else:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "[^a]\n\n[^a]: b",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               footnote_label: Some("Notes de bas de page".into()),
    ///               ..CompileOptions::gfm()
    ///             }
    ///         }
    ///     ),
    ///     "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Notes de bas de page</h2>\n<ol>\n<li id=\"user-content-fn-a\">\n<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    /// );
    /// ```
    pub footnote_label: Option<String>,

    /// Whether or not task list HTML `<input>` items are enabled.
    ///
    /// This determines whether or not the user of the browser is able
    /// to click and toggle generated checkbox items. The default is false.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options, ParseOptions};
    ///
    /// // With `task_list_item_checkable`, generated `<input type="checkbox" />`
    /// // tags do not contain the attribute `disabled=""` and are thus toggleable by
    /// // browser users.
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "* [x] y.",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///                 task_list_item_checkable: true,
    ///                 ..CompileOptions::gfm()
    ///             }
    ///         }
    ///     ),
    ///     "<ul>\n<li><input type=\"checkbox\" checked=\"\" /> y.</li>\n</ul>"
    /// );
    /// ```
    pub task_list_item_checkable: bool,

    /// Whether to filter disallowed raw HTML tags.
    ///
    /// This option does nothing if `allow_dangerous_html` is not turned on.
    /// The default is `false`, which does not filter raw HTML tags.
    /// Pass `true` for output that is a bit closer to GitHub’s actual output.
    ///
    /// The tagfilter is kinda weird and kinda useless.
    /// The tag filter is a naïve attempt at XSS protection.
    /// You should use a proper HTML sanitizing algorithm instead.
    ///
    /// It filters a tag name with a namespace prefix by its local name, as
    /// [`ParseOptions::html_tag_namespaces`] reads one, so `<h:script>` is
    /// filtered like `<script>`, which GFM does not do: an XHTML document that
    /// binds `h` to the XHTML namespace runs it as a script.
    ///
    /// ## Examples
    ///
    /// ```
    /// use base_markdown::{to_html_with_options, CompileOptions, Options, ParseOptions};
    ///
    /// // With `allow_dangerous_html`, `markdown-rs` passes HTML through untouched:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "<iframe>",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               allow_dangerous_html: true,
    ///               ..CompileOptions::default()
    ///             }
    ///         }
    ///     ),
    ///     "<iframe>"
    /// );
    ///
    /// // Pass `tagfilter: true` to make some of that safe:
    /// assert_eq!(
    ///     to_html_with_options(
    ///         "<iframe>",
    ///         &Options {
    ///             parse: ParseOptions::gfm(),
    ///             compile: CompileOptions {
    ///               allow_dangerous_html: true,
    ///               tagfilter: true,
    ///               ..CompileOptions::default()
    ///             }
    ///         }
    ///     ),
    ///     "&lt;iframe>"
    /// );
    /// ```
    ///
    /// ## References
    ///
    /// * [*§ 6.1 Disallowed Raw HTML (extension)* in GFM](https://github.github.com/gfm/#disallowed-raw-html-extension-)
    /// * [`cmark-gfm#extensions/tagfilter.c`](https://github.com/github/cmark-gfm/blob/master/extensions/tagfilter.c)
    pub tagfilter: bool,

    /// Whether to add unique `id` attributes to headings for in-page links
    /// and tables of contents.
    ///
    /// IDs use the same text normalization and duplicate suffixes as
    /// [`Resolution::headings`][crate::Resolution::headings].
    ///
    /// The default is `false`.
    pub heading_ids: bool,
}

impl CompileOptions {
    /// `CommonMark`.
    ///
    /// This is the same as the default, and exists for parity with parse
    /// options.
    pub fn commonmark() -> Self {
        Self::default()
    }

    /// GFM.
    ///
    /// GFM stands for **GitHub flavored markdown**.
    /// On the compilation side, the GFM preset turns on the tagfilter.
    /// The tagfilter is useless, but it’s included here for consistency, and
    /// this method exists for parity to parse options.
    ///
    /// For more information, see the GFM specification:
    /// <https://github.github.com/gfm/>.
    ///
    /// HTML output differs from GitHub in a few deliberate ways, such as using
    /// LF line endings, which
    /// [`Options::gfm`](crate::Options::gfm) lists.
    pub fn gfm() -> Self {
        Self {
            tagfilter: true,
            ..Self::default()
        }
    }
}

/// An HTML tag name: an ASCII letter, then ASCII letters, digits and hyphens, as
/// `h2`, `div` or `my-label`.
///
/// A name of any other form is refused when the value is made, by
/// [`HtmlTagName::new`] or when deserializing, so no value of this type can add
/// attributes to the tag it names or end it: `h2 onclick=x`, `h2/onclick=x`
/// and `h2>` are refused. Any element passes, so the name is still trusted
/// input: see [`CompileOptions::footnote_label_tag_name`].
///
/// ## Examples
///
/// ```
/// use base_markdown::HtmlTagName;
///
/// assert_eq!(HtmlTagName::new("h3").unwrap().as_str(), "h3");
/// assert!(HtmlTagName::new("h2 onclick=alert(1)").is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(try_from = "String", into = "String")
)]
pub struct HtmlTagName(String);

impl HtmlTagName {
    /// Check that `name` is an HTML tag name, an ASCII letter then ASCII letters, digits
    /// and hyphens.
    ///
    /// # Errors
    /// Returns [`InvalidHtmlTagName`] for a name of any other form, such as an empty one or
    /// one holding a space, `/`, `=`, `>` or a quote.
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidHtmlTagName> {
        let name = name.into();
        let mut bytes = name.bytes();
        let valid = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        if valid {
            Ok(Self(name))
        } else {
            Err(InvalidHtmlTagName)
        }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for HtmlTagName {
    type Error = InvalidHtmlTagName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(name)
    }
}

impl TryFrom<&str> for HtmlTagName {
    type Error = InvalidHtmlTagName;

    fn try_from(name: &str) -> Result<Self, Self::Error> {
        Self::new(name)
    }
}

impl FromStr for HtmlTagName {
    type Err = InvalidHtmlTagName;

    /// Check that `name` is an HTML tag name, as [`HtmlTagName::new`] does.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::new(name)
    }
}

impl AsRef<str> for HtmlTagName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for HtmlTagName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<HtmlTagName> for String {
    fn from(name: HtmlTagName) -> Self {
        name.0
    }
}

/// The error of [`HtmlTagName::new`] for a name that is not an HTML tag name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidHtmlTagName;

impl core::fmt::Display for InvalidHtmlTagName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("an HTML tag name is an ASCII letter, then ASCII letters, digits and hyphens")
    }
}

impl core::error::Error for InvalidHtmlTagName {}

/// Configuration that describes how to parse from markdown and compile to
/// HTML.
///
/// `CommonMark` is the core syntax. Each extension is a field of
/// [`ParseOptions`], which describes what it recognizes. Three presets combine
/// them:
///
/// | Syntax | `default()` | `gfm()` | `commonmark()` |
/// | --- | --- | --- | --- |
/// | `CommonMark` | yes | yes | yes |
/// | `table`, `task_list_item`, `footnote`, `autolink_literal` | yes | yes | no |
/// | `strikethrough` | `Double` | `SingleOrDouble` | `Off` |
/// | `frontmatter` | yes | no | no |
/// | `inline_code_info` | yes | no | no |
/// | `html_block_blank_lines`, `html_tag_namespaces` | yes | no | no |
/// | `unbound_references` | yes | no | no |
/// | `CompileOptions::tagfilter` | no | yes | no |
///
/// * [`Options::default`] is what most documents expect: `CommonMark` and
///   GFM's tables, task list items, footnotes, strikethrough and literal
///   autolinks, with frontmatter, inline code languages and robust raw
///   HTML. Single-tilde strikethrough is off, so prose such as `~5 min`
///   stays text, and ``rust:`main()` `` is code in Rust, where GitHub and
///   `CommonMark` read `rust:` as text. An HTML block continues across a
///   blank line before more HTML, so indented HTML after it stays HTML where
///   GitHub and `CommonMark` read indented code, and `<svg:circle/>` is a
///   tag, where they read it as text.
/// * [`Options::gfm`] is GitHub-flavored Markdown, which differs from GitHub
///   in the ways it lists.
/// * [`Options::commonmark`] is strict `CommonMark`, which differs from the
///   specification only in which angle-bracket autolinks form.
///
/// Every preset links a `www.` literal, where literals are on, to
/// `https://`, and every field can be adjusted afterward.
///
/// ## Examples
///
/// ```
/// use base_markdown::{Options, ParseOptions, Strikethrough};
/// # fn main() {
///
/// // Use the default trait for `CommonMark` with the common extensions:
/// let default = Options::default();
///
/// // Use the `commonmark` method to compile markdown to HTML according to `CommonMark`:
/// let commonmark = Options::commonmark();
///
/// // Use the `gfm` method to compile markdown to HTML according to GFM:
/// let gfm = Options::gfm();
///
/// // Or adjust a preset, here to add single-tilde strikethrough:
/// let single_tilde = Options {
///     parse: ParseOptions {
///         strikethrough: Strikethrough::SingleOrDouble,
///         ..ParseOptions::default()
///     },
///     ..Options::default()
/// };
/// # }
/// ```
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(default)
)]
pub struct Options {
    /// Configuration that describes how to parse from markdown.
    pub parse: ParseOptions,
    /// Configuration that describes how to compile to HTML.
    pub compile: CompileOptions,
}

impl Options {
    /// `CommonMark`, with no extensions.
    ///
    /// For more information, see the `CommonMark` specification:
    /// <https://spec.commonmark.org>.
    ///
    /// # Differences from `CommonMark`
    ///
    /// In every preset, angle-bracket autolinks accept email addresses and only these
    /// schemes, in any case:
    ///
    /// * `http`, `https`, `ftp`, `sftp`, `ssh`, `irc` and `ircs`, followed by `://` and a host,
    ///   such as `<ssh://example.com>`.
    /// * `mailto` and `xmpp`, followed by one email address and an optional `?query`, such as
    ///   `<mailto:a@example.com?subject=x>`. `xmpp` also allows a `/resource` after the address.
    /// * `tel` and `sms`, followed by `+`, digits, `-`, `.`, `(` and `)`, with at least one
    ///   digit, such as `<tel:+1-555-0100>`.
    ///
    /// `CommonMark` accepts any scheme of 2–32 characters and an empty target. The restriction
    /// deliberately keeps `<gopher://a>`, `<http:>` and `Option<std::io::Error>` from linking.
    pub fn commonmark() -> Self {
        Self {
            parse: ParseOptions::commonmark(),
            compile: CompileOptions::commonmark(),
        }
    }

    /// GFM.
    ///
    /// GFM stands for GitHub flavored markdown.
    /// GFM extends `CommonMark` and adds support for autolink literals,
    /// footnotes, strikethrough, tables, and tasklists.
    /// On the compilation side, the GFM preset turns on the tagfilter.
    /// The tagfilter is useless, but it’s included here for consistency.
    ///
    /// For more information, see the GFM specification:
    /// <https://github.github.com/gfm/>
    ///
    /// # Differences from GitHub
    ///
    /// GitHub reads Markdown with cmark-gfm. Elsewhere, the parser follows cmark-gfm; these
    /// differences are deliberate, and each names its kind, as `design/github-compatibility.md`
    /// defines them: an artifact of how cmark-gfm is implemented, a *shortcut* for speed, *state*
    /// that it does not reset, *characters* that it drops or mangles, an *inconsistency* in how it
    /// treats equivalent input, or behaviour *against the spec* that only cmark-gfm has; a
    /// *requirement* of another design document; or a difference that *predates the policy*.
    ///
    /// * *Predates the policy:* a `www.` literal links to `https://`, not `http://`: `www.a.com`
    ///   links to `https://www.a.com`.
    /// * *Predates the policy:* a `www.` literal needs a domain after the dot: `www. a` and
    ///   `www.#a` are text, where GitHub links `www`.
    /// * *Predates the policy:* literal domains must be RFC 952 and RFC 1123 host names, with no
    ///   `_`, no empty label and no `-` at either end of a label, though letters of
    ///   internationalized names are allowed: `www.a_b.com`, `a@-b.com` and `www.a.b./c`, whose
    ///   last label is empty, are text, with no shorter link, and `www.例.jp` links. A `]` is in a
    ///   literal, not trailing punctuation, so a `.` before it is not trailing either: `www.a.]`
    ///   and `http://a.b.c.]` are text, as their domains end in an empty label, where GitHub
    ///   links them.
    /// * *Predates the policy:* a backslash ends a URL or `www.` literal: `www.a.b\x` links
    ///   `www.a.b`, not `http://www.a.b%5Cx`. Not one before a `|` in a table cell, which
    ///   cmark-gfm takes out of the cell before it reads it, as the parser does: there
    ///   `www.a.b\|x` links `www.a.b|x` (#477).
    /// * *Requirement, `design/round-trip.md`:* an email is read through escapes and
    ///   character references, as on GitHub, but none is found at an escaped `@`, so that an
    ///   address can be written as text: `a\@b.c` and `a@b.c\@d.ef` are text, where GitHub links
    ///   `a@b.c` and `b.c@d.ef`.
    /// * *State:* an email whose domain runs into another `@` is none, and the address at that `@`
    ///   is judged on its own, as comrak judges it: `a@b.c@d` is text, where GitHub counts the dot
    ///   of `b.c` for `d` and links `b.c@d`, and `mailto:a@b.c@d.ef` links `b.c@d.ef` to
    ///   `mailto:b.c@d.ef`, where GitHub's link has no scheme.
    /// * *Predates the policy:* literals also link `ftp://`, `sftp://`, `ssh://`, `irc://` and
    ///   `ircs://`: `ssh://a.b`.
    /// * *Predates the policy:* angle-bracket autolinks need a scheme from the link-scheme table,
    ///   or an email address: `<gopher://a>` and `Option<std::io::Error>` are not links.
    /// * *Predates the policy:* a `*` or `_` run next to `~` is not flanking on that side:
    ///   `a*~b~*c` has no emphasis.
    /// * *Predates the policy:* HTML output uses LF line endings, whatever the source used:
    ///   `a\r\nb` renders `a\nb`.
    /// * *Requirement, `design/linear-time.md`:* a table ends once its rows lack more than 16,384
    ///   cells of its head's columns in all, which the HTML gives them empty, where GitHub, and
    ///   cmark-gfm, end it at 524,288 (`MAX_AUTOCOMPLETED_CELLS`); the line after is read as
    ///   whatever it starts, usually a paragraph, in both ([`ParseOptions::table`]).
    /// * *Characters:* in a table row, `\\|` is an escaped backslash and a pipe that ends the
    ///   cell, as `\\` is elsewhere: `x\\|y` is the cells `x\` and `y`, where GitHub reads one
    ///   cell, `x|y`.
    /// * *Shortcut:* a paragraph whose line failed to head a table can have a later line head one:
    ///   `b\n|-|-\n|-|-` is a paragraph `b` and a table, where GitHub, as cmark-gfm since it fixed
    ///   quadratic time in table heads (`TABLE_VISITED`), keeps the paragraph.
    /// * *Inconsistency:* a lazy continuation line indented less than four columns heads a table
    ///   as if it were not indented, and one indented more heads none: `> z\n  |x|y\n> |-|-` is a
    ///   table of the columns `x` and `y`, where GitHub keeps the indentation, reads an empty cell
    ///   before them and so makes no table, and `> z\n    x|y\n> -|-` is a paragraph, where GitHub
    ///   makes a table.
    /// * *State:* a code span closes wherever a run of as many backticks follows it, though an
    ///   earlier run found no closer: ``` `` `x` `y` ``` holds the code spans `x` and `y`, where
    ///   GitHub reads `` `y` `` as text, as cmark-gfm, once a run finds no closer, remembers where
    ///   it last saw each run to skip scans that cannot succeed (`src/inlines.c`, line 321), but a
    ///   span that then closes moves that place back before the next run (line 341).
    /// * *Inconsistency:* a lazy continuation line's leading spaces and tabs are dropped, as any
    ///   paragraph line's are, in a code span and after a backslash hard break alike:
    ///   `` > `x\n   y` `` holds `x y`, where GitHub holds `x    y`, and the lines `- a\` and ` b`
    ///   write `a<br />\nb`, where GitHub writes `a<br />\n b`, though it drops them where the
    ///   line continues the item, as `- a\` and `  b` do. cmark-gfm adds a lazy line to the
    ///   paragraph from where its containers end (`src/blocks.c`, line 1378), but any other line
    ///   from its first character that is not a space or tab (line 1434), and skips the spaces
    ///   after a soft or space hard break (`src/inlines.c`, line 1368), but not after a backslash
    ///   hard break (line 845). So they are dropped too at the start of a paragraph or setext
    ///   heading left once the definitions before it are read: `> [x]: /u` and `    b` hold the
    ///   paragraph `b`, where GitHub holds `    b`, and in `- [x]: /u` and ` [y]: /v` the second
    ///   line is a definition too, where GitHub, which reads definitions only while the
    ///   paragraph's content starts with `[` (`src/blocks.c`, line 272), reads the text
    ///   ` [y]: /v`, so a `[y]` after the list is text.
    /// * *Against the spec:* an item that starts with a blank line ends at the next blank line,
    ///   whatever whitespace that line holds, as an item can begin with at most one blank line,
    ///   as in the spec's example 280: `-\n  \n  a` is an empty item and the paragraph `a`, as
    ///   `-\n\n  a` is, where GitHub puts `a` in the item, as it does for `- \n  \n  a` and
    ///   `1.\n   \n   a`, since it continues an item at any line indented as far as its content,
    ///   blank or not (`src/blocks.c`, line 945), and ends one that started blank only at a blank
    ///   line indented less (line 951).
    /// * *Against the spec:* a code fence that a tab indents in a container is indented by the
    ///   columns of the tab that the container leaves, as tabs in block structure are tab stops
    ///   of 4: `>\t```\n>     b` holds `  b`, as `>   ```\n>     b` does, and `-\n\t~~~\n    > b`
    ///   holds `> b`, where GitHub, which counts a fence's indentation in bytes
    ///   (`src/blocks.c`, line 1181), so counts the tab as one, holds `   b` and ` > b`.
    /// * *Inconsistency:* a list whose item holds a table of only a head row, with more after it,
    ///   is tight when no blank line makes it loose: `- a|b\n  -|-\n- c` writes `c` without
    ///   `<p>`, where GitHub, which reads the line of the delimiter row as blank, as it consumes the
    ///   row whole, makes the list loose, as it does for `- a|b\n  -|-\n  |`, but not for a table
    ///   with a row after its head.
    /// * *Inconsistency:* link reference definitions at the start of a paragraph whose last line
    ///   heads a table are definitions: `[d]: /d\nx|y\n-|-` is a definition and a table, where
    ///   GitHub keeps `[d]: /d` as the text of a paragraph before the table, as it reads no
    ///   definitions in the paragraph that it splits off before a table head (#377).
    /// * *Inconsistency:* only footnote calls that are rendered count when numbering footnotes and
    ///   making back references: not one in a footnote definition that is not rendered, as it is a
    ///   copy, a later definition of its identifier that binds nothing, or as no rendered call
    ///   binds it, such as one that only calls itself, and not one in an image's alternative
    ///   text, which renders only text. cmark-gfm numbers footnotes and back references in
    ///   `process_footnotes` (`src/blocks.c`) by every call in the tree: those in a copy, which
    ///   it drops, as its map keeps the first definition of a label (`sort_map`, `src/map.c`),
    ///   those in a definition that no call reaches, which it unlinks, and those in alternative
    ///   text, of which its HTML renderer writes nothing (`S_render_node`, `src/html.c`). So it
    ///   gives a back reference to an anchor that is not rendered, and an entry for a footnote
    ///   that only such calls call:
    ///   `[^a]\n\n[^a]: x\n\n[^a]: y [^a]` gives `a` one back reference, where GitHub gives it two,
    ///   the second to `#fnref-a-2`, which nothing has; `[^b]: b [^b]` renders nothing, where
    ///   GitHub renders an entry for `b`; and `![i [^c]](/u)\n\n[^c]: c` renders only the image,
    ///   where GitHub renders an entry for `c` (#225).
    /// * *Requirement, `design/footnote-calls-in-links.md`:* a link holds no footnote call, as its
    ///   HTML would nest an `<a>` in an `<a>`, so the brackets before a call start no link:
    ///   `[x [^n] y][ab]` is text holding a call, then a link `ab`, and `[a [^n]](u)` is text
    ///   holding a call, where GitHub links `x [^n] y` and `a [^n]` (#386).
    /// * *Against the spec:* a destination without angle brackets holds only balanced parentheses,
    ///   as `CommonMark` requires: `[a](x(u "t")` is text, where GitHub links `x(u` with the title
    ///   `t`, as cmark-gfm lacks the check that cmark has (#387).
    /// * *Against the spec:* in a link title, a backslash escapes the character after it only where
    ///   no backslash escapes it, as `CommonMark` has it and commonmark.js reads it. cmark-gfm's
    ///   scanner, like that of cmark, the C reference implementation, can read the first backslash
    ///   of `\\` as a character of its own and the second as escaping what follows it, and takes the
    ///   longest title that matches, so GitHub reads otherwise both ways. `[a](u "b\\"c")`, `[a](u (b\\)c))` and `[a](u (\\())` are text, and so
    ///   are their definitions, as `\\` escapes no quote or parenthesis after it, and a title in
    ///   parentheses holds a `(` only escaped, where GitHub reads the titles `b\"c`, `b\)c` and `\(`.
    ///   `[a](u (\\))` and `[a](u (b\\))` are links with the titles `\` and `b\`, where GitHub reads
    ///   text, as its longest title takes the last `)`, though it reads the definition
    ///   `[x]: u (\\)` with the title `\`, as here (#436).
    /// * *Against the spec:* a task marker is read at the start of an item's first block, a
    ///   paragraph, before whitespace or the paragraph's end, wherever the item's first line is:
    ///   `-\n  [ ] a`, `- [ ]\n  a`, `> - [ ] a` and `- - [ ] a` are tasks, where GitHub, which
    ///   looks for the marker only on a line that starts with the item's list marker, before a
    ///   space, tab, line tabulation or form feed on that line, reads text.
    /// * *Inconsistency:* a marker that ends its paragraph is a task with no text, as one followed
    ///   by spaces is, since a paragraph's final spaces are no part of it: `- [ ]` is a task, as
    ///   `- [ ] ` is, where GitHub reads text, as cmark-gfm tells the two apart only by the space
    ///   after the marker, which neither shows (#199).
    /// * *Against the spec:* an item of a marker and spaces goes on as any item does:
    ///   `- [ ] \n\n  b` is a task holding the paragraph `b`, and in `- [ ] \na` a lazy line
    ///   continues the task's paragraph, as do `[x]: /u` in `- [ ] \n  [x]: /u` and `===` in
    ///   `- [ ] \n  ===`, the second as the underline of the heading `[ ]`, where GitHub, which
    ///   takes the marker before it reads the line, reads the line as blank and the item as
    ///   starting with a blank line, so ends the item at the blank line and puts `b` after the
    ///   list, has no paragraph for `a` to continue, so puts `a` after the list too, and starts the
    ///   item's first block on the next line, a definition `[x]: /u` and the text `===`.
    /// * *Against the spec:* the marker alone checks the box: `- [ ] [x] a` is unchecked, where
    ///   GitHub checks it, as it looks for `[x]` anywhere on the line.
    /// * *Inconsistency:* in the HTML, a task's checkbox is rendered at the start of its first
    ///   paragraph, where the Markdown writes it, in a loose list too: `- [ ] a\n\n- b` renders
    ///   `<p><input … /> a</p>`, and the empty task `- [ ] \n\n- b` renders
    ///   `<p><input … /> </p>`, where GitHub, which writes the checkbox as it enters the item
    ///   (`extensions/tasklist.c`, line 119), puts it before the `<p>`, beside the text in a tight
    ///   list but on a line of its own in a loose one unless CSS joins them.
    /// * *Against the spec:* a marker on the first line of a setext heading, a table's head or a
    ///   definition is read as that block reads the line, as a task's first block is a paragraph:
    ///   `- [ ] a\n  ===` holds the heading `[ ] a`, `- [ ] a|b\n  -|-` a table whose first head
    ///   cell is `[ ] a`, `- [ ] |a|\n  |-|` the task `|a|\n|-|`, as its head row of two cells does
    ///   not match the delimiter row's one, and `- [ ] [d]: /d` the task `[d]: /d`, where GitHub,
    ///   which reads the marker before it knows the line's block, gives a checkbox before the
    ///   heading `a`, before a table of the head `a` and `b`, or of `a`, and before a definition.
    /// * *Characters:* a line tabulation or form feed between an item's list marker and a task
    ///   marker is text before it, so the marker is text too: `- \f[ ] a` is the text `\f[ ] a`,
    ///   where GitHub gives a checkbox and the text `] a`, dropping `\f[ `, as cmark-gfm skips the
    ///   marker's three bytes from where the item's content starts, which is that character
    ///   (`extensions/tasklist.c`, line 89).
    /// * *Against the spec:* a definition in an item counts as a block in judging whether its list
    ///   is loose, as in the spec's example 317: `* a\n\n  [b]: /u` is loose, where GitHub, which
    ///   removes the definition before it judges, makes it tight.
    /// * *Inconsistency:* a footnote definition's label is at most 1,000 bytes, as a footnote
    ///   call's is: `[^a…]: note` with a longer label is a paragraph, where GitHub reads a
    ///   definition, which no call can reach, and drops it, as cmark-gfm bounds a call's label
    ///   (`src/inlines.c`, line 1046) but not a definition's (`src/scanners.re`, line 362).
    /// * *State:* a definition whose title is followed on its line by more than whitespace ends
    ///   before the title and has none: `[a]: /u\n"t"x` is a definition of `/u` and a paragraph
    ///   `"t"x`, where GitHub, which goes back to before the title but keeps it, gives the
    ///   definition the title `t`.
    /// * *Characters:* the brackets of a footnote call that no definition binds are text, and what
    ///   is between them is read as it is elsewhere, where GitHub writes back the source between
    ///   them as it is written, dropping what it read there, and nothing of a label across lines:
    ///   `[^a\*b]` is `[^a*b]`, where GitHub keeps `[^a\*b]`; `[^a[^n]]` holds a call to `n`, and
    ///   `[^a ![b](u)]` an image, where GitHub keeps them as text; `*[^a*]` holds emphasis, where
    ///   GitHub has none; and `[^a\nb]` keeps its text, where GitHub writes `[^]`.
    /// * *Inconsistency:* a colon beside a line tabulation or form feed in a delimiter row counts
    ///   for the alignment, as one beside a space does, where GitHub drops it in two cases: such a
    ///   character before the colon that starts a row without a leading pipe, and one after a
    ///   closing colon. A column aligned by that colon alone is aligned here and not on GitHub:
    ///   `a\n\f:-` and `a\n\f:-|` are left, and `a\n-:\f`, `a|b\n-:\f|-` and `a\n|-:\f` right; one
    ///   with a colon on each side is centered here and aligned to the other side on GitHub:
    ///   `a\n:-:\f` and `a\n|:-:\f|` are left there, and `a\n\f:-:` right. cmark-gfm takes those
    ///   characters as space around the hyphens (`extensions/ext_scanners.re`, line 34) and after
    ///   a pipe (`scan_table_cell_end`), but reads a cell's alignment from its first and last bytes
    ///   once `cmark_strbuf_trim` has trimmed it (`extensions/table.c`, line 384), which keeps
    ///   them, as `cmark_isspace` does not count them; so it aligns `a\n|\f:-|`, `a|b\n-|\f:-`,
    ///   `a\n|\f-:|` and `a\n|:-\f` as here.
    pub fn gfm() -> Self {
        Self {
            parse: ParseOptions::gfm(),
            compile: CompileOptions::gfm(),
        }
    }
}

#[cfg(test)]
#[path = "configuration/tests.rs"]
mod tests;

# Unbound References

## Requirement

Under `ParseOptions::unbound_references`, the parser reads every bracket shape the same way whatever the definitions: a definition changes where a link leads, never how text is read. A *bracket shape* is brackets that can be a reference or a footnote call: a full reference `[t][l]`, a collapsed one `[t][]`, a shortcut `[t]` and a call `[^d]`, with `!` before them for images. `ParseOptions::default()` turns it on; `ParseOptions::commonmark()` and `ParseOptions::gfm()` keep it off.

- **Inline links.** `[t](d)` is a link wherever it is one, as without the option.
- **References.** A full reference `[t][l]` is a reference to `l`, and a collapsed one `[t][]` and a shortcut `[t]` are references to `t`, whenever the label is one as `CommonMark` reads labels: not blank, at most 1,000 characters, and without unescaped brackets. As in `CommonMark`, a shortcut followed by a `[` that starts a label is not one, so `[a][b]` is a full reference, and a `[` that starts no label leaves the shortcut before it (#299).
- **Footnote calls.** With `ParseOptions::footnote`, `[^d]` is a footnote call wherever `d`, without the spaces, tabs and line endings at its ends, which its identifier drops, is not empty and holds none, as a footnote definition's label never does, whatever the definitions: `[^ a]` and `[^a ]` are calls, which `[^a]:` binds. With whitespace inside, `[^a b]` is a reference. After a `]`, a label that is a call's is the call, never a full reference's label, whatever the definitions: `Claim.[^1][^2]` is two calls, and `[t][^n]` is text before a call, as `[t]`, followed by a label, is no shortcut, which is how they read without the option, where no definition of the label `^n` binds. As without the option, the brackets are a link's text where a link forms after the `]`: an inline link, or a full reference, which now always forms.
- **Links in links.** A reference inside another link's text is text, so only an inline link and a footnote call keep the link openers before them from forming a link. A reference that closes while a link opener before it is pending is a reference only if that opener forms no link. If one forms around it, the reference becomes text: its delimiters pair with those around it, as a text's would, so `[x *a [b* c] d](/u)` emphasizes `a [b`, and its brackets are text. A full or collapsed reference's label, after its text, is plain text: escapes and character references in it are decoded, but nothing forms in it, no code, emphasis, HTML, autolink or link, so `[x [b][*l*] d](/u)` keeps `[*l*]` as written, and in `[[a][](/u)](/u)` the label `[]` takes the `[]` that would otherwise start the inner link, so only the outer one forms. Scanning the label again as text instead could form a link in it, which would then contradict the link that made it text. An image is no link: a reference in an image's text is a reference, and an image reference in link text is an image.
- **Unbound references.** A reference or call that no definition binds is unbound. A document stores it by name, as any reference, and it renders as its text: the opening bracket, what it holds, and the rest as a document writes it (contract 2.5), so `to_html` and `Document::render_html` agree. No email literal forms in what it holds, as none forms in link text.
- **Untouched.** Block-level definitions, task markers and everything else read as without the option.

The writer writes an unbound reference as it writes a bound one, so that it reads back as one, which takes three escapes, each of which it already writes:

1. an opening bracket outside it that would otherwise make a link around it, such as `\[see [1] here]\(/u)`, as text's `[` is escaped;
2. a delimiter run outside it that would otherwise pair with one in it, such as `\*[a*]`, as text's `*` and `_` are;
3. a `(` after a shortcut, as `[a]\(x)`, or a `[` that would make it a full reference, which it is written collapsed before, as after a bound one.

Where a bound reference has no spelling, an unbound one has none either: a shortcut or collapsed reference whose text an edit changed is refused, not written full, which would read back as another kind, and so is one whose label is too long to read as a reference with the option on, and, with footnotes, a full reference whose label is a call's. Calls next to each other, `[^n][^m]`, read back as calls. A link or reference right after a footnote call is a full reference whatever its text, but a call's label, so the writer writes the text with a spelling that is no label or a call's: first with its brackets unescaped, which is none where they hold one another, as `[^n][[b]](/u)`, then with its leading `^` unescaped, as `[^n][^m](/u)`, then one too long to be one, or refuses it, where without the option a spelling that no definition binds does. The test fixtures from mdast read references by their definitions, as mdast does.

`normalize` keeps an unbound reference or footnote call under the option where it reads back as itself unbound, and `is_normalized` agrees: a reference whose label, once normalized, fits a full reference's, and every call whose identifier holds no whitespace, as every call read with the option does. A reference whose label is longer, which only an edit leaves unbound, reads back as text, and becomes text as without the option. So does a shortcut directly before a link or footnote call, which the writer writes collapsed so that the two read back apart, and which unbound renders `][]` after its text: Ruby's release notes write `[EXPERIMENTAL][[Feature #14606]](…)`, which renders the same as text.

Two shapes read differently in cmark-gfm whatever is escaped: an unbound full reference followed by a shape that cmark-gfm pairs with its label, such as `[t][l][m]` with only `m` defined, and an email in an unbound shortcut's label, such as `[a@b.cd]`. Under the option, they need only read back as themselves under this parser.

With the option on, the default options read differently from `main` in these places, and nowhere else in the spec examples and the 11,828 real documents of the writer budget's `real` set:

| Example | Input | Off | On |
|---|---|---|---|
| Links (523) | `*foo [bar* baz]` | `<em>foo [bar</em> baz]` | `*foo [bar* baz]` |
| Links (533) | `[foo *bar [baz][ref]*][ref]`, `[ref]: /uri` | `[foo <em>bar <a href="/uri">baz</a></em>]<a href="/uri">ref</a>` | `<a href="/uri">foo <em>bar [baz][ref]</em></a>` |
| Links (569) | `[foo][bar][baz]`, `[baz]: /url` | `[foo]<a href="/url">bar</a>` | `[foo][bar]<a href="/url">baz</a>` |
| Links (571) | `[foo][bar][baz]`, `[baz]: /url1`, `[foo]: /url2` | `[foo]<a href="/url1">bar</a>` | `[foo][bar]<a href="/url1">baz</a>` |

Each output is inside `<p>`. The real documents that change are four:

- two design documents that name keys in bold, `**[** and **]** turn it`, which render `<strong>[** and **]</strong>`, as `[** and **]` is a shortcut, where off they render `<strong>[</strong> and <strong>]</strong>`; a code span, `` **`[`** ``, reads the same either way;
- Ruby in prose, `email[/<(.*?)>/, 1]`, whose `*` pairs across the brackets off and stays in the shortcut on;
- Ruby 1.8.0's release notes, `[<URL:…>][4](英語)`, where `[4](英語)` was a link after bracketed text, and is now a full reference followed by text.

## Rationale

`CommonMark` reads a shape as a link only where a definition, anywhere in the document, binds its label, and that decision changes the structure around it: what emphasis pairs with, which brackets are text, and whether an email links. So text cannot be read without every definition of its document. A fragment that `parse_children` reads needs a `Resolution` of the definitions around it (`design/resolution.md`), the parser reads every definition before it reads any text, and a reference keeps its reading only while the definitions stay as they were. With the option, definitions decide only where a link leads.

The rule is the third of the variants measured on the real documents, with what each changes: reading every inner shape as deactivating the outer openers breaks the links whose text holds brackets, `[[Bug #17268]](…)` or `[dependabot[bot]](…)`, in 118 documents (1%); letting full and collapsed references deactivate them changes 7; this rule changes 4. Reading only full and collapsed unbound references, as djot does, changes 4 too, but keeps shortcuts, and so the text, dependent on the definitions.

It is an option, not the core, because the spec and GitHub read a shape by its definitions: `Options::commonmark()` keeps the spec examples (`design/commonmark-core.md`) and `Options::gfm()` reads as GitHub does (`design/github-compatibility.md`). The default options are this crate's own dialect, for documents it writes and edits, where a reading that definitions cannot change is worth the four documents.

## Scope

`ParseOptions::unbound_references`; the inline parser's reading of bracket shapes and footnote calls, its events, which give an unbound reference by name to a document and as its text otherwise, and `Resolution::parse_children`, which reads no definitions with the option on; and `normalize`, `is_normalized` and the writer under the option. Block parsing and definitions are unchanged.

## Validation

- With the option off, the five outputs of the gate (the HTML, the parsed tree's HTML, its normalized Markdown under both wrappings and that tree's HTML) are byte-identical to the last release's on the spec inputs, the real documents and the gate's 11 corpora, under `Options::commonmark()`, `Options::gfm()` and `Options::default()` with the option off.
- The spec suites run under their presets unchanged; the examples above are asserted under `Options::default()` in `tests/link_reference.rs` and `tests/unbound_references.rs`, with the shapes of the real documents, a reference that reverts to text, footnote calls with whitespace and unbound references in tables, images and link text.
- With the option on, `Document::render_html` of the parsed document equals `to_html` on every input of the corpora, no input panics, and no link nests in a link that does not nest without the option.
- The round-trip corpora draw the option with the other parse options (`tests/support/corpus.rs`), the round-trip fuzz reads its 12 corpora under `Options::default()`, so with the option on, with no failure, and the linear-time tests include references that wait inside many pending openers.
- With the option on, every input of the gate's corpora, the spec and the real documents round-trips under each preset, normalized, written and read back with the same HTML and written the same again.
- `tests/unbound_references.rs` writes parsed unbound references and calls, with the three escapes and links after calls, and reads them back as the same names, HTML and Markdown; the writer tests check both readings where they differ: a link after a footnote call, a shortcut whose text an edit changed, and a label too long to read as a reference with the option on.
- Speed: with the option off, every stage of `bench:instructions` stays within 1% of the last release's instructions on its workloads, and with it on, so do the real documents among the comparison workloads but one, the CommonMark spec, whose prose writes 247 bracket shapes that no definition binds, so 8.5% more document nodes: it takes 3.1% more instructions for events, 5.9% to parse and 2.7% for HTML, and 17% more to normalize. Input dense with such shapes costs more with it on, an accepted cost: those shapes are reference nodes, which without it are text. The `labels` workload gives 43% more document nodes and 22% more events, and takes 12–17% more instructions, and `paren-titles` gives 19% more nodes and takes 4–16% more. With definitions for those labels, so that both read the same structure, the option costs at most 0.2 percentage points more than without it.

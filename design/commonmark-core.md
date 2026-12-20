# CommonMark Core

## Requirement

Every parser configuration recognizes the core CommonMark constructs wherever the grammar permits them. Every `ParseOptions` field that changes syntax selects an extension but `unbound_references`, which reads the core's references whatever the definitions, keeping unbound ones as references, (`design/unbound-references.md`), and which `Options::commonmark()` keeps off; none turns off core syntax. Angle-bracket autolinks use the library's known schemes and email rules in every configuration; bare autolinks are an extension.

The core reads a definition in a list item as a block, as the spec does, where cmark departs from it. cmark 0.31.1, like cmark-gfm (`design/github-compatibility.md`), removes a paragraph of link reference definitions before it judges whether a list is loose, so `1. [x]: /u\n\n   p` is tight there. The spec counts a definition as a leaf block, so the blank line between it and the paragraph makes the list loose here.

## Rationale

Documents and the Markdown writer need a common syntax for representing headings, links, escaped text and other core content. Turning these constructs off can leave valid content with no spelling. Restricting schemes avoids false links in text such as `Option<std::io::Error>`.

Matching cmark's looseness would take four rules from the order of its `finalize` calls, and changes to the writer and `normalize`, for little. Measured on 7.8 million inputs, it changes whether the lists of 121,055 are tight under `Options::commonmark()` and 51,189 under `Options::gfm()`. Almost all of those inputs are generated: among 11,828 real documents, it changes the looseness of one (#533).

## Scope

This applies to parsing, document validation and Markdown serialization. It does not prescribe Markdown formatting preferences or how HTML is rendered.

## Validation

Inspect `ParseOptions` for extension-only switches. Run the CommonMark examples and incremental parser tests, the autolink tests, and the contract and dialect round trips with varied extensions. Check that switching presets accepts core content and rejects nodes requiring unavailable extensions.

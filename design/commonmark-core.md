# CommonMark Core

## Requirement

Every parser configuration recognizes the core CommonMark constructs wherever the grammar permits them. Every `ParseOptions` field that changes syntax selects an extension; none turns off core syntax. Angle-bracket autolinks use the library's known schemes and email rules in every configuration; bare autolinks are an extension.

## Rationale

Documents and the Markdown writer need a common syntax for representing headings, links, escaped text and other core content. Turning these constructs off can leave valid content with no spelling. Restricting schemes avoids false links in text such as `Option<std::io::Error>`.

## Scope

This applies to parsing, document validation and Markdown serialization. It does not prescribe Markdown formatting preferences or how HTML is rendered.

## Validation

Inspect `ParseOptions` for extension-only switches. Run the CommonMark examples and incremental parser tests, the autolink tests, and the contract and dialect round trips with varied extensions. Check that switching presets accepts core content and rejects nodes requiring unavailable extensions.

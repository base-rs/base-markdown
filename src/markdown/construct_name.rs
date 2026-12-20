// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! Contexts consulted by escaping or nested-list marker selection.
//!
//! JS equivalent: <https://github.com/syntax-tree/mdast-util-to-markdown/blob/fd6a508/index.d.ts#L18>.
#[derive(Clone, Copy, PartialEq)]
pub enum ConstructName {
    /// Whole autolink.
    ///
    /// ```markdown
    /// > | <https://example.com> and <admin@example.com>
    ///     ^^^^^^^^^^^^^^^^^^^^^     ^^^^^^^^^^^^^^^^^^^
    /// ```
    Autolink,
    /// Whole block quote.
    ///
    /// ```markdown
    /// > | > a
    ///     ^^^
    /// > | b
    ///     ^
    /// ```
    Blockquote,
    /// Code (fenced) info string, when fenced with grave accents.
    ///
    /// ````markdown
    /// > | ```js eval
    ///        ^^^^^^^
    ///   | console.log(1)
    ///   | ```
    /// ````
    CodeFencedInfoGraveAccent,
    /// Code (fenced) info string, when fenced with tildes.
    ///
    /// ````markdown
    /// > | ~~~js eval
    ///        ^^^^^^^
    ///   | console.log(1)
    ///   | ~~~
    /// ````
    CodeFencedInfoTilde,
    /// Destination (literal) (occurs in definition, image, link).
    ///
    /// ```markdown
    /// > | [a]: <b> "c"
    ///          ^^^
    /// > | a ![b](<c> "d") e
    ///            ^^^
    /// ```
    DestinationLiteral,
    /// Destination (raw) (occurs in definition, image, link).
    ///
    /// ```markdown
    /// > | [a]: b "c"
    ///          ^
    /// > | a ![b](c "d") e
    ///            ^
    /// ```
    DestinationRaw,
    /// Whole heading (atx).
    ///
    /// ```markdown
    /// > | # alpha
    ///     ^^^^^^^
    /// ```
    HeadingAtx,
    /// Image text (occurs in image reference, image), where no literal autolink forms, as in link
    /// text.
    ///
    /// ```markdown
    /// > | a ![b][c] d
    ///       ^^^^
    /// > | a ![b](c) d
    ///       ^^^^
    /// ```
    ImageLabel,
    /// A soft break in image text, which is written as a line ending there, where a line ending
    /// in text is written as a character reference, as the alternative text renders a soft break
    /// as a space and a line ending in text as one (#483).
    ///
    /// ```markdown
    /// > | ![a
    ///        ^
    /// > | b](c)
    /// ```
    ImageBreak,
    /// Label (occurs in definitions, link reference, link).
    ///
    /// ```markdown
    /// > | [a]: b "c"
    ///     ^^^
    /// > | a [b] c
    ///       ^^^
    /// > | a [b](c) d
    ///       ^^^
    /// ```
    Label,
    /// List.
    ///
    /// ```markdown
    /// > | * a
    ///     ^^^
    /// > | 1. b
    ///     ^^^^
    /// ```
    List,
    /// List item.
    ///
    /// ```markdown
    /// > | * a
    ///     ^^^
    /// > | 1. b
    ///     ^^^^
    /// ```
    ListItem,
    /// Phrasing (occurs in headings, paragraphs, etc).
    ///
    /// ```markdown
    /// > | a
    ///     ^
    /// ```
    Phrasing,
    /// Reference (occurs in image, link).
    ///
    /// ```markdown
    /// > | [a][]
    ///        ^^
    /// ```
    Reference,
    /// Table cell (occurs in GFM tables).
    ///
    /// ```markdown
    /// > | | a | b |
    ///       ^   ^
    /// ```
    TableCell,
    /// Title using single quotes (occurs in definition, image, link).
    ///
    /// ```markdown
    /// > | [a](b 'c')
    ///           ^^^
    /// ```
    TitleApostrophe,
    /// Title using double quotes (occurs in definition, image, link).
    ///
    /// ```markdown
    /// > | [a](b "c")
    ///           ^^^
    /// ```
    TitleQuote,
}

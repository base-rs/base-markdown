// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::{to_html_with_options, Document, Options, ParseOptions};
use pretty_assertions::assert_eq;

#[test]
fn paragraphs_preserve_container_chunks_and_source_positions() {
    let source = "> a\tb\r\n> *c*\r\n\r\ntext\r\nnext";
    assert_eq!(
        to_html_with_options(source, &Options::default()),
        // Line endings in content are LF, and those between blocks are authored.
        "<blockquote>\n<p>a\tb\n<em>c</em></p>\n</blockquote>\n<p>text\nnext</p>"
    );
    let tree = Document::parse(source, &ParseOptions::default()).unwrap();
    let children: Vec<_> = tree
        .root()
        .children()
        .filter(|node| {
            !matches!(
                node.kind(),
                base_markdown::stream::EventKind::Separator { .. }
            )
        })
        .collect();
    let paragraph = children[0].first_child().unwrap();
    assert!(matches!(
        paragraph.kind(),
        base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::Paragraph { .. })
    ));
    assert_eq!(paragraph.span(), 2..14);
    let emphasis = paragraph
        .children()
        .find(|node| {
            matches!(
                node.kind(),
                base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::Emphasis)
            )
        })
        .unwrap();
    assert_eq!(emphasis.span(), 9..12);
    assert_eq!(children[1].span(), 16..26);
    let resolution = tree.resolve();
    assert_eq!(resolution.at(paragraph).unwrap().text_content(), "a\tb\nc");
}

#[test]
fn paragraphs_and_definitions_share_forward_references() {
    let source = "first [ref]\ncontinued\n\n   [ref]:\n     /url\n     'title'\n\nafter [ref]\n\n[other]: /other\nlast [other]";
    assert_eq!(
        to_html_with_options(source, &Options::default()),
        "<p>first <a href=\"/url\" title=\"title\">ref</a>\ncontinued</p>\n<p>after <a href=\"/url\" title=\"title\">ref</a></p>\n<p>last <a href=\"/other\">other</a></p>"
    );
    assert_eq!(
        to_html_with_options("- [x] first\n  continued\n\n  second\n\n- [ ] next", &Options::gfm()),
        "<ul>\n<li>\n<p><input type=\"checkbox\" disabled=\"\" checked=\"\" /> first\ncontinued</p>\n<p>second</p>\n</li>\n<li>\n<p><input type=\"checkbox\" disabled=\"\" /> next</p>\n</li>\n</ul>"
    );
}

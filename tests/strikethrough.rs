// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2023, by awilder.
// Copyright, 2026-2027, by Samuel Williams.

#![allow(clippy::needless_raw_string_hashes)]

// To do: clippy introduced this in 1.72 but breaks when it fixes it.
// Remove when solved.
mod support;
use base_markdown::{message, to_html, to_html_with_options, Options, ParseOptions, Strikethrough};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::to_markdown;
use support::fixture::Position;
use support::fixture::{Delete, Node, Paragraph, Root, Text};

#[test]
fn strikethrough() -> Result<(), message::Message> {
    assert_eq!(
        to_html_with_options("a ~~b~~ c", &Options::commonmark()),
        "<p>a ~~b~~ c</p>",
        "should ignore strikethrough in CommonMark"
    );

    assert_eq!(
        to_html("a ~~b~~ ~c~ d"),
        "<p>a <del>b</del> ~c~ d</p>",
        "should support double but not single tildes by default"
    );

    assert_eq!(
        to_html_with_options("a ~b~", &Options::gfm()),
        "<p>a <del>b</del></p>",
        "should support strikethrough w/ one tilde"
    );

    assert_eq!(
        to_html_with_options("a ~~b~~", &Options::gfm()),
        "<p>a <del>b</del></p>",
        "should support strikethrough w/ two tildes"
    );

    assert_eq!(
        to_html_with_options("a ~~~b~~~", &Options::gfm()),
        "<p>a ~~~b~~~</p>",
        "should not support strikethrough w/ three tildes"
    );

    assert_eq!(
        to_html_with_options("a \\~~~b~~ c", &Options::gfm()),
        "<p>a ~<del>b</del> c</p>",
        "should support strikethrough after an escaped tilde"
    );

    assert_eq!(
        to_html_with_options("a ~~b ~~c~~ d~~ e", &Options::gfm()),
        "<p>a <del>b <del>c</del> d</del> e</p>",
        "should support nested strikethrough"
    );

    assert_eq!(
        to_html_with_options("a ~-1~ b", &Options::gfm()),
        "<p>a <del>-1</del> b</p>",
        "should open if preceded by whitespace and followed by punctuation"
    );

    assert_eq!(
        to_html_with_options("a ~b.~ c", &Options::gfm()),
        "<p>a <del>b.</del> c</p>",
        "should close if preceded by punctuation and followed by whitespace"
    );

    assert_eq!(
        to_html_with_options("~b.~.", &Options::gfm()),
        "<p><del>b.</del>.</p>",
        "should close if preceded and followed by punctuation"
    );

    assert_eq!(
        to_html_with_options(
            r###"
# Balanced

a ~one~ b

a ~~two~~ b

a ~~~three~~~ b

a ~~~~four~~~~ b

# Unbalanced

a ~one/two~~ b

a ~one/three~~~ b

a ~one/four~~~~ b

***

a ~~two/one~ b

a ~~two/three~~~ b

a ~~two/four~~~~ b

***

a ~~~three/one~ b

a ~~~three/two~~ b

a ~~~three/four~~~~ b

***

a ~~~~four/one~ b

a ~~~~four/two~~ b

a ~~~~four/three~~~ b

## Multiple

a ~one b one~ c one~ d

a ~one b two~~ c one~ d

a ~one b one~ c two~~ d

a ~~two b two~~ c two~~ d

a ~~two b one~ c two~~ d

a ~~two b two~~ c one~ d
"###,
            &Options::gfm()
        ),
        r###"<h1>Balanced</h1>
<p>a <del>one</del> b</p>
<p>a <del>two</del> b</p>
<p>a ~~~three~~~ b</p>
<p>a ~~~~four~~~~ b</p>
<h1>Unbalanced</h1>
<p>a ~one/two~~ b</p>
<p>a ~one/three~~~ b</p>
<p>a ~one/four~~~~ b</p>
<hr />
<p>a ~~two/one~ b</p>
<p>a ~~two/three~~~ b</p>
<p>a ~~two/four~~~~ b</p>
<hr />
<p>a ~~~three/one~ b</p>
<p>a ~~~three/two~~ b</p>
<p>a ~~~three/four~~~~ b</p>
<hr />
<p>a ~~~~four/one~ b</p>
<p>a ~~~~four/two~~ b</p>
<p>a ~~~~four/three~~~ b</p>
<h2>Multiple</h2>
<p>a <del>one b one</del> c one~ d</p>
<p>a <del>one b two~~ c one</del> d</p>
<p>a <del>one b one</del> c two~~ d</p>
<p>a <del>two b two</del> c two~~ d</p>
<p>a <del>two b one~ c two</del> d</p>
<p>a <del>two b two</del> c one~ d</p>
"###,
        "should handle balance like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"
# Flank

a oneRight~ b oneRight~ c oneRight~ d

a oneRight~ b oneRight~ c ~oneLeft d

a oneRight~ b ~oneLeft c oneRight~ d

a ~oneLeft b oneRight~ c oneRight~ d

a ~oneLeft b oneRight~ c ~oneLeft d

a ~oneLeft b ~oneLeft c oneRight~ d

a ~oneLeft b ~oneLeft c ~oneLeft d

***

a twoRight~~ b twoRight~~ c twoRight~~ d

a twoRight~~ b twoRight~~ c ~~twoLeft d

a twoRight~~ b ~~twoLeft c twoRight~~ d

a ~~twoLeft b twoRight~~ c twoRight~~ d

a ~~twoLeft b twoRight~~ c ~~twoLeft d

a ~~twoLeft b ~~twoLeft c twoRight~~ d

a ~~twoLeft b ~~twoLeft c ~~twoLeft d
"###,
            &Options::gfm()
        ),
        r###"<h1>Flank</h1>
<p>a oneRight~ b oneRight~ c oneRight~ d</p>
<p>a oneRight~ b oneRight~ c ~oneLeft d</p>
<p>a oneRight~ b <del>oneLeft c oneRight</del> d</p>
<p>a <del>oneLeft b oneRight</del> c oneRight~ d</p>
<p>a <del>oneLeft b oneRight</del> c ~oneLeft d</p>
<p>a ~oneLeft b <del>oneLeft c oneRight</del> d</p>
<p>a ~oneLeft b ~oneLeft c ~oneLeft d</p>
<hr />
<p>a twoRight~~ b twoRight~~ c twoRight~~ d</p>
<p>a twoRight~~ b twoRight~~ c ~~twoLeft d</p>
<p>a twoRight~~ b <del>twoLeft c twoRight</del> d</p>
<p>a <del>twoLeft b twoRight</del> c twoRight~~ d</p>
<p>a <del>twoLeft b twoRight</del> c ~~twoLeft d</p>
<p>a ~~twoLeft b <del>twoLeft c twoRight</del> d</p>
<p>a ~~twoLeft b ~~twoLeft c ~~twoLeft d</p>
"###,
        "should handle flanking like GitHub"
    );

    // Deliberate divergence from micromark, markdown-rs and cmark-gfm in `e`, `f` and `g`: micromark and markdown-rs treat `*` or `_` next to `~` as flanking on that side, and cmark-gfm looks through `~` to the next character when classifying flanking; neither CommonMark nor GFM specifies either. A closing `***` preceded by `~` and followed by a letter is not right-flanking, so it stays literal. They expect `<p>e <em><strong><del>xxx</del></strong></em>yyy</p>`, `<p>f <strong><del>xxx</del></strong>yyy</p>` and `<p>g <em><del>xxx</del></em>yyy</p>`.
    assert_eq!(
        to_html_with_options(
            r###"
# Interlpay

## Interleave with attention

a ~~two *emphasis* two~~ b

a ~~two **strong** two~~ b

a *marker ~~two marker* two~~ b

a ~~two *marker two~~ marker* b

## Interleave with links

a ~~two [resource](#) two~~ b

a ~~two [reference][#] two~~ b

a [label start ~~two label end](#) two~~ b

a ~~two [label start two~~ label end](#) b

a ~~two [label start ~one one~ label end](#) two~~ b

a ~one [label start ~~two two~~ label end](#) one~ b

a ~one [label start ~one one~ label end](#) one~ b

a ~~two [label start ~~two two~~ label end](#) two~~ b

[#]: #

## Interleave with code (text)

a ~~two `code` two~~ b

a ~~two `code two~~` b

a `code start ~~two code end` two~~ b

a ~~two `code start two~~ code end` b

a ~~two `code start ~one one~ code end` two~~ b

a ~one `code start ~~two two~~ code end` one~ b

a ~one `code start ~one one~ code end` one~ b

a ~~two `code start ~~two two~~ code end` two~~ b

## Emphasis/strong/strikethrough interplay

a ***~~xxx~~*** zzz

b ***xxx***zzz

c **xxx**zzz

d *xxx*zzz

e ***~~xxx~~***yyy

f **~~xxx~~**yyy

g *~~xxx~~*yyy

h ***~~xxx~~*** zzz

i **~~xxx~~** zzz

j *~~xxx~~* zzz

k ~~~**xxx**~~~ zzz

l ~~~xxx~~~zzz

m ~~xxx~~zzz

n ~xxx~zzz

o ~~~**xxx**~~~yyy

p ~~**xxx**~~yyy

r ~**xxx**~yyy

s ~~~**xxx**~~~ zzz

t ~~**xxx**~~ zzz

u ~**xxx**~ zzz
"###,
            &Options::gfm()
        ),
        r###"<h1>Interlpay</h1>
<h2>Interleave with attention</h2>
<p>a <del>two <em>emphasis</em> two</del> b</p>
<p>a <del>two <strong>strong</strong> two</del> b</p>
<p>a <em>marker ~~two marker</em> two~~ b</p>
<p>a <del>two *marker two</del> marker* b</p>
<h2>Interleave with links</h2>
<p>a <del>two <a href="#">resource</a> two</del> b</p>
<p>a <del>two <a href="#">reference</a> two</del> b</p>
<p>a <a href="#">label start ~~two label end</a> two~~ b</p>
<p>a ~~two <a href="#">label start two~~ label end</a> b</p>
<p>a <del>two <a href="#">label start <del>one one</del> label end</a> two</del> b</p>
<p>a <del>one <a href="#">label start <del>two two</del> label end</a> one</del> b</p>
<p>a <del>one <a href="#">label start <del>one one</del> label end</a> one</del> b</p>
<p>a <del>two <a href="#">label start <del>two two</del> label end</a> two</del> b</p>
<h2>Interleave with code (text)</h2>
<p>a <del>two <code>code</code> two</del> b</p>
<p>a ~~two <code>code two~~</code> b</p>
<p>a <code>code start ~~two code end</code> two~~ b</p>
<p>a ~~two <code>code start two~~ code end</code> b</p>
<p>a <del>two <code>code start ~one one~ code end</code> two</del> b</p>
<p>a <del>one <code>code start ~~two two~~ code end</code> one</del> b</p>
<p>a <del>one <code>code start ~one one~ code end</code> one</del> b</p>
<p>a <del>two <code>code start ~~two two~~ code end</code> two</del> b</p>
<h2>Emphasis/strong/strikethrough interplay</h2>
<p>a <em><strong><del>xxx</del></strong></em> zzz</p>
<p>b <em><strong>xxx</strong></em>zzz</p>
<p>c <strong>xxx</strong>zzz</p>
<p>d <em>xxx</em>zzz</p>
<p>e ***<del>xxx</del>***yyy</p>
<p>f **<del>xxx</del>**yyy</p>
<p>g *<del>xxx</del>*yyy</p>
<p>h <em><strong><del>xxx</del></strong></em> zzz</p>
<p>i <strong><del>xxx</del></strong> zzz</p>
<p>j <em><del>xxx</del></em> zzz</p>
<p>k ~~~<strong>xxx</strong>~~~ zzz</p>
<p>l ~~~xxx~~~zzz</p>
<p>m <del>xxx</del>zzz</p>
<p>n <del>xxx</del>zzz</p>
<p>o ~~~<strong>xxx</strong>~~~yyy</p>
<p>p ~~<strong>xxx</strong>~~yyy</p>
<p>r ~<strong>xxx</strong>~yyy</p>
<p>s ~~~<strong>xxx</strong>~~~ zzz</p>
<p>t <del><strong>xxx</strong></del> zzz</p>
<p>u <del><strong>xxx</strong></del> zzz</p>
"###,
        "should handle interplay with strikethrough"
    );

    // Deliberate divergence from micromark, markdown-rs and cmark-gfm, for the same reason: `*` after a letter and before `~` is not left-flanking. They expect `<p>a<em><del>b</del></em>c</p>`; `~` is punctuation here, exactly as `.` is in `a*.b.*c`.
    assert_eq!(
        to_html_with_options("a*~b~*c\n\na*.b.*c", &Options::gfm()),
        "<p>a*<del>b</del>*c</p>\n<p>a*.b.*c</p>",
        "should treat `~` next to other attention markers as punctuation (GFM)"
    );

    assert_eq!(
        to_html("a*~b~*c\n\na*.b.*c"),
        "<p>a*~b~*c</p>\n<p>a*.b.*c</p>",
        "should handle interplay w/ other attention markers (CM reference)"
    );

    assert_eq!(
        to_html_with_options(
            "a ~b~ ~~c~~ d",
            &Options {
                parse: ParseOptions {
                    strikethrough: Strikethrough::Double,
                    ..ParseOptions::gfm()
                },
                ..Options::gfm()
            }
        ),
        "<p>a ~b~ <del>c</del> d</p>",
        "should not support strikethrough w/ one tilde if `Double`"
    );

    assert_eq!(
        to_html_with_options(
            "a ~b~ ~~c~~ d",
            &Options {
                parse: ParseOptions {
                    strikethrough: Strikethrough::SingleOrDouble,
                    ..ParseOptions::gfm()
                },
                ..Options::gfm()
            }
        ),
        "<p>a <del>b</del> <del>c</del> d</p>",
        "should support strikethrough w/ one tilde if `SingleOrDouble`"
    );

    assert_eq!(
        parse_fixture("a ~~alpha~~ b.", &ParseOptions::gfm())?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![
                    Node::Text(Text {
                        value: "a ".into(),
                        position: Some(Position::new(1, 1, 0, 1, 3, 2))
                    }),
                    Node::Delete(Delete {
                        children: vec![Node::Text(Text {
                            value: "alpha".into(),
                            position: Some(Position::new(1, 5, 4, 1, 10, 9))
                        }),],
                        position: Some(Position::new(1, 3, 2, 1, 12, 11))
                    }),
                    Node::Text(Text {
                        value: " b.".into(),
                        position: Some(Position::new(1, 12, 11, 1, 15, 14))
                    }),
                ],
                position: Some(Position::new(1, 1, 0, 1, 15, 14))
            })],
            position: Some(Position::new(1, 1, 0, 1, 15, 14))
        }),
        "should support GFM strikethrough as `Delete`s in mdast"
    );

    Ok(())
}

#[test]
fn strikethrough_is_invariant_under_unrelated_options() {
    use base_markdown::{render_events, Document, EventParser};
    for strikethrough in [Strikethrough::Double, Strikethrough::SingleOrDouble] {
        let mut options = Options::gfm();
        options.parse.strikethrough = strikethrough;
        let mut configured = Options::gfm();
        configured.parse.strikethrough = strikethrough;
        configured.parse.frontmatter = true;
        for open in ["~", "~~", "~~~", "~~~~"] {
            for close in ["~", "~~", "~~~", "~~~~"] {
                for content in [
                    "word",
                    "*word*",
                    "**word**",
                    "_word_",
                    "[word](path)",
                    "word\nnext",
                    "a ~b~ c",
                    "a ~~b~~ c",
                    "word!",
                    "!word",
                    " word ",
                ] {
                    for (before, after) in
                        [("", ""), ("a", "b"), ("a ", " b"), ("(", ")"), ("中", "文")]
                    {
                        let source = format!("prefix {before}{open}{content}{close}{after}");
                        let direct = to_html_with_options(&source, &options);
                        assert_eq!(
                            direct,
                            to_html_with_options(&source, &configured),
                            "{source:?}, {strikethrough:?}"
                        );
                        let mut checked = String::new();
                        render_events(
                            &source,
                            EventParser::new(&source, &options.parse),
                            &options.compile,
                            &mut checked,
                        )
                        .unwrap();
                        assert_eq!(checked, direct);
                        let document = Document::parse(source.as_str(), &options.parse).unwrap();
                        let mut arena = String::new();
                        render_events(&source, document.events(), &options.compile, &mut arena)
                            .unwrap();
                        assert_eq!(arena, direct);
                    }
                }
            }
        }
    }
}

#[test]
fn mixed_adjacent_delimiters_preserve_partial_match_precedence() {
    for (source, expected) in [
        ("*b***~*", "<p><em>b</em>**~*</p>"),
        ("**a***~**", "<p><strong>a</strong>*~**</p>"),
    ] {
        assert_eq!(to_html_with_options(source, &Options::gfm()), expected);
    }
}

#[test]
fn strikethrough_is_valid_unless_it_is_off() {
    use base_markdown::{stream::StreamError, Document};
    // The writer writes `~~`, which both tilde settings read.
    let document = Document::parse("~a~\n", &ParseOptions::gfm()).unwrap();
    // The commit normalizes the edited tree.
    let document = document.edit(base_markdown::MarkdownOptions::default(), |mut document| {
        document.set_parse_options(ParseOptions::default()).unwrap();
        document.commit()
    });
    assert_eq!(to_markdown(&document).unwrap(), "~~a~~\n");
    document.edit(base_markdown::MarkdownOptions::default(), |mut document| {
        assert!(matches!(
            document.set_parse_options(ParseOptions::commonmark()),
            Err(StreamError::InvalidValue)
        ));
        assert_eq!(document.view().parse_options(), &ParseOptions::default());
        assert_eq!(document.commit().parse_options(), &ParseOptions::default());
    });
}

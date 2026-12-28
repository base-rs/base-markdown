// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

#![allow(clippy::needless_raw_string_hashes)]

// To do: clippy introduced this in 1.72 but breaks when it fixes it.
// Remove when solved.
mod support;
use base_markdown::{message, to_html, to_html_with_options, to_markdown, Options, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{Link, Node, Paragraph, Root, Text};
use support::linear::{assert_linear, timed};
use support::session::{Read, Tree};

#[test]
fn autolink_literal() -> Result<(), message::Message> {
    assert_eq!(
        to_html_with_options("https://example.com", &Options::commonmark()),
        "<p>https://example.com</p>",
        "should ignore protocol urls in CommonMark"
    );
    assert_eq!(
        to_html_with_options("www.example.com", &Options::commonmark()),
        "<p>www.example.com</p>",
        "should ignore www urls in CommonMark"
    );
    assert_eq!(
        to_html_with_options("user@example.com", &Options::commonmark()),
        "<p>user@example.com</p>",
        "should ignore email urls in CommonMark"
    );
    assert_eq!(
        to_html("https://example.com www.example.com user@example.com"),
        "<p><a href=\"https://example.com\">https://example.com</a> <a href=\"https://www.example.com\">www.example.com</a> <a href=\"mailto:user@example.com\">user@example.com</a></p>",
        "should support literal urls by default"
    );

    assert_eq!(
        to_html_with_options("https://example.com", &Options::gfm()),
        "<p><a href=\"https://example.com\">https://example.com</a></p>",
        "should support protocol urls if enabled"
    );
    assert_eq!(
        to_html_with_options("HTTPS://example.com", &Options::gfm()),
        "<p><a href=\"HTTPS://example.com\">HTTPS://example.com</a></p>",
        "should recognize uppercase protocol prefixes"
    );
    assert_eq!(
        to_html_with_options("www.example.com", &Options::gfm()),
        "<p><a href=\"https://www.example.com\">www.example.com</a></p>",
        "should support www urls if enabled"
    );
    assert_eq!(
        to_html_with_options("WWW.EXAMPLE.COM", &Options::gfm()),
        "<p><a href=\"https://WWW.EXAMPLE.COM\">WWW.EXAMPLE.COM</a></p>",
        "should recognize uppercase www prefixes"
    );
    assert_eq!(
        to_html_with_options("user@example.com", &Options::gfm()),
        "<p><a href=\"mailto:user@example.com\">user@example.com</a></p>",
        "should support email urls if enabled"
    );
    assert_eq!(
        to_html_with_options("&amp;x;b@c.d", &Options::gfm()),
        "<p>&amp;x;<a href=\"mailto:b@c.d\">b@c.d</a></p>",
        "should end a local part at a `;` that ends no reference, after one that ends before it"
    );
    assert_eq!(
        to_html_with_options("&x;b@c.d", &Options::gfm()),
        "<p>&amp;x;<a href=\"mailto:b@c.d\">b@c.d</a></p>",
        "should end a local part at a `;` after an `&` that starts no reference"
    );

    assert_eq!(
        to_html_with_options("[https://example.com](xxx)", &Options::gfm()),
        "<p><a href=\"xxx\">https://example.com</a></p>",
        "should not link protocol urls in links"
    );
    assert_eq!(
        to_html_with_options("[www.example.com](xxx)", &Options::gfm()),
        "<p><a href=\"xxx\">www.example.com</a></p>",
        "should not link www urls in links"
    );
    assert_eq!(
        to_html_with_options("[user@example.com](xxx)", &Options::gfm()),
        "<p><a href=\"xxx\">user@example.com</a></p>",
        "should not link email urls in links"
    );

    assert_eq!(
        to_html_with_options("user@example.com", &Options::gfm()),
        "<p><a href=\"mailto:user@example.com\">user@example.com</a></p>",
        "should support a closing paren at TLD (email)"
    );

    assert_eq!(
        to_html_with_options("www.a.)", &Options::gfm()),
        "<p><a href=\"https://www.a\">www.a</a>.)</p>",
        "should support a closing paren at TLD (www)"
    );

    assert_eq!(
        to_html_with_options("www.a b", &Options::gfm()),
        "<p><a href=\"https://www.a\">www.a</a> b</p>",
        "should support no TLD"
    );

    assert_eq!(
        to_html_with_options("www.a/b c", &Options::gfm()),
        "<p><a href=\"https://www.a/b\">www.a/b</a> c</p>",
        "should support a path instead of TLD"
    );

    assert_eq!(
        to_html_with_options("www.�a", &Options::gfm()),
        "<p>www.�a</p>",
        "should not support a replacement character as a domain (GitHub links it as a path after an empty domain)"
    );

    assert_eq!(
        to_html_with_options("http://點看.com", &Options::gfm()),
        "<p><a href=\"http://%E9%BB%9E%E7%9C%8B.com\">http://點看.com</a></p>",
        "should support non-ascii characters in a domain (http)"
    );

    assert_eq!(
        to_html_with_options("www.點看.com", &Options::gfm()),
        "<p><a href=\"https://www.%E9%BB%9E%E7%9C%8B.com\">www.點看.com</a></p>",
        "should support non-ascii characters in a domain (www)"
    );

    assert_eq!(
        to_html_with_options("點看@example.com", &Options::gfm()),
        "<p>點看@example.com</p>",
        "should *not* support non-ascii characters in atext (email)"
    );

    assert_eq!(
        to_html_with_options("example@點看.com", &Options::gfm()),
        "<p>example@點看.com</p>",
        "should *not* support non-ascii characters in a domain (email)"
    );

    assert_eq!(
        to_html_with_options("www.a.com/點看", &Options::gfm()),
        "<p><a href=\"https://www.a.com/%E9%BB%9E%E7%9C%8B\">www.a.com/點看</a></p>",
        "should support non-ascii characters in a path"
    );

    assert_eq!(
        to_html_with_options("www.-a.b", &Options::gfm()),
        "<p>www.-a.b</p>",
        "should not support a dash to start a domain label (GitHub does)"
    );

    assert_eq!(
        to_html_with_options("www.$", &Options::gfm()),
        "<p>www.$</p>",
        "should not support a dollar as a domain name (GitHub links it as a path after an empty domain)"
    );

    assert_eq!(
        to_html_with_options("www.a..b.c", &Options::gfm()),
        "<p>www.a..b.c</p>",
        "should not support an empty label in a domain name (GitHub does)"
    );

    assert_eq!(
        to_html_with_options("www.a&a;", &Options::gfm()),
        "<p><a href=\"https://www.a\">www.a</a>&amp;a;</p>",
        "should support named character references in domains"
    );

    assert_eq!(
        to_html_with_options("https://a.bc/d/e/).", &Options::gfm()),
        "<p><a href=\"https://a.bc/d/e/\">https://a.bc/d/e/</a>).</p>",
        "should support a closing paren and period after a path"
    );

    assert_eq!(
        to_html_with_options("https://a.bc/d/e/.)", &Options::gfm()),
        "<p><a href=\"https://a.bc/d/e/\">https://a.bc/d/e/</a>.)</p>",
        "should support a period and closing paren after a path"
    );

    assert_eq!(
        to_html_with_options("https://a.bc).", &Options::gfm()),
        "<p><a href=\"https://a.bc\">https://a.bc</a>).</p>",
        "should support a closing paren and period after a domain"
    );

    assert_eq!(
        to_html_with_options("https://a.bc.)", &Options::gfm()),
        "<p><a href=\"https://a.bc\">https://a.bc</a>.)</p>",
        "should support a period and closing paren after a domain"
    );

    assert_eq!(
        to_html_with_options("https://a.bc).d", &Options::gfm()),
        "<p><a href=\"https://a.bc).d\">https://a.bc).d</a></p>",
        "should support a closing paren and period in a path"
    );

    assert_eq!(
        to_html_with_options("https://a.bc.)d", &Options::gfm()),
        "<p>https://a.bc.)d</p>",
        "should not support a domain that ends in a period before more of the literal (GitHub does)"
    );

    assert_eq!(
        to_html_with_options("https://a.bc/))d", &Options::gfm()),
        "<p><a href=\"https://a.bc/))d\">https://a.bc/))d</a></p>",
        "should support two closing parens in a path"
    );

    assert_eq!(
        to_html_with_options("ftp://a/b/c.txt", &Options::gfm()),
        "<p><a href=\"ftp://a/b/c.txt\">ftp://a/b/c.txt</a></p>",
        "should support ftp links"
    );

    // Note: GH comments/issues/PRs do not link this, but Gists/readmes do.
    // Fixing it would mean deviating from `cmark-gfm`:
    // Source: <https://github.com/github/cmark-gfm/blob/ef1cfcb/extensions/autolink.c#L156>.
    // assert_eq!(
    //     to_html_with_options("，www.example.com", &Options::gfm())?,
    //     "<p>，<a href=\"https://www.example.com\">www.example.com</a></p>",
    //     "should support www links after Unicode punctuation",
    // );

    assert_eq!(
        to_html_with_options("，https://example.com", &Options::gfm()),
        "<p>，<a href=\"https://example.com\">https://example.com</a></p>",
        "should support http links after Unicode punctuation"
    );

    assert_eq!(
        to_html_with_options("，example@example.com", &Options::gfm()),
        "<p>，<a href=\"mailto:example@example.com\">example@example.com</a></p>",
        "should support email links after Unicode punctuation"
    );

    assert_eq!(
        to_html_with_options(
            "http&#x3A;//user:password@host:port/path?key=value#fragment",
            &Options::gfm()
        ),
        "<p>http://user:password@host:port/path?key=value#fragment</p>",
        "should not link character reference for `:`"
    );

    assert_eq!(
        to_html_with_options("http://example.com/ab<cd", &Options::gfm()),
        "<p><a href=\"http://example.com/ab\">http://example.com/ab</a>&lt;cd</p>",
        "should stop domains/paths at `<`"
    );

    assert_eq!(
        to_html_with_options(
            r###"
mailto:scyther@pokemon.com

This is a mailto:scyther@pokemon.com

mailto:scyther@pokemon.com.

mmmmailto:scyther@pokemon.com

mailto:scyther@pokemon.com/

mailto:scyther@pokemon.com/message

mailto:scyther@pokemon.com/mailto:beedrill@pokemon.com

xmpp:scyther@pokemon.com

xmpp:scyther@pokemon.com.

xmpp:scyther@pokemon.com/message

xmpp:scyther@pokemon.com/message.

Email me at:scyther@pokemon.com"###,
            &Options::gfm()
        ),
        r###"<p><a href="mailto:scyther@pokemon.com">mailto:scyther@pokemon.com</a></p>
<p>This is a <a href="mailto:scyther@pokemon.com">mailto:scyther@pokemon.com</a></p>
<p><a href="mailto:scyther@pokemon.com">mailto:scyther@pokemon.com</a>.</p>
<p>mmmmailto:<a href="mailto:scyther@pokemon.com">scyther@pokemon.com</a></p>
<p><a href="mailto:scyther@pokemon.com">mailto:scyther@pokemon.com</a>/</p>
<p><a href="mailto:scyther@pokemon.com">mailto:scyther@pokemon.com</a>/message</p>
<p><a href="mailto:scyther@pokemon.com">mailto:scyther@pokemon.com</a>/<a href="mailto:beedrill@pokemon.com">mailto:beedrill@pokemon.com</a></p>
<p><a href="xmpp:scyther@pokemon.com">xmpp:scyther@pokemon.com</a></p>
<p><a href="xmpp:scyther@pokemon.com">xmpp:scyther@pokemon.com</a>.</p>
<p><a href="xmpp:scyther@pokemon.com/message">xmpp:scyther@pokemon.com/message</a></p>
<p><a href="xmpp:scyther@pokemon.com/message">xmpp:scyther@pokemon.com/message</a>.</p>
<p>Email me at:<a href="mailto:scyther@pokemon.com">scyther@pokemon.com</a></p>"###,
        "should support `mailto:` and `xmpp:` protocols"
    );

    assert_eq!(
        to_html_with_options(
            r###"
a www.example.com&xxx;b c

a www.example.com&xxx;. b

a www.example.com&xxxxxxxxx;. b

a www.example.com&xxxxxxxxxx;. b

a www.example.com&xxxxxxxxxxx;. b

a www.example.com&xxx. b

a www.example.com&#123. b

a www.example.com&123. b

a www.example.com&x. b

a www.example.com&#1. b

a www.example.com&1. b

a www.example.com&. b

a www.example.com& b
"###,
            &Options::gfm()
        ),
        r###"<p>a <a href="https://www.example.com&amp;xxx;b">www.example.com&amp;xxx;b</a> c</p>
<p>a <a href="https://www.example.com">www.example.com</a>&amp;xxx;. b</p>
<p>a <a href="https://www.example.com">www.example.com</a>&amp;xxxxxxxxx;. b</p>
<p>a <a href="https://www.example.com">www.example.com</a>&amp;xxxxxxxxxx;. b</p>
<p>a <a href="https://www.example.com">www.example.com</a>&amp;xxxxxxxxxxx;. b</p>
<p>a <a href="https://www.example.com&amp;xxx">www.example.com&amp;xxx</a>. b</p>
<p>a <a href="https://www.example.com&amp;#123">www.example.com&amp;#123</a>. b</p>
<p>a <a href="https://www.example.com&amp;123">www.example.com&amp;123</a>. b</p>
<p>a <a href="https://www.example.com&amp;x">www.example.com&amp;x</a>. b</p>
<p>a <a href="https://www.example.com&amp;#1">www.example.com&amp;#1</a>. b</p>
<p>a <a href="https://www.example.com&amp;1">www.example.com&amp;1</a>. b</p>
<p>a <a href="https://www.example.com&amp;">www.example.com&amp;</a>. b</p>
<p>a <a href="https://www.example.com&amp;">www.example.com&amp;</a> b</p>
"###,
        "should match “character references” like GitHub does"
    );

    // As in cmark-gfm and comrak, no literal starts while a link or image opener is pending,
    // whether or not a later `]` closes it, so its bytes stay open to emphasis and code spans
    // (<https://github.com/github/cmark-gfm/issues/278>).
    assert_eq!(
        to_html_with_options(
            r###"
[ www.example.com

[ https://example.com

[ contact@example.com

[ www.example.com ]

[ https://example.com ]

[ contact@example.com ]

[ www.example.com ](#)

[ https://example.com ](#)

[ contact@example.com ](#)

![ www.example.com ](#)

![ https://example.com ](#)

![ contact@example.com ](#)
"###,
            &Options::gfm()
        ),
        r###"<p>[ www.example.com</p>
<p>[ https://example.com</p>
<p>[ <a href="mailto:contact@example.com">contact@example.com</a></p>
<p>[ www.example.com ]</p>
<p>[ https://example.com ]</p>
<p>[ <a href="mailto:contact@example.com">contact@example.com</a> ]</p>
<p><a href="#"> www.example.com </a></p>
<p><a href="#"> https://example.com </a></p>
<p><a href="#"> contact@example.com </a></p>
<p><img src="#" alt=" www.example.com " /></p>
<p><img src="#" alt=" https://example.com " /></p>
<p><img src="#" alt=" contact@example.com " /></p>
"###,
        "should match interplay with brackets, links, and images, like GitHub does"
    );

    assert_eq!(
        to_html_with_options(
            r###"
www.example.com/?=a(b)cccccc

www.example.com/?=a(b(c)ccccc

www.example.com/?=a(b(c)c)cccc

www.example.com/?=a(b(c)c)c)ccc

www.example.com/?q=a(business)

www.example.com/?q=a(business)))

(www.example.com/?q=a(business))

(www.example.com/?q=a(business)

www.example.com/?q=a(business)".

www.example.com/?q=a(business)))

(www.example.com/?q=a(business))".

(www.example.com/?q=a(business)".)

(www.example.com/?q=a(business)".
"###,
            &Options::gfm()
        ),
        r###"<p><a href="https://www.example.com/?=a(b)cccccc">www.example.com/?=a(b)cccccc</a></p>
<p><a href="https://www.example.com/?=a(b(c)ccccc">www.example.com/?=a(b(c)ccccc</a></p>
<p><a href="https://www.example.com/?=a(b(c)c)cccc">www.example.com/?=a(b(c)c)cccc</a></p>
<p><a href="https://www.example.com/?=a(b(c)c)c)ccc">www.example.com/?=a(b(c)c)c)ccc</a></p>
<p><a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a></p>
<p><a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>))</p>
<p>(<a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>)</p>
<p>(<a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a></p>
<p><a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>&quot;.</p>
<p><a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>))</p>
<p>(<a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>)&quot;.</p>
<p>(<a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>&quot;.)</p>
<p>(<a href="https://www.example.com/?q=a(business)">www.example.com/?q=a(business)</a>&quot;.</p>
"###,
        "should match parens like GitHub does"
    );

    // Note: this deviates from GFM.
    // Here, the following issues are fixed:
    // - <https://github.com/github/cmark-gfm/issues/280>
    assert_eq!(
        to_html_with_options(
            r###"
# Literal autolinks

## WWW autolinks

w.commonmark.org

ww.commonmark.org

www.commonmark.org

Www.commonmark.org

wWw.commonmark.org

wwW.commonmark.org

WWW.COMMONMARK.ORG

Visit www.commonmark.org/help for more information.

Visit www.commonmark.org.

Visit www.commonmark.org/a.b.

www.aaa.bbb.ccc_ccc

www.aaa_bbb.ccc

www.aaa.bbb.ccc.ddd_ddd

www.aaa.bbb.ccc_ccc.ddd

www.aaa.bbb_bbb.ccc.ddd

www.aaa_aaa.bbb.ccc.ddd

Visit www.commonmark.org.

Visit www.commonmark.org/a.b.

www.google.com/search?q=Markup+(business)

www.google.com/search?q=Markup+(business)))

(www.google.com/search?q=Markup+(business))

(www.google.com/search?q=Markup+(business)

www.google.com/search?q=(business))+ok

www.google.com/search?q=commonmark&hl=en

www.google.com/search?q=commonmark&hl;en

www.google.com/search?q=commonmark&hl;

www.commonmark.org/he<lp

## HTTP autolinks

hexample.com

htexample.com

httexample.com

httpexample.com

http:example.com

http:/example.com

https:/example.com

http://example.com

https://example.com

https://example

http://commonmark.org

(Visit https://encrypted.google.com/search?q=Markup+(business))

## Email autolinks

No dot: foo@barbaz

No dot: foo@barbaz.

foo@bar.baz

hello@mail+xyz.example isn’t valid, but hello+xyz@mail.example is.

a.b-c_d@a.b

a.b-c_d@a.b.

a.b-c_d@a.b-

a.b-c_d@a.b_

a@a_b.c

a@a-b.c

Can’t end in an underscore followed by a period: aaa@a.b_.

Can contain an underscore followed by a period: aaa@a.b_.c

## Link text should not be expanded

[Visit www.example.com](http://www.example.com) please.

[Visit http://www.example.com](http://www.example.com) please.

[Mail example@example.com](mailto:example@example.com) please.

[link]() <http://autolink> should still be expanded.
"###,
            &Options::gfm()
        ),
        r###"<h1>Literal autolinks</h1>
<h2>WWW autolinks</h2>
<p>w.commonmark.org</p>
<p>ww.commonmark.org</p>
<p><a href="https://www.commonmark.org">www.commonmark.org</a></p>
<p><a href="https://Www.commonmark.org">Www.commonmark.org</a></p>
<p><a href="https://wWw.commonmark.org">wWw.commonmark.org</a></p>
<p><a href="https://wwW.commonmark.org">wwW.commonmark.org</a></p>
<p><a href="https://WWW.COMMONMARK.ORG">WWW.COMMONMARK.ORG</a></p>
<p>Visit <a href="https://www.commonmark.org/help">www.commonmark.org/help</a> for more information.</p>
<p>Visit <a href="https://www.commonmark.org">www.commonmark.org</a>.</p>
<p>Visit <a href="https://www.commonmark.org/a.b">www.commonmark.org/a.b</a>.</p>
<p>www.aaa.bbb.ccc_ccc</p>
<p>www.aaa_bbb.ccc</p>
<p>www.aaa.bbb.ccc.ddd_ddd</p>
<p>www.aaa.bbb.ccc_ccc.ddd</p>
<p>www.aaa.bbb_bbb.ccc.ddd</p>
<p>www.aaa_aaa.bbb.ccc.ddd</p>
<p>Visit <a href="https://www.commonmark.org">www.commonmark.org</a>.</p>
<p>Visit <a href="https://www.commonmark.org/a.b">www.commonmark.org/a.b</a>.</p>
<p><a href="https://www.google.com/search?q=Markup+(business)">www.google.com/search?q=Markup+(business)</a></p>
<p><a href="https://www.google.com/search?q=Markup+(business)">www.google.com/search?q=Markup+(business)</a>))</p>
<p>(<a href="https://www.google.com/search?q=Markup+(business)">www.google.com/search?q=Markup+(business)</a>)</p>
<p>(<a href="https://www.google.com/search?q=Markup+(business)">www.google.com/search?q=Markup+(business)</a></p>
<p><a href="https://www.google.com/search?q=(business))+ok">www.google.com/search?q=(business))+ok</a></p>
<p><a href="https://www.google.com/search?q=commonmark&amp;hl=en">www.google.com/search?q=commonmark&amp;hl=en</a></p>
<p><a href="https://www.google.com/search?q=commonmark&amp;hl;en">www.google.com/search?q=commonmark&amp;hl;en</a></p>
<p><a href="https://www.google.com/search?q=commonmark">www.google.com/search?q=commonmark</a>&amp;hl;</p>
<p><a href="https://www.commonmark.org/he">www.commonmark.org/he</a>&lt;lp</p>
<h2>HTTP autolinks</h2>
<p>hexample.com</p>
<p>htexample.com</p>
<p>httexample.com</p>
<p>httpexample.com</p>
<p>http:example.com</p>
<p>http:/example.com</p>
<p>https:/example.com</p>
<p><a href="http://example.com">http://example.com</a></p>
<p><a href="https://example.com">https://example.com</a></p>
<p><a href="https://example">https://example</a></p>
<p><a href="http://commonmark.org">http://commonmark.org</a></p>
<p>(Visit <a href="https://encrypted.google.com/search?q=Markup+(business)">https://encrypted.google.com/search?q=Markup+(business)</a>)</p>
<h2>Email autolinks</h2>
<p>No dot: foo@barbaz</p>
<p>No dot: foo@barbaz.</p>
<p><a href="mailto:foo@bar.baz">foo@bar.baz</a></p>
<p>hello@mail+xyz.example isn’t valid, but <a href="mailto:hello+xyz@mail.example">hello+xyz@mail.example</a> is.</p>
<p><a href="mailto:a.b-c_d@a.b">a.b-c_d@a.b</a></p>
<p><a href="mailto:a.b-c_d@a.b">a.b-c_d@a.b</a>.</p>
<p>a.b-c_d@a.b-</p>
<p>a.b-c_d@a.b_</p>
<p>a@a_b.c</p>
<p><a href="mailto:a@a-b.c">a@a-b.c</a></p>
<p>Can’t end in an underscore followed by a period: aaa@a.b_.</p>
<p>Can contain an underscore followed by a period: aaa@a.b_.c</p>
<h2>Link text should not be expanded</h2>
<p><a href="http://www.example.com">Visit www.example.com</a> please.</p>
<p><a href="http://www.example.com">Visit http://www.example.com</a> please.</p>
<p><a href="mailto:example@example.com">Mail example@example.com</a> please.</p>
<p><a href="">link</a> <a href="http://autolink">http://autolink</a> should still be expanded.</p>
"###,
        "should match base like GitHub does (except for `_` in a domain, which is not a host name)"
    );

    assert_eq!(
        to_html_with_options(
            r###"H0.

[https://a.com&copy;b

[www.a.com&copy;b

H1.

[]https://a.com&copy;b

[]www.a.com&copy;b

H2.

[] https://a.com&copy;b

[] www.a.com&copy;b

H3.

[[https://a.com&copy;b

[[www.a.com&copy;b

H4.

[[]https://a.com&copy;b

[[]www.a.com&copy;b

H5.

[[]]https://a.com&copy;b

[[]]www.a.com&copy;b
"###,
            &Options::gfm()
        ),
        r###"<p>H0.</p>
<p>[https://a.com©b</p>
<p>[www.a.com©b</p>
<p>H1.</p>
<p>[]<a href="https://a.com&amp;copy;b">https://a.com&amp;copy;b</a></p>
<p>[]www.a.com©b</p>
<p>H2.</p>
<p>[] <a href="https://a.com&amp;copy;b">https://a.com&amp;copy;b</a></p>
<p>[] <a href="https://www.a.com&amp;copy;b">www.a.com&amp;copy;b</a></p>
<p>H3.</p>
<p>[[https://a.com©b</p>
<p>[[www.a.com©b</p>
<p>H4.</p>
<p>[[]https://a.com©b</p>
<p>[[]www.a.com©b</p>
<p>H5.</p>
<p>[[]]<a href="https://a.com&amp;copy;b">https://a.com&amp;copy;b</a></p>
<p>[[]]www.a.com©b</p>
"###,
        "should match brackets like GitHub does, where a `www.` literal does not start after `]` (#298)"
    );

    assert_eq!(
        to_html_with_options(
            r###"Image start.

![https://a.com

![http://a.com

![www.a.com

![a@b.c

Image start and label end.

![https://a.com]

![http://a.com]

![www.a.com]

![a@b.c]

Image label with reference (note: GH cleans hashes here, but we keep them in).

![https://a.com][x]

![http://a.com][x]

![www.a.com][x]

![a@b.c][x]

[x]: #

Image label with resource.

![https://a.com]()

![http://a.com]()

![www.a.com]()

![a@b.c]()

Autolink literal after image.

![a]() https://a.com

![a]() http://a.com

![a]() www.a.com

![a]() a@b.c
"###,
            &Options::gfm()
        ),
        r###"<p>Image start.</p>
<p>![https://a.com</p>
<p>![http://a.com</p>
<p>![www.a.com</p>
<p>![<a href="mailto:a@b.c">a@b.c</a></p>
<p>Image start and label end.</p>
<p>![https://a.com]</p>
<p>![http://a.com]</p>
<p>![www.a.com]</p>
<p>![<a href="mailto:a@b.c">a@b.c</a>]</p>
<p>Image label with reference (note: GH cleans hashes here, but we keep them in).</p>
<p><img src="#" alt="https://a.com" /></p>
<p><img src="#" alt="http://a.com" /></p>
<p><img src="#" alt="www.a.com" /></p>
<p><img src="#" alt="a@b.c" /></p>
<p>Image label with resource.</p>
<p><img src="" alt="https://a.com" /></p>
<p><img src="" alt="http://a.com" /></p>
<p><img src="" alt="www.a.com" /></p>
<p><img src="" alt="a@b.c" /></p>
<p>Autolink literal after image.</p>
<p><img src="" alt="a" /> <a href="https://a.com">https://a.com</a></p>
<p><img src="" alt="a" /> <a href="http://a.com">http://a.com</a></p>
<p><img src="" alt="a" /> <a href="https://www.a.com">www.a.com</a></p>
<p><img src="" alt="a" /> <a href="mailto:a@b.c">a@b.c</a></p>
"###,
        "should match autolink literals combined w/ images like GitHub does"
    );

    assert_eq!(
        to_html_with_options(r###"Link start.

[https://a.com

[http://a.com

[www.a.com

[a@b.c

Label end.

https://a.com]

http://a.com]

www.a.com]

a@b.c]

Link start and label end.

[https://a.com]

[http://a.com]

[www.a.com]

[a@b.c]

What naïvely seems like a label end (A).

https://a.com`]`

http://a.com`]`

www.a.com`]`

a@b.c`]`

Link start and what naïvely seems like a balanced brace (B).

[https://a.com`]`

[http://a.com`]`

[www.a.com`]`

[a@b.c`]`

What naïvely seems like a label end (C).

https://a.com `]`

http://a.com `]`

www.a.com `]`

a@b.c `]`

Link start and what naïvely seems like a balanced brace (D).

[https://a.com `]`

[http://a.com `]`

[www.a.com `]`

[a@b.c `]`

Link label with reference.

[https://a.com][x]

[http://a.com][x]

[www.a.com][x]

[a@b.c][x]

[x]: #

Link label with resource.

[https://a.com]()

[http://a.com]()

[www.a.com]()

[a@b.c]()

More in link.

[a https://b.com c]()

[a http://b.com c]()

[a www.b.com c]()

[a b@c.d e]()

Autolink literal after link.

[a]() https://a.com

[a]() http://a.com

[a]() www.a.com

[a]() a@b.c
"###, &Options::gfm()),
        r###"<p>Link start.</p>
<p>[https://a.com</p>
<p>[http://a.com</p>
<p>[www.a.com</p>
<p>[<a href="mailto:a@b.c">a@b.c</a></p>
<p>Label end.</p>
<p><a href="https://a.com%5D">https://a.com]</a></p>
<p><a href="http://a.com%5D">http://a.com]</a></p>
<p><a href="https://www.a.com%5D">www.a.com]</a></p>
<p><a href="mailto:a@b.c">a@b.c</a>]</p>
<p>Link start and label end.</p>
<p>[https://a.com]</p>
<p>[http://a.com]</p>
<p>[www.a.com]</p>
<p>[<a href="mailto:a@b.c">a@b.c</a>]</p>
<p>What naïvely seems like a label end (A).</p>
<p><a href="https://a.com%60%5D%60">https://a.com`]`</a></p>
<p><a href="http://a.com%60%5D%60">http://a.com`]`</a></p>
<p><a href="https://www.a.com%60%5D%60">www.a.com`]`</a></p>
<p><a href="mailto:a@b.c">a@b.c</a><code>]</code></p>
<p>Link start and what naïvely seems like a balanced brace (B).</p>
<p>[https://a.com<code>]</code></p>
<p>[http://a.com<code>]</code></p>
<p>[www.a.com<code>]</code></p>
<p>[<a href="mailto:a@b.c">a@b.c</a><code>]</code></p>
<p>What naïvely seems like a label end (C).</p>
<p><a href="https://a.com">https://a.com</a> <code>]</code></p>
<p><a href="http://a.com">http://a.com</a> <code>]</code></p>
<p><a href="https://www.a.com">www.a.com</a> <code>]</code></p>
<p><a href="mailto:a@b.c">a@b.c</a> <code>]</code></p>
<p>Link start and what naïvely seems like a balanced brace (D).</p>
<p>[https://a.com <code>]</code></p>
<p>[http://a.com <code>]</code></p>
<p>[www.a.com <code>]</code></p>
<p>[<a href="mailto:a@b.c">a@b.c</a> <code>]</code></p>
<p>Link label with reference.</p>
<p><a href="#">https://a.com</a></p>
<p><a href="#">http://a.com</a></p>
<p><a href="#">www.a.com</a></p>
<p><a href="#">a@b.c</a></p>
<p>Link label with resource.</p>
<p><a href="">https://a.com</a></p>
<p><a href="">http://a.com</a></p>
<p><a href="">www.a.com</a></p>
<p><a href="">a@b.c</a></p>
<p>More in link.</p>
<p><a href="">a https://b.com c</a></p>
<p><a href="">a http://b.com c</a></p>
<p><a href="">a www.b.com c</a></p>
<p><a href="">a b@c.d e</a></p>
<p>Autolink literal after link.</p>
<p><a href="">a</a> <a href="https://a.com">https://a.com</a></p>
<p><a href="">a</a> <a href="http://a.com">http://a.com</a></p>
<p><a href="">a</a> <a href="https://www.a.com">www.a.com</a></p>
<p><a href="">a</a> <a href="mailto:a@b.c">a@b.c</a></p>
"###,
        "should match autolink literals combined w/ links like GitHub does, where a `]` after a literal is part of it (#300)"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a&amp;b%5C">www.a&amp;b\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# “character reference”

www.a&b (space)

www.a&b!

www.a&b"

www.a&b#

www.a&b$

www.a&b%

www.a&b&

www.a&b'

www.a&b(

www.a&b)

www.a&b*

www.a&b+

www.a&b,

www.a&b-

www.a&b

www.a&b.

www.a&b/

www.a&b:

www.a&b;

www.a&b<

www.a&b=

www.a&b>

www.a&b?

www.a&b@

www.a&b[

www.a&b\

www.a&b]

www.a&b^

www.a&b_

www.a&b`

www.a&b{

www.a&b|

www.a&b}

www.a&b~
"###,
            &Options::gfm()
        ),
        r###"<h1>“character reference”</h1>
<p><a href="https://www.a&amp;b">www.a&amp;b</a> (space)</p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>!</p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>&quot;</p>
<p><a href="https://www.a&amp;b#">www.a&amp;b#</a></p>
<p><a href="https://www.a&amp;b$">www.a&amp;b$</a></p>
<p><a href="https://www.a&amp;b%25">www.a&amp;b%</a></p>
<p><a href="https://www.a&amp;b&amp;">www.a&amp;b&amp;</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>'</p>
<p><a href="https://www.a&amp;b(">www.a&amp;b(</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>)</p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>*</p>
<p><a href="https://www.a&amp;b+">www.a&amp;b+</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>,</p>
<p><a href="https://www.a&amp;b-">www.a&amp;b-</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>.</p>
<p><a href="https://www.a&amp;b/">www.a&amp;b/</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>:</p>
<p><a href="https://www.a">www.a</a>&amp;b;</p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>&lt;</p>
<p><a href="https://www.a&amp;b=">www.a&amp;b=</a></p>
<p><a href="https://www.a&amp;b%3E">www.a&amp;b&gt;</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>?</p>
<p><a href="https://www.a&amp;b@">www.a&amp;b@</a></p>
<p><a href="https://www.a&amp;b%5B">www.a&amp;b[</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>\</p>
<p><a href="https://www.a&amp;b%5D">www.a&amp;b]</a></p>
<p><a href="https://www.a&amp;b%5E">www.a&amp;b^</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>_</p>
<p><a href="https://www.a&amp;b%60">www.a&amp;b`</a></p>
<p><a href="https://www.a&amp;b%7B">www.a&amp;b{</a></p>
<p><a href="https://www.a&amp;b%7C">www.a&amp;b|</a></p>
<p><a href="https://www.a&amp;b%7D">www.a&amp;b}</a></p>
<p><a href="https://www.a&amp;b">www.a&amp;b</a>~</p>
"###,
        "should match “character references (named)” like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a&amp;#35%5C">www.a&amp;#35\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# “character reference”

www.a&#35 (space)

www.a&#35!

www.a&#35"

www.a&#35#

www.a&#35$

www.a&#35%

www.a&#35&

www.a&#35'

www.a&#35(

www.a&#35)

www.a&#35*

www.a&#35+

www.a&#35,

www.a&#35-

www.a&#35

www.a&#35.

www.a&#35/

www.a&#35:

www.a&#35;

www.a&#35<

www.a&#35=

www.a&#35>

www.a&#35?

www.a&#35@

www.a&#35[

www.a&#35\

www.a&#35]

www.a&#35^

www.a&#35_

www.a&#35`

www.a&#35{

www.a&#35|

www.a&#35}

www.a&#35~
"###,
            &Options::gfm()
        ),
        r###"<h1>“character reference”</h1>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a> (space)</p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>!</p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>&quot;</p>
<p><a href="https://www.a&amp;#35#">www.a&amp;#35#</a></p>
<p><a href="https://www.a&amp;#35$">www.a&amp;#35$</a></p>
<p><a href="https://www.a&amp;#35%25">www.a&amp;#35%</a></p>
<p><a href="https://www.a&amp;#35&amp;">www.a&amp;#35&amp;</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>'</p>
<p><a href="https://www.a&amp;#35(">www.a&amp;#35(</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>)</p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>*</p>
<p><a href="https://www.a&amp;#35+">www.a&amp;#35+</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>,</p>
<p><a href="https://www.a&amp;#35-">www.a&amp;#35-</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>.</p>
<p><a href="https://www.a&amp;#35/">www.a&amp;#35/</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>:</p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>;</p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>&lt;</p>
<p><a href="https://www.a&amp;#35=">www.a&amp;#35=</a></p>
<p><a href="https://www.a&amp;#35%3E">www.a&amp;#35&gt;</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>?</p>
<p><a href="https://www.a&amp;#35@">www.a&amp;#35@</a></p>
<p><a href="https://www.a&amp;#35%5B">www.a&amp;#35[</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>\</p>
<p><a href="https://www.a&amp;#35%5D">www.a&amp;#35]</a></p>
<p><a href="https://www.a&amp;#35%5E">www.a&amp;#35^</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>_</p>
<p><a href="https://www.a&amp;#35%60">www.a&amp;#35`</a></p>
<p><a href="https://www.a&amp;#35%7B">www.a&amp;#35{</a></p>
<p><a href="https://www.a&amp;#35%7C">www.a&amp;#35|</a></p>
<p><a href="https://www.a&amp;#35%7D">www.a&amp;#35}</a></p>
<p><a href="https://www.a&amp;#35">www.a&amp;#35</a>~</p>
"###,
        "should match “character references (numeric)” like GitHub does"
    );

    assert_eq!(
        to_html_with_options(
            r###"a@0.0

a@0.b

a@a.29

a@a.b

a@0.0.c

react@0.11.1

react@0.12.0-rc1

react@0.14.0-alpha1

react@16.7.0-alpha.2

react@0.0.0-experimental-aae83a4b9

[ react@0.11.1

[ react@0.12.0-rc1

[ react@0.14.0-alpha1

[ react@16.7.0-alpha.2

[ react@0.0.0-experimental-aae83a4b9
"###,
            &Options::gfm()
        ),
        r###"<p>a@0.0</p>
<p><a href="mailto:a@0.b">a@0.b</a></p>
<p>a@a.29</p>
<p><a href="mailto:a@a.b">a@a.b</a></p>
<p><a href="mailto:a@0.0.c">a@0.0.c</a></p>
<p>react@0.11.1</p>
<p>react@0.12.0-rc1</p>
<p>react@0.14.0-alpha1</p>
<p>react@16.7.0-alpha.2</p>
<p>react@0.0.0-experimental-aae83a4b9</p>
<p>[ react@0.11.1</p>
<p>[ react@0.12.0-rc1</p>
<p>[ react@0.14.0-alpha1</p>
<p>[ react@16.7.0-alpha.2</p>
<p>[ react@0.0.0-experimental-aae83a4b9</p>
"###,
        "should match email TLD digits like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="http://a%5C">http://a\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# httpshhh? (2)

http://a (space)

http://a!

http://a"

http://a#

http://a$

http://a%

http://a&

http://a'

http://a(

http://a)

http://a*

http://a+

http://a,

http://a-

http://a

http://a.

http://a/

http://a:

http://a;

http://a<

http://a=

http://a>

http://a?

http://a@

http://a[

http://a\

http://a]

http://a^

http://a_

http://a`

http://a{

http://a|

http://a}

http://a~
"###,
            &Options::gfm()
        ),
        r###"<h1>httpshhh? (2)</h1>
<p><a href="http://a">http://a</a> (space)</p>
<p><a href="http://a">http://a</a>!</p>
<p><a href="http://a">http://a</a>&quot;</p>
<p><a href="http://a#">http://a#</a></p>
<p><a href="http://a$">http://a$</a></p>
<p><a href="http://a%25">http://a%</a></p>
<p><a href="http://a&amp;">http://a&amp;</a></p>
<p><a href="http://a">http://a</a>'</p>
<p><a href="http://a(">http://a(</a></p>
<p><a href="http://a">http://a</a>)</p>
<p><a href="http://a">http://a</a>*</p>
<p><a href="http://a+">http://a+</a></p>
<p><a href="http://a">http://a</a>,</p>
<p>http://a-</p>
<p><a href="http://a">http://a</a></p>
<p><a href="http://a">http://a</a>.</p>
<p><a href="http://a/">http://a/</a></p>
<p><a href="http://a">http://a</a>:</p>
<p><a href="http://a">http://a</a>;</p>
<p><a href="http://a">http://a</a>&lt;</p>
<p><a href="http://a=">http://a=</a></p>
<p><a href="http://a%3E">http://a&gt;</a></p>
<p><a href="http://a">http://a</a>?</p>
<p><a href="http://a@">http://a@</a></p>
<p><a href="http://a%5B">http://a[</a></p>
<p><a href="http://a">http://a</a>\</p>
<p><a href="http://a%5D">http://a]</a></p>
<p><a href="http://a%5E">http://a^</a></p>
<p><a href="http://a">http://a</a>_</p>
<p><a href="http://a%60">http://a`</a></p>
<p><a href="http://a%7B">http://a{</a></p>
<p><a href="http://a%7C">http://a|</a></p>
<p><a href="http://a%7D">http://a}</a></p>
<p><a href="http://a">http://a</a>~</p>
"###,
        "should match protocol domain continue like GitHub does (except for a domain that ends in `-`)"
    );

    assert_eq!(
        to_html_with_options(
            r###"# httpshhh? (1)

http:// (space)

http://!

http://"

http://#

http://$

http://%

http://&

http://'

http://(

http://)

http://*

http://+

http://,

http://-

http://

http://.

http:///

http://:

http://;

http://<

http://=

http://>

http://?

http://@

http://[

http://\

http://]

http://^

http://_

http://`

http://{

http://|

http://}

http://~
"###,
            &Options::gfm()
        ),
        r###"<h1>httpshhh? (1)</h1>
<p>http:// (space)</p>
<p>http://!</p>
<p>http://&quot;</p>
<p>http://#</p>
<p>http://$</p>
<p>http://%</p>
<p>http://&amp;</p>
<p>http://'</p>
<p>http://(</p>
<p>http://)</p>
<p>http://*</p>
<p>http://+</p>
<p>http://,</p>
<p>http://-</p>
<p>http://</p>
<p>http://.</p>
<p>http:///</p>
<p>http://:</p>
<p>http://;</p>
<p>http://&lt;</p>
<p>http://=</p>
<p>http://&gt;</p>
<p>http://?</p>
<p>http://@</p>
<p>http://[</p>
<p>http://\</p>
<p>http://]</p>
<p>http://^</p>
<p>http://_</p>
<p>http://`</p>
<p>http://{</p>
<p>http://|</p>
<p>http://}</p>
<p>http://~</p>
"###,
        "should match protocol domain start like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="http://a/b%5C">http://a/b\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# httpshhh? (4)

http://a/b (space)

http://a/b!

http://a/b"

http://a/b#

http://a/b$

http://a/b%

http://a/b&

http://a/b'

http://a/b(

http://a/b)

http://a/b*

http://a/b+

http://a/b,

http://a/b-

http://a/b

http://a/b.

http://a/b/

http://a/b:

http://a/b;

http://a/b<

http://a/b=

http://a/b>

http://a/b?

http://a/b@

http://a/b[

http://a/b\

http://a/b]

http://a/b^

http://a/b_

http://a/b`

http://a/b{

http://a/b|

http://a/b}

http://a/b~
"###,
            &Options::gfm()
        ),
        r###"<h1>httpshhh? (4)</h1>
<p><a href="http://a/b">http://a/b</a> (space)</p>
<p><a href="http://a/b">http://a/b</a>!</p>
<p><a href="http://a/b">http://a/b</a>&quot;</p>
<p><a href="http://a/b#">http://a/b#</a></p>
<p><a href="http://a/b$">http://a/b$</a></p>
<p><a href="http://a/b%25">http://a/b%</a></p>
<p><a href="http://a/b&amp;">http://a/b&amp;</a></p>
<p><a href="http://a/b">http://a/b</a>'</p>
<p><a href="http://a/b(">http://a/b(</a></p>
<p><a href="http://a/b">http://a/b</a>)</p>
<p><a href="http://a/b">http://a/b</a>*</p>
<p><a href="http://a/b+">http://a/b+</a></p>
<p><a href="http://a/b">http://a/b</a>,</p>
<p><a href="http://a/b-">http://a/b-</a></p>
<p><a href="http://a/b">http://a/b</a></p>
<p><a href="http://a/b">http://a/b</a>.</p>
<p><a href="http://a/b/">http://a/b/</a></p>
<p><a href="http://a/b">http://a/b</a>:</p>
<p><a href="http://a/b">http://a/b</a>;</p>
<p><a href="http://a/b">http://a/b</a>&lt;</p>
<p><a href="http://a/b=">http://a/b=</a></p>
<p><a href="http://a/b%3E">http://a/b&gt;</a></p>
<p><a href="http://a/b">http://a/b</a>?</p>
<p><a href="http://a/b@">http://a/b@</a></p>
<p><a href="http://a/b%5B">http://a/b[</a></p>
<p><a href="http://a/b">http://a/b</a>\</p>
<p><a href="http://a/b%5D">http://a/b]</a></p>
<p><a href="http://a/b%5E">http://a/b^</a></p>
<p><a href="http://a/b">http://a/b</a>_</p>
<p><a href="http://a/b%60">http://a/b`</a></p>
<p><a href="http://a/b%7B">http://a/b{</a></p>
<p><a href="http://a/b%7C">http://a/b|</a></p>
<p><a href="http://a/b%7D">http://a/b}</a></p>
<p><a href="http://a/b">http://a/b</a>~</p>
"###,
        "should match protocol path continue like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="http://a/%5C">http://a/\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# httpshhh? (3)

http://a/ (space)

http://a/!

http://a/"

http://a/#

http://a/$

http://a/%

http://a/&

http://a/'

http://a/(

http://a/)

http://a/*

http://a/+

http://a/,

http://a/-

http://a/

http://a/.

http://a//

http://a/:

http://a/;

http://a/<

http://a/=

http://a/>

http://a/?

http://a/@

http://a/[

http://a/\

http://a/]

http://a/^

http://a/_

http://a/`

http://a/{

http://a/|

http://a/}

http://a/~
"###,
            &Options::gfm()
        ),
        r###"<h1>httpshhh? (3)</h1>
<p><a href="http://a/">http://a/</a> (space)</p>
<p><a href="http://a/">http://a/</a>!</p>
<p><a href="http://a/">http://a/</a>&quot;</p>
<p><a href="http://a/#">http://a/#</a></p>
<p><a href="http://a/$">http://a/$</a></p>
<p><a href="http://a/%25">http://a/%</a></p>
<p><a href="http://a/&amp;">http://a/&amp;</a></p>
<p><a href="http://a/">http://a/</a>'</p>
<p><a href="http://a/(">http://a/(</a></p>
<p><a href="http://a/">http://a/</a>)</p>
<p><a href="http://a/">http://a/</a>*</p>
<p><a href="http://a/+">http://a/+</a></p>
<p><a href="http://a/">http://a/</a>,</p>
<p><a href="http://a/-">http://a/-</a></p>
<p><a href="http://a/">http://a/</a></p>
<p><a href="http://a/">http://a/</a>.</p>
<p><a href="http://a//">http://a//</a></p>
<p><a href="http://a/">http://a/</a>:</p>
<p><a href="http://a/">http://a/</a>;</p>
<p><a href="http://a/">http://a/</a>&lt;</p>
<p><a href="http://a/=">http://a/=</a></p>
<p><a href="http://a/%3E">http://a/&gt;</a></p>
<p><a href="http://a/">http://a/</a>?</p>
<p><a href="http://a/@">http://a/@</a></p>
<p><a href="http://a/%5B">http://a/[</a></p>
<p><a href="http://a/">http://a/</a>\</p>
<p><a href="http://a/%5D">http://a/]</a></p>
<p><a href="http://a/%5E">http://a/^</a></p>
<p><a href="http://a/">http://a/</a>_</p>
<p><a href="http://a/%60">http://a/`</a></p>
<p><a href="http://a/%7B">http://a/{</a></p>
<p><a href="http://a/%7C">http://a/|</a></p>
<p><a href="http://a/%7D">http://a/}</a></p>
<p><a href="http://a/">http://a/</a>~</p>
"###,
        "should match protocol path start like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash ends a literal autolink, so `www.example.com/a\.` links `www.example.com/a` and `\.` is an escape, also inside the link label.
    // GitHub expects `<p><a href="#">www.example.com/a\.</a></p>` and `<p><a href="https://www.example.com/a%5C">www.example.com/a\</a>.</p>`.
    assert_eq!(
        to_html_with_options(
            r###"[www.example.com/a&copy;](#)

www.example.com/a&copy;

[www.example.com/a&bogus;](#)

www.example.com/a&bogus;

[www.example.com/a\.](#)

www.example.com/a\.
"###,
            &Options::gfm()
        ),
        r###"<p><a href="#">www.example.com/a©</a></p>
<p><a href="https://www.example.com/a">www.example.com/a</a>©</p>
<p><a href="#">www.example.com/a&amp;bogus;</a></p>
<p><a href="https://www.example.com/a">www.example.com/a</a>&amp;bogus;</p>
<p><a href="#">www.example.com/a.</a></p>
<p><a href="https://www.example.com/a">www.example.com/a</a>.</p>
"###,
        "should match links, autolink literals, and characters like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a/b&amp;c%5C">www.a/b&amp;c\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# “character reference”

www.a/b&c (space)

www.a/b&c!

www.a/b&c"

www.a/b&c#

www.a/b&c$

www.a/b&c%

www.a/b&c&

www.a/b&c'

www.a/b&c(

www.a/b&c)

www.a/b&c*

www.a/b&c+

www.a/b&c,

www.a/b&c-

www.a/b&c

www.a/b&c.

www.a/b&c/

www.a/b&c:

www.a/b&c;

www.a/b&c<

www.a/b&c=

www.a/b&c>

www.a/b&c?

www.a/b&c@

www.a/b&c[

www.a/b&c\

www.a/b&c]

www.a/b&c^

www.a/b&c_

www.a/b&c`

www.a/b&c{

www.a/b&c|

www.a/b&c}

www.a/b&c~
"###,
            &Options::gfm()
        ),
        r###"<h1>“character reference”</h1>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a> (space)</p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>!</p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>&quot;</p>
<p><a href="https://www.a/b&amp;c#">www.a/b&amp;c#</a></p>
<p><a href="https://www.a/b&amp;c$">www.a/b&amp;c$</a></p>
<p><a href="https://www.a/b&amp;c%25">www.a/b&amp;c%</a></p>
<p><a href="https://www.a/b&amp;c&amp;">www.a/b&amp;c&amp;</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>'</p>
<p><a href="https://www.a/b&amp;c(">www.a/b&amp;c(</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>)</p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>*</p>
<p><a href="https://www.a/b&amp;c+">www.a/b&amp;c+</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>,</p>
<p><a href="https://www.a/b&amp;c-">www.a/b&amp;c-</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>.</p>
<p><a href="https://www.a/b&amp;c/">www.a/b&amp;c/</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>:</p>
<p><a href="https://www.a/b">www.a/b</a>&amp;c;</p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>&lt;</p>
<p><a href="https://www.a/b&amp;c=">www.a/b&amp;c=</a></p>
<p><a href="https://www.a/b&amp;c%3E">www.a/b&amp;c&gt;</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>?</p>
<p><a href="https://www.a/b&amp;c@">www.a/b&amp;c@</a></p>
<p><a href="https://www.a/b&amp;c%5B">www.a/b&amp;c[</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>\</p>
<p><a href="https://www.a/b&amp;c%5D">www.a/b&amp;c]</a></p>
<p><a href="https://www.a/b&amp;c%5E">www.a/b&amp;c^</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>_</p>
<p><a href="https://www.a/b&amp;c%60">www.a/b&amp;c`</a></p>
<p><a href="https://www.a/b&amp;c%7B">www.a/b&amp;c{</a></p>
<p><a href="https://www.a/b&amp;c%7C">www.a/b&amp;c|</a></p>
<p><a href="https://www.a/b&amp;c%7D">www.a/b&amp;c}</a></p>
<p><a href="https://www.a/b&amp;c">www.a/b&amp;c</a>~</p>
"###,
        "should match character reference-like (named) things in paths like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a/b&amp;#35%5C">www.a/b&amp;#35\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# “character reference”

www.a/b&#35 (space)

www.a/b&#35!

www.a/b&#35"

www.a/b&#35#

www.a/b&#35$

www.a/b&#35%

www.a/b&#35&

www.a/b&#35'

www.a/b&#35(

www.a/b&#35)

www.a/b&#35*

www.a/b&#35+

www.a/b&#35,

www.a/b&#35-

www.a/b&#35

www.a/b&#35.

www.a/b&#35/

www.a/b&#35:

www.a/b&#35;

www.a/b&#35<

www.a/b&#35=

www.a/b&#35>

www.a/b&#35?

www.a/b&#35@

www.a/b&#35[

www.a/b&#35\

www.a/b&#35]

www.a/b&#35^

www.a/b&#35_

www.a/b&#35`

www.a/b&#35{

www.a/b&#35|

www.a/b&#35}

www.a/b&#35~
"###,
            &Options::gfm()
        ),
        r###"<h1>“character reference”</h1>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a> (space)</p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>!</p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>&quot;</p>
<p><a href="https://www.a/b&amp;#35#">www.a/b&amp;#35#</a></p>
<p><a href="https://www.a/b&amp;#35$">www.a/b&amp;#35$</a></p>
<p><a href="https://www.a/b&amp;#35%25">www.a/b&amp;#35%</a></p>
<p><a href="https://www.a/b&amp;#35&amp;">www.a/b&amp;#35&amp;</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>'</p>
<p><a href="https://www.a/b&amp;#35(">www.a/b&amp;#35(</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>)</p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>*</p>
<p><a href="https://www.a/b&amp;#35+">www.a/b&amp;#35+</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>,</p>
<p><a href="https://www.a/b&amp;#35-">www.a/b&amp;#35-</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>.</p>
<p><a href="https://www.a/b&amp;#35/">www.a/b&amp;#35/</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>:</p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>;</p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>&lt;</p>
<p><a href="https://www.a/b&amp;#35=">www.a/b&amp;#35=</a></p>
<p><a href="https://www.a/b&amp;#35%3E">www.a/b&amp;#35&gt;</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>?</p>
<p><a href="https://www.a/b&amp;#35@">www.a/b&amp;#35@</a></p>
<p><a href="https://www.a/b&amp;#35%5B">www.a/b&amp;#35[</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>\</p>
<p><a href="https://www.a/b&amp;#35%5D">www.a/b&amp;#35]</a></p>
<p><a href="https://www.a/b&amp;#35%5E">www.a/b&amp;#35^</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>_</p>
<p><a href="https://www.a/b&amp;#35%60">www.a/b&amp;#35`</a></p>
<p><a href="https://www.a/b&amp;#35%7B">www.a/b&amp;#35{</a></p>
<p><a href="https://www.a/b&amp;#35%7C">www.a/b&amp;#35|</a></p>
<p><a href="https://www.a/b&amp;#35%7D">www.a/b&amp;#35}</a></p>
<p><a href="https://www.a/b&amp;#35">www.a/b&amp;#35</a>~</p>
"###,
        "should match character reference-like (numeric) things in paths like GitHub does"
    );

    assert_eq!(
        to_html_with_options(
            r###"In autolink literal path or link end?

[https://a.com/d]()

[http://a.com/d]()

[www.a.com/d]()

https://a.com/d]()

http://a.com/d]()

www.a.com/d]()

In autolink literal search or link end?

[https://a.com?d]()

[http://a.com?d]()

[www.a.com?d]()

https://a.com?d]()

http://a.com?d]()

www.a.com?d]()

In autolink literal hash or link end?

[https://a.com#d]()

[http://a.com#d]()

[www.a.com#d]()

https://a.com#d]()

http://a.com#d]()

www.a.com#d]()
"###,
            &Options::gfm()
        ),
        r###"<p>In autolink literal path or link end?</p>
<p><a href="">https://a.com/d</a></p>
<p><a href="">http://a.com/d</a></p>
<p><a href="">www.a.com/d</a></p>
<p><a href="https://a.com/d%5D()">https://a.com/d]()</a></p>
<p><a href="http://a.com/d%5D()">http://a.com/d]()</a></p>
<p><a href="https://www.a.com/d%5D()">www.a.com/d]()</a></p>
<p>In autolink literal search or link end?</p>
<p><a href="">https://a.com?d</a></p>
<p><a href="">http://a.com?d</a></p>
<p><a href="">www.a.com?d</a></p>
<p><a href="https://a.com?d%5D()">https://a.com?d]()</a></p>
<p><a href="http://a.com?d%5D()">http://a.com?d]()</a></p>
<p><a href="https://www.a.com?d%5D()">www.a.com?d]()</a></p>
<p>In autolink literal hash or link end?</p>
<p><a href="">https://a.com#d</a></p>
<p><a href="">http://a.com#d</a></p>
<p><a href="">www.a.com#d</a></p>
<p><a href="https://a.com#d%5D()">https://a.com#d]()</a></p>
<p><a href="http://a.com#d%5D()">http://a.com#d]()</a></p>
<p><a href="https://www.a.com#d%5D()">www.a.com#d]()</a></p>
"###,
        "should match path or link end like GitHub does"
    );

    // An email literal starts after `/` and `\`, as on GitHub (#302).
    assert_eq!(
        to_html_with_options(
            r###"Last non-markdown ASCII whitespace (FF): noreply@example.com, http://example.com, https://example.com, www.example.com

Last non-whitespace ASCII control (US): noreply@example.com, http://example.com, https://example.com, www.example.com

First punctuation after controls: !noreply@example.com, !http://example.com, !https://example.com, !www.example.com

Last punctuation before digits: /noreply@example.com, /http://example.com, /https://example.com, /www.example.com

First digit: 0noreply@example.com, 0http://example.com, 0https://example.com, 0www.example.com

First punctuation after digits: :noreply@example.com, :http://example.com, :https://example.com, :www.example.com

Last punctuation before caps: @noreply@example.com, @http://example.com, @https://example.com, @www.example.com

First uppercase: Anoreply@example.com, Ahttp://example.com, Ahttps://example.com, Awww.example.com

Punctuation after uppercase: \noreply@example.com, \http://example.com, \https://example.com, \www.example.com

Last punctuation before lowercase (1): `noreply@example.com;

(2) `http://example.com;

(3) `https://example.com;

(4) `www.example.com; (broken up to prevent code from forming)

First lowercase: anoreply@example.com, ahttp://example.com, ahttps://example.com, awww.example.com

First punctuation after lowercase: {noreply@example.com, {http://example.com, {https://example.com, {www.example.com

Last punctuation: ~noreply@example.com, ~http://example.com, ~https://example.com, ~www.example.com

First non-ASCII unicode whitespace (0x80): noreply@example.com, http://example.com, https://example.com, www.example.com

Last non-ASCII unicode whitespace (0x3000): 　noreply@example.com, 　http://example.com, 　https://example.com, 　www.example.com

First non-ASCII punctuation: ¡noreply@example.com, ¡http://example.com, ¡https://example.com, ¡www.example.com

Last non-ASCII punctuation: ･noreply@example.com, ･http://example.com, ･https://example.com, ･www.example.com

Some non-ascii: 中noreply@example.com, 中http://example.com, 中https://example.com, 中www.example.com

Some more non-ascii: 🤷‍noreply@example.com, 🤷‍http://example.com, 🤷‍https://example.com, 🤷‍www.example.com
"###,
            &Options::gfm()
        ),
        r###"<p>Last non-markdown ASCII whitespace (FF): <a href="mailto:noreply@example.com">noreply@example.com</a>, <a href="http://example.com">http://example.com</a>, <a href="https://example.com">https://example.com</a>, www.example.com</p>
<p>Last non-whitespace ASCII control (US): <a href="mailto:noreply@example.com">noreply@example.com</a>, <a href="http://example.com">http://example.com</a>, <a href="https://example.com">https://example.com</a>, www.example.com</p>
<p>First punctuation after controls: !<a href="mailto:noreply@example.com">noreply@example.com</a>, !<a href="http://example.com">http://example.com</a>, !<a href="https://example.com">https://example.com</a>, !www.example.com</p>
<p>Last punctuation before digits: /<a href="mailto:noreply@example.com">noreply@example.com</a>, /<a href="http://example.com">http://example.com</a>, /<a href="https://example.com">https://example.com</a>, /www.example.com</p>
<p>First digit: <a href="mailto:0noreply@example.com">0noreply@example.com</a>, 0<a href="http://example.com">http://example.com</a>, 0<a href="https://example.com">https://example.com</a>, 0www.example.com</p>
<p>First punctuation after digits: :<a href="mailto:noreply@example.com">noreply@example.com</a>, :<a href="http://example.com">http://example.com</a>, :<a href="https://example.com">https://example.com</a>, :www.example.com</p>
<p>Last punctuation before caps: @<a href="mailto:noreply@example.com">noreply@example.com</a>, @<a href="http://example.com">http://example.com</a>, @<a href="https://example.com">https://example.com</a>, @www.example.com</p>
<p>First uppercase: <a href="mailto:Anoreply@example.com">Anoreply@example.com</a>, Ahttp://example.com, Ahttps://example.com, Awww.example.com</p>
<p>Punctuation after uppercase: \<a href="mailto:noreply@example.com">noreply@example.com</a>, \<a href="http://example.com">http://example.com</a>, \<a href="https://example.com">https://example.com</a>, \www.example.com</p>
<p>Last punctuation before lowercase (1): `<a href="mailto:noreply@example.com">noreply@example.com</a>;</p>
<p>(2) `<a href="http://example.com">http://example.com</a>;</p>
<p>(3) `<a href="https://example.com">https://example.com</a>;</p>
<p>(4) `www.example.com; (broken up to prevent code from forming)</p>
<p>First lowercase: <a href="mailto:anoreply@example.com">anoreply@example.com</a>, ahttp://example.com, ahttps://example.com, awww.example.com</p>
<p>First punctuation after lowercase: {<a href="mailto:noreply@example.com">noreply@example.com</a>, {<a href="http://example.com">http://example.com</a>, {<a href="https://example.com">https://example.com</a>, {www.example.com</p>
<p>Last punctuation: ~<a href="mailto:noreply@example.com">noreply@example.com</a>, ~<a href="http://example.com">http://example.com</a>, ~<a href="https://example.com">https://example.com</a>, ~<a href="https://www.example.com">www.example.com</a></p>
<p>First non-ASCII unicode whitespace (0x80): <a href="mailto:noreply@example.com">noreply@example.com</a>, <a href="http://example.com">http://example.com</a>, <a href="https://example.com">https://example.com</a>, www.example.com</p>
<p>Last non-ASCII unicode whitespace (0x3000): 　<a href="mailto:noreply@example.com">noreply@example.com</a>, 　<a href="http://example.com">http://example.com</a>, 　<a href="https://example.com">https://example.com</a>, 　www.example.com</p>
<p>First non-ASCII punctuation: ¡<a href="mailto:noreply@example.com">noreply@example.com</a>, ¡<a href="http://example.com">http://example.com</a>, ¡<a href="https://example.com">https://example.com</a>, ¡www.example.com</p>
<p>Last non-ASCII punctuation: ･<a href="mailto:noreply@example.com">noreply@example.com</a>, ･<a href="http://example.com">http://example.com</a>, ･<a href="https://example.com">https://example.com</a>, ･www.example.com</p>
<p>Some non-ascii: 中<a href="mailto:noreply@example.com">noreply@example.com</a>, 中<a href="http://example.com">http://example.com</a>, 中<a href="https://example.com">https://example.com</a>, 中www.example.com</p>
<p>Some more non-ascii: 🤷‍<a href="mailto:noreply@example.com">noreply@example.com</a>, 🤷‍<a href="http://example.com">http://example.com</a>, 🤷‍<a href="https://example.com">https://example.com</a>, 🤷‍www.example.com</p>
"###,
        "should match previous (complex) like GitHub does"
    );

    // An email literal starts after `/` and `\`, as on GitHub (#302).
    assert_eq!(
        to_html_with_options(
            r###"# HTTP

https://a.b can start after EOF

Can start after EOL:
https://a.b

Can start after tab:	https://a.b.

Can start after space: https://a.b.

Can start after left paren (https://a.b.

Can start after asterisk *https://a.b.

Can start after underscore *_https://a.b.

Can start after tilde ~https://a.b.

# www

www.a.b can start after EOF

Can start after EOL:
www.a.b

Can start after tab:	www.a.b.

Can start after space: www.a.b.

Can start after left paren (www.a.b.

Can start after asterisk *www.a.b.

Can start after underscore *_www.a.b.

Can start after tilde ~www.a.b.

# Email

## Correct character before

a@b.c can start after EOF

Can start after EOL:
a@b.c

Can start after tab:	a@b.c.

Can start after space: a@b.c.

Can start after left paren(a@b.c.

Can start after asterisk*a@b.c.

While theoretically it’s possible to start at an underscore, that underscore
is part of the email, so it’s in fact part of the link: _a@b.c.

Can start after tilde~a@b.c.

## Others characters before

While other characters before the email aren’t allowed by GFM, they work on
github.com: !a@b.c, "a@b.c, #a@b.c, $a@b.c, &a@b.c, 'a@b.c, )a@b.c, +a@b.c,
,a@b.c, -a@b.c, .a@b.c, /a@b.c, :a@b.c, ;a@b.c, <a@b.c, =a@b.c, >a@b.c, ?a@b.c,
@a@b.c, \a@b.c, ]a@b.c, ^a@b.c, `a@b.c, {a@b.c, }a@b.c.

## Commas

See `https://github.com/remarkjs/remark/discussions/678`.

,https://github.com

[ ,https://github.com

[asd] ,https://github.com
"###,
            &Options::gfm()
        ),
        r###"<h1>HTTP</h1>
<p><a href="https://a.b">https://a.b</a> can start after EOF</p>
<p>Can start after EOL:
<a href="https://a.b">https://a.b</a></p>
<p>Can start after tab:	<a href="https://a.b">https://a.b</a>.</p>
<p>Can start after space: <a href="https://a.b">https://a.b</a>.</p>
<p>Can start after left paren (<a href="https://a.b">https://a.b</a>.</p>
<p>Can start after asterisk *<a href="https://a.b">https://a.b</a>.</p>
<p>Can start after underscore *_<a href="https://a.b">https://a.b</a>.</p>
<p>Can start after tilde ~<a href="https://a.b">https://a.b</a>.</p>
<h1>www</h1>
<p><a href="https://www.a.b">www.a.b</a> can start after EOF</p>
<p>Can start after EOL:
<a href="https://www.a.b">www.a.b</a></p>
<p>Can start after tab:	<a href="https://www.a.b">www.a.b</a>.</p>
<p>Can start after space: <a href="https://www.a.b">www.a.b</a>.</p>
<p>Can start after left paren (<a href="https://www.a.b">www.a.b</a>.</p>
<p>Can start after asterisk *<a href="https://www.a.b">www.a.b</a>.</p>
<p>Can start after underscore *_<a href="https://www.a.b">www.a.b</a>.</p>
<p>Can start after tilde ~<a href="https://www.a.b">www.a.b</a>.</p>
<h1>Email</h1>
<h2>Correct character before</h2>
<p><a href="mailto:a@b.c">a@b.c</a> can start after EOF</p>
<p>Can start after EOL:
<a href="mailto:a@b.c">a@b.c</a></p>
<p>Can start after tab:	<a href="mailto:a@b.c">a@b.c</a>.</p>
<p>Can start after space: <a href="mailto:a@b.c">a@b.c</a>.</p>
<p>Can start after left paren(<a href="mailto:a@b.c">a@b.c</a>.</p>
<p>Can start after asterisk*<a href="mailto:a@b.c">a@b.c</a>.</p>
<p>While theoretically it’s possible to start at an underscore, that underscore
is part of the email, so it’s in fact part of the link: <a href="mailto:_a@b.c">_a@b.c</a>.</p>
<p>Can start after tilde~<a href="mailto:a@b.c">a@b.c</a>.</p>
<h2>Others characters before</h2>
<p>While other characters before the email aren’t allowed by GFM, they work on
github.com: !<a href="mailto:a@b.c">a@b.c</a>, &quot;<a href="mailto:a@b.c">a@b.c</a>, #<a href="mailto:a@b.c">a@b.c</a>, $<a href="mailto:a@b.c">a@b.c</a>, &amp;<a href="mailto:a@b.c">a@b.c</a>, '<a href="mailto:a@b.c">a@b.c</a>, )<a href="mailto:a@b.c">a@b.c</a>, <a href="mailto:+a@b.c">+a@b.c</a>,
,<a href="mailto:a@b.c">a@b.c</a>, <a href="mailto:-a@b.c">-a@b.c</a>, <a href="mailto:.a@b.c">.a@b.c</a>, /<a href="mailto:a@b.c">a@b.c</a>, :<a href="mailto:a@b.c">a@b.c</a>, ;<a href="mailto:a@b.c">a@b.c</a>, &lt;<a href="mailto:a@b.c">a@b.c</a>, =<a href="mailto:a@b.c">a@b.c</a>, &gt;<a href="mailto:a@b.c">a@b.c</a>, ?<a href="mailto:a@b.c">a@b.c</a>,
@<a href="mailto:a@b.c">a@b.c</a>, \<a href="mailto:a@b.c">a@b.c</a>, ]<a href="mailto:a@b.c">a@b.c</a>, ^<a href="mailto:a@b.c">a@b.c</a>, `<a href="mailto:a@b.c">a@b.c</a>, {<a href="mailto:a@b.c">a@b.c</a>, }<a href="mailto:a@b.c">a@b.c</a>.</p>
<h2>Commas</h2>
<p>See <code>https://github.com/remarkjs/remark/discussions/678</code>.</p>
<p>,<a href="https://github.com">https://github.com</a></p>
<p>[ ,https://github.com</p>
<p>[asd] ,<a href="https://github.com">https://github.com</a></p>
"###,
        "should match previous like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a%5C">www.a\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# wwwtf 2?

www.a (space)

www.a!

www.a"

www.a#

www.a$

www.a%

www.a&

www.a'

www.a(

www.a)

www.a*

www.a+

www.a,

www.a-

www.a

www.a.

www.a/

www.a:

www.a;

www.a<

www.a=

www.a>

www.a?

www.a@

www.a[

www.a\

www.a]

www.a^

www.a_

www.a`

www.a{

www.a|

www.a}

www.a~
"###,
            &Options::gfm()
        ),
        r###"<h1>wwwtf 2?</h1>
<p><a href="https://www.a">www.a</a> (space)</p>
<p><a href="https://www.a">www.a</a>!</p>
<p><a href="https://www.a">www.a</a>&quot;</p>
<p><a href="https://www.a#">www.a#</a></p>
<p><a href="https://www.a$">www.a$</a></p>
<p><a href="https://www.a%25">www.a%</a></p>
<p><a href="https://www.a&amp;">www.a&amp;</a></p>
<p><a href="https://www.a">www.a</a>'</p>
<p><a href="https://www.a(">www.a(</a></p>
<p><a href="https://www.a">www.a</a>)</p>
<p><a href="https://www.a">www.a</a>*</p>
<p><a href="https://www.a+">www.a+</a></p>
<p><a href="https://www.a">www.a</a>,</p>
<p>www.a-</p>
<p><a href="https://www.a">www.a</a></p>
<p><a href="https://www.a">www.a</a>.</p>
<p><a href="https://www.a/">www.a/</a></p>
<p><a href="https://www.a">www.a</a>:</p>
<p><a href="https://www.a">www.a</a>;</p>
<p><a href="https://www.a">www.a</a>&lt;</p>
<p><a href="https://www.a=">www.a=</a></p>
<p><a href="https://www.a%3E">www.a&gt;</a></p>
<p><a href="https://www.a">www.a</a>?</p>
<p><a href="https://www.a@">www.a@</a></p>
<p><a href="https://www.a%5B">www.a[</a></p>
<p><a href="https://www.a">www.a</a>\</p>
<p><a href="https://www.a%5D">www.a]</a></p>
<p><a href="https://www.a%5E">www.a^</a></p>
<p><a href="https://www.a">www.a</a>_</p>
<p><a href="https://www.a%60">www.a`</a></p>
<p><a href="https://www.a%7B">www.a{</a></p>
<p><a href="https://www.a%7C">www.a|</a></p>
<p><a href="https://www.a%7D">www.a}</a></p>
<p><a href="https://www.a">www.a</a>~</p>
"###,
        "should match www (domain continue) like GitHub does (except for a domain that ends in `-`)"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a.%5C">www.a.\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# wwwtf 5?

www.a. (space)

www.a.!

www.a."

www.a.#

www.a.$

www.a.%

www.a.&

www.a.'

www.a.(

www.a.)

www.a.*

www.a.+

www.a.,

www.a.-

www.a.

www.a..

www.a./

www.a.:

www.a.;

www.a.<

www.a.=

www.a.>

www.a.?

www.a.@

www.a.[

www.a.\

www.a.]

www.a.^

www.a._

www.a.`

www.a.{

www.a.|

www.a.}

www.a.~
"###,
            &Options::gfm()
        ),
        r###"<h1>wwwtf 5?</h1>
<p><a href="https://www.a">www.a</a>. (space)</p>
<p><a href="https://www.a">www.a</a>.!</p>
<p><a href="https://www.a">www.a</a>.&quot;</p>
<p>www.a.#</p>
<p>www.a.$</p>
<p>www.a.%</p>
<p>www.a.&amp;</p>
<p><a href="https://www.a">www.a</a>.'</p>
<p>www.a.(</p>
<p><a href="https://www.a">www.a</a>.)</p>
<p><a href="https://www.a">www.a</a>.*</p>
<p>www.a.+</p>
<p><a href="https://www.a">www.a</a>.,</p>
<p>www.a.-</p>
<p><a href="https://www.a">www.a</a>.</p>
<p><a href="https://www.a">www.a</a>..</p>
<p>www.a./</p>
<p><a href="https://www.a">www.a</a>.:</p>
<p><a href="https://www.a">www.a</a>.;</p>
<p><a href="https://www.a">www.a</a>.&lt;</p>
<p>www.a.=</p>
<p>www.a.&gt;</p>
<p><a href="https://www.a">www.a</a>.?</p>
<p>www.a.@</p>
<p>www.a.[</p>
<p><a href="https://www.a">www.a</a>.\</p>
<p>www.a.]</p>
<p>www.a.^</p>
<p><a href="https://www.a">www.a</a>._</p>
<p>www.a.`</p>
<p>www.a.{</p>
<p>www.a.|</p>
<p>www.a.}</p>
<p><a href="https://www.a">www.a</a>.~</p>
"###,
        "should match www (domain dot) like GitHub does (except for a domain that ends in an empty label, as `a.` of `www.a.]` does, where the `.` is not trailing, as the `]` after it is in the literal (#300))"
    );

    // Deliberate divergence from GitHub: `www.` needs a domain after it, so none of these link.
    // GitHub links `www` before trailing punctuation, such as `www. (space)` and `www.)`, and
    // `www.` with what follows as a path, such as `www.#`, `www./` and `www.\`.
    assert_eq!(
        to_html_with_options(
            r###"# wwwtf?

www. (space)

www.!

www."

www.#

www.$

www.%

www.&

www.'

www.(

www.)

www.*

www.+

www.,

www.-

www.

www..

www./

www.:

www.;

www.<

www.=

www.>

www.?

www.@

www.[

www.\

www.]

www.^

www._

www.`

www.{

www.|

www.}

www.~
"###,
            &Options::gfm()
        ),
        r###"<h1>wwwtf?</h1>
<p>www. (space)</p>
<p>www.!</p>
<p>www.&quot;</p>
<p>www.#</p>
<p>www.$</p>
<p>www.%</p>
<p>www.&amp;</p>
<p>www.'</p>
<p>www.(</p>
<p>www.)</p>
<p>www.*</p>
<p>www.+</p>
<p>www.,</p>
<p>www.-</p>
<p>www.</p>
<p>www..</p>
<p>www./</p>
<p>www.:</p>
<p>www.;</p>
<p>www.&lt;</p>
<p>www.=</p>
<p>www.&gt;</p>
<p>www.?</p>
<p>www.@</p>
<p>www.[</p>
<p>www.\</p>
<p>www.]</p>
<p>www.^</p>
<p>www._</p>
<p>www.`</p>
<p>www.{</p>
<p>www.|</p>
<p>www.}</p>
<p>www.~</p>
"###,
        "should not match www with an empty domain, unlike GitHub, which links `www` or `www.` and a path"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a/b%5C">www.a/b\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# wwwtf? (4)

www.a/b (space)

www.a/b!

www.a/b"

www.a/b#

www.a/b$

www.a/b%

www.a/b&

www.a/b'

www.a/b(

www.a/b)

www.a/b*

www.a/b+

www.a/b,

www.a/b-

www.a/b

www.a/b.

www.a/b/

www.a/b:

www.a/b;

www.a/b<

www.a/b=

www.a/b>

www.a/b?

www.a/b@

www.a/b[

www.a/b\

www.a/b]

www.a/b^

www.a/b_

www.a/b`

www.a/b{

www.a/b|

www.a/b}

www.a/b~
"###,
            &Options::gfm()
        ),
        r###"<h1>wwwtf? (4)</h1>
<p><a href="https://www.a/b">www.a/b</a> (space)</p>
<p><a href="https://www.a/b">www.a/b</a>!</p>
<p><a href="https://www.a/b">www.a/b</a>&quot;</p>
<p><a href="https://www.a/b#">www.a/b#</a></p>
<p><a href="https://www.a/b$">www.a/b$</a></p>
<p><a href="https://www.a/b%25">www.a/b%</a></p>
<p><a href="https://www.a/b&amp;">www.a/b&amp;</a></p>
<p><a href="https://www.a/b">www.a/b</a>'</p>
<p><a href="https://www.a/b(">www.a/b(</a></p>
<p><a href="https://www.a/b">www.a/b</a>)</p>
<p><a href="https://www.a/b">www.a/b</a>*</p>
<p><a href="https://www.a/b+">www.a/b+</a></p>
<p><a href="https://www.a/b">www.a/b</a>,</p>
<p><a href="https://www.a/b-">www.a/b-</a></p>
<p><a href="https://www.a/b">www.a/b</a></p>
<p><a href="https://www.a/b">www.a/b</a>.</p>
<p><a href="https://www.a/b/">www.a/b/</a></p>
<p><a href="https://www.a/b">www.a/b</a>:</p>
<p><a href="https://www.a/b">www.a/b</a>;</p>
<p><a href="https://www.a/b">www.a/b</a>&lt;</p>
<p><a href="https://www.a/b=">www.a/b=</a></p>
<p><a href="https://www.a/b%3E">www.a/b&gt;</a></p>
<p><a href="https://www.a/b">www.a/b</a>?</p>
<p><a href="https://www.a/b@">www.a/b@</a></p>
<p><a href="https://www.a/b%5B">www.a/b[</a></p>
<p><a href="https://www.a/b">www.a/b</a>\</p>
<p><a href="https://www.a/b%5D">www.a/b]</a></p>
<p><a href="https://www.a/b%5E">www.a/b^</a></p>
<p><a href="https://www.a/b">www.a/b</a>_</p>
<p><a href="https://www.a/b%60">www.a/b`</a></p>
<p><a href="https://www.a/b%7B">www.a/b{</a></p>
<p><a href="https://www.a/b%7C">www.a/b|</a></p>
<p><a href="https://www.a/b%7D">www.a/b}</a></p>
<p><a href="https://www.a/b">www.a/b</a>~</p>
"###,
        "should match www (path continue) like GitHub does"
    );

    // Deliberate divergence from GitHub: a backslash is never part of a host or URI, so it ends a literal autolink.
    // GitHub expects `<p><a href="https://www.a/%5C">www.a/\</a></p>`.
    assert_eq!(
        to_html_with_options(
            r###"# wwwtf? (3)

www.a/ (space)

www.a/!

www.a/"

www.a/#

www.a/$

www.a/%

www.a/&

www.a/'

www.a/(

www.a/)

www.a/*

www.a/+

www.a/,

www.a/-

www.a/

www.a/.

www.a//

www.a/:

www.a/;

www.a/<

www.a/=

www.a/>

www.a/?

www.a/@

www.a/[

www.a/\

www.a/]

www.a/^

www.a/_

www.a/`

www.a/{

www.a/|

www.a/}

www.a/~
"###,
            &Options::gfm()
        ),
        r###"<h1>wwwtf? (3)</h1>
<p><a href="https://www.a/">www.a/</a> (space)</p>
<p><a href="https://www.a/">www.a/</a>!</p>
<p><a href="https://www.a/">www.a/</a>&quot;</p>
<p><a href="https://www.a/#">www.a/#</a></p>
<p><a href="https://www.a/$">www.a/$</a></p>
<p><a href="https://www.a/%25">www.a/%</a></p>
<p><a href="https://www.a/&amp;">www.a/&amp;</a></p>
<p><a href="https://www.a/">www.a/</a>'</p>
<p><a href="https://www.a/(">www.a/(</a></p>
<p><a href="https://www.a/">www.a/</a>)</p>
<p><a href="https://www.a/">www.a/</a>*</p>
<p><a href="https://www.a/+">www.a/+</a></p>
<p><a href="https://www.a/">www.a/</a>,</p>
<p><a href="https://www.a/-">www.a/-</a></p>
<p><a href="https://www.a/">www.a/</a></p>
<p><a href="https://www.a/">www.a/</a>.</p>
<p><a href="https://www.a//">www.a//</a></p>
<p><a href="https://www.a/">www.a/</a>:</p>
<p><a href="https://www.a/">www.a/</a>;</p>
<p><a href="https://www.a/">www.a/</a>&lt;</p>
<p><a href="https://www.a/=">www.a/=</a></p>
<p><a href="https://www.a/%3E">www.a/&gt;</a></p>
<p><a href="https://www.a/">www.a/</a>?</p>
<p><a href="https://www.a/@">www.a/@</a></p>
<p><a href="https://www.a/%5B">www.a/[</a></p>
<p><a href="https://www.a/">www.a/</a>\</p>
<p><a href="https://www.a/%5D">www.a/]</a></p>
<p><a href="https://www.a/%5E">www.a/^</a></p>
<p><a href="https://www.a/">www.a/</a>_</p>
<p><a href="https://www.a/%60">www.a/`</a></p>
<p><a href="https://www.a/%7B">www.a/{</a></p>
<p><a href="https://www.a/%7C">www.a/|</a></p>
<p><a href="https://www.a/%7D">www.a/}</a></p>
<p><a href="https://www.a/">www.a/</a>~</p>
"###,
        "should match www (path start) like GitHub does"
    );

    assert_eq!(
        parse_fixture(
            "a https://alpha.com b bravo@charlie.com c www.delta.com d xmpp:echo@foxtrot.com e mailto:golf@hotel.com f.",
            &ParseOptions::gfm()
        )?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![
                    Node::Text(Text {
                        value: "a ".into(),
                        position: Some(Position::new(1, 1, 0, 1, 3, 2))
                    }),
                    Node::Link(Link {
                        url: "https://alpha.com".into(),
                        title: None,
                        children: vec![Node::Text(Text {
                            value: "https://alpha.com".into(),
                            position: Some(Position::new(1, 3, 2, 1, 20, 19))
                        }),],
                        position: Some(Position::new(1, 3, 2, 1, 20, 19))
                    }),
                    Node::Text(Text {
                        value: " b ".into(),
                        position: Some(Position::new(1, 20, 19, 1, 23, 22))
                    }),
                    Node::Link(Link {
                        url: "mailto:bravo@charlie.com".into(),
                        title: None,
                        children: vec![Node::Text(Text {
                            value: "bravo@charlie.com".into(),
                            position: Some(Position::new(1, 23, 22, 1, 40, 39))
                        }),],
                        position: Some(Position::new(1, 23, 22, 1, 40, 39))
                    }),
                    Node::Text(Text {
                        value: " c ".into(),
                        position: Some(Position::new(1, 40, 39, 1, 43, 42))
                    }),
                    Node::Link(Link {
                        url: "https://www.delta.com".into(),
                        title: None,
                        children: vec![Node::Text(Text {
                            value: "www.delta.com".into(),
                            position: Some(Position::new(1, 43, 42, 1, 56, 55))
                        }),],
                        position: Some(Position::new(1, 43, 42, 1, 56, 55))
                    }),
                    Node::Text(Text {
                        value: " d ".into(),
                        position: Some(Position::new(1, 56, 55, 1, 59, 58))
                    }),
                    Node::Link(Link {
                        url: "xmpp:echo@foxtrot.com".into(),
                        title: None,
                        children: vec![Node::Text(Text {
                            value: "xmpp:echo@foxtrot.com".into(),
                            position: Some(Position::new(1, 59, 58, 1, 80, 79))
                        }),],
                        position: Some(Position::new(1, 59, 58, 1, 80, 79))
                    }),
                    Node::Text(Text {
                        value: " e ".into(),
                        position: Some(Position::new(1, 80, 79, 1, 83, 82))
                    }),
                    Node::Link(Link {
                        url: "mailto:golf@hotel.com".into(),
                        title: None,
                        children: vec![Node::Text(Text {
                            value: "mailto:golf@hotel.com".into(),
                            position: Some(Position::new(1, 83, 82, 1, 104, 103))
                        }),],
                        position: Some(Position::new(1, 83, 82, 1, 104, 103))
                    }),
                    Node::Text(Text {
                        value: " f.".into(),
                        position: Some(Position::new(1, 104, 103, 1, 107, 106))
                    })
                ],
                position: Some(Position::new(1, 1, 0, 1, 107, 106))
            })],
            position: Some(Position::new(1, 1, 0, 1, 107, 106))
        }),
        "should support GFM autolink literals as `Link`s in mdast"
    );

    Ok(())
}

#[test]
fn email_runs_preserve_boundaries_after_long_unicode_prefixes() {
    let prefix = "世界 ordinary ".repeat(256);
    for (source, expected) in [
        (
            "first@example.com, then second@example.org.",
            "<a href=\"mailto:first@example.com\">first@example.com</a>, then <a href=\"mailto:second@example.org\">second@example.org</a>.",
        ),
        (
            "bad@localhost 世界@example.com ，valid@example.com",
            "bad@localhost 世界@example.com ，<a href=\"mailto:valid@example.com\">valid@example.com</a>",
        ),
    ] {
        assert_eq!(
            to_html_with_options(&format!("{prefix}{source}"), &Options::gfm()),
            format!("<p>{prefix}{expected}</p>")
        );
    }
}

#[test]
fn compact_literal_links_preserve_destinations_and_boundaries() {
    use base_markdown::{
        render_events,
        stream::{EventKind, Tag, TagKind},
        Document, EventParser, Options,
    };
    let options = Options::gfm();
    let mut configured = Options::gfm();
    configured.parse.frontmatter = true;
    for address in [
        "https://example.com",
        "HTTP://localhost",
        "https://a-b.c",
        "http://x",
        "www.example.com",
        "WWW.example.com",
        "www.",
        "www..com",
        "www.a-",
        "user@example.com",
        "USER@EXAMPLE.COM",
        "a@b.c",
        "a@b.2",
        "a@localhost",
        "a@-b.com",
        "a@b-.com",
        "a@b..com",
        "@example.com",
        "a.b@example.com",
        "a+b@example.com",
        "a_b@example.com",
        "mailto:a@example.com",
        "https://example.com/path?q=1&x=2",
        "https://a_b.com",
        "https://例子.com",
        "https:example.com",
        "ftp://example.com",
        "http://",
        "http://-",
        "http://...",
    ] {
        for (before, after) in [
            ("", ""),
            ("Visit ", " now"),
            ("Visit ", "."),
            ("Visit ", "...\nnext"),
            ("(", ")"),
            ("*", "*"),
            ("[", "](destination)"),
            ("![", "](image)"),
            ("a", ""),
            ("\\", ""),
            ("&#9;", ""),
        ] {
            let source = format!("{before}{address}{after}");
            let direct = base_markdown::to_html_with_options(&source, &options);
            assert_eq!(
                direct,
                base_markdown::to_html_with_options(&source, &configured),
                "{source:?}"
            );
            let links = |parse: &base_markdown::ParseOptions| {
                EventParser::new(&source, parse)
                    .map(Result::unwrap)
                    .filter(|event| {
                        matches!(
                            event.kind,
                            EventKind::Start(Tag::Link { .. }) | EventKind::End(TagKind::Link)
                        )
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                links(&options.parse),
                links(&configured.parse),
                "{source:?}"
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
            render_events(&source, document.events(), &options.compile, &mut arena).unwrap();
            assert_eq!(arena, direct);
        }
    }
}

#[test]
fn backslashes_end_literal_autolinks() {
    use base_markdown::{markdown::to_markdown, Document};
    use support::fixture::canonical;
    // A backslash is never part of a host or URI, and browsers read it as `/`, so it ends a literal autolink. The rest is parsed normally, as escapes, hard breaks or text.
    for (input, html, markdown) in [
        (
            "www.com\\_\n",
            "<p><a href=\"https://www.com\">www.com</a>_</p>\n",
            "[www.com](https://www.com)\\_\n",
        ),
        (
            "www.a\\_b.com\n",
            "<p><a href=\"https://www.a\">www.a</a>_b.com</p>\n",
            "[www.a](https://www.a)\\_b.com\n",
        ),
        (
            "https://a.b/c\\\nb\n",
            "<p><a href=\"https://a.b/c\">https://a.b/c</a><br />\nb</p>\n",
            "<https://a.b/c>\\\nb\n",
        ),
        (
            "www.x.org\\\nb\n",
            "<p><a href=\"https://www.x.org\">www.x.org</a><br />\nb</p>\n",
            "[www.x.org](https://www.x.org)\\\nb\n",
        ),
        (
            "http://a.b/x\\y\n",
            "<p><a href=\"http://a.b/x\">http://a.b/x</a>\\y</p>\n",
            "<http://a.b/x>\\y\n",
        ),
        (
            "a@b.c\\d\n",
            "<p><a href=\"mailto:a@b.c\">a@b.c</a>\\d</p>\n",
            "<a@b.c>\\d\n",
        ),
        // An email literal starts after the backslash, as after `/`, as on GitHub (#302).
        (
            "http://x\\a@b.c\n",
            "<p><a href=\"http://x\">http://x</a>\\<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
            "<http://x>\\\\<a@b.c>\n",
        ),
        (
            "x\\a@b.c\n",
            "<p>x\\<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
            "x\\\\<a@b.c>\n",
        ),
        (
            "(see https://a.b/c\\)\n",
            "<p>(see <a href=\"https://a.b/c\">https://a.b/c</a>)</p>\n",
            "(see <https://a.b/c>)\n",
        ),
        // Trailing punctuation before the backslash is outside the link, as at the end of the text.
        (
            "https://a.b/c.\\\n",
            "<p><a href=\"https://a.b/c\">https://a.b/c</a>.\\</p>\n",
            "<https://a.b/c>.\\\\\n",
        ),
        // As at the end of the text, a bare `www.` before a backslash is not a link.
        ("www.\\\nb\n", "<p>www.<br />\nb</p>\n", "www.\\\nb\n"),
        ("http://\\x\n", "<p>http://\\x</p>\n", "http://\\x\n"),
    ] {
        let options = Options::gfm();
        assert_eq!(to_html_with_options(input, &options), html, "{input:?}");
        let tree = Document::parse(input, &options.parse).unwrap();
        let first = to_markdown(&tree).unwrap();
        assert_eq!(first, markdown, "{input:?}");
        let reparsed = Document::parse(first.as_str(), &options.parse).unwrap();
        assert_eq!(canonical(&reparsed), canonical(&tree), "{input:?}");
        assert_eq!(to_markdown(&reparsed).unwrap(), first, "{input:?}");
    }
    // In a table cell, `\|` is a `|` in the link, as cmark-gfm takes the backslash out of the cell
    // before it reads it (#477).
    assert_eq!(
        to_html_with_options("| a |\n| - |\n| www.a\\|b |\n", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td><a href=\"https://www.a%7Cb\">www.a|b</a></td>\n</tr>\n</tbody>\n</table>\n"
    );
    // An escaped `@` is no email's, though GitHub links `a@b.c` here, so that an address can be
    // written as text. Text is literal, so the serializer escapes the `@` again.
    let options = Options::gfm();
    assert_eq!(
        to_html_with_options("a\\@b.c\n", &options),
        "<p>a@b.c</p>\n"
    );
    let tree = Document::parse("a\\@b.c\n", &options.parse).unwrap();
    let first = to_markdown(&tree).unwrap();
    assert_eq!(first, "a\\@b.c\n");
    let reparsed = Document::parse(first.as_str(), &options.parse).unwrap();
    assert_eq!(canonical(&reparsed), canonical(&tree));
    assert_eq!(to_markdown(&reparsed).unwrap(), first);
}

#[test]
fn www_needs_a_domain_after_it() {
    // A deliberate divergence from GitHub, which links `www` before trailing punctuation and
    // `www.` before a path: `www.` with nothing that is a domain after it is text.
    let options = Options::gfm();
    for (input, html) in [
        ("www. a\n", "<p>www. a</p>\n"),
        ("x www.\nb\n", "<p>x www.\nb</p>\n"),
        ("www.  \nb\n", "<p>www.<br />\nb</p>\n"),
        ("www.)\n", "<p>www.)</p>\n"),
        ("www.-\n", "<p>www.-</p>\n"),
        ("www.-a.b\n", "<p>www.-a.b</p>\n"),
        ("www..a\n", "<p>www..a</p>\n"),
        ("www.#a\n", "<p>www.#a</p>\n"),
        ("www./a\n", "<p>www./a</p>\n"),
        ("**www.**\n", "<p><strong>www.</strong></p>\n"),
        ("~~www.~~\n", "<p><del>www.</del></p>\n"),
        ("www.*a*\n", "<p>www.<em>a</em></p>\n"),
        ("www.`x`\n", "<p>www.<code>x</code></p>\n"),
        ("a www.<b>\n", "<p>a www.&lt;b&gt;</p>\n"),
        (
            "(www.*![a](http://a.b)*\n",
            "<p>(www.<em><img src=\"http://a.b\" alt=\"a\" /></em></p>\n",
        ),
        // A domain after `www.` still links.
        ("www.a\n", "<p><a href=\"https://www.a\">www.a</a></p>\n"),
        ("WWW.a\n", "<p><a href=\"https://WWW.a\">WWW.a</a></p>\n"),
        (
            "www.a-b.c\n",
            "<p><a href=\"https://www.a-b.c\">www.a-b.c</a></p>\n",
        ),
    ] {
        assert_eq!(to_html_with_options(input, &options), html, "{:?}", input);
        let document = base_markdown::Document::parse(input, &options.parse).unwrap();
        let links = document
            .events()
            .filter(|event| {
                matches!(
                    event.as_ref().unwrap().kind,
                    base_markdown::stream::EventKind::Start(
                        base_markdown::stream::Tag::Link { .. }
                    )
                )
            })
            .count();
        assert_eq!(links, usize::from(html.contains("<a ")), "{:?}", input);
    }
}

#[test]
fn www_does_not_start_after_a_bracket() {
    // As in cmark-gfm and the GFM spec, a `www.` literal starts only after whitespace, `*`, `_`,
    // `~` or `(`: not after `]`, nor after an escaped `[`, which micromark allows (#298). The HTML
    // is cmark-gfm's, with `https://` for its `http://`.
    let options = Options::gfm();
    for (input, html) in [
        ("]www.a.com\n", "<p>]www.a.com</p>\n"),
        ("a]www.a.com\n", "<p>a]www.a.com</p>\n"),
        ("[]www.a.com\n", "<p>[]www.a.com</p>\n"),
        ("*]www.x\n", "<p>*]www.x</p>\n"),
        ("\\]www.a.com\n", "<p>]www.a.com</p>\n"),
        ("\\[www.a.com\n", "<p>[www.a.com</p>\n"),
        ("![]www.a.com\n", "<p>![]www.a.com</p>\n"),
        (
            "[a](b)]www.a.com\n",
            "<p><a href=\"b\">a</a>]www.a.com</p>\n",
        ),
        (
            "[r]www.a.com\n\n[r]: /r\n",
            "<p><a href=\"/r\">r</a>www.a.com</p>\n",
        ),
        // A scheme literal takes only the letters before it, so it still starts there.
        (
            "]http://a.com\n",
            "<p>]<a href=\"http://a.com\">http://a.com</a></p>\n",
        ),
        // After whitespace or `(`, `*`, `_` or `~`, it does.
        (
            "] www.a.com\n",
            "<p>] <a href=\"https://www.a.com\">www.a.com</a></p>\n",
        ),
        (
            "](www.a.com\n",
            "<p>](<a href=\"https://www.a.com\">www.a.com</a></p>\n",
        ),
    ] {
        assert_eq!(to_html_with_options(input, &options), html, "{:?}", input);
    }
    // A literal that an edit puts after `]` is not written bare, which would read back as text.
    let document =
        base_markdown::Document::parse("[r]x www.a.com\n\n[r]: /r\n", &options.parse).unwrap();
    // The commit normalizes the edited tree.
    let document = document.edit(base_markdown::MarkdownOptions::default(), |mut document| {
        let text = document
            .descendants(document.root_id())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind(),
                    base_markdown::stream::EventKind::Text(text)
                        if text.resolve(document.source()).ok() == Some("x ")
                )
            })
            .unwrap();
        document.detach(text).unwrap();
        document.commit()
    });
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, "[r][][www.a.com](https://www.a.com)\n\n[r]: /r\n");
    assert_eq!(
        to_html_with_options(&markdown, &options),
        "<p><a href=\"/r\">r</a><a href=\"https://www.a.com\">www.a.com</a></p>\n"
    );
}

#[test]
fn literals_run_on_through_brackets() {
    // As in cmark-gfm, a `]` is neither trailing punctuation nor an end of a literal, so a literal
    // takes a reference or link after it, and a `]` at its end (#300). No `[` before the literal
    // is pending, or it would not start. The HTML is cmark-gfm's, with `https://` for its
    // `http://`; comrak 0.57.0 gives `www.c&amp;<a href="/r">r</a>` for the first.
    let options = Options::gfm();
    for (input, html) in [
        (
            "www.c&amp;[r][]\n\n[r]: /r\n",
            "<p><a href=\"https://www.c&amp;amp;%5Br%5D%5B%5D\">www.c&amp;amp;[r][]</a></p>\n",
        ),
        (
            "www.c[r]\n\n[r]: /r\n",
            "<p><a href=\"https://www.c%5Br%5D\">www.c[r]</a></p>\n",
        ),
        (
            "www.c][r]\n\n[r]: /r\n",
            "<p><a href=\"https://www.c%5D%5Br%5D\">www.c][r]</a></p>\n",
        ),
        (
            "www.c[a](/u)\n",
            "<p><a href=\"https://www.c%5Ba%5D(/u)\">www.c[a](/u)</a></p>\n",
        ),
        (
            "http://a.com](x)\n",
            "<p><a href=\"http://a.com%5D(x)\">http://a.com](x)</a></p>\n",
        ),
        (
            "www.a.com]].\n",
            "<p><a href=\"https://www.a.com%5D%5D\">www.a.com]]</a>.</p>\n",
        ),
        (
            "(www.a.com])\n",
            "<p>(<a href=\"https://www.a.com%5D\">www.a.com]</a>)</p>\n",
        ),
        // A space ends it before the reference.
        (
            "www.c [r][]\n\n[r]: /r\n",
            "<p><a href=\"https://www.c\">www.c</a> <a href=\"/r\">r</a></p>\n",
        ),
        // A deliberate divergence from cmark-gfm, which links `www.a.]`: the `.` before the `]`
        // is not trailing, so the domain is `a.`, which ends in an empty label and is no host name.
        ("www.a.]\n", "<p>www.a.]</p>\n"),
        ("see http://a.b.c.]\n", "<p>see http://a.b.c.]</p>\n"),
    ] {
        assert_eq!(to_html_with_options(input, &options), html, "{:?}", input);
    }
    // A literal that an edit puts before a reference is written so that it does not take it.
    let document =
        base_markdown::Document::parse("www.a.com x[r]\n\n[r]: /r\n", &options.parse).unwrap();
    // The commit normalizes the edited tree.
    let document = document.edit(base_markdown::MarkdownOptions::default(), |mut document| {
        let text = document
            .descendants(document.root_id())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind(),
                    base_markdown::stream::EventKind::Text(text)
                        if text.resolve(document.source()).ok() == Some(" x")
                )
            })
            .unwrap();
        document.detach(text).unwrap();
        document.commit()
    });
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, "[www.a.com](https://www.a.com)[r]\n\n[r]: /r\n");
    assert_eq!(
        to_html_with_options(&markdown, &options),
        "<p><a href=\"https://www.a.com\">www.a.com</a><a href=\"/r\">r</a></p>\n"
    );
}

#[test]
fn emails_start_after_a_slash_or_backslash() {
    // As on GitHub and in cmark-gfm, an email literal starts after `/` and `\`, as after any byte
    // that its local part cannot hold (#302). The HTML is cmark-gfm's.
    let options = Options::gfm();
    for (input, html) in [
        ("\\a@b.c\n", "<p>\\<a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        ("x/a@b.c\n", "<p>x/<a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        ("//a@b.c\n", "<p>//<a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        (
            "a/b/c@d.e\n",
            "<p>a/b/<a href=\"mailto:c@d.e\">c@d.e</a></p>\n",
        ),
        (
            "/.a@b.c\n",
            "<p>/<a href=\"mailto:.a@b.c\">.a@b.c</a></p>\n",
        ),
        (
            "mailto:/a@b.c\n",
            "<p>mailto:/<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        // An escaped backslash ends the run before it, as any escape does.
        (
            "\\\\a@b.c\n",
            "<p>\\<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        (
            "\\\\\\a@b.c\n",
            "<p>\\\\<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        // A path that a URL literal takes in stays in it.
        (
            "http://x/a@b.c\n",
            "<p><a href=\"http://x/a@b.c\">http://x/a@b.c</a></p>\n",
        ),
    ] {
        assert_eq!(to_html_with_options(input, &options), html, "{:?}", input);
        let document = base_markdown::Document::parse(input, &options.parse).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &options),
            html,
            "{:?} reads back from {:?}",
            input,
            markdown
        );
    }
}

#[test]
fn emails_whose_domain_runs_into_another_at() {
    // A domain that runs into another `@` is no domain: the address is the one at that `@`,
    // whose local part is what comes between, as in cmark-gfm and comrak (#301). It is judged on
    // its own, as comrak judges it, where cmark-gfm counts the dots of the domain before it and
    // keeps its address scheme. The HTML is comrak's, and cmark-gfm's but where noted.
    let options = Options::gfm();
    let link = |before: &str, address: &str, after: &str| {
        format!("<p>{before}<a href=\"mailto:{address}\">{address}</a>{after}</p>\n")
    };
    for (input, html) in [
        ("a@b.ca@b.ca.b", link("a@", "b.ca@b.ca.b", "")),
        ("a@b.c@d.e", link("a@", "b.c@d.e", "")),
        ("a@b@c.d", link("a@", "b@c.d", "")),
        ("a@b.c@d@e.f", link("a@b.c@", "d@e.f", "")),
        ("a@b-c@d.e", link("a@", "b-c@d.e", "")),
        ("\\x@y.zx@y.z", link("\\x@", "y.zx@y.z", "")),
        // A `.` that no letter or digit follows ends the domain before the `@`.
        (
            "a@b.c.@d.e",
            "<p><a href=\"mailto:a@b.c\">a@b.c</a><a href=\"mailto:.@d.e\">.@d.e</a></p>\n".into(),
        ),
        ("a@@b.c", "<p>a@@b.c</p>\n".into()),
        ("a@b@c", "<p>a@b@c</p>\n".into()),
        // cmark-gfm links `b.c@d`, `b.cd@e` and `b.c-@d`, counting the dot before.
        ("a@b.c@d", "<p>a@b.c@d</p>\n".into()),
        ("a@b.cd@e", "<p>a@b.cd@e</p>\n".into()),
        ("a@b.c-@d", "<p>a@b.c-@d</p>\n".into()),
        // cmark-gfm links these without a scheme, to `b.c@d.e` and `c@d.e`.
        ("mailto:a@b.c@d.e", link("mailto:a@", "b.c@d.e", "")),
        ("xmpp:a@b/c@d.e", link("xmpp:a@b/", "c@d.e", "")),
    ] {
        let input = format!("{input}\n");
        assert_eq!(to_html_with_options(&input, &options), html, "{:?}", input);
        let document =
            base_markdown::Document::parse(input.as_str(), &ParseOptions::default()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &options),
            html,
            "{:?} reads back from {:?}",
            input,
            markdown
        );
    }
}

#[test]
fn emails_are_read_through_escapes() {
    // An escaped character, or a character reference, is read as itself in an email, in its local
    // part, the `:` after an address scheme, its domain and an `xmpp` resource, as cmark-gfm reads
    // emails in the text after escapes and references (#360). The HTML is cmark-gfm's.
    let options = Options::gfm();
    for (input, html) in [
        (
            "x\\_a@b.c",
            "<p><a href=\"mailto:x_a@b.c\">x_a@b.c</a></p>\n",
        ),
        (
            "a\\_b@c\\-d.e",
            "<p><a href=\"mailto:a_b@c-d.e\">a_b@c-d.e</a></p>\n",
        ),
        ("a@b\\.c", "<p><a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        (
            "a\\.\\.b@c.d",
            "<p><a href=\"mailto:a..b@c.d\">a..b@c.d</a></p>\n",
        ),
        (
            "a\\+b@c.d",
            "<p><a href=\"mailto:a+b@c.d\">a+b@c.d</a></p>\n",
        ),
        ("\\_a@b.c", "<p><a href=\"mailto:_a@b.c\">_a@b.c</a></p>\n"),
        (
            "mailto\\:a@b.c",
            "<p><a href=\"mailto:a@b.c\">mailto:a@b.c</a></p>\n",
        ),
        (
            "xmpp:a@b.c\\/r",
            "<p><a href=\"xmpp:a@b.c/r\">xmpp:a@b.c/r</a></p>\n",
        ),
        ("a@b.c\\.", "<p><a href=\"mailto:a@b.c\">a@b.c</a>.</p>\n"),
        ("a@b.c\\_", "<p>a@b.c_</p>\n"),
        ("a@b.c\\-", "<p>a@b.c-</p>\n"),
        (
            "x\\\\_a@b.c",
            "<p>x\\<a href=\"mailto:_a@b.c\">_a@b.c</a></p>\n",
        ),
        (
            "\\\\\\_a@b.c",
            "<p>\\<a href=\"mailto:_a@b.c\">_a@b.c</a></p>\n",
        ),
        (
            "mailto\\\\:a@b.c",
            "<p>mailto\\:<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        (
            "a\\_b@c.d\\_e@f.g",
            "<p>a_b@<a href=\"mailto:c.d_e@f.g\">c.d_e@f.g</a></p>\n",
        ),
        (
            "<foo\\+@bar.example.com>",
            "<p>&lt;<a href=\"mailto:foo+@bar.example.com\">foo+@bar.example.com</a>&gt;</p>\n",
        ),
        (
            "*a\\_b@c.d*",
            "<p><em><a href=\"mailto:a_b@c.d\">a_b@c.d</a></em></p>\n",
        ),
        ("[a\\_b@c.d](u)", "<p><a href=\"u\">a_b@c.d</a></p>\n"),
        // And through character references, which cmark-gfm also reads before it looks.
        (
            "&eacute;a@b.c",
            "<p>é<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        (
            "&amp;#x5F;a@b.c",
            "<p>&amp;#x5F;<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        ("a&#64;b.c", "<p><a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        ("a@b&#46;c", "<p><a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        (
            "a&#95;b@c.d",
            "<p><a href=\"mailto:a_b@c.d\">a_b@c.d</a></p>\n",
        ),
        (
            "x&#x5F;a@b.c",
            "<p><a href=\"mailto:x_a@b.c\">x_a@b.c</a></p>\n",
        ),
        (
            "a&commat;b.c",
            "<p><a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        (
            "&#x5F;a@b.c",
            "<p><a href=\"mailto:_a@b.c\">_a@b.c</a></p>\n",
        ),
        ("a@b.c&#x5F;", "<p>a@b.c_</p>\n"),
        (
            "a@b.c&#x2D;d",
            "<p><a href=\"mailto:a@b.c-d\">a@b.c-d</a></p>\n",
        ),
        ("a@b.c&#46;", "<p><a href=\"mailto:a@b.c\">a@b.c</a>.</p>\n"),
        (
            "mailto&#58;a@b.c",
            "<p><a href=\"mailto:a@b.c\">mailto:a@b.c</a></p>\n",
        ),
        (
            "&#109;ailto:a@b.c",
            "<p><a href=\"mailto:a@b.c\">mailto:a@b.c</a></p>\n",
        ),
        (
            "xmpp:a@b.c&#47;r",
            "<p><a href=\"xmpp:a@b.c/r\">xmpp:a@b.c/r</a></p>\n",
        ),
        (
            "a&#64;b.c&#64;d.ef",
            "<p>a@<a href=\"mailto:b.c@d.ef\">b.c@d.ef</a></p>\n",
        ),
        ("a\\&#64;b.c", "<p>a&amp;#64;b.c</p>\n"),
        (
            "\\&#x5F;a@b.c",
            "<p>&amp;#x5F;<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        (
            "a&amp;b@c.d",
            "<p>a&amp;<a href=\"mailto:b@c.d\">b@c.d</a></p>\n",
        ),
        ("a&#92;@b.c", "<p>a\\@b.c</p>\n"),
        (
            "a@b.c&#92;@d.ef",
            "<p><a href=\"mailto:a@b.c\">a@b.c</a>\\@d.ef</p>\n",
        ),
        (
            "&#xE9;a@b.c",
            "<p>é<a href=\"mailto:a@b.c\">a@b.c</a></p>\n",
        ),
        (
            "a@b.&#x61;c",
            "<p><a href=\"mailto:a@b.ac\">a@b.ac</a></p>\n",
        ),
        (
            "*x&#x61;b@c.d*",
            "<p><em><a href=\"mailto:xab@c.d\">xab@c.d</a></em></p>\n",
        ),
        // An escaped `@` ends a domain as one does, but no email is found at it, so that an
        // address can be written as text, where cmark-gfm links `a@b.c` and `b.c@d.ef`.
        ("a\\@b.c", "<p>a@b.c</p>\n"),
        ("a@b.c\\@d.ef", "<p>a@b.c@d.ef</p>\n"),
        ("www\\.@b.c\\@", "<p>www.@b.c@</p>\n"),
    ] {
        let input = format!("{input}\n");
        assert_eq!(to_html_with_options(&input, &options), html, "{:?}", input);
        let document =
            base_markdown::Document::parse(input.as_str(), &ParseOptions::default()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &options),
            html,
            "{:?} reads back from {:?}",
            input,
            markdown
        );
    }
}

#[test]
fn literal_domains_are_host_names() {
    let options = Options::gfm();
    for (input, html) in [
        ("www._a.b.c\n", "<p>www._a.b.c</p>\n"),
        ("www.a_b.c.d\n", "<p>www.a_b.c.d</p>\n"),
        ("www.a_b.com\n", "<p>www.a_b.com</p>\n"),
        ("www.-a.b\n", "<p>www.-a.b</p>\n"),
        ("www.a-.b\n", "<p>www.a-.b</p>\n"),
        ("www.a..b\n", "<p>www.a..b</p>\n"),
        ("www.a./b\n", "<p>www.a./b</p>\n"),
        ("http://_a.b.c\n", "<p>http://_a.b.c</p>\n"),
        ("https://a_b.com\n", "<p>https://a_b.com</p>\n"),
        ("https://a-.b/c\n", "<p>https://a-.b/c</p>\n"),
        ("a@b_c.com\n", "<p>a@b_c.com</p>\n"),
        ("a@-b.com\n", "<p>a@-b.com</p>\n"),
        ("a@b-.com\n", "<p>a@b-.com</p>\n"),
        ("x www._a.b.c_\n", "<p>x www.<em>a.b.c</em></p>\n"),
        // Valid host names, internationalized ones too, and the local part may have `_`.
        (
            "www.例.jp\n",
            "<p><a href=\"https://www.%E4%BE%8B.jp\">www.例.jp</a></p>\n",
        ),
        (
            "www.a-b.c\n",
            "<p><a href=\"https://www.a-b.c\">www.a-b.c</a></p>\n",
        ),
        (
            "www.a.b_\n",
            "<p><a href=\"https://www.a.b\">www.a.b</a>_</p>\n",
        ),
        (
            "www.a.b.\n",
            "<p><a href=\"https://www.a.b\">www.a.b</a>.</p>\n",
        ),
        (
            "https://a-b.c/d_e\n",
            "<p><a href=\"https://a-b.c/d_e\">https://a-b.c/d_e</a></p>\n",
        ),
        (
            "http://localhost\n",
            "<p><a href=\"http://localhost\">http://localhost</a></p>\n",
        ),
        (
            "a_b@c-d.ef\n",
            "<p><a href=\"mailto:a_b@c-d.ef\">a_b@c-d.ef</a></p>\n",
        ),
        (
            "_www.a.b_\n",
            "<p><em><a href=\"https://www.a.b\">www.a.b</a></em></p>\n",
        ),
        // A `www` after `_` in an invalid domain starts a domain of its own, which is decided
        // alone.
        (
            "www.a_www.b.c\n",
            "<p>www.a_<a href=\"https://www.b.c\">www.b.c</a></p>\n",
        ),
        (
            "http://a_www.b_www.例.jp\n",
            "<p>http://a_www.b_<a href=\"https://www.%E4%BE%8B.jp\">www.例.jp</a></p>\n",
        ),
        ("www.a_www.-b.c\n", "<p>www.a_www.-b.c</p>\n"),
        ("www.a_www.b..c\n", "<p>www.a_www.b..c</p>\n"),
        ("www.a_www.b-.c\n", "<p>www.a_www.b-.c</p>\n"),
        ("www.a-_www.b_c\n", "<p>www.a-_www.b_c</p>\n"),
    ] {
        assert_eq!(to_html_with_options(input, &options), html, "{:?}", input);
        let document = base_markdown::Document::parse(input, &options.parse).unwrap();
        let links = document
            .events()
            .filter(|event| {
                matches!(
                    event.as_ref().unwrap().kind,
                    base_markdown::stream::EventKind::Start(
                        base_markdown::stream::Tag::Link { .. }
                    )
                )
            })
            .count();
        assert_eq!(links, usize::from(html.contains("<a ")), "{:?}", input);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn literal_autolinks_are_linear() {
    for unit in [
        // A `www` after `_` within a domain, which an `_` makes invalid, starts another domain
        // inside it (#123), with ASCII, non-ASCII and `-` before the `_`.
        "www.a_",
        "www.例_",
        "www.a-_",
        // Other literals: the cached trailing suffix of protocols and paths, an email with a
        // scheme and resource, whose scans are bounded by the `@` on either side, and the
        // parentheses of a path, counted once.
        "http://a_www.a_",
        "http://a_b.c/",
        "xmpp:a@b/c_",
        "a_b@c_",
        "https://a.b/(",
        // Brackets, which a literal runs on through, as `]` neither ends it nor trails (#300),
        // with domains that an `_` makes invalid and literals that end at a space.
        "www.a_b][",
        "www.a]http://b[",
        "a www.a][ ",
        // Emails whose domains run into the next `@`, whose local part is then scanned back to it
        // (#301).
        "a@",
        "a.b@",
        "a@b.c@d.e ",
        // Emails read through escapes, whose backslashes are counted for the byte after them
        // (#360).
        "a\\_b@",
        "\\\\\\_@",
        "\\\\",
        "a@b\\.c\\-",
        "x\\@a\\.",
        "mailto\\:a@b\\/",
        // And through character references, each read back no further than the longest (#360).
        "a&#95;b@",
        "&#64;a&#46;",
        ";@",
        "&a;;@",
        "&#x5F;&commat;",
        "&#109;ailto:a@",
    ] {
        assert_linear(unit, 1 << 8, |size| {
            let source = unit.repeat(size) + "\n";
            timed(|| {
                let document =
                    base_markdown::Document::parse(source.as_str(), &ParseOptions::default())
                        .unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}

#[test]
fn literals_do_not_start_while_an_opener_is_pending() {
    // As in cmark-gfm and comrak, no URL or `www.` literal starts while a link or image opener is
    // pending, so the bytes it would span stay open to emphasis, code and references (#295).
    for (source, expected) in [
        (
            "[*http://b*a](u)",
            r#"<p><a href="u"><em>http://b</em>a</a></p>"#,
        ),
        (
            "[http://b`*`](u)",
            r#"<p><a href="u">http://b<code>*</code></a></p>"#,
        ),
        (
            "[http://a.b**b**](u)",
            r#"<p><a href="u">http://a.b<strong>b</strong></a></p>"#,
        ),
        (
            "[www.a.b*c*](u)",
            r#"<p><a href="u">www.a.b<em>c</em></a></p>"#,
        ),
        (
            "[_http://a.b*a*_](u)",
            r#"<p><a href="u"><em>http://a.b<em>a</em></em></a></p>"#,
        ),
        (
            "[x http://a.b*a*](u)",
            r#"<p><a href="u">x http://a.b<em>a</em></a></p>"#,
        ),
        (
            "[x www.a.b*c*](u)",
            r#"<p><a href="u">x www.a.b<em>c</em></a></p>"#,
        ),
        // Outside link text, the literal takes what follows it.
        (
            "_http://a.b*a*_",
            r#"<p><em><a href="http://a.b*a">http://a.b*a</a>*</em></p>"#,
        ),
        // Emails are found after attention, in the text of the finished tree, as in cmark-gfm: none
        // forms in link text, but an opener that no `]` closes does not stop one.
        ("[a@b.c*d*](u)", r#"<p><a href="u">a@b.c<em>d</em></a></p>"#),
        (
            "[*a@b.c*",
            r#"<p>[<em><a href="mailto:a@b.c">a@b.c</a></em></p>"#,
        ),
        (
            "[a [b](v) c@d.ef](u)",
            r#"<p>[a <a href="v">b</a> <a href="mailto:c@d.ef">c@d.ef</a>](u)</p>"#,
        ),
        ("[a@b.c", r#"<p>[<a href="mailto:a@b.c">a@b.c</a></p>"#),
        (
            "[a] b@c.d",
            r#"<p>[a] <a href="mailto:b@c.d">b@c.d</a></p>"#,
        ),
        // References in what would be the literal are decoded (#279).
        (
            "[https://a.b>&#x2A;a](u)",
            r#"<p><a href="u">https://a.b&gt;*a</a></p>"#,
        ),
        // Image text.
        (
            "![http://a.b*a*](u)",
            r#"<p><img src="u" alt="http://a.ba" /></p>"#,
        ),
        (
            "![www.a.b*c*](u)",
            r#"<p><img src="u" alt="www.a.bc" /></p>"#,
        ),
        (
            "[a ![http://a.b*a*](i)](u)",
            r#"<p><a href="u">a <img src="i" alt="http://a.ba" /></a></p>"#,
        ),
        // References, full, collapsed and shortcut.
        (
            "[http://a.b*a*][r]\n\n[r]: /x",
            r#"<p><a href="/x">http://a.b<em>a</em></a></p>"#,
        ),
        (
            "[http://a.b*a*][]\n\n[http://a.b*a*]: /x",
            r#"<p><a href="/x">http://a.b<em>a</em></a></p>"#,
        ),
        (
            "[http://a.b*a*]\n\n[http://a.b*a*]: /x",
            r#"<p><a href="/x">http://a.b<em>a</em></a></p>"#,
        ),
        // Nested brackets.
        (
            "[[http://a.b*a*](u)](v)",
            r#"<p>[<a href="u">http://a.b<em>a</em></a>](v)</p>"#,
        ),
        (
            "[a [b](c) http://a.b*a*",
            r#"<p>[a <a href="c">b</a> http://a.b<em>a</em></p>"#,
        ),
        // Openers that no `]` closes, or that close as no link.
        ("[http://a.b*a*", "<p>[http://a.b<em>a</em></p>"),
        ("[http://a.b*a*] x", "<p>[http://a.b<em>a</em>] x</p>"),
        ("[http://a.b`x`", "<p>[http://a.b<code>x</code></p>"),
        // Once the opener is gone, literals form again.
        (
            "[a](b) http://a.b*a*",
            r#"<p><a href="b">a</a> <a href="http://a.b*a">http://a.b*a</a>*</p>"#,
        ),
        (
            "[http://a.b](u) http://c.d",
            r#"<p><a href="u">http://a.b</a> <a href="http://c.d">http://c.d</a></p>"#,
        ),
    ] {
        assert_eq!(
            to_html_with_options(source, &Options::gfm()).trim_end(),
            expected,
            "{source:?}"
        );
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn literals_in_link_text_are_linear() {
    // Each opener's text is scanned once, however many URLs it holds or follow it.
    for unit in [
        "[http://a.b*a* ",
        "[www.a.b`c` ](u)",
        "[x http://a.b*a*](u) ",
        "![a@b.c ",
    ] {
        assert_linear(unit, 1 << 8, |size| {
            let source = unit.repeat(size) + "\n";
            timed(|| {
                let document =
                    base_markdown::Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}

/// A literal runs across code spans, as on GitHub, whose parser reads literals in the raw text,
/// but where inline code languages are read it ends before a language, which belongs to the code
/// span after it: `www.a.b:` before code is that code's language.
#[test]
fn literals_end_before_an_inline_code_language() {
    for (source, default, gfm) in [
        (
            "www.a.b:`c`",
            "<p><code class=\"language-www.a.b\">c</code></p>",
            "<p><a href=\"https://www.a.b:%60c%60\">www.a.b:`c`</a></p>",
        ),
        (
            "WWW.a:`c`",
            "<p><code class=\"language-WWW.a\">c</code></p>",
            "<p><a href=\"https://WWW.a:%60c%60\">WWW.a:`c`</a></p>",
        ),
        // Code without a language does not stop a literal.
        (
            "www.a.b`c`",
            "<p><a href=\"https://www.a.b%60c%60\">www.a.b`c`</a></p>",
            "<p><a href=\"https://www.a.b%60c%60\">www.a.b`c`</a></p>",
        ),
        (
            "www.a`b`x:`c`",
            "<p><a href=\"https://www.a%60b%60\">www.a`b`</a><code class=\"language-x\">c</code></p>",
            "<p><a href=\"https://www.a%60b%60x:%60c%60\">www.a`b`x:`c`</a></p>",
        ),
        (
            "www.a.b/x-y:`c`",
            "<p><a href=\"https://www.a.b/\">www.a.b/</a><code class=\"language-x-y\">c</code></p>",
            "<p><a href=\"https://www.a.b/x-y:%60c%60\">www.a.b/x-y:`c`</a></p>",
        ),
        // A literal that keeps no domain before the language is none.
        (
            "https://a.b:`x`",
            "<p>https://<code class=\"language-a.b\">x</code></p>",
            "<p><a href=\"https://a.b:%60x%60\">https://a.b:`x`</a></p>",
        ),
        // A language is read only before code, so a run that does not close is text.
        (
            "www.a.b:`c",
            "<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a></p>",
            "<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a></p>",
        ),
        (
            "www.a.b:`c d",
            "<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a> d</p>",
            "<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a> d</p>",
        ),
        // Code that closes on a later line of a container.
        (
            "> www.a.b:`c\n> d` e",
            "<blockquote>\n<p><code class=\"language-www.a.b\">c d</code> e</p>\n</blockquote>",
            "<blockquote>\n<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a>\nd` e</p>\n</blockquote>",
        ),
        (
            "> www.a.b:`c\n> d e",
            "<blockquote>\n<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a>\nd e</p>\n</blockquote>",
            "<blockquote>\n<p><a href=\"https://www.a.b:%60c\">www.a.b:`c</a>\nd e</p>\n</blockquote>",
        ),
        // An escaped run of two ticks leaves the run of two before a language of two.
        (
            "x:`a` \\`` www.b:``c``",
            "<p><code class=\"language-x\">a</code> `` <code class=\"language-www.b\">c</code></p>",
            "<p>x:<code>a</code> `` <a href=\"https://www.b:%60%60c%60%60\">www.b:``c``</a></p>",
        ),
        // Literals before and after code with a language, and swallowed code between them.
        (
            "www.a.b:`c` www.d`e` www.f.g:`h` www.i",
            "<p><code class=\"language-www.a.b\">c</code> <a href=\"https://www.d%60e%60\">www.d`e`</a> <code class=\"language-www.f.g\">h</code> <a href=\"https://www.i\">www.i</a></p>",
            "<p><a href=\"https://www.a.b:%60c%60\">www.a.b:`c`</a> <a href=\"https://www.d%60e%60\">www.d`e`</a> <a href=\"https://www.f.g:%60h%60\">www.f.g:`h`</a> <a href=\"https://www.i\">www.i</a></p>",
        ),
    ] {
        assert_eq!(to_html(source), default, "default: {source:?}");
        assert_eq!(
            to_html_with_options(source, &Options::gfm()),
            gfm,
            "gfm: {source:?}"
        );
    }
}

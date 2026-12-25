// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! Autolink selection adapted from `mdast-util-to-markdown`.
use crate::{
    inline_parser::{email_may_follow, literal_autolink_prefix, www_previous},
    markdown::{construct_name::ConstructName, state::State},
    stream::{EventKind, Tag},
    util::{
        attention::sides,
        autolink::recognize,
        char::{classify, Kind},
        scheme::{scheme, SchemeKind},
    },
    Document, LineWrapping, LinkForm, NodeId, NodeSyntax,
};

/// How the serializer writes a link that is not a reference.
pub enum WrittenLink<'a> {
    /// The link's text, as a GFM literal autolink.
    Bare(&'a str),
    /// The text between angle brackets.
    Angle(&'a str),
    /// `[text](destination)`.
    Explicit,
}

/// Write a link in its stored form, unless that form cannot hold the link at all. A link without a
/// stored form is written explicitly, and so is every link under `resource_link`, but for one in
/// link text, which is written as `<…>`, as no other link reads back there.
///
/// A bare link is written bare only between whitespace or line boundaries, where nothing next to
/// it can change where it ends, and outside link and image text, where no literal forms.
/// `after_boundary` says whether the output before the link ends at one. Anywhere else it is
/// written as `<…>` when that reads back as the same link, and explicitly otherwise, but for a
/// link that only closing emphasis, strong or strikethrough separates from code with a language
/// (`before_language`): their runs could not close after `>` or `)` before the language, and the
/// literal ends before them, as they are trailing punctuation and the literal ends before a
/// language, so it is written bare where it would start where it does (`starts_here`). Its text
/// is judged after what comes before it (`before_link`): after `:`, `www.a@b.cd` is an email.
pub fn written_link<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    id: NodeId,
    destination: &str,
    has_title: bool,
    after_boundary: bool,
    state: &State,
) -> WrittenLink<'a> {
    let literal = |www_start: bool| {
        link_text(document, id, state).filter(|text| {
            state.parse.autolink_literal
                && !has_title
                && reads_back_bare(text, destination, www_start)
                && !state.stack.contains(&ConstructName::Label)
                && !state.stack.contains(&ConstructName::ImageLabel)
        })
    };
    let bare = || {
        if before_language(document, id, state) {
            let before = before_link(document, id, destination, state);
            literal(before.www_start()).filter(|text| before.starts(text))
        } else {
            // A `:` and a backtick in the literal would read as a language and code after
            // whitespace, which only what is before the literal, as `_` is, keeps from being one.
            literal(true).filter(|text| {
                after_boundary
                    && boundary_after(
                        document,
                        id,
                        state.options.line_wrapping == LineWrapping::Unwrap,
                        !is_email(destination, text),
                        state,
                    )
                    && !(is_email(destination, text) && underscores(text, Kind::Whitespace).0)
                    && !(state.parse.inline_code_info && text.contains(":`"))
            })
        }
    };
    // Under `resource_link`, a link in link text, even in an image's text there, is still written
    // as `<…>`, the only link the parser reads inside another's text, which normalizing leaves
    // there only where that reads back (#206).
    let angle = || {
        auto_link_text(document, id, destination, has_title, state)
            .filter(|_| !state.options.resource_link || state.stack.contains(&ConstructName::Label))
    };
    let stored = match document.syntax(id) {
        Some(NodeSyntax::Link {
            form: LinkForm::Bare,
        }) if !state.options.resource_link && !has_title => bare()
            .map(WrittenLink::Bare)
            .or_else(|| angle().map(WrittenLink::Angle)),
        Some(NodeSyntax::Link {
            form: LinkForm::Angle,
        }) => angle().map(WrittenLink::Angle),
        _ => None,
    };
    stored.unwrap_or(WrittenLink::Explicit)
}

/// Whether the parser reads `text`, written alone, back as one literal autolink to `destination`,
/// after a character that lets a `www.` literal start, or, unless `www_start`, one that does not.
/// Edited text that no longer forms that link, or forms another, is not written bare.
fn reads_back_bare(text: &str, destination: &str, www_start: bool) -> bool {
    literal_autolink_prefix(text, www_start)
        .is_some_and(|prefix| destination.strip_prefix(prefix) == Some(text))
}

/// Whether a bare link may touch `character`: a space, a tab or a line ending. A CR is written
/// as a reference, which a link would take.
pub fn boundary(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n')
}

/// Whether `node`, written before a link, ends at a boundary, judged from the tree alone. A line
/// ending in text is written `&#xA;`, or a space where `unwrap`, as a soft break is (#609).
pub fn ends_at_boundary<S: AsRef<str>>(document: &Document<S>, node: NodeId, unwrap: bool) -> bool {
    match &document.node(node).expect("phrasing node exists").kind {
        EventKind::Text(value) => value
            .resolve(document.source())
            .unwrap()
            .chars()
            .next_back()
            .is_some_and(|last| boundary(last) && (last != '\n' || unwrap)),
        EventKind::SoftBreak(_) | EventKind::HardBreak => true,
        _ => false,
    }
}

/// Whether what follows the link starts at a boundary: whitespace before more content, a line
/// ending, or the end of a paragraph, heading or table cell. Spaces and tabs before a line ending
/// or the end of a block are written as references, which a link would take, so they do not count,
/// and neither does a node whose first character is only known once written. Unwrapped
/// (`unwrap`), a soft break is written as a space, and so is each run of line endings, spaces and
/// tabs in text that holds a line ending, so they count as spaces, as the text that a soft break
/// reads back as does (#207, #245). A line ending written as `&#xA;` is taken by a `www.` or
/// scheme literal before it (`references`), though not by an email, so it does not count before
/// one: every line ending in text (#609), a soft break where every one is written so
/// (`encoded`), as in a table cell or an ATX heading, and one that ends a paragraph, heading or
/// inline document, as a soft break at the end of an inline document, which normalizing keeps
/// (#347). Spaces and tabs before a line ending in text are written as they are, as it is no line
/// ending once written. What writes nothing (`State::writes_nothing`) is passed over.
fn boundary_after<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeId,
    unwrap: bool,
    references: bool,
    state: &State,
) -> bool {
    let encoded = crate::markdown::escape::line_endings_encoded(&state.stack);
    let written_after = |node: NodeId| {
        let next = document.node(node).unwrap().next_sibling();
        state.nearest_written(document, next, false)
    };
    let node = document.node(id).expect("link exists");
    let kind = |sibling: NodeId| &document.node(sibling).unwrap().kind;
    // Whether soft break `sibling` is written as a reference that the link takes.
    let taken = |sibling: NodeId| {
        references
            && (encoded
                || written_after(sibling).is_none()
                    && node.parent().is_some_and(|parent| {
                        matches!(
                            document.node(parent).unwrap().kind,
                            EventKind::Start(
                                Tag::Paragraph { .. } | Tag::Heading(_) | Tag::Document { .. }
                            )
                        )
                    }))
    };
    let whitespace: &[char] = if unwrap {
        &[' ', '\t', '\n']
    } else {
        &[' ', '\t']
    };
    let mut next = written_after(id);
    // Whether spaces or tabs come first. Normalized text is not followed by more text, so after
    // text of only spaces and tabs comes another kind of node, or the end; unwrapped, soft breaks
    // and such text can alternate, and text that is not normalized is split at escapes and
    // references.
    let mut spaces = false;
    loop {
        match next.map(kind) {
            Some(EventKind::Text(value)) => {
                let value = value.resolve(document.source()).unwrap();
                let rest = value.trim_start_matches(whitespace);
                spaces |= rest.len() < value.len();
                match rest.chars().next() {
                    Some('\n') => return spaces || !references,
                    Some(_) => return spaces,
                    None => {}
                }
            }
            Some(EventKind::SoftBreak(_)) if unwrap => spaces = true,
            Some(EventKind::SoftBreak(_)) => return !spaces && !taken(next.unwrap()),
            Some(EventKind::HardBreak) => return false,
            Some(_) => return spaces,
            None => {
                return node.parent().is_some_and(|parent| {
                    match document.node(parent).unwrap().kind {
                        EventKind::Start(
                            Tag::Paragraph { .. } | Tag::Heading(_) | Tag::TableCell,
                        ) => !spaces,
                        _ => false,
                    }
                })
            }
        }
        next = written_after(next.unwrap());
    }
}

/// Whether only the closing runs of emphasis, strong or strikethrough, at least one, come between
/// link `id` and code with a language after it, but for what writes nothing.
fn before_language<S: AsRef<str>>(document: &Document<S>, id: NodeId, state: &State) -> bool {
    let kind = |node: NodeId| &document.node(node).unwrap().kind;
    let mut node = id;
    let mut closes = false;
    loop {
        let entry = document.node(node).expect("link exists");
        if let Some(next) = state.nearest_written(document, entry.next_sibling(), false) {
            return closes
                && matches!(
                    kind(next),
                    EventKind::Code {
                        language: Some(_),
                        ..
                    }
                );
        }
        match entry.parent().map(kind) {
            Some(EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)) => {
                closes = true;
                node = entry.parent().unwrap();
            }
            _ => return false,
        }
    }
}

/// Whether the bare `text` of a link to `destination` is an email, plain or after an address
/// scheme, which the parser finds after attention, rather than a `www.` or scheme literal.
pub fn is_email(destination: &str, text: &str) -> bool {
    destination.strip_prefix("mailto:") == Some(text)
        || destination == text && !text.contains("://")
}

/// Whether an email's `text`, written after a character of kind `before`, holds a run of `_`
/// that can open emphasis, and one that can open or close it, as the parser reads its `_`, as
/// delimiters, before it finds emails (`sides`). One between two letters or digits, as in
/// `a_b@c.d`, can do neither; that of `_a@b.c` and `a._b@c.d` can open, and that of `a_@b.c` can
/// close. An email that holds one that can open is written `<…>` between whitespace, as a later
/// `_` run that can also open would close at it, and `<…>` is read before attention; before a
/// language, where only the bare form is read, it is the last child of attention, whose
/// delimiters the parser drops as it closes. No `_` run is written next to or around an email
/// written bare that holds either (`Piece::Other`), which it could join or close.
pub fn underscores(text: &str, before: Kind) -> (bool, bool) {
    let bytes = text.as_bytes();
    let (mut opens, mut either) = (false, false);
    let mut at = 0;
    while let Some(offset) = memchr::memchr(b'_', &bytes[at..]) {
        let start = at + offset;
        let mut end = start;
        while end < bytes.len() && bytes[end] == b'_' {
            end += 1;
        }
        let kind =
            |byte: Option<&u8>| byte.map_or(Kind::Whitespace, |&byte| classify(char::from(byte)));
        let before = if start == 0 {
            before
        } else {
            kind(bytes.get(start - 1))
        };
        let (open, close) = sides(b'_', before, kind(bytes.get(end)));
        opens |= open;
        either |= open || close;
        at = end;
    }
    (opens, either)
}

/// What the parser reads before a link written bare: the character it ends in, as written, and,
/// when that is text, the text, which an email continues the run of.
struct Before<'a> {
    last: char,
    text: Option<&'a str>,
}

impl Before<'_> {
    /// Whether a `www.` literal can start after it.
    fn www_start(&self) -> bool {
        self.last.is_ascii() && www_previous(self.last as u8)
    }

    /// Whether the literal `text`, written bare after it, starts at its start. An email is read
    /// within a run of text, which any other node bounds, and a scheme takes only the letters
    /// before it, which no other node ends in, so only text before them matters: text that ends
    /// at a boundary or in a character that lets the literal start after it. A `www.` literal
    /// starts after what lets one start, which `www_start` judged its text by.
    fn starts(&self, text: &str) -> bool {
        if self.text.is_none() {
            return true;
        }
        let last = self.last;
        boundary(last)
            || match literal_autolink_prefix(text, self.www_start()) {
                Some("https://") => true,
                // Text that would start another email before it ends in a reference, but text that
                // the email would take, or whose address scheme it would take, cannot be kept
                // from it (`encodes_before`).
                Some("mailto:") => {
                    !last.is_ascii()
                        || email_after(last as u8)
                            && !(last == ':' && self.text.is_some_and(address_scheme_before))
                }
                _ if text.contains("://") => !last.is_ascii_alphabetic(),
                _ => !last.is_ascii_alphanumeric(),
            }
    }
}

/// What comes before link `id`, which `before_language` holds, from the tree, as `Before`
/// describes it: first in emphasis, strong or strikethrough, its opening run; text, its last
/// character, or `;` when it is written as a reference (`encodes_before`); attention, its closing
/// run; code, a backtick; inline HTML, `>`; a footnote call, `]`, or a link or image, `)`, `>` or
/// `]`, all as `)`, which lets the fewest literals start, and no more than `]`, as no `www.`
/// literal starts after either (#298); and a break, a line ending.
/// What is before a node that writes nothing (`State::writes_nothing`) counts instead of it.
fn before_link<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    id: NodeId,
    destination: &str,
    state: &State,
) -> Before<'a> {
    // A link before a language is in attention, so it has a parent, and may have siblings.
    let previous = state.nearest_written(document, document.previous_sibling(id), true);
    let Some(previous) = previous else {
        return Before {
            last: '*',
            text: None,
        };
    };
    let last = match &document.node(previous).unwrap().kind {
        EventKind::Text(value) => {
            let text = value.resolve(document.source()).unwrap();
            let last = text.chars().next_back().unwrap();
            // A CR is written as a reference.
            let last = if last == '\r' || encodes_before(document, id, destination, text, state) {
                ';'
            } else {
                last
            };
            return Before {
                last,
                text: Some(text),
            };
        }
        EventKind::SoftBreak(_) | EventKind::HardBreak => '\n',
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => '*',
        EventKind::Code { .. } => '`',
        EventKind::Html { .. } => '>',
        _ => ')',
    };
    Before { last, text: None }
}

/// Whether `text` ends in an address scheme and `:`, which an email after it would join.
fn address_scheme_before(text: &str) -> bool {
    let name = text.strip_suffix(':').unwrap_or(text);
    let word = name
        .bytes()
        .rev()
        .take_while(u8::is_ascii_alphanumeric)
        .count();
    scheme(&name.as_bytes()[name.len() - word..])
        .is_some_and(|scheme| matches!(scheme.kind, SchemeKind::Address { .. }))
}

/// Whether an email written bare starts after `byte`, the last byte of the text before it as
/// written, which the email continues the run of: one after which the parser starts an email
/// (`email_may_follow`), but for `@`, which could make an email of the text before it with the
/// email's local part as its domain, as `x@` before `a.b@c.d` would make `x@a.b`.
fn email_after(byte: u8) -> bool {
    email_may_follow(byte) && byte != b'@'
}

/// Whether `text`, written before link `id` to `destination`, a scheme or email written bare
/// before a language, is to end in a reference instead of its last character, which would keep
/// the literal from starting there: for a scheme, whose text is its destination, a letter or
/// digit, which it would take, as a scheme literal is read in the text as written; for an email,
/// whose destination is its text after `mailto:`, an `@`, after which it does not start
/// (`email_after`), and which starts no email before it, whose domain runs into the email's `@`.
/// An email is read through references (#360), so nothing else is separated from one so: text
/// that it would take, or whose address scheme it would take, as `mailto:` before `a@b.cd` does,
/// keeps it from being written bare (`Before::starts`). A `www.` literal starts only after the
/// characters that let one start, which a reference is not.
/// The link's kind is its destination's, as its text can read as either a `www.` literal or an
/// email, as `www.a.b@c.d` does. A reference ends a run of text, and in `;`, after which no
/// `www.` literal starts, so the link's text is judged so. The last character of text is written
/// as it is or escaped, as no run comes between it and the link, and the escape is replaced. The
/// text is not empty.
pub fn encodes_before<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeId,
    destination: &str,
    text: &str,
    state: &State,
) -> bool {
    let last = text.chars().next_back().expect("the text is not empty");
    before_language(document, id, state)
        && link_text(document, id, state).is_some_and(|link| {
            if destination.strip_prefix("mailto:") == Some(link) {
                last == '@'
            } else {
                destination == link && !is_email(destination, link) && last.is_ascii_alphanumeric()
            }
        })
}

/// The text of a link whose only child that writes anything is text. A link's children are
/// written with it, so they are inside the nodes written, which `State::may_write_nothing` covers
/// in any write, of a subtree or the whole document: where it is off, every child writes
/// something, and none is asked.
fn link_text<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    id: NodeId,
    state: &State,
) -> Option<&'a str> {
    // The flag is found only by `write`, which sets `serialization_root` too: a state made
    // otherwise, as `Spreads` is, has not looked, and its flag, off, would skip children that write
    // nothing. None reaches here today; this keeps one from doing so unseen.
    debug_assert!(
        state.serialization_root.is_some(),
        "a link's text is judged only in a write, which finds `may_write_nothing`"
    );
    let mut children = document
        .children(id)
        .filter(|&child| !state.may_write_nothing || !state.writes_nothing(document, child));
    let child = children.next()?;
    if children.next().is_some() {
        return None;
    }
    let EventKind::Text(text) = &document.node(child).expect("link child exists").kind else {
        return None;
    };
    Some(text.resolve(document.source()).unwrap())
}

/// The text to write between angle brackets, when an autolink can hold the link, whatever the
/// options.
fn auto_link_text<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    id: NodeId,
    destination: &str,
    has_title: bool,
    state: &State,
) -> Option<&'a str> {
    if destination.is_empty() || has_title {
        return None;
    }
    let text = link_text(document, id, state)?;
    // GFM splits table cells at `|` before parsing autolinks, so in a cell each `|` is written
    // escaped, and the parser takes the backslash out again, as cmark-gfm does; a `|` after an odd
    // number of backslashes cannot be written so, and keeps the resource form (#477).
    (angle_reads_back(text, destination)
        && (!state.stack.contains(&ConstructName::TableCell)
            || crate::block_parser::table::writable_with_pipes(text)))
    .then_some(text)
}

/// Whether the parser reads `<text>`, written verbatim, back as an autolink to `destination`.
///
/// This uses the parser's own recognizer, so it accepts only the schemes in the link-scheme
/// table, each followed by what its kind requires, or an email address.
pub fn angle_reads_back(text: &str, destination: &str) -> bool {
    let Some((length, email)) = recognize(text.bytes().chain(Some(b'>'))) else {
        return false;
    };
    let target = if email {
        destination.strip_prefix("mailto:")
    } else {
        Some(destination)
    };
    length == text.len() + 1
        && target == Some(text)
        && !text
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

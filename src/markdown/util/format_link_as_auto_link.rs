// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! Autolink selection adapted from `mdast-util-to-markdown`.
use crate::{
    inline_parser::literal_autolink_prefix,
    markdown::{construct_name::ConstructName, state::State},
    stream::{EventKind, Tag},
    util::autolink::recognize,
    Document, LinkForm, NodeId, NodeSyntax,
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
/// stored form is written explicitly.
///
/// A bare link is written bare only between whitespace or line boundaries, where nothing next to
/// it can change where it ends, and outside link and image text, where no literal forms.
/// `after_boundary` says whether the output before the link ends at one. Anywhere else it is
/// written as `<…>` when that reads back as the same link, and explicitly otherwise, but for a
/// link that only closing emphasis, strong or strikethrough separates from code with a language
/// (`before_language`): their runs could not close after `>` or `)` before the language, and the
/// literal ends before them, as they are trailing punctuation and the literal ends before a
/// language, so it is written bare where it would start where it does (`starts_here`).
pub fn written_link<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    id: NodeId,
    destination: &str,
    has_title: bool,
    after_boundary: bool,
    state: &State,
) -> WrittenLink<'a> {
    let constructs = &state.parse.constructs;
    let literal = || {
        link_text(document, id).filter(|text| {
            constructs.autolink_literal
                && !has_title
                && reads_back_bare(text, destination)
                && !state.stack.contains(&ConstructName::Label)
                && !state.stack.contains(&ConstructName::ImageLabel)
                && !(text.contains('|') && state.stack.contains(&ConstructName::TableCell))
        })
    };
    let bare = || {
        literal().filter(|text| {
            if before_language(document, id) {
                starts_here(document, id, text)
            } else {
                after_boundary && boundary_after(document, id)
            }
        })
    };
    let angle = || {
        auto_link_text(document, id, destination, has_title, state)
            .filter(|_| !state.options.resource_link)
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

/// Whether the parser reads `text`, written alone, back as one literal autolink to `destination`.
/// Edited text that no longer forms that link, or forms another, is not written bare.
fn reads_back_bare(text: &str, destination: &str) -> bool {
    literal_autolink_prefix(text)
        .is_some_and(|prefix| destination.strip_prefix(prefix) == Some(text))
}

/// Whether a bare link may touch `character`: a space, a tab or a line ending. A CR is written
/// as a reference, which a link would take.
pub fn boundary(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n')
}

/// Whether `node`, written before a link, ends at a boundary, judged from the tree alone.
pub fn ends_at_boundary<S: AsRef<str>>(document: &Document<S>, node: NodeId) -> bool {
    match &document.node(node).expect("phrasing node exists").kind {
        EventKind::Text(value) => value
            .resolve(document.source())
            .unwrap()
            .chars()
            .next_back()
            .is_some_and(boundary),
        EventKind::SoftBreak(_) | EventKind::HardBreak => true,
        _ => false,
    }
}

/// Whether what follows the link starts at a boundary: whitespace before more content, a line
/// ending, or the end of a paragraph, heading or table cell. Spaces and tabs before a line ending
/// or the end of a block are written as references, which a link would take, so they do not count,
/// and neither does a node whose first character is only known once written.
fn boundary_after<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> bool {
    let node = document.node(id).expect("link exists");
    let kind = |sibling: NodeId| &document.node(sibling).unwrap().kind;
    let mut next = node.next_sibling();
    // Whether spaces or tabs come first. Normalized text is not followed by more text, so after
    // text of only spaces and tabs comes another kind of node, or the end.
    let mut spaces = false;
    if let Some(EventKind::Text(value)) = next.map(kind) {
        let value = value.resolve(document.source()).unwrap();
        let rest = value.trim_start_matches([' ', '\t']);
        spaces = rest.len() < value.len();
        match rest.chars().next() {
            Some('\n') => return !spaces,
            Some(_) => return spaces,
            None => next = document.node(next.unwrap()).unwrap().next_sibling(),
        }
    }
    match next.map(kind) {
        Some(EventKind::SoftBreak(_)) => !spaces,
        Some(EventKind::HardBreak) => false,
        Some(_) => spaces,
        None => node
            .parent()
            .is_some_and(|parent| match document.node(parent).unwrap().kind {
                EventKind::Start(
                    Tag::Paragraph { .. } | Tag::Heading(_) | Tag::TableCell { .. },
                ) => !spaces,
                _ => false,
            }),
    }
}

/// Whether only the closing runs of emphasis, strong or strikethrough, at least one, come between
/// link `id` and code with a language after it.
fn before_language<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> bool {
    let kind = |node: NodeId| &document.node(node).unwrap().kind;
    let mut node = id;
    let mut closes = false;
    loop {
        let entry = document.node(node).expect("link exists");
        if let Some(next) = entry.next_sibling() {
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

/// Whether the literal `text` of link `id`, written bare, starts where the link does, judged from
/// the tree. An email is read within a run of text, which any other node bounds, and a scheme
/// takes only the letters before it, which no other node ends in, so only text before them
/// matters: text that ends at a boundary, or in a character that lets the literal start after it
/// (`may_follow`), as written: a letter or digit, which a scheme or email would take, is written
/// as a reference (`encodes_before`), which ends in `;`. A `www.` literal also starts first in
/// emphasis, strong or strikethrough, after its opening run, after attention, which ends in its
/// closing run, and after a footnote call, which ends in `]`, but not after code, inline HTML, a
/// link or an image, which end in a backtick, `>` or `)`.
fn starts_here<S: AsRef<str>>(document: &Document<S>, id: NodeId, text: &str) -> bool {
    // A link before a language is in attention, so it has a parent.
    let parent = document.node(id).expect("link exists").parent().unwrap();
    let Some(previous) = document
        .children(parent)
        .take_while(|&child| child != id)
        .last()
    else {
        return true;
    };
    match &document.node(previous).unwrap().kind {
        EventKind::Text(value) => value
            .resolve(document.source())
            .unwrap()
            .chars()
            .next_back()
            .map(|last| {
                if encodes_before(document, id, last) {
                    ';'
                } else {
                    last
                }
            })
            .is_some_and(|last| boundary(last) || may_follow(last, text)),
        EventKind::SoftBreak(_)
        | EventKind::HardBreak
        | EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
        | EventKind::FootnoteReference { .. } => true,
        _ => literal_autolink_prefix(text) != Some("https://"),
    }
}

/// Whether text that ends in `last`, written before link `id`, is to end in a reference instead:
/// when `last` is a letter or digit, which the literal the link is written as would take, a
/// scheme or email written bare before a language. A letter or digit at the end of text is
/// written as it is, as no run comes between it and the link.
pub fn encodes_before<S: AsRef<str>>(document: &Document<S>, id: NodeId, last: char) -> bool {
    last.is_ascii_alphanumeric()
        && before_language(document, id)
        && link_text(document, id)
            .and_then(literal_autolink_prefix)
            .is_some_and(|prefix| prefix != "https://")
}

/// Whether a literal of `text` starts at its start after `last`: a `www.` literal after the
/// punctuation the parser lets one follow, a scheme after anything but a letter, which it would
/// take, an address scheme after anything but a letter or digit, and an email after punctuation
/// that an address does not hold and that no scheme or path reads before one.
fn may_follow(last: char, text: &str) -> bool {
    match literal_autolink_prefix(text) {
        Some("https://") => matches!(last, '(' | '*' | '_' | '[' | ']' | '~'),
        Some("mailto:") => {
            last.is_ascii_punctuation()
                && !matches!(last, '+' | '-' | '.' | '_' | '/' | '\\' | ':' | '@')
        }
        _ if text.contains("://") => !last.is_ascii_alphabetic(),
        _ => !last.is_ascii_alphanumeric(),
    }
}

/// The text of a link whose only child is text.
fn link_text<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> Option<&str> {
    let mut children = document.children(id);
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
    let text = link_text(document, id)?;
    // GFM splits table cells at `|` before parsing autolinks, so a pipe in a cell keeps the resource form.
    (angle_reads_back(text, destination)
        && !(text.contains('|') && state.stack.contains(&ConstructName::TableCell)))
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

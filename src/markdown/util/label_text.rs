// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Whether a label, written as the text of a shortcut or collapsed reference, reads back as that
//! reference's text.
//!
//! A shortcut reference, `[text]`, and a collapsed one, `[text][]`, take their label from their
//! text as written, which the parser matches to a definition after normalizing it, as
//! `normalize_reference_identifier_into` does: whitespace collapsed and case folded, but escapes
//! and character references kept. So the text must be written with a spelling that both reads
//! back as the reference's text and normalizes to its label. The writer's own spelling of the
//! text does where it escapes nothing that the label does not, which `State::reference` checks
//! first. Otherwise the label itself, which is how the source spelled the text of a parsed
//! reference, is the spelling, where it reads back as the text: this module checks that by
//! parsing it.
use crate::{
    stream::{EventKind, Tag, Text},
    Document, NodeIndex, ParseOptions,
};
use alloc::{borrow::Cow, string::String, vec::Vec};

/// Whether `spelling`, written as the text of reference link or image `id`, reads back as the
/// text the document holds, or, with `unwrap`, the text `LineWrapping::Unwrap` writes it as, each
/// text value unwrapped on its own, as the writer writes it, and each soft break a space: `None`
/// where it does not, and otherwise whether it may leave a code span, autolink or HTML open,
/// which what is written after it could close (`OpenLabel`). `spelling` is written in a table
/// cell when `cell` is set, with the cell's pipes escaped.
///
/// The spelling is parsed as the text of a full reference, which a shortcut or collapsed one
/// reads its text as, in the attention that holds `id`, as normalizing unwraps emphasis in
/// emphasis through a link, and compared with the text as parsed and as normalized, as the
/// document may be either. Code spans, autolinks and HTML bind more tightly than brackets, so one
/// that the spelling opens and does not close could take what is written after it, which this
/// does not see: where the spelling holds a backtick or `<`, it is parsed again with what closes
/// each of them after it (`PROBE`), and one that then reads back otherwise leaves one open. This
/// takes time linear in the spelling and the text.
pub(crate) fn reads_back_as_text<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
    unwrap: bool,
) -> Option<bool> {
    let mut expected = Vec::new();
    tokens(document, id, unwrap, &mut expected);
    if !parses_as(document, id, spelling, options, cell, false, &expected) {
        return None;
    }
    Some(
        spelling.contains(['`', '<'])
            && !parses_as(document, id, spelling, options, cell, true, &expected),
    )
}

/// Whether `spelling`, followed by `PROBE` where `probe` is set, parses as the text of `id` that
/// `expected` holds the pieces of (`reads_back_as_text`).
fn parses_as<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
    probe: bool,
    expected: &[Token],
) -> bool {
    let Some(Parsed {
        document: mut parsed,
        block,
        link,
        ..
    }) = parse(document, id, spelling, options, cell, probe)
    else {
        return false;
    };
    let mut actual = Vec::new();
    tokens(&parsed, link, false, &mut actual);
    if actual == expected {
        return true;
    }
    // The attention that holds `id`, outermost last.
    let mut holders = Vec::new();
    let mut ancestor = document.linked(id).parent;
    while let Some(node) = ancestor {
        match &document.linked(node).kind {
            kind @ EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => {
                holders.push(kind.clone());
            }
            EventKind::Start(Tag::Link(_) | Tag::Image(_)) => {}
            _ => break,
        }
        ancestor = document.linked(node).parent;
    }
    // Attention holds phrasing wherever it is, and the options are those it was valid under.
    let mut parent = block;
    for kind in holders.into_iter().rev() {
        parent = parsed
            .append_child(parent, kind)
            .expect("attention holds attention and links");
    }
    if parent != block {
        parsed.detach(link).expect("the link is in its block");
        parsed
            .attach(parent, link, None)
            .expect("attention holds links");
    }
    parsed.normalize();
    actual.clear();
    tokens(&parsed, link, false, &mut actual);
    actual == expected
}

/// The ranges of `spelling` that the parser reads as text or a soft break where it is the text of
/// a full reference like `id`, as `parse` places it: the text of the reference, but not of a link
/// or image in it, such as an autolink, nor code, HTML or a hard break, whose characters have no
/// other spelling. None where the spelling reads as no such reference. One parse, so linear in the
/// spelling.
pub(crate) fn text_ranges<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
) -> Vec<core::ops::Range<usize>> {
    parse(document, id, spelling, options, cell, false).map_or_else(Vec::new, |parsed| {
        let Parsed {
            document: parsed,
            link,
            offset,
            ..
        } = parsed;
        let mut ranges = Vec::new();
        let mut next = parsed.linked(link).first_child;
        while let Some(node) = next {
            let entry = parsed.linked(node);
            match entry.kind {
                EventKind::Text(_) | EventKind::SoftBreak(_) => ranges.push(
                    entry.span.start.saturating_sub(offset).min(spelling.len())
                        ..entry.span.end.saturating_sub(offset).min(spelling.len()),
                ),
                // Attention holds text that has other spellings; a link or image in the text
                // does not, nor does code or HTML, which hold no text.
                EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => {
                    next = entry.first_child;
                    continue;
                }
                _ => {}
            }
            // The next sibling of the node, or of the nearest ancestor below the link that has
            // one.
            let mut at = node;
            next = loop {
                if let Some(sibling) = parsed.linked(at).next_sibling {
                    break Some(sibling);
                }
                match parsed.linked(at).parent {
                    Some(parent) if parent != link => at = parent,
                    _ => break None,
                }
            };
        }
        ranges
    })
}

/// `spelling` parsed as the text of a full reference like `id`, and where it is in the source.
struct Parsed {
    document: Document<String>,
    /// The paragraph or cell, and the reference first in it.
    block: NodeIndex,
    link: NodeIndex,
    /// Where `spelling` starts in the source.
    offset: usize,
}

/// Parse `spelling` as the text of a full reference, a link or an image as `id` is, alone in a
/// paragraph, or in a table cell where `cell` is set, followed by `PROBE` where `probe` is set.
fn parse<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
    probe: bool,
) -> Option<Parsed> {
    let image = matches!(document.linked(id).kind, EventKind::Start(Tag::Image(_)));
    let mut source = String::with_capacity(spelling.len() * 2 + 64);
    if cell {
        source.push_str("| ");
    }
    source.push_str(if image { "![" } else { "[" });
    let offset = source.len();
    source.push_str(spelling);
    source.push_str("][x]");
    if probe {
        source.push_str(PROBE);
        // A backtick run that the spelling leaves open is closed by the next run of its size.
        for size in tick_sizes(spelling) {
            source.push('a');
            source.extend(core::iter::repeat_n('`', size));
        }
    }
    if cell {
        source.push_str(" |\n| - |");
    }
    source.push_str("\n\n[x]: #\n");
    let parsed = Document::parse(source, options)
        .expect("the built-in Markdown producer yields a valid document");
    // The reference first in the paragraph, or in the first cell of the table's head.
    let mut first = Some(NodeIndex::ROOT);
    for _ in 0..if cell { 5 } else { 2 } {
        first = first.and_then(|node| parsed.nodes().children(node).next());
    }
    let link = first.filter(|&node| {
        matches!(
            parsed.linked(node).kind,
            EventKind::Start(Tag::Link(_) | Tag::Image(_))
        )
    })?;
    let block = parsed.linked(link).parent.unwrap();
    Some(Parsed {
        document: parsed,
        block,
        link,
        offset,
    })
}

/// `spelling` with each code span in it written with the value of the code of the text of `id`
/// in its place, between the spelling's own delimiters, or `None` where the spelling does not
/// read as the text of a link that holds as many code spans as the text, or where a value holds
/// a run of its delimiter's size. Where an edit changed a value, the result is not the label once
/// normalized, which the caller checks.
/// The line endings and whitespace in a code span are its content, which a label that
/// normalizing gave a shape that reads back wherever it is written may no longer hold, as where
/// a continuation line's tab becomes four spaces, while what the label normalizes as, with its
/// whitespace collapsed, is the same with the value in it.
pub(crate) fn code_rewritten<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
) -> Option<String> {
    let ours = code_nodes(document, id);
    let parsed = parse(document, id, spelling, options, cell, false)
        .filter(|parsed| code_nodes(&parsed.document, parsed.link).len() == ours.len())?;
    let theirs = code_nodes(&parsed.document, parsed.link);
    let mut result = String::with_capacity(spelling.len());
    let mut cursor = 0;
    for (&our, &their) in ours.iter().zip(&theirs) {
        let EventKind::Code { value, .. } = &document.linked(our).kind else {
            unreachable!("only code is collected")
        };
        let value = value.resolve(document.source()).unwrap();
        // The code is the spelling's, between its brackets.
        let span = parsed.document.linked(their).span.clone();
        let (start, end) = (span.start - parsed.offset, span.end - parsed.offset);
        let written = &spelling[start..end];
        // A language is written before the delimiter.
        let ticks = written.find('`').expect("code is delimited with backticks");
        let size = written[ticks..]
            .bytes()
            .take_while(|&byte| byte == b'`')
            .count();
        if super::scan::marker_runs(value.as_bytes(), b'`').any(|run| run.len() == size) {
            return None;
        }
        result.push_str(&spelling[cursor..start + ticks]);
        let pad = if super::scan::code_padded(value) {
            " "
        } else {
            ""
        };
        result.extend(core::iter::repeat_n('`', size));
        result.push_str(pad);
        if cell {
            result.push_str(&value.replace('|', "\\|"));
        } else {
            result.push_str(value);
        }
        result.push_str(pad);
        result.extend(core::iter::repeat_n('`', size));
        cursor = end;
    }
    result.push_str(&spelling[cursor..]);
    Some(result)
}

/// The sizes of the backtick runs that `spelling`, written as the text of `id`, which reads
/// back as it (`reads_back_as_text`), leaves open, sorted: those that its parse leaves in text,
/// each one less where a backslash escapes its first backtick, and not those in code, HTML or an
/// autolink, which a run after the spelling cannot close. Each is a size that a run written after
/// the spelling in its block would close (`OpenLabel`).
pub(crate) fn open_ticks<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
) -> Vec<usize> {
    let parsed = parse(document, id, spelling, options, cell, false)
        .expect("the spelling reads back as the text of the reference");
    // Where code, HTML and autolinks are in the spelling, in order.
    let mut inert: Vec<core::ops::Range<usize>> = Vec::new();
    for node in parsed.document.nodes().descendants(parsed.link).skip(1) {
        let closed = match &parsed.document.linked(node).kind {
            EventKind::Code { .. } | EventKind::Html { .. } => true,
            EventKind::Start(Tag::Link(_)) => matches!(
                parsed.document.syntax_at(node),
                Some(crate::NodeSyntax::Link {
                    form: crate::LinkForm::Angle
                })
            ),
            _ => false,
        };
        // None holds another, as an autolink holds only text.
        if closed {
            let span = parsed.document.linked(node).span.clone();
            inert.push(span.start - parsed.offset..span.end - parsed.offset);
        }
    }
    let bytes = spelling.as_bytes();
    let mut sizes = Vec::new();
    let mut next = 0;
    for run in super::scan::marker_runs(bytes, b'`') {
        let escaped = bytes[..run.start]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count()
            % 2;
        let start = run.start + escaped;
        while inert.get(next).is_some_and(|span| span.end <= start) {
            next += 1;
        }
        if run.len() > escaped && !inert.get(next).is_some_and(|span| span.start <= start) {
            sizes.push(run.len() - escaped);
        }
    }
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// Escape each pipe after `start` that an even run of backslashes leaves splitting a table cell.
pub(crate) fn escape_table_pipes(output: &mut String, start: usize) {
    let mut position = start;
    while let Some(offset) = memchr::memchr(b'|', &output.as_bytes()[position..]) {
        let pipe = position + offset;
        let backslashes = output.as_bytes()[start..pipe]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count();
        if backslashes % 2 == 0 {
            output.insert(pipe, '\\');
            position = pipe + 2;
        } else {
            position = pipe + 1;
        }
    }
}

/// The spelling of `label` in a table cell as the label of the full reference, or, where
/// `footnote` is its identifier, of the footnote call, whose text is written as `before`, up to
/// the label's `[`, and whether it binds as `label`, or with that identifier, there (#209). A `|`
/// would split the cell, so each is written escaped, as text writes one: with a backslash before
/// each that does not have one, so that a label that holds an escaped pipe as `\|` reads back as
/// itself where the parser keeps the escape, and then, where the parser reads that otherwise,
/// with a backslash before each, which cmark-gfm takes out of a cell before reading it. Neither
/// binds where the parser keeps every escape and the label holds a `|` without one, which no cell
/// then spells, and the first is given. The writer writes the label so, and normalizing makes a
/// reference whose label binds in neither a resource, or its text where nothing binds it. A label
/// without a `|`, as nearly every one is, is written as it is, which binds, without asking.
pub(crate) fn cell_label<'a>(
    before: &str,
    label: &'a str,
    footnote: Option<&str>,
    options: &ParseOptions,
) -> (Cow<'a, str>, bool) {
    if !label.contains('|') {
        return (Cow::Borrowed(label), true);
    }
    let mut parity = String::from(label);
    escape_table_pipes(&mut parity, 0);
    let every = escape_every_pipe(label);
    for spelling in [&parity, &every] {
        if binds_in_cell(
            &alloc::format!("{before}{spelling}]"),
            label,
            footnote,
            options,
        ) {
            return (Cow::Owned(spelling.clone()), true);
        }
    }
    (Cow::Owned(parity), false)
}

/// `label` with a backslash before each `|`, which cmark-gfm takes out of a table cell before it
/// reads the cell's content, so that the label reads back as itself there in a dialect that does
/// so (#209).
pub(crate) fn escape_every_pipe(label: &str) -> String {
    label.replace('|', "\\|")
}

/// Whether `written`, a reference, as written first in a table cell, reads back there as one
/// whose label is `label` once normalized, which a definition of `label` outside the table then
/// binds, or, where `footnote` is the identifier of a footnote call, whether `written` reads back
/// as a call with that identifier, which a footnote definition with it as its label binds: not
/// with the call's label, which may hold whitespace, as a footnote definition's may not. A `|`
/// in a label is written escaped, so as not to split the cell, and whether the escape stays in
/// the label depends on how the dialect reads a cell, which this asks the parser (#209).
pub(crate) fn binds_in_cell(
    written: &str,
    label: &str,
    footnote: Option<&str>,
    options: &ParseOptions,
) -> bool {
    // A definition after another, indented, is one whatever its label starts with, as one after a
    // copy is (contract 2.3).
    let definition = match footnote {
        Some(identifier) => alloc::format!("[^{identifier}]: n"),
        None => alloc::format!("[c]: #\n    [{label}]: #"),
    };
    let source = alloc::format!("| {written} |\n| - |\n\n{definition}\n");
    let parsed = Document::parse(source, options)
        .expect("the built-in Markdown producer yields a valid document");
    let mut first = Some(NodeIndex::ROOT);
    for _ in 0..5 {
        first = first.and_then(|node| parsed.nodes().children(node).next());
    }
    first.is_some_and(|node| match &parsed.linked(node).kind {
        EventKind::FootnoteReference { identifier, .. } => {
            footnote == Some(identifier.resolve(parsed.source()).unwrap())
        }
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
            footnote.is_none()
                && target.reference().is_some_and(|reference| {
                    let mut key = String::new();
                    let mut expected = String::new();
                    crate::util::normalize_identifier::normalize_reference_identifier_into(
                        reference.label.resolve(parsed.source()).unwrap(),
                        &mut key,
                    );
                    crate::util::normalize_identifier::normalize_reference_identifier_into(
                        label,
                        &mut expected,
                    );
                    key == expected
                })
        }
        _ => false,
    })
}

/// The code under `root`, in document order.
fn code_nodes<S: AsRef<str>>(document: &Document<S>, root: NodeIndex) -> Vec<NodeIndex> {
    document
        .nodes()
        .descendants(root)
        .filter(|&node| matches!(document.linked(node).kind, EventKind::Code { .. }))
        .collect()
}

/// Whether `LineWrapping::Unwrap` writes the text of link or image `id` otherwise than it is: as
/// where it holds a soft break, or text with a line ending.
pub(crate) fn unwrapping_changes<S: AsRef<str>>(document: &Document<S>, id: NodeIndex) -> bool {
    document
        .nodes()
        .descendants(id)
        .any(|node| match &document.linked(node).kind {
            EventKind::SoftBreak(_) => true,
            EventKind::Text(value) => value.resolve(document.source()).unwrap().contains('\n'),
            _ => false,
        })
}

/// The sizes of the backtick runs that `spelling` may leave open, sorted: of each run, its size,
/// and one less, as a backslash before it escapes its first backtick.
pub(crate) fn tick_sizes(spelling: &str) -> Vec<usize> {
    let mut sizes = Vec::new();
    for run in super::scan::marker_runs(spelling.as_bytes(), b'`') {
        sizes.push(run.len());
        if run.len() > 1 {
            sizes.push(run.len() - 1);
        }
    }
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// What closes each construct that binds more tightly than brackets and that can run on past a
/// `]`: an autolink, an unquoted, double-quoted or single-quoted attribute value, a declaration, a
/// comment, a processing instruction and CDATA. Each takes the characters of the closers before
/// its own, so the first `>` closes what it can, and none starts with whitespace, which would end
/// an autolink or an unquoted value first.
const PROBE: &str = ">\">'>-->?>]]>";

/// One piece of the text of a link or image, as the round trip compares it: text and soft breaks
/// joined, as `support::fixture::canonical` joins them, and other nodes by their resolved kind.
#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Node(EventKind<'static>),
    End,
}

/// The pieces of the children of `id`, in document order, or, with `unwrap`, of the text that
/// `LineWrapping::Unwrap` writes them as. What writes nothing, as inline HTML without a value and
/// attention that holds nothing else, is no piece, so the text on either side of it is joined.
fn tokens<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    unwrap: bool,
    output: &mut Vec<Token>,
) {
    let source = document.source();
    let mut text = String::new();
    let mut open = Vec::new();
    let mut next = document.linked(id).first_child;
    loop {
        let Some(node) = next else {
            flush(&mut text, output);
            let Some(parent) = open.pop() else {
                break;
            };
            let parent = document.linked(parent);
            if matches!(
                (&parent.kind, output.last()),
                (
                    EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete),
                    Some(Token::Node(EventKind::Start(_)))
                )
            ) {
                output.pop();
                if let Some(Token::Text(before)) =
                    output.pop_if(|token| matches!(token, Token::Text(_)))
                {
                    text = before;
                }
            } else {
                output.push(Token::End);
            }
            next = parent.next_sibling;
            continue;
        };
        let kind = &document.linked(node).kind;
        match kind {
            // Unwrapped, as `LineWrapping::Unwrap` writes them: each text value on its own, and
            // each soft break as a space.
            EventKind::Text(value) if unwrap => text.push_str(
                &crate::markdown::handle::unwrap_soft_line_breaks(value.resolve(source).unwrap()),
            ),
            EventKind::Text(value) => text.push_str(value.resolve(source).unwrap()),
            EventKind::SoftBreak(_) => text.push(if unwrap { ' ' } else { '\n' }),
            // What `State::writes_nothing` leaves out of what is written, by the same rule, as is
            // attention left without pieces, above. The two are one rule once the writer has one
            // list of the children it writes (#574).
            EventKind::Html {
                value,
                block: false,
            } if value.resolve(source).unwrap().is_empty() => {}
            _ => {
                flush(&mut text, output);
                output.push(Token::Node(kind.clone().map_text(|value| {
                    Text::Value(Cow::Owned(String::from(value.resolve(source).unwrap())))
                })));
                if let EventKind::Start(_) = kind {
                    open.push(node);
                    next = document.linked(node).first_child;
                    continue;
                }
            }
        }
        next = document.linked(node).next_sibling;
    }
}

/// End the run of text in `text`, if any, as a piece.
fn flush(text: &mut String, output: &mut Vec<Token>) {
    if !text.is_empty() {
        output.push(Token::Text(core::mem::take(text)));
    }
}

/// Where `spelling`, written as the text of reference link or image `id`, holds a line ending
/// that `LineWrapping::Unwrap` keeps: one in inline HTML, whose value is raw, where one in text
/// or code is a space, as the parser makes a code span's line endings: each one's offset in
/// `spelling`, in order. None where the spelling reads as no such reference. One parse, so linear
/// in the spelling.
pub(crate) fn kept_line_endings<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    spelling: &str,
    options: &ParseOptions,
    cell: bool,
) -> Vec<usize> {
    parse(document, id, spelling, options, cell, false).map_or_else(Vec::new, |parsed| {
        let Parsed {
            document: parsed,
            link,
            offset,
            ..
        } = parsed;
        // The inline HTML, in order, as none holds another.
        let mut html = parsed
            .nodes()
            .descendants(link)
            .filter(|&node| {
                matches!(
                    parsed.linked(node).kind,
                    EventKind::Html { block: false, .. }
                )
            })
            .map(|node| {
                let span = &parsed.linked(node).span;
                span.start.saturating_sub(offset)..span.end.saturating_sub(offset)
            })
            .peekable();
        let mut kept = Vec::new();
        for (at, _) in spelling.match_indices('\n') {
            while html.next_if(|span| span.end <= at).is_some() {}
            if html.peek().is_some_and(|span| span.start <= at) {
                kept.push(at);
            }
        }
        kept
    })
}

/// `label` as `LineWrapping::Unwrap` writes text: each line ending that is no hard break, with the
/// spaces and tabs around it, one space. A hard break, a line ending after two spaces or more, or
/// after a backslash that is not escaped, stays, and with `indent`, the line after it starts with
/// four spaces, so that what unwrapping joins on it, such as `+ a`, starts no block there. A line
/// ending at an offset in `kept`, in inline HTML, which unwrapping keeps (`kept_line_endings`),
/// stays as it is, with the spaces and tabs around it (#625).
pub(crate) fn unwrapped_label<'a>(label: &'a str, indent: bool, kept: &[usize]) -> Cow<'a, str> {
    if !label.contains('\n') {
        return Cow::Borrowed(label);
    }
    let mut result = String::with_capacity(label.len());
    let mut rest = label;
    while let Some(line_ending) = rest.find('\n') {
        if kept.contains(&(label.len() - rest.len() + line_ending)) {
            result.push_str(&rest[..=line_ending]);
            rest = &rest[line_ending + 1..];
            continue;
        }
        let line = &rest[..line_ending];
        // Two spaces or more make a break, as the inline parser reads one.
        let spaces = line.len() - line.trim_end_matches(' ').len() >= 2;
        let backslashes = line.len() - line.trim_end_matches('\\').len();
        if spaces || backslashes % 2 == 1 {
            result.push_str(&rest[..=line_ending]);
            rest = &rest[line_ending + 1..];
            if indent {
                result.push_str("    ");
                rest = rest.trim_start_matches([' ', '\t']);
            }
        } else {
            result.push_str(line.trim_end_matches([' ', '\t']));
            result.push(' ');
            rest = rest[line_ending + 1..].trim_start_matches([' ', '\t']);
        }
    }
    result.push_str(rest);
    Cow::Owned(result)
}

// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026-2027, by Samuel Williams.

//! API.
//!
//! JS equivalent: <https://github.com/syntax-tree/mdast-util-to-markdown/blob/main/lib/index.js>.

// Formatting rules are adapted from `mdast-util-to-markdown`; keep the parser's stricter lints on the surrounding API.
#![allow(clippy::pedantic)]

pub use self::configure::{IndentOptions, LineWrapping, Options};
use self::construct_name::ConstructName;
use self::state::{Info, State};
use crate::stream::{EventKind, Tag};
use crate::{message::Message, Document, NodeIndex, ParseOptions};
use alloc::string::String;

extern crate alloc;
mod attention;
mod configure;
mod construct_name;
mod escape;
mod handle;
mod local;
mod plan;
mod state;
// The writer's tests on trees that are not normalized, moved from the integration tests as they
// are, under their lints (`crate::tests`).
#[cfg(test)]
#[allow(clippy::pedantic)]
mod tests;
pub(crate) use self::{state::Spacing, util::format_link_as_auto_link::angle_reads_back};
mod util;

/// Normalize a Markdown document.
///
/// Parses with the default options ([`ParseOptions::default`]: `CommonMark`, tables, task list items, footnotes, strikethrough, literal autolinks, frontmatter, inline code languages, HTML blocks that continue across blank lines before more HTML, and namespaced tags), then serializes the result with default formatting and soft source line breaks unwrapped. Explicit hard breaks, code content, and block boundaries are preserved. The output uses LF line endings and ends with one when non-empty. Tools that generate Markdown can pass their output through this function to produce exactly what `bake-markdown`'s `markdown:normalize` task writes. Section 5.5 of [the contract](crate::contract) states what the output reads back as.
///
/// ```
/// use base_markdown::normalize_markdown;
///
/// assert_eq!(normalize_markdown("* A wrapped\r\nline.").unwrap(), "- A wrapped line.\n");
/// ```
///
/// # Errors
/// Returns content nested more than 128 levels deep, as for [`to_markdown`].
pub fn normalize_markdown(source: &str) -> Result<String, Message> {
    normalize_markdown_with_options(source, &ParseOptions::default())
}

/// Normalize a Markdown document using explicit parser options.
///
/// Use this for syntax beyond the default options of [`normalize_markdown`], such as single-tilde strikethrough, or to disable individual extensions. The output is serialized as by [`normalize_markdown`].
///
/// # Errors
/// Returns content nested more than 128 levels deep, as for [`to_markdown`].
pub fn normalize_markdown_with_options(
    source: &str,
    parse_options: &ParseOptions,
) -> Result<String, Message> {
    let mut document = Document::parse(source, parse_options)
        .expect("the built-in Markdown parser produces a valid document");
    // Normalized as a session's commit normalizes, which leaves the document exactly its tree,
    // and what normalizing removed behind, never freed (5.5).
    document.open_session();
    document.commit_session(true, true, None);

    to_markdown_with_options(
        &document,
        &Options {
            line_wrapping: LineWrapping::Unwrap,
            ..Options::default()
        },
    )
}

/// Serialize an arena document to Markdown.
///
/// Output is written for the options the document records, [`Document::parse_options`].
/// For example, the writer escapes a table delimiter row in text only when
/// [`crate::ParseOptions::table`] is enabled. Reading with other options may give a
/// different document. Where the writer finds no spelling that reads back under the
/// recorded options, it returns an error.
///
/// The output uses LF line endings. The parser stores every source line ending as LF in node values, so a CR in a value is a character: it is written as `&#xD;` where character references are decoded, such as in text and titles, and as it is in code, HTML and frontmatter, where a parsed value never has one.
///
/// A normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, as [the contract](crate::contract), section 5, states. A document that an editing session gave back after an edit is normalized ([`Editor::commit`](crate::Editor::commit)), as is one built from events, which [`DocumentBuilder::finish`](crate::DocumentBuilder::finish) gives in a session; a parsed one is not, so normalize it first, in a session ([`Editor::normalize`](crate::Editor::normalize)), or through [`normalize_markdown`].
///
/// # Errors
/// Returns invalid formatting options, unsupported syntax metadata, content nested too deeply, or a node that has no spelling under the document's options. Serializing recurses once per level of nesting, so content nested more than 128 levels below the serialized node is an error rather than a stack overflow. Every block and inline node counts one level, including those in an image's text. CommonMark limits an ordered list marker to 9 digits, and a list's start has at most 9, as the parser stores it. An item is written with its number, its [`NodeSyntax::Item`](crate::NodeSyntax::Item), as its source writes it, leading zeros included, or as an edit gave it: `set_syntax` any number of at most 9 digits, and an edit that places an item one more than the item before it, but never past 9 digits; or with its list's start where it has none. The first item's is its list's start. A node that no Markdown reads back as under [`Document::parse_options`] is an error with the rule id `unwritable-node`, whose span is the first such node's and whose reason names it by its `Debug` form, `NodeId(n)`, where `n` counts from 1, as [the contract](crate::contract), section 3.3, lists. For example, a heading ending in a hard break has no spelling because the parser drops that break.
pub fn to_markdown<S: AsRef<str>>(document: &Document<S>) -> Result<String, Message> {
    to_markdown_with_options(document, &Options::default())
}

/// Serialize an arena document with formatting options.
///
/// A normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, as [the contract](crate::contract), section 5, states. A document that an editing session gave back after an edit is normalized ([`Editor::commit`](crate::Editor::commit)), as is one built from events, which [`DocumentBuilder::finish`](crate::DocumentBuilder::finish) gives in a session; a parsed one is not, so normalize it first, in a session ([`Editor::normalize`](crate::Editor::normalize)), or through [`normalize_markdown`].
///
/// # Errors
/// Returns invalid formatting options, unsupported syntax metadata, content nested more than 128 levels deep, or a node without a spelling under the document's options (`unwritable-node`), as for [`to_markdown`].
pub fn to_markdown_with_options<S: AsRef<str>>(
    document: &Document<S>,
    options: &Options,
) -> Result<String, Message> {
    write_node(document, NodeIndex::ROOT, options, false, None).map(|(output, _)| output)
}

/// Whether writing `node`, as
/// [`ResolvedRef::to_markdown_node`](crate::ResolvedRef::to_markdown_node) does, writes each run
/// of attention as its plan chose it, for the tests and fuzz sweeps, which ask it of every
/// normalized tree they write: the plan models every
/// character next to a run, so this holds for a normalized tree, whose round trip the writer
/// guarantees, while a tree that is not normalized is written as best it can, and its runs need
/// not be the plan's (#512). No tree is known to write runs other than its plan's since what
/// writes nothing, as attention without children, is left out of the plan, the runs and the
/// children written, so the check is tested by feeding it runs that do not pair
/// (`runs_that_do_not_pair_are_not_the_plan`); a tree it finds wrong in is a gap to fix.
///
/// # Errors
/// As [`ResolvedRef::to_markdown_node`](crate::ResolvedRef::to_markdown_node).
#[doc(hidden)]
pub fn runs_as_planned<S: AsRef<str>>(
    node: crate::NodeRef<'_, crate::Committed, S>,
    options: &Options,
) -> Result<bool, Message> {
    write_node(node.document(), node.index(), options, true, None).map(|(_, planned)| planned)
}

/// Write `node` of `document`, and whether its runs of attention are the ones their plans chose,
/// where they are checked (`check`), looking its references up with `tree`, the lookup of the
/// tree that holds it, or, where none is given, one made on first use.
pub(crate) fn write_node<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    node: NodeIndex,
    options: &'a Options,
    check: bool,
    tree: Option<crate::bindings::Lookup<'a>>,
) -> Result<(String, bool), Message> {
    write(document, node, options, (check, false), tree)
        .map(|(output, state)| (output, state.runs_planned != Some(false)))
}

/// Check that `block`, a paragraph, heading or table cell of `document`, has a spelling in its
/// place under `options`, as its container writes it after what comes before it, looking its
/// references up with `tree` (`State::enter_place`). The editor asks it of a block that it has
/// just changed, which it puts back if this refuses. A first line that reads as another block is
/// not refused, as the commit gives such a block a leading space (`first_line_reads_as_block`),
/// decided by the maintainer on 2026-12-30.
pub(crate) fn check_in_place<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    block: NodeIndex,
    options: &'a Options,
    tree: crate::bindings::Lookup<'a>,
) -> Result<(), Message> {
    write(document, block, options, (false, true), Some(tree)).map(|_| ())
}

/// Whether `block`, a paragraph, a heading of level 1 or 2 or an inline document of `document`,
/// written in its place (`check_in_place`) under some `Options`, would start with a first line that
/// reads as another block, an HTML block or a link reference definition, which the writer has no
/// spelling for: as where its first child is inline HTML that starts an HTML block, or a link
/// whose text holds the `]:` of a definition in code or inline HTML, which no escape keeps from
/// it (`State::phrasing_in`), looking its references up in `table`. Normalizing, which does not
/// know the options a document will be written with, gives such a block a leading space, which
/// starts its first line with `&#x20;` (`RepairKind::FirstLineReadsAsBlock`), decided by the
/// maintainer on 2026-12-30, so that a committed document writes under every `Options`. Of the
/// options, only `line_wrapping` changes that first line, which `Unwrap` joins to the next, and
/// the quote of titles, which `respell_definition_start` may requote, so each of those is tried.
pub(crate) fn first_line_reads_as_block<S: AsRef<str>>(
    document: &Document<S>,
    block: NodeIndex,
    table: &crate::bindings::Table,
) -> bool {
    for &line_wrapping in &[LineWrapping::Preserve, LineWrapping::Unwrap] {
        for &quote in &['"', '\''] {
            let options = Options {
                line_wrapping,
                quote,
                ..Options::default()
            };
            let tree = Some(crate::bindings::Lookup::Borrowed(table));
            if write_with(document, block, &options, (false, true), tree)
                .1
                .first_line_block
            {
                return true;
            }
        }
    }
    false
}

/// Whether `label`, the label of a full reference, or of an image's where `image`, written in a
/// table cell under `options`, binds as itself there in one of its spellings
/// (`label_text::cell_label`): normalizing makes one whose label binds in none a resource, or its
/// text where nothing binds it.
pub(crate) fn cell_label_binds(label: &str, image: bool, options: &crate::ParseOptions) -> bool {
    let text = if image { "![x][" } else { "[x][" };
    util::label_text::cell_label(text, label, None, options).1
}

/// Write `node` of `document`, as `write_node` does, checking its runs of attention where `check`
/// and writing it as in its place where `place` (`check_in_place`), with the state the write
/// leaves, which the tests read.
fn write<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    node: NodeIndex,
    options: &'a Options,
    flags: (bool, bool),
    tree: Option<crate::bindings::Lookup<'a>>,
) -> Result<(String, State<'a>), Message> {
    let (written, state) = write_with(document, node, options, flags, tree);
    written.map(|output| (output, state))
}

/// Write `node` as `write` does, and give the state the write leaves, written or not.
fn write_with<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    node: NodeIndex,
    options: &'a Options,
    (check, place): (bool, bool),
    tree: Option<crate::bindings::Lookup<'a>>,
) -> (Result<String, Message>, State<'a>) {
    let kind = &document.linked(node).kind;
    let inline = state::is_phrasing(kind);
    let mut state = State::new(options);
    state.parse = document.parse_options().clone();
    state.serialization_root = Some(node);
    // A document outside a session is exactly its tree, in its arena with no freed slot, as a
    // commit leaves it, and as `normalize_markdown`'s session does, so the whole document reads
    // its nodes by their places in the arena; a subtree is sized by its nodes, so that a write
    // takes time in the subtree, not in the rest of the arena, and a session's check of a block
    // in its place (`check_in_place`) in its own, not in what the session left detached. Only a
    // tree that an edit gave or that was built holds what writes nothing, which the writer then
    // looks for, found in the walk over what is written that sizes a subtree's index. For the
    // whole document, a pass over the arena, which is cheaper than a walk, finds whether any node
    // but the root may, as none of a parsed one does. An inline document written in its place is
    // written by normalizing, whose arena still holds what it removed
    // (`first_line_reads_as_block`), so it is sized as a subtree is.
    let holds_nothing = |id: NodeIndex| state::may_write_nothing(document.linked(id));
    if node == NodeIndex::ROOT && !place {
        let arena = document.arena();
        debug_assert_eq!(
            arena.len(),
            document.nodes().descendants(node).count(),
            "a document written whole is exactly its tree"
        );
        state.may_write_nothing = arena
            .live()
            .any(|(_, node)| state::may_write_nothing(node) && node.parent.is_some());
    } else {
        let mut nothing = false;
        state.local = local::Local::subtree(document, node, |id| {
            nothing = nothing || holds_nothing(id);
        });
        state.may_write_nothing = nothing;
    }
    // Unwrapping writes text of spaces and tabs alone as nothing where a run that it writes as one
    // space goes on through it (`State::text_value`).
    state.may_write_nothing |= options.line_wrapping == LineWrapping::Unwrap;
    state.tree = tree;
    state.runs_planned = check.then_some(true);
    // A table cell written on its own is written as in a table, between nothing, as a row writes
    // it, so its content is escaped as there, the whitespace at its edges with it, and the runs
    // of its attention are planned and checked for that.
    let cell = matches!(kind, EventKind::Start(Tag::TableCell { .. }));
    if cell {
        state.enter(ConstructName::TableCell);
        state.enter(ConstructName::Phrasing);
    }
    // A definition whose label starts with `^`, which reads back as a footnote definition at the
    // start of a line, is written only as a continuation line of the definition before it, so it
    // has no spelling alone (#208, #351).
    if state.caret_definition(document, node) {
        state.no_spelling_of(node);
    }
    let info = if cell {
        Info::new("", "")
    } else {
        Info::new("\n", "\n")
    };
    if place {
        state.in_place = true;
        state.enter_place(document, node, &info);
    }
    let written = if inline {
        state.phrasing_root(document, node, &info)
    } else {
        state.handle(document, node, &info)
    };
    let mut result = match written {
        Ok(result) => result,
        Err(message) => return (Err(message), state),
    };
    // Only block output is line-terminated, matching cmark's renderer. An HTML block whose last
    // line is empty ends with that line's line ending, which is not the final one.
    if !inline
        && !result.is_empty()
        && (!result.ends_with('\n')
            || state
                .trailing_html(document, node)
                .is_some_and(|(shape, _)| shape.ends_in_empty_line))
    {
        result.push('\n');
    }
    debug_assert!(
        !state.misfit || state.unwritable.is_some(),
        "a container that no plan fits holds or precedes a block that does not fit"
    );
    if let Some(id) = state.unwritable {
        return (Err(state::unwritable_node(document, id)), state);
    }
    (Ok(result), state)
}

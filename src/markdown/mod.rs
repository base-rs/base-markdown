// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! API.
//!
//! JS equivalent: <https://github.com/syntax-tree/mdast-util-to-markdown/blob/main/lib/index.js>.

// Formatting rules are adapted from `mdast-util-to-markdown`; keep the parser's stricter lints on the surrounding API.
#![allow(clippy::pedantic)]

pub use self::configure::{IndentOptions, LineWrapping, Options};
use self::construct_name::ConstructName;
use self::state::{Info, State};
use crate::stream::{EventKind, Tag};
use crate::{message::Message, Document, NodeId, NodeIndex, ParseOptions};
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
    document.normalize();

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

/// Serialize a document subtree with formatting options, its references bound as `resolution`,
/// the [`Document::resolve`] of its document, binds them.
///
/// The output always uses LF line endings. Non-empty block subtrees end with a line ending; inline (phrasing) subtrees, such as text, emphasis, or a link, are returned without an added line ending.
///
/// A phrasing subtree is written as [`to_markdown`] writes the inline document that holds only it, without the line ending that [`to_markdown`] ends the output with, so it is escaped as a paragraph's content and reads back on its own as that node in a paragraph: text `a ` is written `a&#x20;`, as a paragraph would drop its space. A reference or footnote call reads back so only beside its definition, a soft break, which no paragraph starts or ends with, reads back as text that holds its line ending, and inline HTML that a line holds alone, which starts an HTML block, does not read back, as [the contract](crate::contract), section 3.3, states. A hard break, which no paragraph ends with, and inline code without a value have no spelling on their own, and return `unwritable-node`. So does a definition whose label starts with `^` and would read as a footnote definition's, which is written only as a continuation line of the definition before it. A table cell is written as its content is in a table.
///
/// A normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, as [the contract](crate::contract), section 5, states. A document that an editing session gave back after an edit is normalized ([`Editor::commit`](crate::Editor::commit)), as is one built from events, which [`DocumentBuilder::finish`](crate::DocumentBuilder::finish) gives in a session; a parsed one is not, so normalize it first, in a session ([`Editor::normalize`](crate::Editor::normalize)), or through [`normalize_markdown`].
///
/// # Errors
/// Returns an invalid node index, invalid formatting options, unsupported syntax metadata, content nested more than 128 levels below `node`, or a node without a spelling under the document's options (`unwritable-node`), as for [`to_markdown`]. An item serialized on its own is written with its number ([`crate::NodeSyntax::Item`]), as in its list, which it looks up in constant time.
pub fn to_markdown_node<S: AsRef<str>>(
    resolution: &crate::Resolution<'_, S>,
    node: NodeId,
    options: &Options,
) -> Result<String, Message> {
    let (document, node) = (resolution.document(), node.index());
    let lookup = document.nodes().get(node).map(|_| resolution.lookup(node));
    write_node(document, node, options, false, lookup).map(|(output, _)| output)
}

/// Whether writing `node` of `document`, as [`to_markdown_node`] does, writes each run of
/// attention as its plan chose it, for the tests
/// and fuzz sweeps, which ask it of every normalized tree they write: the plan models every
/// character next to a run, so this holds for a normalized tree, whose round trip the writer
/// guarantees, while a tree that is not normalized is written as best it can, and its runs need
/// not be the plan's (#512). No tree is known to write runs other than its plan's since what
/// writes nothing, as attention without children, is left out of the plan, the runs and the
/// children written, so the check is tested by feeding it runs that do not pair
/// (`runs_that_do_not_pair_are_not_the_plan`); a tree it finds wrong in is a gap to fix.
///
/// # Errors
/// As [`to_markdown_node`].
#[doc(hidden)]
pub fn runs_as_planned<S: AsRef<str>>(
    document: &Document<S>,
    node: NodeId,
    options: &Options,
) -> Result<bool, Message> {
    write_node(document, node.index(), options, true, None).map(|(_, planned)| planned)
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
/// just changed, which it puts back if this refuses.
pub(crate) fn check_in_place<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    block: NodeIndex,
    options: &'a Options,
    tree: crate::bindings::Lookup<'a>,
) -> Result<(), Message> {
    write(document, block, options, (false, true), Some(tree)).map(|_| ())
}

/// Write `node` of `document`, as `write_node` does, checking its runs of attention where `check`
/// and writing it as in its place where `place` (`check_in_place`), with the state the write
/// leaves, which the tests read.
fn write<'a, S: AsRef<str>>(
    document: &'a Document<S>,
    node: NodeIndex,
    options: &'a Options,
    (check, place): (bool, bool),
    tree: Option<crate::bindings::Lookup<'a>>,
) -> Result<(String, State<'a>), Message> {
    if document.nodes().get(node).is_none() {
        return Err(state::invalid_node());
    }
    let kind = &document.linked(node).kind;
    let inline = state::is_phrasing(kind);
    let mut state = State::new(options);
    state.parse = document.parse_options().clone();
    state.serialization_root = Some(node);
    // The whole document reads nodes from all of the arena, where at most half of its slots are
    // tombstones, as in a parsed document; a subtree, or a document whose commits and
    // normalizing freed more, is sized by its nodes, so that a write takes time in the tree, not
    // in what sessions freed. Only a tree that an edit gave or that was built holds what writes
    // nothing, which the writer then looks for, found in the walk over what is written that
    // sizes a subtree's index, so that nodes the tree does not hold, such as detached ones, do
    // not count. For the whole document read from the arena, a pass over it, which is cheaper
    // than a walk, finds whether any node with a parent may, as none of a parsed one does, and
    // only then the walk over the document decides: what an edit detached, which is left without
    // a parent, leaves the filter off without it.
    let holds_nothing = |id: NodeIndex| state::may_write_nothing(document.linked(id));
    let arena = document.arena();
    if node != NodeIndex::ROOT || arena.len() > 2 * arena.live_len() {
        let mut nothing = false;
        state.local = local::Local::subtree(document, node, |id| {
            nothing = nothing || holds_nothing(id);
        });
        state.may_write_nothing = nothing;
    } else {
        state.may_write_nothing = document
            .arena()
            .live()
            .any(|(_, node)| state::may_write_nothing(node) && node.parent.is_some())
            && document.nodes().descendants(node).any(holds_nothing);
    }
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
    let mut result = if inline {
        state.phrasing_root(document, node, &info)?
    } else {
        state.handle(document, node, &info)?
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
        return Err(state::unwritable_node(document, id));
    }
    Ok((result, state))
}

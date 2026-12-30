// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A source-backed arena document and its incremental pull consumer.
use crate::node_ref::Brand;
use crate::stream::{Event, EventKind, Resolved, StreamError, Target, Text};
use crate::{
    markdown::{angle_reads_back, Spacing},
    stream::{Tag, TagKind},
    Committed, Editor, NodeRef, NodeSyntax, Resolution, Session,
};
use alloc::{borrow::Cow, collections::BTreeSet, string::String, vec::Vec};
use core::{marker::PhantomData, num::NonZeroUsize, ops::Range};

pub(crate) use arena::{Arena, Nodes, Preorder, Siblings};
pub(crate) use node_table::NodeTable;

mod arena;
mod attention;
#[cfg(test)]
mod edit_tests;
mod insert;
mod node_table;
mod repairs;
mod spellings;
pub use insert::{InsertOptions, Inserted};
pub use repairs::{Repair, RepairClass, RepairKind, Report};

/// An index into a document's contiguous node arena, stable for the editing session whose brand
/// `'id` it carries, which alone gives and takes it ([`Document::edit`]), and which its commit
/// numbers anew.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeId<'id>(NodeIndex, Brand<'id>);

impl NodeId<'_> {
    pub(crate) fn new(index: NodeIndex) -> Self {
        Self(index, PhantomData)
    }
    pub(crate) fn index(self) -> NodeIndex {
        self.0
    }
}

// As its index formats, in the form that contract 5.3 names (`NodeIndex`).
impl core::fmt::Debug for NodeId<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

// The index of a node's slot in the arena, which the arena's links and the crate's own code hold.
// Only the public API gives and takes a `NodeId`, which wraps it. Both format as `NodeId(n)`,
// where `n` counts from 1: a writing error names its node so (contract 5.3), and the `Debug` of a
// `Node` or a `Document` shows its links so.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct NodeIndex(NonZeroUsize);

impl NodeIndex {
    // The document's root, which is always the first slot.
    pub(crate) const ROOT: NodeIndex = NodeIndex(NonZeroUsize::MIN);

    #[inline]
    pub(crate) fn new(index: usize) -> Self {
        Self(NonZeroUsize::new(index + 1).expect("an arena index cannot reach usize::MAX"))
    }
    #[inline]
    pub(crate) fn index(self) -> usize {
        self.0.get() - 1
    }
}

impl core::fmt::Debug for NodeIndex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("NodeId").field(&self.0).finish()
    }
}

/// A semantic AST node. Child and sibling lists use arena indices, not heap objects.
#[derive(Clone, Debug)]
pub struct Node {
    /// Node meaning. Container nodes store their start tag.
    pub kind: EventKind<'static>,
    /// Source provenance, which remains unchanged when a value is edited.
    pub span: Range<usize>,
    // The links, which the crate's code reads as they are, and only the `document` module's code
    // changes, as only it holds the arena mutably.
    pub(crate) parent: Option<NodeIndex>,
    pub(crate) first_child: Option<NodeIndex>,
    pub(crate) next_sibling: Option<NodeIndex>,
    // The previous sibling, or, for a first child, its parent's last child, so that finding the
    // sibling before a node or the last child of a parent takes constant time. `None` for a node
    // without a parent. It is derived from the other links.
    pub(crate) previous: Option<NodeIndex>,
}

impl Node {
    /// What a freed node's slot holds: a node of an end tag, which no live node is, as a node
    /// stores a container's start, and no edit stores an end.
    pub(crate) const TOMBSTONE: Node = Node {
        kind: EventKind::End(TagKind::Document),
        span: 0..0,
        parent: None,
        first_child: None,
        next_sibling: None,
        previous: None,
    };

    /// Whether this is a freed node's tombstone ([`Node::TOMBSTONE`]).
    #[inline]
    pub(crate) fn is_tombstone(&self) -> bool {
        matches!(self.kind, EventKind::End(_))
    }
}

/// The result of one bounded AST-building operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildProgress {
    /// The event budget was consumed; more input may remain.
    Pending,
    /// The iterator ended with a balanced document.
    Complete,
}

/// An incremental consumer that pulls events directly into an arena.
#[derive(Debug, Default)]
pub struct DocumentBuilder {
    nodes: Arena,
    open: Vec<NodeIndex>,
    // Only the active container needs a tail. Opening a child resets it; closing that child makes the child the parent's new tail.
    last_child: Option<NodeIndex>,
    complete: bool,
    failed: bool,
    // The options that the document is valid under, which it records.
    options: crate::ParseOptions,
    // The slots of the links and images given with their resolved targets, which the document
    // stores as names where they read so (`Document::store_resolved`), collected as they are
    // appended.
    resolved: Vec<usize>,
}

impl DocumentBuilder {
    /// Create an empty builder of a document with [`ParseOptions::default`][crate::ParseOptions::default]. It does not borrow or own the parser's source.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an empty builder of a document with `options`, which it records as
    /// [`Document::parse_options`]: each event must be one that a parse with them could produce,
    /// so a construct that they turn off, or a value only other options read, such as an inline
    /// code language without [`ParseOptions::inline_code_info`][crate::ParseOptions::inline_code_info],
    /// is rejected. Give the options the events were parsed with.
    pub fn with_options(options: crate::ParseOptions) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    /// Reserve arena and open-container capacity for allocation reuse.
    pub fn with_capacity(nodes: usize, depth: usize) -> Self {
        Self {
            nodes: Arena::with_capacity(nodes),
            open: Vec::with_capacity(depth),
            ..Self::default()
        }
    }

    /// Pull up to `budget` events, retaining construction state between calls.
    /// A zero budget does no work. Reaching the exact budget does not probe the iterator for another event.
    ///
    /// # Errors
    /// Returns parser errors, [`StreamError::Unbalanced`] for malformed streams, [`StreamError::InvalidNesting`] for a node that its parent cannot hold, and [`StreamError::InvalidValue`] for an invalid value or one that the builder's options do not read ([`DocumentBuilder::with_options`]). A failed builder cannot be finished.
    pub fn consume<'a>(
        &mut self,
        events: &mut impl Iterator<Item = Result<Event<'a>, StreamError>>,
        budget: usize,
    ) -> Result<BuildProgress, StreamError> {
        if self.failed {
            return Err(StreamError::Unbalanced);
        }
        if self.complete {
            return Ok(BuildProgress::Complete);
        }
        for _ in 0..budget {
            let event = match events.next() {
                Some(Ok(event)) => event,
                Some(Err(error)) => {
                    self.failed = true;
                    return Err(error);
                }
                None => {
                    if !self.open.is_empty() || self.nodes.is_empty() {
                        self.failed = true;
                        return Err(StreamError::Unbalanced);
                    }
                    self.complete = true;
                    return Ok(BuildProgress::Complete);
                }
            };
            let event = Event {
                kind: event.kind.map_text(Text::owned),
                span: event.span,
            };
            if let Err(error) = self.append(event, true) {
                self.failed = true;
                return Err(error);
            }
        }
        Ok(BuildProgress::Pending)
    }

    // A builder of all the events of the built-in parser, which are `'static` and valid by
    // construction, so they are appended as they are, and checked when `check` is set, as its
    // callers set it in debug builds (#212).
    fn parsed(
        options: crate::ParseOptions,
        events: impl Iterator<Item = Result<Event<'static>, StreamError>>,
        check: bool,
    ) -> Self {
        let mut builder = Self::with_options(options);
        for event in events {
            let event = event.expect("the built-in Markdown producer yields no errors");
            builder
                .append(event, check)
                .expect("the built-in Markdown producer yields a valid, balanced stream");
        }
        debug_assert!(builder.open.is_empty() && !builder.nodes.is_empty());
        builder.complete = true;
        builder
    }

    // Append `event`, checking it when `check` is set: always for other producers, and for the
    // built-in parser in debug builds, which tests and fuzzing run, as #212 checks its values.
    // The build profile is a value its callers pass, so both profiles compile, lint and cover
    // the same code, and a test builds as a release build does.
    fn append(&mut self, event: Event<'static>, check: bool) -> Result<(), StreamError> {
        if check {
            self.check(&event)?;
        }
        if let EventKind::End(kind) = event.kind {
            let id = self.open.pop().ok_or(StreamError::Unbalanced)?;
            let node = &mut self.nodes[id.index()];
            if !matches!(&node.kind, EventKind::Start(tag) if tag.kind() == kind) {
                return Err(StreamError::Unbalanced);
            }
            if event.span.end < node.span.end {
                return Err(StreamError::InvalidRange);
            }
            node.span.end = event.span.end;
            // The first child leads to the last, which is only known once the container closes.
            if let (Some(first), Some(last)) = (node.first_child, self.last_child) {
                self.nodes[first.index()].previous = Some(last);
            }
            self.last_child = Some(id);
            return Ok(());
        }
        let id = NodeIndex::new(self.nodes.len());
        let parent = self.open.last().copied();
        let start = matches!(event.kind, EventKind::Start(_));
        if matches!(
            event.kind,
            EventKind::Start(Tag::Link(Target::Resolved(_)) | Tag::Image(Target::Resolved(_)))
        ) {
            self.resolved.push(id.index());
        }
        self.nodes.push(Node {
            kind: event.kind,
            span: event.span,
            parent,
            first_child: None,
            next_sibling: None,
            previous: self.last_child,
        });
        if let Some(parent) = parent {
            if let Some(previous) = self.last_child {
                self.nodes[previous.index()].next_sibling = Some(id);
            } else {
                self.nodes[parent.index()].first_child = Some(id);
            }
        }
        self.last_child = if start { None } else { Some(id) };
        if start {
            self.open.push(id);
        }
        Ok(())
    }

    // Whether `event` has a valid value and, unless it is an end, can go where it would be
    // appended.
    fn check(&self, event: &Event<'static>) -> Result<(), StreamError> {
        event.validate(None, Some(&self.options))?;
        if matches!(event.kind, EventKind::End(_)) {
            return Ok(());
        }
        if let Some(&parent) = self.open.last() {
            // A nested document start is a node of the root class, which nothing holds.
            let node = &self.nodes[parent.index()];
            let EventKind::Start(tag) = &node.kind else {
                unreachable!("only containers are open")
            };
            let first = node
                .first_child
                .map(|first| &self.nodes[first.index()].kind);
            if !event.kind.nests_in(tag, first) {
                return Err(StreamError::InvalidNesting);
            }
        } else if !self.nodes.is_empty()
            || !matches!(&event.kind, EventKind::Start(tag) if tag.kind() == TagKind::Document)
        {
            return Err(StreamError::Unbalanced);
        }
        Ok(())
    }

    /// Attach the original source after the stream has ended, and give `edit` the document in an
    /// editing session whose edits are for `options`, the options it will be written with, as
    /// [`Document::edit`] does, returning what `edit` returns. The buffer is moved, not copied.
    /// Every node of the tree is one the builder made, so the session counts as changed, and
    /// [`Editor::commit`] settles the whole tree, normalizing it, as a producer's events need not
    /// give a normalized tree; until the commit, the session's view reads the tree as the events
    /// gave it. A document built from the events of [`EventParser`] or [`IncrementalParser`] keeps
    /// their meaning, but its commit may write it otherwise than its source, which
    /// [`Document::parse`] keeps (`design/spelling.md`, *Step 1*).
    ///
    /// ```
    /// use base_markdown::{DocumentBuilder, EventParser, MarkdownOptions, ParseOptions};
    ///
    /// let options = ParseOptions::default();
    /// let mut builder = DocumentBuilder::with_options(options.clone());
    /// builder
    ///     .consume(&mut EventParser::new("*a*\n", &options), usize::MAX)
    ///     .unwrap();
    /// let finished = builder.finish("*a*\n", MarkdownOptions::default(), |editor| editor.commit());
    /// let document = finished.unwrap();
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "*a*\n");
    /// ```
    ///
    /// [`EventParser`]: crate::EventParser
    /// [`IncrementalParser`]: crate::IncrementalParser
    ///
    /// # Errors
    /// Returns [`StreamError::Unbalanced`] if consumption failed or has not reached EOF, or [`StreamError::InvalidRange`] for invalid source-backed values, without running `edit`.
    pub fn finish<S: AsRef<str>, R>(
        self,
        source: S,
        options: crate::MarkdownOptions,
        edit: impl for<'id> FnOnce(Editor<'id, S>) -> R,
    ) -> Result<R, StreamError> {
        Ok(edit(Editor::built(self.build(source, true)?, options)))
    }

    // Finish a document, checking each node's span and values against the source when `check` is
    // set: always for other producers, whose offsets can be anything, and whose events come
    // before the source does, so that this is the first point at which they can be checked; and
    // for the built-in parser in debug builds, which tests and fuzzing run, where a parser that
    // gives an invalid one fails as any producer does. Its spans and values are valid by
    // construction, so a release build trusts them as its output, and finishes the document
    // without a walk over the arena it has just built (#212). It checks only that the source
    // still has the length the parser read, the root's span: a source whose text changes
    // between calls, which `Document` rules out, would leave spans that point past its end.
    fn build<S: AsRef<str>>(self, source: S, check: bool) -> Result<Document<S>, StreamError> {
        if self.failed || !self.complete {
            return Err(StreamError::Unbalanced);
        }
        let mut document = Document {
            source,
            nodes: self.nodes,
            syntax: spellings::Spellings::default(),
            options: self.options,
        };
        if check {
            let source = document.source.as_ref();
            for (_, node) in document.nodes.live() {
                if node.span.start > node.span.end || source.get(node.span.clone()).is_none() {
                    return Err(StreamError::InvalidRange);
                }
                node.kind.validate(Some(source), Some(&document.options))?;
            }
            document
                .syntax
                .number_items(document.nodes.view(), document.source.as_ref());
        } else if document.nodes[0].span.end != document.source.as_ref().len() {
            return Err(StreamError::InvalidRange);
        }
        document.store_resolved(&self.resolved);
        Ok(document)
    }

    /// Number of nodes constructed so far; useful when selecting the next work budget.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    /// Whether no nodes have been constructed.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// An owned source buffer and a direct semantic AST.
///
/// A document is read here and edited in a session: [`Document::edit`] moves it into an
/// [`Editor`](crate::Editor), whose [`Editor::commit`](crate::Editor::commit) gives it back.
/// Outside a session it is exactly its tree, the nodes its root reaches, with no freed slot
/// (contract 1.1), and it has no mutator:
///
/// ```compile_fail,E0624
/// use base_markdown::{Document, ParseOptions};
///
/// let mut document = Document::parse("a\n", &ParseOptions::default()).unwrap();
/// document.normalize();
/// ```
///
///
/// [The contract](crate::contract) states what a document holds and what normalizing, writing and rendering it guarantee.
///
/// The source `S` must give the same text from `as_ref` on every call: a document is parsed from
/// the text of one call and resolves its spans and values against the text of later ones, and a
/// parsed document's spans and values are trusted as the parser's output in release builds
/// (#212), so a source that gives other text later leaves spans and values that do not resolve
/// to what was parsed. [`Document::parse`] refuses one whose text has another length by then.
#[derive(Clone, Debug)]
pub struct Document<S = String> {
    source: S,
    nodes: Arena,
    syntax: spellings::Spellings,
    // The options the document is valid under: what some parse with them could produce.
    options: crate::ParseOptions,
}

impl<S: AsRef<str>> Document<S> {
    /// Parse an owned or borrowed UTF-8 buffer into an arena document, which records `options`
    /// as its [`Document::parse_options`].
    ///
    /// The spans and values the parser gives, as text and labels, are trusted as its own output,
    /// which is valid by construction, and checked only in debug builds, where a parser that gave a
    /// value invalid on its own would panic, and one that gave a span or value that the source
    /// shows invalid returns the error [`DocumentBuilder::finish`] would; the builder and every
    /// edit check them in any build.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidRange`] where `source` gives text of another length on a
    /// later call of `as_ref` than on the first, which the source's contract rules out
    /// ([`Document`]); built-in Markdown parsing has no syntax errors.
    pub fn parse(source: S, options: &crate::ParseOptions) -> Result<Self, StreamError> {
        let events = crate::EventParser::new(source.as_ref(), options).names();
        let document = DocumentBuilder::parsed(options.clone(), events, cfg!(debug_assertions))
            .build(source, cfg!(debug_assertions))?;
        // The parser numbers each item in its source, so building it numbered none, and a parsed
        // document holds no explicit spelling.
        debug_assert!(document.syntax.is_empty(), "a parsed item has a number");
        Ok(document)
    }

    /// The options the document is valid under, which it records: every node is one that a parse
    /// with them could produce in its place. [`Document::parse`] records the options it parses
    /// with, and [`DocumentBuilder::with_options`] those it is given. Edits keep the document valid
    /// under them, [`ResolvedRef::parse_children`](crate::ResolvedRef::parse_children) reads with
    /// them, and [`Editor::insert_from`](crate::Editor::insert_from) and
    /// [`Editor::replace_heading_section`](crate::Editor::replace_heading_section) check each copy
    /// against them.
    pub fn parse_options(&self) -> &crate::ParseOptions {
        &self.options
    }

    // The edit behind `Editor::set_parse_options`, which documents it.
    pub(crate) fn set_parse_options(
        &mut self,
        options: crate::ParseOptions,
    ) -> Result<(), StreamError> {
        let source = self.source.as_ref();
        // Options affect values. Check every node: the document's tree, and each tree that the
        // session left detached, which its list holds once compacted, never the arena.
        self.nodes.compact_unlinked();
        let roots = core::iter::once(NodeIndex::ROOT).chain(self.nodes.listed().iter().copied());
        for root in roots {
            for id in self.nodes().descendants(root) {
                self.nodes[id.index()]
                    .kind
                    .validate(Some(source), Some(&options))?;
            }
        }
        self.options = options;
        Ok(())
    }

    // Parse a fragment of a document whose references and footnote calls are bound by the
    // definitions `outside` it too.
    fn parse_fragment(
        source: S,
        options: &crate::ParseOptions,
        outside: &mut dyn crate::definitions::Outside,
    ) -> Self {
        let text = source.as_ref();
        let definitions = crate::definitions::Definitions::outside(outside);
        let (blocks, definitions) =
            crate::block_parser::Blocks::default().prepare(text, options, definitions);
        let raw = crate::util::line_ending::needs_normalizing(text);
        let events =
            crate::EventParser::from_blocks(text, options, blocks, definitions, raw).names();
        DocumentBuilder::parsed(options.clone(), events, cfg!(debug_assertions))
            .build(source, cfg!(debug_assertions))
            .expect("the built-in Markdown producer yields a valid document")
    }

    /// The immutable source buffer.
    pub fn source(&self) -> &str {
        self.source.as_ref()
    }
    /// The arena, a slot for each node, by its ID: outside a session, each of the tree's, and in a
    /// session, each it made too, a node or, once freed, a tombstone.
    pub(crate) fn arena(&self) -> &Arena {
        &self.nodes
    }
    /// The node that `id` names, which a link or a walk of a tree led to, so is live: only debug
    /// builds check.
    #[inline]
    pub(crate) fn linked(&self, id: NodeIndex) -> &Node {
        &self.nodes[id.index()]
    }
    /// Every arena slot, in the order of the IDs, each its node or `None` for a freed node, for
    /// tests and measurements of what is allocated: outside a session, each of the tree's nodes,
    /// in document order, as a parse leaves them and a commit keeps them, with no freed slot.
    #[doc(hidden)]
    pub fn slots(&self) -> impl ExactSizeIterator<Item = Option<&Node>> + '_ {
        self.nodes.slots()
    }
    /// The document's root, whose reads walk its tree ([`NodeRef`]). A finished document always
    /// has exactly one root.
    pub fn root(&self) -> NodeRef<'_, Committed, S> {
        NodeRef::new(self, NodeIndex::ROOT)
    }
    /// The arena's slots, read by index, as the crate's code reads the tree.
    #[inline]
    pub(crate) fn nodes(&self) -> Nodes<'_> {
        self.nodes.view()
    }

    // The edit behind `Editor::set_kind`, which documents it.
    pub(crate) fn set_kind(
        &mut self,
        id: NodeIndex,
        kind: EventKind<'static>,
    ) -> Result<(), StreamError> {
        let kind = stored(kind);
        kind.validate(Some(self.source()), Some(&self.options))?;
        let node = self.nodes.get(id).ok_or(StreamError::InvalidRange)?;
        if !interchangeable(&node.kind, &kind) {
            return Err(StreamError::InvalidNesting);
        }
        // Frontmatter makes a root hold blocks, so an inline root cannot take it.
        if let (EventKind::Start(tag), Some(first)) = (&kind, node.first_child) {
            if !self.nodes[first.index()].kind.nests_in(tag, None) {
                return Err(StreamError::InvalidNesting);
            }
        }
        self.nodes[id.index()].kind = kind;
        // An item keeps its number, and its new kind records its spread.
        if id != NodeIndex::ROOT
            && !matches!(
                self.nodes[id.index()].kind,
                EventKind::Start(Tag::Item { .. })
            )
        {
            self.syntax.set(id, spellings::Spelling::Nothing);
        }
        Ok(())
    }

    // The edit behind `Editor::set_text`, which documents it.
    pub(crate) fn set_text(
        &mut self,
        id: NodeIndex,
        value: impl Into<String>,
    ) -> Result<(), StreamError> {
        let node = self.nodes.get(id).ok_or(StreamError::InvalidRange)?;
        let value = Text::Value(Cow::Owned(value.into()));
        let kind = match node.kind {
            EventKind::Text(_) => EventKind::Text(value),
            EventKind::SoftBreak(_) => EventKind::SoftBreak(value),
            _ => return Err(StreamError::InvalidRange),
        };
        kind.validate(Some(self.source.as_ref()), Some(&self.options))?;
        self.nodes[id.index()].kind = kind;
        Ok(())
    }

    /// The body of the document's frontmatter, without its fences, or `None` when it has none.
    /// The body is the lines between the fences, each with its line ending, so `---\na\n---` has
    /// the body `a\n`, `---\n\n---` the body `\n`, and `---\n---` an empty one.
    /// It is [`Tag::Document`]'s `frontmatter`; its fences and info are the root's
    /// [`NodeSyntax::Frontmatter`].
    pub fn frontmatter(&self) -> Option<&str> {
        match &self.nodes[NodeIndex::ROOT.index()].kind {
            EventKind::Start(Tag::Document {
                frontmatter: Some(value),
                ..
            }) => Some(
                value
                    .resolve(self.source())
                    .expect("document text is validated"),
            ),
            _ => None,
        }
    }

    /// Traverse without a heap-allocated traversal stack or cloned owned strings.
    pub fn events(&self) -> DocumentEvents<'_, S> {
        DocumentEvents::new(self, NodeIndex::ROOT, None)
    }

    /// The bindings of the document's references, in each of its trees: a [`Resolution`], which
    /// the queries that need bindings are methods of, built in one walk of the document's tree,
    /// which is all of it outside an editing session, and, through a session's view, of each tree
    /// that the session detached, never of the arena. It borrows the document, so the document
    /// cannot move into an editing session while it lives, and a resolution cannot be stale.
    ///
    /// ```compile_fail,E0505
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("[a]\n\n[a]: /u\n".to_owned(), &ParseOptions::default()).unwrap();
    /// let resolution = document.resolve();
    /// // A session takes the document, which the resolution borrows.
    /// let document = document.edit(MarkdownOptions::default(), |editor| editor.commit());
    /// resolution.definition("a");
    /// ```
    pub fn resolve(&self) -> Resolution<'_, S> {
        Resolution::new(self)
    }

    // What a lookup of this document reads.
    pub(crate) fn context(&self) -> crate::bindings::Context<'_> {
        crate::bindings::Context {
            source: self.source(),
            nodes: &self.nodes,
            root: NodeIndex::ROOT,
        }
    }

    // Store each resolved reference that a builder was given, at `resolved` in the arena, by its
    // name when its label binds to a definition in this document with the destination and title
    // it was resolved to, and otherwise as a resource to them, so that it keeps its meaning
    // whatever the definitions it was built with.
    fn store_resolved(&mut self, resolved: &[usize]) {
        if resolved.is_empty() {
            return;
        }
        let source = self.source.as_ref();
        let names: Vec<bool> = {
            let nodes = &self.nodes;
            let cx = self.context();
            let lookup = crate::bindings::Lookup::new(cx, NodeIndex::ROOT);
            let mut scratch = crate::bindings::Scratch::default();
            resolved
                .iter()
                .map(|&index| {
                    let EventKind::Start(
                        Tag::Link(Target::Resolved(target)) | Tag::Image(Target::Resolved(target)),
                    ) = &nodes[index].kind
                    else {
                        unreachable!("only resolved references are stored")
                    };
                    lookup
                        .definition(cx, text(&target.reference.label, source), &mut scratch)
                        .is_some_and(|definition| {
                            let (destination, title) =
                                crate::bindings::definition_target(nodes.view(), definition);
                            text(destination, source) == text(&target.destination, source)
                                && title.map(|title| text(title, source))
                                    == target.title.as_ref().map(|title| text(title, source))
                        })
                })
                .collect()
        };
        for (&index, name) in resolved.iter().zip(names) {
            let EventKind::Start(Tag::Link(target) | Tag::Image(target)) =
                &mut self.nodes[index].kind
            else {
                unreachable!("only resolved references are stored")
            };
            let placeholder = Target::Resource {
                destination: Text::Literal(""),
                title: None,
            };
            *target = match core::mem::replace(target, placeholder) {
                Target::Resolved(resolved) if name => {
                    Target::Reference(alloc::boxed::Box::new(resolved.reference))
                }
                target => target.resource(),
            };
        }
    }
}

// Whether `kind` is a definition or footnote definition.
fn defines(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}

// `kind` as a document stores it: a resolved reference as a resource to where it leads, as the
// definitions of the document it is put in may lead elsewhere, and anything else as it is.
fn stored(kind: EventKind<'static>) -> EventKind<'static> {
    match kind {
        EventKind::Start(Tag::Link(target)) => EventKind::Start(Tag::Link(target.resource())),
        EventKind::Start(Tag::Image(target)) => EventKind::Start(Tag::Image(target.resource())),
        kind => kind,
    }
}

// Whether a document can store `kind` as it is: not a resolved reference.
#[cfg(any(debug_assertions, test))]
fn storable(kind: &EventKind<'_>) -> Result<(), StreamError> {
    match kind {
        EventKind::Start(Tag::Link(Target::Resolved(_)) | Tag::Image(Target::Resolved(_))) => {
            Err(StreamError::InvalidValue)
        }
        _ => Ok(()),
    }
}

// What `render_node` renders of the footnote definitions around a subtree: those appended after
// it, in order, and, sorted, the copies left out and the bindings whose calls are given as text.
#[derive(Default)]
struct FootnoteNotes {
    appended: Vec<NodeIndex>,
    skipped: Vec<NodeIndex>,
    as_text: Vec<NodeIndex>,
}

/// A pull traversal over the arena's parent/child/sibling links. It allocates nothing, except that
/// at the first reference or footnote call it meets it builds the bindings of the tree that holds
/// what it traverses, in one pass, to give each bound reference as
/// [`crate::stream::Target::Resolved`], with the destination and title of its definition, as the
/// parser's events do. A reference or footnote call that nothing binds is given as the text it
/// renders and reads back as, which [`Editor::normalize`](crate::Editor::normalize) makes it: an
/// unbound reference as text of its opening bracket, its children's events and text of what follows
/// them, with its label for a full reference, and an unbound footnote call as text of its call.
pub struct DocumentEvents<'a, S> {
    document: &'a Document<S>,
    current: Option<NodeIndex>,
    root: NodeIndex,
    closing: bool,
    names: Names<'a>,
    // Nodes below the root left out with what they hold, sorted.
    skipped: &'a [NodeIndex],
    // Footnote definitions whose calls are given as text, as unbound ones are, sorted.
    as_text: &'a [NodeIndex],
}

// What a traversal knows of the references and footnote calls it meets.
#[derive(Default)]
struct Names<'a> {
    // Where the tree that holds the traversal looks bindings up: the one given, or one built at
    // the first reference or footnote call for the tree under the traversal's root.
    lookup: Option<crate::bindings::Lookup<'a>>,
    scratch: crate::bindings::Scratch,
    // Whether each reference open in the traversal is unbound, innermost last.
    open: Vec<bool>,
}

// Borrow values rather than cloning Cow::Owned strings. Structural metadata has no owned storage.
fn borrow_kind<'a>(kind: &'a EventKind<'_>) -> EventKind<'a> {
    match kind {
        EventKind::Start(tag) => {
            let tag = match tag {
                crate::stream::Tag::Link(target) => crate::stream::Tag::Link(target.borrowed()),
                crate::stream::Tag::Image(target) => crate::stream::Tag::Image(target.borrowed()),
                crate::stream::Tag::FootnoteDefinition { identifier, label } => {
                    crate::stream::Tag::FootnoteDefinition {
                        identifier: identifier.borrowed(),
                        label: label.as_ref().map(Text::borrowed),
                    }
                }
                crate::stream::Tag::Document {
                    line_ending,
                    frontmatter,
                } => crate::stream::Tag::Document {
                    line_ending: line_ending.clone(),
                    frontmatter: frontmatter.as_ref().map(Text::borrowed),
                },
                _ => tag.clone(),
            };
            EventKind::Start(tag)
        }
        EventKind::Text(value) => EventKind::Text(value.borrowed()),
        EventKind::SoftBreak(value) => EventKind::SoftBreak(value.borrowed()),
        EventKind::Separator { value, conditional } => EventKind::Separator {
            value: value.borrowed(),
            conditional: *conditional,
        },
        EventKind::Code { value, language } => EventKind::Code {
            value: value.borrowed(),
            language: language.as_ref().map(Text::borrowed),
        },
        EventKind::CodeBlock {
            value,
            info,
            fence,
            unclosed,
        } => EventKind::CodeBlock {
            value: value.borrowed(),
            info: info.as_ref().map(Text::borrowed),
            fence: *fence,
            unclosed: *unclosed,
        },
        EventKind::Html { value, block } => EventKind::Html {
            value: value.borrowed(),
            block: *block,
        },
        EventKind::Definition {
            label,
            destination,
            title,
        } => EventKind::Definition {
            label: label.borrowed(),
            destination: destination.borrowed(),
            title: title.as_ref().map(Text::borrowed),
        },
        EventKind::FootnoteReference { identifier, label } => EventKind::FootnoteReference {
            identifier: identifier.borrowed(),
            label: label.as_ref().map(Text::borrowed),
        },
        _ => kind.clone(),
    }
}

impl<'a, S: AsRef<str>> DocumentEvents<'a, S> {
    // The events of the subtree under `root`, a live node, looking references up with `lookup`,
    // that of the tree that holds it, or, where none is given, one of the tree under `root`,
    // which is a tree's root.
    fn new(
        document: &'a Document<S>,
        root: NodeIndex,
        lookup: Option<crate::bindings::Lookup<'a>>,
    ) -> Self {
        Self {
            document,
            current: Some(root),
            root,
            closing: false,
            names: Names {
                lookup,
                ..Names::default()
            },
            skipped: &[],
            as_text: &[],
        }
    }

    // The binding of the label or identifier of the reference or footnote call `kind` in the
    // tree that holds `root`.
    fn binding(&mut self, kind: &EventKind<'_>) -> Option<NodeIndex> {
        let (document, root) = (self.document, self.root);
        let cx = document.context();
        let names = &mut self.names;
        let lookup = names
            .lookup
            .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root));
        match kind {
            EventKind::FootnoteReference { identifier, .. } => {
                lookup.footnote_definition(cx, text(identifier, cx.source), &mut names.scratch)
            }
            kind => lookup.definition_of(cx, kind, &mut names.scratch),
        }
    }

    // The event that starts the reference or footnote call `node`: a bound reference resolved,
    // and an unbound reference or footnote call as the text it reads back as up to its
    // children, which starts where it does.
    fn named(&mut self, node: &'a Node) -> Event<'a> {
        let source = self.document.source();
        let definition = self
            .binding(&node.kind)
            .filter(|definition| self.as_text.binary_search(definition).is_err());
        let kind = match &node.kind {
            EventKind::FootnoteReference { .. } if definition.is_some() => borrow_kind(&node.kind),
            EventKind::FootnoteReference { identifier, label } => {
                EventKind::Text(Text::from(crate::bindings::unbound_footnote_text(text(
                    label.as_ref().unwrap_or(identifier),
                    source,
                ))))
            }
            EventKind::Start(
                tag @ (Tag::Link(Target::Reference(reference))
                | Tag::Image(Target::Reference(reference))),
            ) => {
                self.names.open.push(definition.is_none());
                let Some(definition) = definition else {
                    return Event {
                        kind: EventKind::Text(Text::Literal(unbound_open(&node.kind))),
                        span: node.span.start..node.span.start,
                    };
                };
                let (destination, title) =
                    crate::bindings::definition_target(self.document.nodes.view(), definition);
                let target = Target::Resolved(alloc::boxed::Box::new(Resolved {
                    reference: reference.borrowed(),
                    destination: destination.borrowed(),
                    title: title.map(Text::borrowed),
                }));
                EventKind::Start(if matches!(tag, Tag::Link(_)) {
                    Tag::Link(target)
                } else {
                    Tag::Image(target)
                })
            }
            _ => unreachable!("only a reference or footnote call is named"),
        };
        Event {
            kind,
            span: node.span.clone(),
        }
    }

    // The event that closes the reference `node`: its end, or for an unbound reference the text
    // of what follows its children.
    fn closed(&mut self, node: &'a Node) -> Event<'a> {
        let span = node.span.end..node.span.end;
        let EventKind::Start(
            tag @ (Tag::Link(Target::Reference(reference))
            | Tag::Image(Target::Reference(reference))),
        ) = &node.kind
        else {
            unreachable!("only a reference is closed by name")
        };
        if !self
            .names
            .open
            .pop()
            .expect("a reference is closed after it is started")
        {
            return Event {
                kind: EventKind::End(tag.kind()),
                span,
            };
        }
        let label = text(&reference.label, self.document.source());
        let (_, close) =
            crate::bindings::unbound_text(reference.kind, label, matches!(tag, Tag::Image(_)));
        Event {
            kind: EventKind::Text(Text::from(close)),
            span,
        }
    }

    // The event of a reference or footnote call, opened or closed, after which the traversal
    // advances. Kept out of line, so that other nodes take the path they take without names.
    #[cold]
    #[inline(never)]
    fn next_named(&mut self, id: NodeIndex) -> Event<'a> {
        let node = &self.document.nodes[id.index()];
        let event = if self.closing {
            self.closed(node)
        } else {
            self.named(node)
        };
        self.advance(id, node);
        event
    }

    // Move past node `id` to the next event, inline in each path of `next`, which is hot.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn advance(&mut self, id: NodeIndex, node: &Node) {
        if !self.closing && matches!(node.kind, EventKind::Start(_)) {
            if let Some(child) = node.first_child {
                self.current = Some(child);
            } else {
                self.closing = true;
            }
        } else if id == self.root {
            self.current = None;
        } else if let Some(sibling) = node.next_sibling {
            self.current = Some(sibling);
            self.closing = false;
        } else {
            self.current = node.parent;
            self.closing = true;
        }
    }

    // Where this traversal looked bindings up, to look up the next with.
    fn into_lookup(self) -> Option<crate::bindings::Lookup<'a>> {
        self.names.lookup
    }
}

fn text<'v>(value: &'v Text<'_>, source: &'v str) -> &'v str {
    value.resolve(source).expect("document text is validated")
}

// Whether `kind` is a reference or footnote call, which a definition may bind.
fn names(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Link(Target::Reference(_)) | Tag::Image(Target::Reference(_)))
            | EventKind::FootnoteReference { .. }
    )
}

// Whether `id`, a reference or footnote call, is one that normalizing makes text where no
// definition binds it, which `options` read: any but, with `ParseOptions::unbound_references`, one
// that reads back as itself unbound, a reference whose label fits once normalized, on more than one
// line where it may be, so that normalizing keeps its label (`label_change`), and a call whose
// identifier holds no whitespace.
// A shortcut directly before a link or footnote call, which the writer writes collapsed so that the
// two read back apart, reads back unbound as a collapsed one, which renders other text, so it is
// made text too, as is one that, with `task_list_item`, would read as an item's checkbox, which the
// writer writes collapsed too (`reads_as_checkbox`, #508, #627). So is a shortcut or collapsed
// reference directly after a footnote call, which the writer can write neither as itself nor as a
// full one, as the call's `]` before it would read as text before a full reference whose label is
// the call's, and a full reference in a table cell, where `cell`, whose label no spelling keeps
// there (`markdown::cell_label_binds`), both decided by the maintainer on 2026-12-30.
fn unbinds(
    nodes: Nodes<'_>,
    id: NodeIndex,
    source: &str,
    options: &crate::ParseOptions,
    cell: bool,
) -> bool {
    !options.unbound_references || unbinds_unbound(nodes, id, source, options, cell)
}

// Whether `id` is made text where no definition binds it, as `unbinds` says, read as with
// `ParseOptions::unbound_references`.
fn unbinds_unbound(
    nodes: Nodes<'_>,
    id: NodeIndex,
    source: &str,
    options: &crate::ParseOptions,
    cell: bool,
) -> bool {
    use crate::node_syntax::{label_fits, normalized_label};
    fn resolved<'v>(value: &'v Text<'_>, source: &'v str) -> &'v str {
        value.resolve(source).expect("document text is validated")
    }
    let kind = &nodes[id.index()].kind;
    let task_list_item = options.task_list_item;
    let resolve = |value| resolved(value, source);
    match kind {
        // A call reads back as one where its identifier, which drops the whitespace at its
        // label's ends, holds none.
        EventKind::FootnoteReference { identifier, .. } => resolve(identifier).contains(' '),
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
            let reference = target.reference().expect("a name");
            let label = resolve(&reference.label);
            // Normalizing changes only the lines of a label after its first.
            let normalized = label
                .contains('\n')
                .then(|| normalized_label(label, false, false))
                .flatten();
            let after_call = || {
                previous_sibling(nodes, id).is_some_and(|before| {
                    matches!(
                        nodes[before.index()].kind,
                        EventKind::FootnoteReference { .. }
                    )
                })
            };
            !label_fits(normalized.as_deref().unwrap_or(label))
                || reference.kind != crate::ReferenceKind::Full && after_call()
                // Normalizing changes only a label's whitespace, so one without a `|` is not
                // normalized to ask.
                || cell
                    && label.contains('|')
                    && !cell_label_binds_here(
                        &normalized_label(label, true, false)
                            .map_or(Cow::Borrowed(label), Cow::Owned),
                        reference.kind,
                        matches!(kind, EventKind::Start(Tag::Image(_))),
                        cell,
                        options,
                    )
                || reference.kind == crate::ReferenceKind::Shortcut
                    && (nodes[id.index()].next_sibling.is_some_and(|next| {
                        matches!(
                            nodes[next.index()].kind,
                            EventKind::Start(Tag::Link(_)) | EventKind::FootnoteReference { .. }
                        )
                    }) || checkbox_label(label)
                        && task_list_item
                        && matches!(kind, EventKind::Start(Tag::Link(_)))
                        && reads_as_checkbox(nodes, id, source, options))
        }
        _ => unreachable!("only references and footnote calls are names"),
    }
}

// Whether `label` is `x` or `X` but for whitespace at its ends: a checkbox holds `x` or `X`, which
// the text written for a label is only where the label is one of them, as no other character
// folds to `x`. Nearly every shortcut is answered here, by its bytes, without trimming, which
// only a label that starts or ends with whitespace takes.
fn checkbox_label(label: &str) -> bool {
    // A label holds no `\r`, which the tree rejects.
    const WHITESPACE: [char; 3] = [' ', '\t', '\n'];
    match label.as_bytes() {
        [b'x' | b'X'] => true,
        [b' ' | b'\t' | b'\n', ..] | [.., b' ' | b'\t' | b'\n'] => {
            matches!(label.trim_matches(WHITESPACE), "x" | "X")
        }
        _ => false,
    }
}

// Whether shortcut link `id`, written `[text]`, would read as the checkbox of a task item, as the
// writer's `checkbox_at` asks: it is written first in the paragraph that starts an item without a
// checkbox, past what writes nothing (`writes_nothing`) and the empty paragraphs that normalizing
// removes after this is asked (`settle_blocks`), and the definitions whose labels start with `^`
// that it removes before it (`removed_caret`), its text is one character, and the parser reads
// `[text]` and what is written after it as a checkbox (`task_checked`): the end of the paragraph,
// a soft break, or text that starts with whitespace, where other phrasing starts with something
// else. What is before it
// is walked backward, so that each node is passed by one walk at most, that of the next node
// after it that writes something, and only that one walks forward, so linear in all asked. The
// cheapest tests come first, as nearly every shortcut, bound or not, is asked: most have text
// written before them.
fn reads_as_checkbox(
    nodes: Nodes<'_>,
    id: NodeIndex,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    let node = &nodes[id.index()];
    let Some(paragraph) = node.parent.filter(|&paragraph| {
        matches!(
            nodes[paragraph.index()].kind,
            EventKind::Start(Tag::Paragraph)
        )
    }) else {
        return false;
    };
    // Its paragraph is in an item without a checkbox.
    if !nodes[paragraph.index()].parent.is_some_and(|item| {
        matches!(
            nodes[item.index()].kind,
            EventKind::Start(Tag::Item { checked: None, .. })
        )
    }) {
        return false;
    }
    // It is written first, past what writes nothing.
    let mut before = previous_sibling(nodes, id);
    while let Some(sibling) = before {
        if !writes_nothing(nodes, sibling) {
            return false;
        }
        before = previous_sibling(nodes, sibling);
    }
    // Its text is one character, which a checkbox holds.
    let mut text =
        core::iter::successors(node.first_child, |&child| nodes[child.index()].next_sibling)
            .filter(|&child| !writes_nothing(nodes, child));
    let (Some(only), None) = (text.next(), text.next()) else {
        return false;
    };
    let EventKind::Text(value) = &nodes[only.index()].kind else {
        return false;
    };
    let value = value.resolve(source).expect("document text is validated");
    if value.chars().nth(1).is_some() {
        return false;
    }
    // The paragraph is the first block of the item, past separators, empty paragraphs and caret
    // definitions, each of which normalizing removes, as nothing before it is kept.
    let mut before = previous_sibling(nodes, paragraph);
    while let Some(sibling) = before {
        let node = &nodes[sibling.index()];
        if !matches!(node.kind, EventKind::Separator { .. })
            && !empty_paragraph(nodes, node, false)
            && !caret_definition(&node.kind, source, options)
        {
            return false;
        }
        before = previous_sibling(nodes, sibling);
    }
    // What is written after it, of which the parser reads one character.
    let next = core::iter::successors(node.next_sibling, |&sibling| {
        nodes[sibling.index()].next_sibling
    })
    .find(|&sibling| !writes_nothing(nodes, sibling));
    // Text's first character, which the parser takes as whitespace after a checkbox
    // (`task_marker`) where the writer writes it as it is, as a space, tab, line tabulation or
    // form feed, or as a space, as unwrapping does a line ending, and as no whitespace where it
    // encodes or escapes it, as it does any other character.
    let after = match next.map(|next| &nodes[next.index()].kind) {
        None => None,
        Some(EventKind::SoftBreak(_)) => Some('\n'),
        Some(EventKind::Text(value)) => value
            .resolve(source)
            .expect("document text is validated")
            .chars()
            .next(),
        Some(_) => Some('a'),
    };
    let mut written = alloc::format!("[{value}]");
    written.extend(after);
    crate::inline_parser::task_checked(&written, core::iter::once(0..written.len())).is_some()
}

// Whether phrasing node `id` writes nothing, as the writer's `writes_nothing` asks: text or
// inline HTML without a value, or attention whose children all write nothing. One walk of the
// attention under it, which stops at the first leaf that writes something.
fn writes_nothing(nodes: Nodes<'_>, id: NodeIndex) -> bool {
    // Nearly always a leaf, which takes no stack.
    match &nodes[id.index()].kind {
        EventKind::Text(value)
        | EventKind::Html {
            value,
            block: false,
        } => return empty_value(value),
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => {}
        _ => return false,
    }
    let mut pending = alloc::vec![id];
    while let Some(id) = pending.pop() {
        let node = &nodes[id.index()];
        match &node.kind {
            EventKind::Text(value)
            | EventKind::Html {
                value,
                block: false,
            } if empty_value(value) => {}
            EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => {
                pending.extend(core::iter::successors(node.first_child, |&child| {
                    nodes[child.index()].next_sibling
                }));
            }
            _ => return false,
        }
    }
    true
}

// Whether `kind` is a shortcut or collapsed reference, which what normalizing removes can leave
// where it reads back otherwise unbound, after a footnote call or, for a shortcut, before a link or
// call (`unbinds`, `unbind_shortcuts`).
fn text_reference(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Link(Target::Reference(reference)) | Tag::Image(Target::Reference(reference)))
            if reference.kind != crate::ReferenceKind::Full
    )
}

// The opening bracket of the reference `kind`, a link or image, as text.
fn unbound_open(kind: &EventKind<'_>) -> &'static str {
    if matches!(kind, EventKind::Start(Tag::Image(_))) {
        "!["
    } else {
        "["
    }
}

impl<'a, S: AsRef<str>> Iterator for DocumentEvents<'a, S> {
    type Item = Result<Event<'a>, StreamError>;
    fn next(&mut self) -> Option<Self::Item> {
        let mut id = self.current?;
        // A skipped node is passed as if it had been closed.
        while !self.closing && id != self.root && self.skipped.binary_search(&id).is_ok() {
            self.closing = true;
            self.advance(id, &self.document.nodes[id.index()]);
            id = self
                .current
                .expect("a skipped node is below the root, which is closed after it");
        }
        let node = &self.document.nodes[id.index()];
        if matches!(
            node.kind,
            EventKind::Start(Tag::Link(Target::Reference(_)) | Tag::Image(Target::Reference(_)))
        ) || (!self.closing && matches!(node.kind, EventKind::FootnoteReference { .. }))
        {
            return Some(Ok(self.next_named(id)));
        }
        let event = if self.closing {
            match &node.kind {
                EventKind::Start(tag) => Event {
                    kind: EventKind::End(tag.kind()),
                    span: node.span.end..node.span.end,
                },
                _ => unreachable!("only container nodes are closed"),
            }
        } else {
            Event {
                kind: borrow_kind(&node.kind),
                span: node.span.clone(),
            }
        };
        self.advance(id, node);
        Some(Ok(event))
    }
}

pub(crate) fn next_descendant(
    nodes: Nodes<'_>,
    root: NodeIndex,
    id: NodeIndex,
) -> Option<NodeIndex> {
    if let Some(child) = nodes[id.index()].first_child {
        return Some(child);
    }
    let mut at = id;
    loop {
        if at == root {
            return None;
        }
        let node = &nodes[at.index()];
        if let Some(next) = node.next_sibling {
            return Some(next);
        }
        at = node
            .parent
            .expect("a descendant has a parent before its subtree root");
    }
}

impl<S: AsRef<str>> Document<S> {
    // The events of the subtree under `id`, without surrounding document events unless `id` is
    // the root, looking references up with `lookup`, that of the tree that holds it
    // (`ResolvedRef::subtree_events`).
    pub(crate) fn events_with<'a>(
        &'a self,
        id: NodeIndex,
        lookup: crate::bindings::Lookup<'a>,
    ) -> DocumentEvents<'a, S> {
        DocumentEvents::new(self, id, Some(lookup))
    }
    // The text of the subtree under `id`, looking references up with `lookup`, that of the tree
    // that holds it (`ResolvedRef::text_content`).
    pub(crate) fn collect_text<'a, const HEADING: bool>(
        &'a self,
        id: NodeIndex,
        lookup: &mut Option<crate::bindings::Lookup<'a>>,
    ) -> String {
        let mut text = String::new();
        let mut events = DocumentEvents::new(self, id, lookup.take());
        // How many links hold the event, as the renderer counts them (`append_text`).
        let mut links = 0usize;
        for event in events.by_ref() {
            let kind = &event.expect("document traversal cannot fail").kind;
            match kind {
                EventKind::Start(Tag::Link(_)) => links += 1,
                EventKind::End(crate::stream::TagKind::Link) => links -= 1,
                _ => {}
            }
            crate::headings::append_text::<HEADING>(kind, self.source(), links != 0, &mut text);
        }
        *lookup = events.into_lookup();
        text
    }
    // The headings of the attached document, whose references `lookup` looks up, as nodes of
    // marker `B` (`Resolution::headings`).
    pub(crate) fn headings_with<'a, B>(
        &'a self,
        options: crate::HeadingOptions,
        lookup: crate::bindings::Lookup<'_>,
    ) -> Vec<crate::HeadingEntry<'a, B, S>> {
        let mut anchors = crate::headings::AnchorGenerator::default();
        let mut entries = Vec::new();
        // Every heading is in the attached document, so they share its lookup.
        let mut lookup = Some(lookup);
        for id in self.nodes().descendants(NodeIndex::ROOT) {
            if let EventKind::Start(Tag::Heading(level)) = self.nodes[id.index()].kind {
                let mut text = self.collect_text::<true>(id, &mut lookup);
                text.truncate(crate::util::line_ending::trim_terminal_ending(&text).len());
                let anchor = anchors.anchor_for(&text);
                if (options.minimum_level..=options.maximum_level).contains(&level) {
                    let node = NodeRef::new(self, id);
                    entries.push(crate::HeadingEntry {
                        node,
                        level,
                        text,
                        anchor,
                    });
                }
            }
        }
        entries
    }
    // The read behind `NodeRef::syntax`, by index, as the crate's code reads it, of a live node.
    pub(crate) fn syntax_at(&self, id: NodeIndex) -> Option<NodeSyntax<'_>> {
        let node = self.linked(id);
        if let EventKind::Start(Tag::Item { .. }) = node.kind {
            return self.item_syntax(id);
        }
        match self.syntax.get(id) {
            spellings::Spelling::Source => {
                crate::node_syntax::infer(self.source(), node.span.clone(), &node.kind)
            }
            spellings::Spelling::Nothing => None,
            spellings::Spelling::Explicit(value) => Some(value.borrowed()),
        }
    }
    // The children of `id` other than separators.
    fn flow_children(&self, id: NodeIndex) -> impl Iterator<Item = NodeIndex> + '_ {
        self.nodes()
            .children(id)
            .filter(move |id| !matches!(self.nodes[id.index()].kind, EventKind::Separator { .. }))
    }
    // The number of item `id` as its syntax. Kept out of `syntax_at`, which the writer calls for
    // other nodes, so that it stays small enough to be inlined there.
    #[inline(never)]
    fn item_syntax(&self, id: NodeIndex) -> Option<NodeSyntax<'static>> {
        self.syntax
            .item_number(self.nodes.view(), self.source(), id)
            .map(|(number, leading_zeros)| NodeSyntax::Item {
                number,
                leading_zeros,
            })
    }
    // The edit behind `Editor::set_syntax`, which documents it.
    pub(crate) fn set_syntax(
        &mut self,
        id: NodeIndex,
        syntax: Option<NodeSyntax<'static>>,
    ) -> Result<(), StreamError> {
        let node = self.nodes().get(id).ok_or(StreamError::InvalidRange)?;
        if matches!(node.kind, EventKind::Start(Tag::Item { .. }))
            && (syntax.is_none() || !spellings::takes_number(self.nodes.view(), id))
        {
            return Err(StreamError::InvalidRange);
        }
        if let Some(value) = &syntax {
            value.validate(&node.kind, self.source())?;
        }
        self.syntax.set(
            id,
            syntax.map_or(spellings::Spelling::Nothing, spellings::Spelling::Explicit),
        );
        Ok(())
    }
    /// Render the whole document through the shared event HTML writer.
    ///
    /// # Errors
    /// Propagates output writer errors.
    pub fn render_html(
        &self,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        crate::render_events(self.source(), self.events(), options, output)
    }
    // Render the subtree under `id`, a node of the document, looking references up with
    // `lookup`, that of the tree that holds it (`ResolvedRef::render_node`).
    pub(crate) fn render_node_with<'a>(
        &'a self,
        id: NodeIndex,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
        lookup: crate::bindings::Lookup<'a>,
    ) -> Result<(), StreamError> {
        if id == NodeIndex::ROOT {
            return crate::render_events(
                self.source(),
                self.events_with(id, lookup),
                options,
                output,
            );
        }
        let start = Event {
            kind: EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            span: 0..0,
        };
        let end = Event {
            kind: EventKind::End(TagKind::Document),
            span: self.source().len()..self.source().len(),
        };
        // Whether the subtree's root renders tight, as the events around it in the document would
        // tell the renderer: a paragraph in an item of a tight list, or an item of a tight list.
        let tight = match self.nodes[id.index()].kind {
            EventKind::Start(Tag::Item { .. }) => self.tight_item(id),
            _ => tight_paragraph(self.nodes.view(), id),
        };
        // The footnote definitions that calls in the subtree, and in those, bind outside it, which
        // render as the subtree's own, after it, so that each call has its entry.
        let plan = self.called_outside(id, &lookup);
        let events = |root: NodeIndex| {
            let mut events = self.events_with(root, lookup.clone());
            events.skipped = &plan.skipped;
            events.as_text = &plan.as_text;
            events
        };
        crate::event_html_renderer::render_fragment(
            self.source(),
            core::iter::once(Ok(start))
                .chain(events(id))
                .chain(
                    plan.appended
                        .iter()
                        .flat_map(|&definition| events(definition)),
                )
                .chain(core::iter::once(Ok(end))),
            options,
            output,
            self.fragment_table(id),
            tight,
        )
    }
    // What `render_node` renders of the footnote definitions around the subtree under `id`. It
    // renders the subtree, and after it, each alone, the footnote definitions that calls in it
    // bind outside it and those that calls in those bind in turn, as if they followed it in its
    // document. Copies, which render nothing, are left out wherever they are, but for the
    // subtree's root, which is never left out, so none can take the place of a binding; a
    // root that is a footnote definition stands for its identifier, and the other definitions of
    // it are left out too, as the renderer binds an identifier to whichever of them ends first.
    // A definition appended is left out where another that renders holds it, so that none
    // renders twice, and one in the subtree is not appended. A call whose binding holds the
    // subtree is given as text, as an unbound one is, as that binding cannot render after the
    // subtree without rendering it again. This walks the subtree and each definition appended
    // once, as one held by another walked is not walked again, so it takes time linear in the
    // nodes passed, times a logarithmic factor for the sets of nodes it keeps, and a lookup in
    // the tree's table for each call and each footnote definition passed.
    fn called_outside(&self, id: NodeIndex, lookup: &crate::bindings::Lookup<'_>) -> FootnoteNotes {
        let nodes = &self.nodes;
        let calls =
            |id: NodeIndex| matches!(nodes[id.index()].kind, EventKind::FootnoteReference { .. });
        let mut plan = FootnoteNotes::default();
        if !self.nodes().descendants(id).any(calls) {
            return plan;
        }
        let cx = self.context();
        let source = self.source();
        let footnote = |id: NodeIndex| match &nodes[id.index()].kind {
            EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) => Some(identifier),
            _ => None,
        };
        let mut scratch = crate::bindings::Scratch::default();
        let mut binding = |identifier: &Text<'_>| {
            lookup.footnote_definition(cx, text(identifier, source), &mut scratch)
        };
        let stands_for = footnote(id).and_then(&mut binding);
        // The ancestors of the subtree, which nothing appended holds.
        let above: BTreeSet<NodeIndex> =
            core::iter::successors(nodes[id.index()].parent, |&at| nodes[at.index()].parent)
                .collect();
        let mut skipped = BTreeSet::new();
        let mut as_text = BTreeSet::new();
        // The bindings met, and those met in the walk under way, which are placed once it ends,
        // as the bindings in the subtree are known only once it has been walked.
        let mut met = BTreeSet::new();
        let mut called = Vec::new();
        // The footnote definitions walked into, and those of them in the subtree.
        let mut walked = BTreeSet::new();
        let mut inside = BTreeSet::new();
        let mut appended = BTreeSet::new();
        let mut next = 0;
        let mut root = id;
        loop {
            let mut current = Some(root);
            while let Some(at) = current {
                if let Some(identifier) = footnote(at).filter(|_| at != root) {
                    let bound = binding(identifier);
                    if bound != Some(at) || bound == stands_for {
                        skipped.insert(at);
                        current = crate::bindings::next_after(nodes.view(), root, at);
                        continue;
                    }
                    if !walked.insert(at) {
                        current = crate::bindings::next_after(nodes.view(), root, at);
                        continue;
                    }
                    if root == id {
                        inside.insert(at);
                    }
                }
                if let EventKind::FootnoteReference { identifier, .. } = &nodes[at.index()].kind {
                    called.extend(binding(identifier).filter(|&bound| met.insert(bound)));
                }
                current = next_descendant(nodes.view(), root, at);
            }
            for bound in called.drain(..) {
                if above.contains(&bound) {
                    as_text.insert(bound);
                } else if Some(bound) != stands_for && bound != id && !inside.contains(&bound) {
                    appended.insert(bound);
                    plan.appended.push(bound);
                }
            }
            // A definition appended that one walked before holds was walked with it.
            let mut unwalked = None;
            while let Some(&definition) = plan.appended.get(next) {
                next += 1;
                if walked.insert(definition) {
                    unwalked = Some(definition);
                    break;
                }
            }
            let Some(definition) = unwalked else {
                break;
            };
            root = definition;
        }
        // An appended definition renders alone, and is left out where another holds it.
        skipped.extend(appended);
        plan.skipped = skipped.into_iter().collect();
        plan.as_text = as_text.into_iter().collect();
        plan
    }

    // What a subtree whose root is `id` renders its cells by, when `id` is in a table: the table's
    // alignments and columns, for a row or a part of the table, and whether a head holds the
    // cells. The table's columns are the cells of the first row of its first part, its first
    // child's first child, or none when that is not a part and a row, which takes constant time
    // to find, and time linear in the columns to count, as padding the row to them takes. A
    // subtree that holds that row finds them as it renders it. A cell rendered alone has no
    // column, as finding its place would walk its siblings, so it is not aligned.
    fn fragment_table(&self, id: NodeIndex) -> crate::event_html_renderer::FragmentTable<'_> {
        let node = |id: NodeIndex| &self.nodes[id.index()];
        let (part, table) = match node(id).kind {
            EventKind::Start(Tag::TableHead | Tag::TableBody) => (None, node(id).parent),
            EventKind::Start(Tag::TableRow) => (
                node(id).parent,
                node(id).parent.and_then(|part| node(part).parent),
            ),
            EventKind::Start(Tag::TableCell) => {
                (node(id).parent.and_then(|row| node(row).parent), None)
            }
            _ => (None, None),
        };
        let head =
            part.is_some_and(|part| matches!(node(part).kind, EventKind::Start(Tag::TableHead)));
        let Some(table) = table else {
            return crate::event_html_renderer::FragmentTable {
                head,
                ..Default::default()
            };
        };
        let EventKind::Start(Tag::Table { alignments }) = &node(table).kind else {
            unreachable!("a table head or body is in a table");
        };
        let first_part = node(table).first_child.filter(|&part| {
            matches!(
                node(part).kind,
                EventKind::Start(Tag::TableHead | Tag::TableBody)
            )
        });
        let first_row = first_part
            .and_then(|part| node(part).first_child)
            .filter(|&row| matches!(node(row).kind, EventKind::Start(Tag::TableRow)));
        let (is_first_part, is_first_row) = if part.is_none() {
            (first_part == Some(id), false)
        } else {
            (false, first_row == Some(id))
        };
        crate::event_html_renderer::FragmentTable {
            alignments,
            columns: if is_first_part || is_first_row {
                None
            } else {
                first_row.map(|row| self.nodes().children(row).count().max(1))
            },
            head,
            first_part: is_first_part,
            first_row: is_first_row,
        }
    }
    // The sibling before the child `id`, or `None` for a first child.
    pub(crate) fn previous_sibling(&self, id: NodeIndex) -> Option<NodeIndex> {
        previous_sibling(self.nodes.view(), id)
    }
    // The last child of `parent` that is not a separator, found from its last child backward.
    pub(crate) fn last_flow_child(&self, parent: NodeIndex) -> Option<NodeIndex> {
        let first = self.nodes[parent.index()].first_child;
        let mut at = last_child(self.nodes.view(), parent);
        while let Some(id) = at.filter(|&id| separator(self.nodes.view(), Some(id))) {
            at = (Some(id) != first)
                .then(|| self.nodes[id.index()].previous)
                .flatten();
        }
        at
    }
    // Check `kind` against the one content model as a child of `parent`, whose first child other
    // than the node being placed is `first`. See `TagKind::holds`; no ancestor is checked, as the
    // commit repairs what an ancestor's rule refuses (contract 1.2).
    fn check_nesting(
        &self,
        parent: NodeIndex,
        first: Option<NodeIndex>,
        kind: &EventKind<'_>,
    ) -> Result<(), StreamError> {
        let EventKind::Start(tag) = &self.nodes[parent.index()].kind else {
            unreachable!("callers check that the parent is a container");
        };
        if !kind.nests_in(tag, first.map(|first| &self.nodes[first.index()].kind)) {
            return Err(StreamError::InvalidNesting);
        }
        Ok(())
    }
    // The edit behind `Editor::append_child`, which documents it.
    pub(crate) fn append_child(
        &mut self,
        parent: NodeIndex,
        kind: EventKind<'static>,
    ) -> Result<NodeIndex, StreamError> {
        let Some(node) = self.nodes().get(parent) else {
            return Err(StreamError::InvalidRange);
        };
        let leaf = !matches!(node.kind, EventKind::Start(_));
        let kind = stored(kind);
        kind.validate(Some(self.source()), Some(&self.options))?;
        if leaf || matches!(kind, EventKind::End(_)) {
            return Err(StreamError::Unbalanced);
        }
        self.check_nesting(parent, self.nodes[parent.index()].first_child, &kind)?;
        let last = last_child(self.nodes.view(), parent);
        Ok(self.insert_child(parent, kind, last, None))
    }
    // Link `id`, which has no parent, into `parent` between `previous` and `next`, which are
    // adjacent children of it, or the ends of its list. Callers validate the semantic content and
    // insertion position before changing links.
    fn link_child(
        &mut self,
        parent: NodeIndex,
        id: NodeIndex,
        previous: Option<NodeIndex>,
        next: Option<NodeIndex>,
    ) {
        let nodes = &mut self.nodes;
        debug_assert_eq!(
            next,
            match previous {
                Some(previous) => nodes[previous.index()].next_sibling,
                None => nodes[parent.index()].first_child,
            },
            "a child is linked between adjacent children"
        );
        nodes[id.index()].parent = Some(parent);
        link_run(nodes, parent, (id, id), previous);
        self.syntax
            .number_placed(self.nodes.view(), self.source.as_ref(), id, previous, next);
    }
    fn insert_child(
        &mut self,
        parent: NodeIndex,
        kind: EventKind<'static>,
        previous: Option<NodeIndex>,
        next: Option<NodeIndex>,
    ) -> NodeIndex {
        let id = NodeIndex::new(self.nodes.len());
        // Made with its parent, which `link_child` links it to, so the arena does not list it as
        // a tree's root.
        self.nodes.push(Node {
            kind,
            span: 0..0,
            parent: Some(parent),
            first_child: None,
            next_sibling: None,
            previous: None,
        });
        self.link_child(parent, id, previous, next);
        id
    }
    // The edit behind `Editor::detach`, which documents it.
    pub(crate) fn detach(&mut self, id: NodeIndex) -> Result<(), StreamError> {
        if id == NodeIndex::ROOT {
            return Err(StreamError::Unbalanced);
        }
        let node = self.nodes().get(id).ok_or(StreamError::InvalidRange)?;
        if node.parent.is_some() {
            unlink(&mut self.nodes, id);
        }
        Ok(())
    }

    // The edit behind `Editor::attach`, which documents it.
    pub(crate) fn attach(
        &mut self,
        parent: NodeIndex,
        id: NodeIndex,
        before: Option<NodeIndex>,
    ) -> Result<(), StreamError> {
        let parent_node = self.nodes().get(parent).ok_or(StreamError::InvalidRange)?;
        if id == NodeIndex::ROOT || !matches!(parent_node.kind, EventKind::Start(_)) {
            return Err(StreamError::Unbalanced);
        }
        self.nodes().get(id).ok_or(StreamError::InvalidRange)?;
        if before.is_some_and(|before| {
            self.nodes()
                .get(before)
                .is_none_or(|node| node.parent != Some(parent))
        }) {
            return Err(StreamError::InvalidRange);
        }
        if self.within(parent, id) {
            return Err(StreamError::Unbalanced);
        }
        let first = match self.nodes[parent.index()].first_child {
            Some(first) if first == id => self.nodes[id.index()].next_sibling,
            first => first,
        };
        self.check_nesting(parent, first, &self.nodes[id.index()].kind)?;
        // Attached where it is, it stays as it is, and so do the numbers of a list's items, which
        // unlinking it and linking it back would give again.
        let node = &self.nodes[id.index()];
        if before == Some(id) || node.parent == Some(parent) && node.next_sibling == before {
            return Ok(());
        }
        if node.parent.is_some() {
            unlink(&mut self.nodes, id);
        }
        let previous = match before {
            Some(before) => self.previous_sibling(before),
            None => last_child(self.nodes.view(), parent),
        };
        self.link_child(parent, id, previous, before);
        Ok(())
    }
    // Whether `node` is `root` or below it. It walks up from `node` and through the subtree under
    // `root` in turns, and stops when either ends, so it takes time linear in the smaller of the
    // depth of `node` and the size of the subtree: the subtree holds the path from `root` down to
    // `node`, if there is one, so the walk up meets `root` before the walk through the subtree
    // ends.
    fn within(&self, node: NodeIndex, root: NodeIndex) -> bool {
        let mut up = Some(node);
        let mut down = root;
        while let Some(id) = up {
            if id == root {
                return true;
            }
            match next_descendant(self.nodes.view(), root, down) {
                Some(next) => down = next,
                None => return false,
            }
            up = self.nodes[id.index()].parent;
        }
        false
    }
    // The edit behind `Editor::extract_children`, which documents it.
    pub(crate) fn extract_children(
        &mut self,
        parent: NodeIndex,
    ) -> Result<Vec<NodeIndex>, StreamError> {
        self.nodes().get(parent).ok_or(StreamError::InvalidRange)?;
        let children: Vec<_> = self.nodes().children(parent).collect();
        for &id in &children {
            unlink(&mut self.nodes, id);
        }
        Ok(children)
    }
    // The edit behind `Editor::replace_heading_section`, which documents it.
    pub(crate) fn replace_heading_section<T: AsRef<str>>(
        &mut self,
        parent: NodeIndex,
        heading_index: usize,
        replacement: &Document<T>,
        replace_heading: bool,
        remove_subsections: bool,
    ) -> Result<bool, StreamError> {
        self.nodes().get(parent).ok_or(StreamError::InvalidRange)?;
        let mut children = self.nodes().children(parent);
        let mut previous = children.by_ref().take(heading_index).last();
        let Some(heading) = children.next() else {
            return Ok(false);
        };
        let section = NodeRef::<Session<'_>, S>::new(self, heading);
        let Some(last) = section.heading_section_last(remove_subsections) else {
            return Ok(false);
        };
        let end = last.next_sibling().map(NodeRef::index);
        let first = if replace_heading {
            Some(heading)
        } else {
            self.nodes[heading.index()].next_sibling
        };
        if !replace_heading {
            previous = Some(heading);
        }
        let plan = self.plan(
            parent,
            (previous, end),
            replacement,
            replacement.nodes().children(NodeIndex::ROOT).collect(),
            &InsertOptions::default(),
        )?;
        // Each child of the section leaves, keeping its ID, as an independent detached subtree.
        let mut at = first;
        while at != end {
            let id = at.expect("the section ends in the selected sibling chain");
            at = self.nodes[id.index()].next_sibling;
            unlink(&mut self.nodes, id);
        }
        self.apply(&plan, parent, previous, end, replacement);
        Ok(true)
    }
    // Read `markdown` as the children of `parent` would be read written there, by the parent's
    // kind alone, into a fragment of its own whose root holds them, binding its references and
    // footnote calls against its own definitions and those of `table`, the table of the tree that
    // holds `parent` (`ResolvedRef::parse_children`).
    pub(crate) fn parse_fragment_into(
        &self,
        parent: NodeIndex,
        markdown: &str,
        table: &crate::bindings::Table,
    ) -> Result<Document<String>, StreamError> {
        // Callers check that the parent is a node of this document.
        let EventKind::Start(tag) = &self.nodes[parent.index()].kind else {
            return Err(StreamError::Unbalanced);
        };
        let phrasing = match tag.kind().content() {
            crate::stream::Content::Phrasing => true,
            crate::stream::Content::Root | crate::stream::Content::Blocks => false,
            _ => return Err(StreamError::InvalidNesting),
        };
        // A blank fragment holds nothing, which needs no cell or link around it. The parent alone
        // decides, so that the edit climbs no ancestors: phrasing deeper in a cell or link is
        // read as a paragraph's, and what it holds that its ancestors cannot spell is refused
        // when it is written (contract 1.2).
        let blank = markdown
            .bytes()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'));
        let (cell, link) = (
            !blank && tag.kind() == TagKind::TableCell,
            !blank && tag.kind() == TagKind::Link,
        );
        // A cell is read in a table, which the options read when the document holds a cell.
        let options = crate::ParseOptions {
            frontmatter: false,
            ..self.options.clone()
        };
        // Phrasing in a cell or link is read in one, which a lone head cell of a table and a
        // link without a destination are, with spaces in the cell, which it trims, so that a
        // backslash at the end of the fragment does not escape the `|` after it.
        let mut wrapped = String::new();
        let text = if cell || link {
            for (around, open) in [(cell, "| "), (link, "[")] {
                if around {
                    wrapped.push_str(open);
                }
            }
            wrapped.push_str(markdown);
            for (around, close) in [(link, "]()"), (cell, " |\n|-|\n")] {
                if around {
                    wrapped.push_str(close);
                }
            }
            wrapped.as_str()
        } else {
            markdown
        };
        let mut fragment = {
            let mut outside = Around {
                table,
                footnotes: !link,
            };
            Document::parse_fragment(String::from(text), &options, &mut outside)
        };
        // It is valid under the document's options, which only add frontmatter, so copying it
        // checks nothing again.
        fragment.options = self.options.clone();
        if !phrasing {
            return Ok(fragment);
        }
        // A parent that holds phrasing takes one paragraph's content, or a cell's or link's, which
        // becomes the content of the fragment's root, an inline document.
        let content = fragment
            .phrasing_content(cell, link)
            .ok_or(StreamError::InvalidNesting)?;
        let root = NodeIndex::ROOT;
        let children: Vec<NodeIndex> = content
            .map(|content| fragment.nodes().children(content).collect())
            .unwrap_or_default();
        fragment
            .extract_children(root)
            .expect("the root is a node of the fragment");
        for child in children {
            fragment
                .attach(root, child, None)
                .expect("an empty root takes phrasing");
        }
        // What held the content is left behind by the compaction that a commit makes, so that
        // the fragment is exactly its tree, in document order, with no freed slot, as every
        // document outside a session is (contract 1.1).
        fragment.compact();
        #[cfg(debug_assertions)]
        fragment.check_exact("a fragment's compaction left");
        Ok(fragment)
    }
    // Whether a node is a separator.
    fn separator(&self, id: NodeIndex) -> bool {
        matches!(self.nodes[id.index()].kind, EventKind::Separator { .. })
    }
    // Whether a node is an item of a tight list.
    fn tight_item(&self, id: NodeIndex) -> bool {
        matches!(
            self.nodes[id.index()].kind,
            EventKind::Start(Tag::Item { .. })
        ) && self.nodes[id.index()].parent.is_some_and(|list| {
            matches!(
                self.nodes[list.index()].kind,
                EventKind::Start(Tag::List { tight: true, .. })
            )
        })
    }
    // The node of a fragment parsed for a parent that holds phrasing whose children become the
    // parent's: its one paragraph, or none for a fragment of no blocks, or, for a fragment read in
    // a `cell` or `link`, the cell or link it was read in, if it parsed into the one cell or link.
    #[allow(clippy::option_option)]
    fn phrasing_content(&self, cell: bool, link: bool) -> Option<Option<NodeIndex>> {
        // The one child of `id` other than separators, if it is a container of `kind`.
        let sole = |id: NodeIndex, kind: TagKind| {
            let mut children = self
                .nodes()
                .children(id)
                .filter(|&child| !self.separator(child));
            match (children.next(), children.next()) {
                (Some(child), None)
                    if matches!(
                        &self.nodes[child.index()].kind,
                        EventKind::Start(tag) if tag.kind() == kind
                    ) =>
                {
                    Some(child)
                }
                _ => None,
            }
        };
        let root = NodeIndex::ROOT;
        let mut content = if cell {
            let table = sole(root, TagKind::Table)?;
            let head = sole(table, TagKind::TableHead)?;
            // The delimiter row has one column, so the head's one row has one cell.
            let row = self.flow_children(head).next();
            row.and_then(|row| self.flow_children(row).next())
                .expect("a table's head has a row of a cell")
        } else if self
            .nodes()
            .children(root)
            .all(|child| self.separator(child))
        {
            return Some(None);
        } else {
            sole(root, TagKind::Paragraph)?
        };
        if link {
            content = sole(content, TagKind::Link)?;
        }
        Some(Some(content))
    }
}

// The definitions of the document that a fragment is read into, for the fragment's references and
// footnote calls: those of `table`, that of the tree that holds the parent, but for footnote
// definitions when not `footnotes`, as the parent is a link, whose text the parser reads no
// footnote call in. This is the one place a fragment's names are read against the document.
#[derive(Debug)]
struct Around<'d> {
    table: &'d crate::bindings::Table,
    footnotes: bool,
}

impl crate::definitions::Outside for Around<'_> {
    fn binds(&mut self, footnote: bool, key: &str) -> bool {
        (self.footnotes || !footnote) && self.table.defines(footnote, key)
    }
}

// Whether `set_kind` can replace `old` with `new` without checking the node's children, its
// siblings or its ancestors: a container keeps its kind, except that emphasis, strong and
// strikethrough are interchangeable, and a leaf keeps its variant, with HTML staying a block or
// inline.
fn interchangeable(old: &EventKind<'_>, new: &EventKind<'_>) -> bool {
    let attention =
        |kind: TagKind| matches!(kind, TagKind::Emphasis | TagKind::Strong | TagKind::Delete);
    match (old, new) {
        (EventKind::Start(old), EventKind::Start(new)) => {
            let (old, new) = (old.kind(), new.kind());
            old == new || attention(old) && attention(new)
        }
        (EventKind::Html { block: old, .. }, EventKind::Html { block: new, .. }) => old == new,
        _ => core::mem::discriminant(old) == core::mem::discriminant(new),
    }
}

/// Whether two nodes are emphasis, strong or strikethrough of the same kind, which form one run when adjacent.
fn same_attention(left: &EventKind<'_>, right: &EventKind<'_>) -> bool {
    matches!(
        (left, right),
        (
            EventKind::Start(Tag::Emphasis),
            EventKind::Start(Tag::Emphasis)
        ) | (EventKind::Start(Tag::Strong), EventKind::Start(Tag::Strong))
            | (EventKind::Start(Tag::Delete), EventKind::Start(Tag::Delete))
    )
}

fn empty_text(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Text(value) if empty_value(value))
}

// Whether a value is empty, without resolving it against the source.
fn empty_value(value: &Text<'_>) -> bool {
    match value {
        Text::Source(range) => range.is_empty(),
        Text::Literal(value) => value.is_empty(),
        Text::Value(value) => value.is_empty(),
    }
}

// Whether a node is HTML without a value. In phrasing it writes nothing, so the nodes on either side meet as if it were not there, and a reference after it is written at the start of the line as if it came first.
fn empty_html(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Html { value, .. } if empty_value(value))
}

// Whether a node is inline code without a value, which Markdown cannot write, as a run of backticks with nothing between them is not code.
fn empty_code(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Code { value, .. } if empty_value(value))
}

// Whether a child of a container that does not hold phrasing is a block that Markdown cannot write: a list without items, not counting separators, which is written as nothing, or as a lone `-` where it is the only block of an item, and a table without a row, which is written as nothing; a table of rows without cells gets a cell in each (`shape_table`). An HTML block is one HTML construct ([`EventKind::Html`]), so it is never empty or blank.
// No block this removes is or holds a definition or footnote definition, which `remove_subtree`
// relies on, as it finds a tree's bindings after some of its removals (see its order argument),
// and debug builds check it.
fn unwritable_block(nodes: Nodes<'_>, node: &Node) -> bool {
    let unwritable = match &node.kind {
        EventKind::Start(Tag::List { .. }) => {
            core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling)
                .all(|id| matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
        }
        EventKind::Start(Tag::Table { .. }) => table_rows(nodes, node).next().is_none(),
        _ => false,
    };
    #[cfg(debug_assertions)]
    assert!(
        !unwritable || !holds_binding(nodes, node),
        "removing an unwritable block takes a binding"
    );
    unwritable
}

// Whether `node` is or holds a definition or footnote definition, a binding, which no rule of
// `remove_subtree` may remove (`removed`, `unwritable_block`), as debug builds check.
#[cfg(debug_assertions)]
fn holds_binding(nodes: Nodes<'_>, node: &Node) -> bool {
    matches!(
        node.kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    ) || core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling)
        .any(|id| holds_binding(nodes, &nodes[id.index()]))
}

// The rows of a table, through its heads and bodies, in order.
fn table_rows<'a>(nodes: Nodes<'a>, table: &'a Node) -> impl Iterator<Item = NodeIndex> + 'a {
    blocks(nodes, table.first_child)
        .flat_map(move |group| blocks(nodes, nodes.at(group.index()).first_child))
}

// Whether a table has the shape the parser gives one, so that it is written as it is: a head of
// one row with a cell for each of its columns, of which it has at least one, then at most one
// body of one row or more, each with at least one cell, with the separators of one line ending
// that the parser puts after the head's row, between the head and the body, and between rows.
fn table_shaped(source: &str, nodes: Nodes<'_>, table: &Node) -> bool {
    let kind = |id: NodeIndex| &nodes[id.index()].kind;
    let children = |first: Option<NodeIndex>| {
        core::iter::successors(first, |id| nodes[id.index()].next_sibling)
    };
    let line = |id: NodeIndex| {
        matches!(kind(id), EventKind::Separator { value, conditional: false }
            if value.resolve(source).is_ok_and(|value| value == "\n"))
    };
    let EventKind::Start(Tag::Table { alignments }) = &table.kind else {
        unreachable!("only a table is shaped");
    };
    let mut parts = children(table.first_child);
    let Some(head) = parts
        .next()
        .filter(|&head| matches!(kind(head), EventKind::Start(Tag::TableHead)))
    else {
        return false;
    };
    let mut rows = children(nodes[head.index()].first_child);
    let (Some(header), Some(after), None) = (rows.next(), rows.next(), rows.next()) else {
        return false;
    };
    if !matches!(kind(header), EventKind::Start(Tag::TableRow))
        || !line(after)
        || alignments.is_empty()
        || children(nodes[header.index()].first_child).count() != alignments.len()
    {
        return false;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, ..) => true,
        (Some(between), Some(body), None)
            if line(between) && matches!(kind(body), EventKind::Start(Tag::TableBody)) =>
        {
            // Rows of a cell or more, each but the last followed by a separator.
            let mut row = true;
            for id in children(nodes[body.index()].first_child) {
                let wanted = if row {
                    matches!(kind(id), EventKind::Start(Tag::TableRow))
                        && nodes[id.index()].first_child.is_some()
                } else {
                    line(id)
                };
                if !wanted {
                    return false;
                }
                row = !row;
            }
            !row
        }
        _ => false,
    }
}

// Whether a container holds phrasing, where separators, which are block-level, have no place.
fn phrasing_container(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(
            Tag::Paragraph { .. }
                | Tag::Heading(_)
                | Tag::TableCell
                | Tag::Emphasis
                | Tag::Strong
                | Tag::Delete
                | Tag::Link { .. }
                | Tag::Image { .. }
        )
    )
}

// Whether a node is emphasis, strong or strikethrough.
fn attention(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
    )
}

// The repair that removing a child is, if normalization removes it, in a container that holds phrasing or not, without joining it into another: empty text, HTML or code without a value, in phrasing, and attention without children. Phrasing holds no separator (`Class::holds`).
// None of these is or holds a definition or footnote definition, which `remove_subtree` relies
// on, as it finds a tree's bindings after some of its removals (see its order argument), and debug
// builds check it where they are removed (`remove_children`).
fn removed(node: &Node, phrasing: bool) -> Option<RepairKind> {
    let kind = &node.kind;
    if empty_text(kind) || (phrasing && empty_html(kind)) {
        Some(RepairKind::RemoveEmptyPhrasing)
    } else if phrasing && empty_code(kind) {
        Some(RepairKind::RemoveEmptyCode)
    } else if attention(kind) && node.first_child.is_none() {
        Some(RepairKind::RemoveEmptyAttention)
    } else {
        None
    }
}

// Whether a node is a paragraph without children, which Markdown cannot write, unless it is the paragraph of a task item, its first block, as `first` tells, which is written as the checkbox alone, an empty task.
fn empty_paragraph(nodes: Nodes<'_>, node: &Node, first: bool) -> bool {
    matches!(node.kind, EventKind::Start(Tag::Paragraph { .. }))
        && node.first_child.is_none()
        && !(first
            && node.parent.is_some_and(|item| {
                matches!(
                    nodes[item.index()].kind,
                    EventKind::Start(Tag::Item {
                        checked: Some(_),
                        ..
                    })
                )
            }))
}

// The children from `first`, a first child, on, without separators or the empty paragraphs normalizing removes.
fn blocks(nodes: Nodes<'_>, first: Option<NodeIndex>) -> impl Iterator<Item = NodeIndex> + '_ {
    let mut before = false;
    core::iter::successors(first, move |id| nodes[id.index()].next_sibling).filter(move |id| {
        let node = &nodes[id.index()];
        if matches!(node.kind, EventKind::Separator { .. }) {
            return false;
        }
        !empty_paragraph(nodes, node, !core::mem::replace(&mut before, true))
    })
}

// Whether a child of a list, an item, is empty once normalizing removes its empty paragraphs and
// the definitions whose labels start with `^` that it removes (`removed_caret`): all its children
// are separators and those, as nothing before one is then kept, but a task item's first empty
// paragraph, which it keeps (`empty_paragraph`).
fn empty_item(nodes: Nodes<'_>, node: &Node, source: &str, options: &crate::ParseOptions) -> bool {
    let mut first = true;
    core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling).all(|id| {
        let node = &nodes[id.index()];
        matches!(node.kind, EventKind::Separator { .. })
            || caret_definition(&node.kind, source, options)
            || empty_paragraph(nodes, node, core::mem::replace(&mut first, false))
    })
}

// Whether `kind` is a link reference definition whose label starts with `^`, and holds no
// whitespace, which reads back as a footnote definition at the start of a line where `options`
// read those (`block_parser::caret_definition_label`). The writer asks it too.
pub(crate) fn caret_definition(
    kind: &EventKind<'_>,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    matches!(kind, EventKind::Definition { label, .. }
    if crate::block_parser::caret_definition_label(
        label.resolve(source).expect("document text is validated"),
        options,
    ))
}

// Whether `kind`, a child of a container after a definition where `after_definition`, not
// counting separators, is a caret definition (`caret_definition`) that has no spelling there
// (#208): the writer writes one only on a line that continues the definition before it, as at the
// start of a line it reads as a footnote definition. The writer refuses one, and normalizing
// removes it (`removed_caret`), decided by the maintainer on 2026-12-30.
pub(crate) fn caret_definition_alone(
    kind: &EventKind<'_>,
    after_definition: bool,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    !after_definition && caret_definition(kind, source, options)
}

// Whether `node`, a child of a container, is a definition that normalizing removes, as it has no
// spelling (`caret_definition_alone`), `before` being the last block kept before it, if any. Each
// reference bound to it is a resource first (`resource_caret_references`).
fn removed_caret(
    nodes: Nodes<'_>,
    node: &Node,
    before: Option<NodeIndex>,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    let after_definition = before
        .is_some_and(|before| matches!(nodes[before.index()].kind, EventKind::Definition { .. }));
    caret_definition_alone(&node.kind, after_definition, source, options)
}

// Whether the parser puts a separator after the block `previous`, before another: after every
// block but a definition, a footnote definition, an item and a tight paragraph, and after a
// list too where a definition follows, as cmark ends a list's HTML with a line ending (#260).
fn parted(nodes: Nodes<'_>, previous: NodeIndex) -> bool {
    match nodes[previous.index()].kind {
        EventKind::Definition { .. }
        | EventKind::Start(Tag::FootnoteDefinition { .. } | Tag::Item { .. }) => false,
        EventKind::Start(Tag::Paragraph) if tight_paragraph(nodes, previous) => false,
        _ => true,
    }
}

// The forms of separator the parser gives: a line ending, and an empty one that only ends
// non-empty output, which it gives at the end of a document. Any other is neither.
const LINE: u8 = 1;
const CONDITIONAL: u8 = 2;
const OTHER: u8 = 4;

// The form of the separator of `value` and `conditional`.
fn separator_form(value: &Text<'_>, conditional: bool, source: &str) -> u8 {
    match (
        value.resolve(source).expect("document text is validated"),
        conditional,
    ) {
        ("\n", false) => LINE,
        ("", true) => CONDITIONAL,
        _ => OTHER,
    }
}

// What the parser puts in a place of the child list of a container of blocks: how many
// separators, of which forms, and the form a separator added or rewritten there takes.
struct Place {
    count: core::ops::RangeInclusive<usize>,
    forms: u8,
    form: (&'static str, bool),
}

// What the parser puts in the place after the block `previous`, if any, and before `next`, if
// any, in a container of blocks, which is the attached root when `root` is some, with
// frontmatter when it is `Some(true)`: none before the first block, but a conditional one in a root that holds only
// frontmatter; a line ending between two blocks that `parted` says it parts, and none between
// others; and after the last block, at most one, where the parser's choice depends on the
// source: at the end of the attached document, a line ending or a conditional one after a block
// whose last leaf holds content, as `final_separator` finds, and a conditional one after any
// other, a definition included; and a line ending after a table that ends any other container,
// which a blank line after it in the container gives; none elsewhere.
fn place(
    nodes: Nodes<'_>,
    root: Option<bool>,
    previous: Option<NodeIndex>,
    next: Option<NodeIndex>,
) -> Place {
    match (previous, next) {
        (None, None) if root == Some(true) => Place {
            count: 0..=1,
            forms: CONDITIONAL,
            form: ("", true),
        },
        (Some(previous), Some(_)) if parted(nodes, previous) => Place {
            count: 1..=1,
            forms: LINE,
            form: ("\n", false),
        },
        (Some(last), None) if root.is_some() => {
            if populated(nodes, last) {
                Place {
                    count: 0..=1,
                    forms: LINE | CONDITIONAL,
                    form: ("\n", false),
                }
            } else {
                Place {
                    count: 0..=1,
                    forms: CONDITIONAL,
                    form: ("", true),
                }
            }
        }
        (Some(last), None)
            if matches!(
                nodes[last.index()].kind,
                EventKind::Start(Tag::Table { .. })
            ) =>
        {
            Place {
                count: 0..=1,
                forms: LINE,
                form: ("\n", false),
            }
        }
        _ => Place {
            count: 0..=0,
            forms: 0,
            form: ("\n", false),
        },
    }
}

// Whether `root` is a document with frontmatter.
fn frontmatter(nodes: Nodes<'_>, root: NodeIndex) -> bool {
    matches!(
        nodes[root.index()].kind,
        EventKind::Start(Tag::Document {
            frontmatter: Some(_),
            ..
        })
    )
}

// Whether the last leaf of `last`, the last block of a document, through block quotes, lists and
// items, holds content, after which the parser ends the document with a line ending.
fn populated(nodes: Nodes<'_>, last: NodeIndex) -> bool {
    let mut leaf = last;
    while matches!(
        nodes[leaf.index()].kind,
        EventKind::Start(Tag::BlockQuote | Tag::List { .. } | Tag::Item { .. })
    ) {
        let Some(child) = core::iter::successors(nodes[leaf.index()].first_child, |id| {
            nodes[id.index()].next_sibling
        })
        .filter(|id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
        .last() else {
            break;
        };
        leaf = child;
    }
    matches!(
        nodes[leaf.index()].kind,
        EventKind::Start(Tag::Paragraph | Tag::Heading(_) | Tag::Table { .. })
            | EventKind::Rule
            | EventKind::CodeBlock { .. }
            | EventKind::Html { block: true, .. }
    )
}

// Whether each place in the child list of `parent`, which is the attached root when `at_root`,
// holds what `place` says the parser puts there, or `parent` holds no blocks to part.
fn separators_settled(nodes: Nodes<'_>, source: &str, parent: NodeIndex, at_root: bool) -> bool {
    if !crate::bindings::holds_blocks(&nodes[parent.index()].kind) {
        return true;
    }
    let root = at_root.then(|| frontmatter(nodes, parent));
    // The block before the current place, and how many separators the place holds, of which forms.
    let (mut previous, mut count, mut forms) = (None, 0, 0);
    let fits = |previous, next, count, forms: u8| {
        let place = place(nodes, root, previous, next);
        place.count.contains(&count) && forms & !place.forms == 0
    };
    let mut child = nodes[parent.index()].first_child;
    while let Some(id) = child {
        match &nodes[id.index()].kind {
            EventKind::Separator { value, conditional } => {
                count += 1;
                forms |= separator_form(value, *conditional, source);
            }
            // An inline document holds phrasing, and no blocks to part.
            kind if kind.class() == crate::stream::Class::Phrasing => return true,
            _ if !fits(previous, Some(id), count, forms) => return false,
            _ => (previous, count, forms) = (Some(id), 0, 0),
        }
        child = nodes[id.index()].next_sibling;
    }
    fits(previous, None, count, forms)
}

// Whether `id` is a paragraph that renders without `<p>`, as its parent is an item of a tight
// list, which the renderer finds the same way.
pub(crate) fn tight_paragraph(nodes: Nodes<'_>, id: NodeIndex) -> bool {
    let node = &nodes[id.index()];
    matches!(node.kind, EventKind::Start(Tag::Paragraph))
        && node.parent.is_some_and(|item| {
            matches!(nodes[item.index()].kind, EventKind::Start(Tag::Item { .. }))
                && nodes[item.index()].parent.is_some_and(|list| {
                    matches!(
                        nodes[list.index()].kind,
                        EventKind::Start(Tag::List { tight: true, .. })
                    )
                })
        })
}

// Whether a node is an item of a tight list, whose blocks are written without a blank line between them.
fn tight_item(nodes: Nodes<'_>, node: &Node) -> bool {
    matches!(node.kind, EventKind::Start(Tag::Item { .. }))
        && node.parent.is_some_and(|list| {
            matches!(
                nodes[list.index()].kind,
                EventKind::Start(Tag::List { tight: true, .. })
            )
        })
}

// Whether a block is a paragraph or a link reference definition, which is read from the front of a paragraph's text, so that the line after either continues that paragraph unless it interrupts one (#249).
fn reads_as_paragraph(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
    )
}

// Whether a node is a list whose first item, not counting separators, is empty. In an item of a tight list, such a list cannot be written after a paragraph: an empty item cannot interrupt a paragraph, and a `-` alone under one is a setext underline.
fn starts_empty(
    nodes: Nodes<'_>,
    node: &Node,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    matches!(node.kind, EventKind::Start(Tag::List { .. }))
        && core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling)
            .find(|id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
            .is_some_and(|id| empty_item(nodes, &nodes[id.index()], source, options))
}

// Whether a node is a separator between blocks.
fn separator(nodes: Nodes<'_>, id: Option<NodeIndex>) -> bool {
    id.is_some_and(|id| matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
}

// The last child of `parent`, which its first child's `previous` link leads to.
fn last_child(nodes: Nodes<'_>, parent: NodeIndex) -> Option<NodeIndex> {
    nodes[parent.index()]
        .first_child
        .and_then(|first| nodes[first.index()].previous)
}

// The sibling before the child `id`, or `None` for a first child.
fn previous_sibling(nodes: Nodes<'_>, id: NodeIndex) -> Option<NodeIndex> {
    let node = &nodes[id.index()];
    let parent = node.parent.expect("only a child has siblings");
    if nodes[parent.index()].first_child == Some(id) {
        None
    } else {
        node.previous
    }
}

// Whether `block` is one whose first line may read as another block once written, an HTML block or
// a link reference definition, which the writer is then asked (`first_line_reads_as_block`): a
// paragraph, but a task item's, whose checkbox is written first, a heading of level 1 or 2, which
// may be written setext, or an inline document, whose first child is inline HTML whose value
// alone starts an HTML block of kinds 1 to 6, or of kind 7 where nothing but whitespace and a
// line ending can follow it on its line, which that kind needs, or a link whose text holds inline
// code or HTML with a `]`, or an autolink, the only link left in a link, which can give the `]:`
// of a definition that no escape keeps from it, or, where the options read namespaced tags, an
// autolink alone on its line so, which can read as a tag of kind 7, as `<mailto:a>`. Each is
// asked once, as the blocks are entered, the first child's kind first, as nearly every block
// starts with text, and the text of a link first in its block is walked, which nearly no block's
// is.
fn first_line_candidate(
    syntax: &spellings::Spellings,
    source: &str,
    options: &crate::ParseOptions,
    nodes: Nodes<'_>,
    block: NodeIndex,
) -> bool {
    let node = &nodes[block.index()];
    let Some(first) = node.first_child else {
        return false;
    };
    // The value of inline HTML first, or none for a link first.
    let html = match &nodes[first.index()].kind {
        EventKind::Html {
            value,
            block: false,
        } => Some(value),
        EventKind::Start(Tag::Link(_)) => None,
        _ => return false,
    };
    if !(matches!(
        node.kind,
        EventKind::Start(Tag::Paragraph | Tag::Heading(1 | 2))
    ) || inline_root(nodes, node))
        || is_task_paragraph(nodes, block)
    {
        return false;
    }
    match html {
        Some(value) => {
            let bytes = text(value, source).as_bytes();
            crate::block_parser::html_interrupts_paragraph(bytes)
                || alone_on_line(source, nodes, first)
                    && crate::block_parser::starts_html_block(bytes, options)
        }
        None => {
            options.html_tag_namespaces
                && alone_on_line(source, nodes, first)
                && autolink(syntax, source, nodes, first, false)
                || nodes
                    .descendants(first)
                    .any(|id| match &nodes[id.index()].kind {
                        EventKind::Code { value, .. } | EventKind::Html { value, .. } => {
                            memchr::memchr(b']', text(value, source).as_bytes()).is_some()
                        }
                        EventKind::Start(Tag::Link(_)) => id != first,
                        _ => false,
                    })
        }
    }
}

// Whether nothing but spaces, tabs and a line ending can follow `id` on its line once written: it
// is last, or a break or text of spaces and tabs alone follows it, as text with a line ending
// writes it `&#xA;` (contract 1.4). An HTML block of kind 7 needs its tag alone on its line so.
fn alone_on_line(source: &str, nodes: Nodes<'_>, id: NodeIndex) -> bool {
    nodes[id.index()]
        .next_sibling
        .is_none_or(|next| match &nodes[next.index()].kind {
            EventKind::SoftBreak(_) | EventKind::HardBreak => true,
            EventKind::Text(value) => text(value, source)
                .bytes()
                .all(|byte| matches!(byte, b' ' | b'\t')),
            _ => false,
        })
}

// The value of inline code `value` with a space before each `|` after an odd number of
// backslashes, from which the parser takes the last backslash out in a table cell before it reads
// the code, as joining code puts one there (#494), so that a cell holds it. Each run of
// backslashes is passed once, so this takes time linear in `value`.
fn spaced_cell_code(value: &str) -> String {
    use crate::block_parser::table::escaped;
    let bytes = value.as_bytes();
    let mut spaced = String::with_capacity(value.len() + 4);
    let mut from = 0;
    for at in memchr::memchr_iter(b'|', bytes) {
        if escaped(bytes, at) {
            spaced.push_str(&value[from..at]);
            spaced.push(' ');
            from = at;
        }
    }
    spaced.push_str(&value[from..]);
    spaced
}

// The span of two joined nodes. Constructed nodes have an empty span, which joining does not extend.
fn joined_span(left: &Range<usize>, right: &Range<usize>) -> Range<usize> {
    if left.is_empty() {
        right.clone()
    } else if right.is_empty() {
        left.clone()
    } else {
        left.start.min(right.start)..left.end.max(right.end)
    }
}

// Whether normalization joins `kind` into the child kept before it: text after text, inline code after inline code that has no language of its own, a soft break after a soft or hard break, which the parser never gives, as a line ending after another ends the paragraph (#492), and a hard break holds its own, and attention after attention of the same kind.
fn joined(kept: Option<&EventKind<'_>>, kind: &EventKind<'_>) -> bool {
    kept.is_some_and(|kept| {
        matches!(
            (kept, kind),
            (EventKind::Text(_), EventKind::Text(_))
                | (
                    EventKind::Code { .. },
                    EventKind::Code { language: None, .. }
                )
                | (
                    EventKind::SoftBreak(_) | EventKind::HardBreak,
                    EventKind::SoftBreak(_)
                )
        ) || same_attention(kept, kind)
    })
}

// Whether `node` is a root that holds phrasing, an inline document, which is written as a
// paragraph's content, so its phrasing is normalized as a paragraph's (#347).
fn inline_root(nodes: Nodes<'_>, node: &Node) -> bool {
    matches!(node.kind, EventKind::Start(Tag::Document { .. }))
        && node.first_child.is_some_and(|first| {
            nodes[first.index()].kind.class() == crate::stream::Class::Phrasing
        })
}

// Whether a node is a paragraph, heading or table cell, whose phrasing normalization removes breaks at the edges of.
fn block_phrasing(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Paragraph { .. } | Tag::Heading(_) | Tag::TableCell)
    )
}

// Whether a link is written as an autolink, `<…>`, which is the only link the parser reads inside
// another link's text: one stored in that form, without a title, whose only child is text that
// reads back as an autolink to its destination, and in a table cell, without a `|` after an odd
// number of backslashes, as the serializer writes each `|` there escaped, which the parser reads
// back as `|` (#477).
fn autolink(
    syntax: &spellings::Spellings,
    source: &str,
    nodes: Nodes<'_>,
    id: NodeIndex,
    cell: bool,
) -> bool {
    let node = &nodes[id.index()];
    let EventKind::Start(Tag::Link(Target::Resource {
        destination,
        title: None,
    })) = &node.kind
    else {
        return false;
    };
    // Its text, joined as normalizing joins it, read before its form, which is inferred.
    let mut text = Cow::Borrowed("");
    for child in core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling) {
        let EventKind::Text(value) = &nodes[child.index()].kind else {
            return false;
        };
        let value = value.resolve(source).expect("document text is validated");
        if text.is_empty() {
            text = Cow::Borrowed(value);
        } else {
            text.to_mut().push_str(value);
        }
    }
    let form = syntax
        .get(id)
        .or_infer(|| crate::node_syntax::infer(source, node.span.clone(), &node.kind));
    matches!(
        form,
        Some(NodeSyntax::Link {
            form: crate::LinkForm::Angle
        })
    ) && angle_reads_back(
        &text,
        destination
            .resolve(source)
            .expect("document text is validated"),
    ) && (!cell || crate::block_parser::table::writable_with_pipes(&text))
}

// Whether normalizing unwraps a node, given the nodes that enclose it: strikethrough, emphasis or
// strong inside other attention of its kind (`nested`), and a link inside another link that is
// not written as an autolink.
fn unwrapped(
    syntax: &spellings::Spellings,
    source: &str,
    nodes: Nodes<'_>,
    id: NodeIndex,
    enclosing: Enclosing,
) -> bool {
    match nodes[id.index()].kind {
        EventKind::Start(Tag::Delete | Tag::Emphasis | Tag::Strong) => {
            nested(&nodes[id.index()].kind, enclosing)
        }
        EventKind::Start(Tag::Link { .. }) => {
            enclosing.links > 0 && !autolink(syntax, source, nodes, id, enclosing.cells > 0)
        }
        _ => false,
    }
}

// Whether `kind` is strikethrough, emphasis or strong inside other attention of its kind, at any
// depth, through links and images too, which normalizing unwraps: it renders as the attention
// around it does, and the writer has no spelling for many such shapes.
fn nested(kind: &EventKind<'_>, enclosing: Enclosing) -> bool {
    match kind {
        EventKind::Start(Tag::Delete) => enclosing.deletes > 0,
        EventKind::Start(Tag::Emphasis) => enclosing.emphases > 0,
        EventKind::Start(Tag::Strong) => enclosing.strongs > 0,
        _ => false,
    }
}

// The strikethrough, emphasis, strong, links and table cells that enclose a node.
#[derive(Clone, Copy, Default)]
struct Enclosing {
    deletes: usize,
    emphases: usize,
    strongs: usize,
    links: usize,
    cells: usize,
    // Headings of rank 3 or more, which are written ATX, on one line.
    headings: usize,
    images: usize,
}

impl Enclosing {
    // The count that `kind` adds to, if it is one that encloses, found by one match.
    fn count(&mut self, kind: &EventKind<'_>) -> Option<&mut usize> {
        let EventKind::Start(tag) = kind else {
            return None;
        };
        Some(match tag {
            Tag::Delete => &mut self.deletes,
            Tag::Emphasis => &mut self.emphases,
            Tag::Strong => &mut self.strongs,
            Tag::Link(_) => &mut self.links,
            Tag::TableCell => &mut self.cells,
            Tag::Heading(rank) if *rank > 2 => &mut self.headings,
            Tag::Image(_) => &mut self.images,
            _ => return None,
        })
    }
    // Count a node as enclosing the nodes below it.
    fn enter(&mut self, kind: &EventKind<'_>) {
        if let Some(count) = self.count(kind) {
            *count += 1;
        }
    }
    // Stop counting a node once the nodes below it are passed.
    fn leave(&mut self, kind: &EventKind<'_>) {
        if let Some(count) = self.count(kind) {
            *count -= 1;
        }
    }
    // Whether what this encloses is written on one line, where a line ending in a label cannot be.
    fn one_line(self) -> bool {
        self.cells > 0 || self.headings > 0
    }
}

// What `remove_subtree` keeps for the footnote calls and links that it meets inside links: what
// it needs to find the outermost link around them without keeping it as it walks, and the last
// outermost link it looked through for calls before unwrapping a link in it. The walk unwraps
// each link inside a link before it goes down into it, but for autolinks, which hold no call or
// link, so the nearest link above a node it checks is the outermost one. Strikethrough, emphasis
// and strong inside their own kind are unwrapped too, so between two images, or an image and the
// link, a search up passes at most one of each; only images, which nothing unwraps, nest without
// bound.
#[derive(Default)]
struct OutermostLinks {
    // The last outermost link that `before_unwrapping_link` looked at.
    looked_through: Option<NodeIndex>,
    // For each count of images around an image, the last image with that count that a search
    // went up through, with the link above it. Two such images are in subtrees apart, and the
    // walk leaves a subtree for good, so each image is recorded once at most, and the searches
    // take time linear in the images, the calls and the links that they set off from.
    images: Vec<(NodeIndex, NodeIndex)>,
}

impl OutermostLinks {
    // The link that is `id` or the nearest above it, where `id`, which `images` images enclose,
    // itself among them, is in a link: the outermost one, as the walk has unwrapped the links
    // inside it.
    fn outermost_link(&mut self, nodes: Nodes<'_>, id: NodeIndex, images: usize) -> NodeIndex {
        let parent = |id: NodeIndex| {
            nodes[id.index()]
                .parent
                .expect("a node in a link has a parent")
        };
        // Up to the link, or to an image recorded with it.
        let (mut at, mut count) = (id, images);
        let link = loop {
            match nodes[at.index()].kind {
                EventKind::Start(Tag::Link(_)) => break at,
                EventKind::Start(Tag::Image(_)) => {
                    if let Some(&(image, link)) = self.images.get(count - 1) {
                        if image == at {
                            break link;
                        }
                    }
                    count -= 1;
                }
                _ => {}
            }
            at = parent(at);
        };
        // Record the images passed below where that stopped.
        let (stop, mut here, mut count) = (at, id, images);
        while here != stop {
            if matches!(nodes[here.index()].kind, EventKind::Start(Tag::Image(_))) {
                if self.images.len() < count {
                    self.images.resize(count, (here, link));
                }
                self.images[count - 1] = (here, link);
                count -= 1;
            }
            here = parent(here);
        }
        link
    }
}

// The node after `id` in document order within the subtree at `root`, keeping `enclosing` as the strikethrough, links and table cells that enclose the current node.
fn next_enclosed(
    nodes: Nodes<'_>,
    root: NodeIndex,
    id: NodeIndex,
    enclosing: &mut Enclosing,
) -> Option<NodeIndex> {
    let node = &nodes[id.index()];
    if let Some(child) = node.first_child {
        enclosing.enter(&node.kind);
        return Some(child);
    }
    let mut at = id;
    loop {
        if at == root {
            return None;
        }
        let node = &nodes[at.index()];
        if let Some(next) = node.next_sibling {
            return Some(next);
        }
        at = node
            .parent
            .expect("a descendant has a parent before its subtree root");
        enclosing.leave(&nodes[at.index()].kind);
    }
}

// How much of a child, at one of its edges, is whitespace that normalization moves out of attention.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    // The child does not start or end with whitespace.
    None,
    // The text has whitespace at this edge, up to or from this byte offset.
    Part(usize),
    // The whole child is whitespace.
    All,
}

// Whitespace at the edge of emphasis, strong or strikethrough, which Markdown cannot write there: Unicode whitespace, as CommonMark flanking classifies it.
fn unicode_whitespace(character: char) -> bool {
    character.is_whitespace()
}

// The whitespace at the start of a child: a soft break, or text that starts with it, and a hard
// break where `hard` is set, in what is written on one line, where it becomes text of a line ending
// once the edges are settled (`settle_one_line`).
fn leading_edge(kind: &EventKind<'_>, source: &str, hard: bool) -> Edge {
    match kind {
        EventKind::SoftBreak(_) => Edge::All,
        EventKind::HardBreak if hard => Edge::All,
        EventKind::Text(text) => {
            let value = text.resolve(source).expect("document text is validated");
            let rest = value.trim_start_matches(unicode_whitespace);
            if rest.is_empty() {
                Edge::All
            } else if rest.len() == value.len() {
                Edge::None
            } else {
                Edge::Part(value.len() - rest.len())
            }
        }
        _ => Edge::None,
    }
}

// The whitespace at the end of a child: a soft or hard break, or text that ends with it.
fn trailing_edge(kind: &EventKind<'_>, source: &str) -> Edge {
    match kind {
        EventKind::SoftBreak(_) | EventKind::HardBreak => Edge::All,
        EventKind::Text(text) => {
            let value = text.resolve(source).expect("document text is validated");
            let rest = value.trim_end_matches(unicode_whitespace);
            if rest.is_empty() {
                Edge::All
            } else if rest.len() == value.len() {
                Edge::None
            } else {
                Edge::Part(rest.len())
            }
        }
        _ => Edge::None,
    }
}

// Split `text` at byte `at`, keeping the part before it and returning the part after it, without copying source or literal text.
fn split_text(text: &mut Text<'static>, at: usize) -> Text<'static> {
    match text {
        Text::Source(range) => {
            let tail = range.start + at..range.end;
            range.end = tail.start;
            Text::Source(tail)
        }
        Text::Literal(value) => {
            let (head, tail) = value.split_at(at);
            *value = head;
            Text::Literal(tail)
        }
        Text::Value(Cow::Borrowed(value)) => {
            let (head, tail) = value.split_at(at);
            *value = head;
            Text::Value(Cow::Borrowed(tail))
        }
        Text::Value(Cow::Owned(value)) => Text::Value(Cow::Owned(value.split_off(at))),
    }
}

// Join the value of `right` onto `left`, extending a source range when the two are contiguous.
fn join_text(left: &mut Text<'static>, right: &Text<'_>, source: &str) {
    match (&*left, right) {
        (Text::Source(left_range), Text::Source(right_range))
            if left_range.end == right_range.start =>
        {
            *left = Text::Source(left_range.start..right_range.end);
        }
        _ => left
            .to_mut(source)
            .push_str(right.resolve(source).expect("document text is validated")),
    }
}

// The helpers below are how the edits and every rule of `normalize` change a child list, and each
// keeps every node's `previous` link what the parent and sibling links make it (`recomputed` in
// `edit_tests`), in time linear in what it moves at most: the sibling before a child, or, for a
// first child, the last child, and none without a parent. So nothing remakes the links after
// `normalize`, and what it calls, such as the judge of spacing (`Spacing`), can find a last child
// in constant time. An edit that builds a copy to normalize without them, as the attention edits
// do, links it first (`relink_subtree`).

// Unlink the child `id` from its parent's list, in constant time, leaving it a tree of its own.
fn unlink(nodes: &mut Arena, id: NodeIndex) {
    let parent = nodes[id.index()]
        .parent
        .expect("a child occurs in its parent's child list");
    let next = nodes[id.index()].next_sibling;
    let first = nodes[parent.index()]
        .first_child
        .expect("a child occurs in its parent's child list");
    if first == id {
        nodes[parent.index()].first_child = next;
        // The next child becomes the first, which leads to the last.
        if let Some(next) = next {
            nodes[next.index()].previous = nodes[id.index()].previous;
        }
    } else {
        let previous = nodes[id.index()]
            .previous
            .expect("a child has a previous link");
        nodes[previous.index()].next_sibling = next;
        nodes[next.unwrap_or(first).index()].previous = Some(previous);
    }
    let node = &mut nodes[id.index()];
    node.parent = None;
    node.next_sibling = None;
    node.previous = None;
    nodes.unlinked(id);
}

// Link `run`, the first and last of siblings in a list of their own, whose parent links already
// lead to `parent` and whose links between them hold, into `parent` after `before`, a child of
// it, or first, in constant time.
fn link_run(
    nodes: &mut Arena,
    parent: NodeIndex,
    (first, last): (NodeIndex, NodeIndex),
    before: Option<NodeIndex>,
) {
    let next = match before {
        Some(before) => nodes[before.index()].next_sibling.replace(first),
        None => nodes[parent.index()].first_child.replace(first),
    };
    nodes[last.index()].next_sibling = next;
    // A first child leads to the last, which the old first child led to, or is the run's.
    nodes[first.index()].previous = match (before, next) {
        (Some(_), _) => before,
        (None, Some(next)) => nodes[next.index()].previous,
        (None, None) => Some(last),
    };
    let next = next.unwrap_or_else(|| {
        nodes[parent.index()]
            .first_child
            .expect("the parent holds the run")
    });
    nodes[next.index()].previous = Some(last);
}

// Unlink the children of `parent` after `last`, one of them, or all of them without it, as one
// run whose links between them stay, in constant time, and return its first and last, if it has
// any. Its parent links stay for the caller to set.
fn split_off(
    nodes: &mut Arena,
    parent: NodeIndex,
    last: Option<NodeIndex>,
) -> Option<(NodeIndex, NodeIndex)> {
    let head = nodes[parent.index()].first_child?;
    let end = nodes[head.index()]
        .previous
        .expect("a first child leads to the last");
    let Some(last) = last else {
        nodes[parent.index()].first_child = None;
        return Some((head, end));
    };
    let first = nodes[last.index()].next_sibling.take()?;
    nodes[head.index()].previous = Some(last);
    Some((first, end))
}

// Detach the children of `parent` after `last`, one of them, or all of them without it, each a
// tree of its own, in time linear in them.
fn detach_after(nodes: &mut Arena, parent: NodeIndex, last: Option<NodeIndex>) {
    let mut child = split_off(nodes, parent, last).map(|(first, _)| first);
    while let Some(id) = child {
        let node = &mut nodes[id.index()];
        child = node.next_sibling.take();
        node.parent = None;
        node.previous = None;
        nodes.unlinked(id);
    }
}

// Give the children of `run`, a run split off a list, the parent `parent`, in time linear in them.
fn reparent(nodes: &mut Arena, run: (NodeIndex, NodeIndex), parent: NodeIndex) {
    let mut child = Some(run.0);
    while let Some(id) = child {
        nodes[id.index()].parent = Some(parent);
        child = nodes[id.index()].next_sibling;
    }
}

// Move the children of `from` into `parent` after `before`, a child of it, or first, keeping
// their order, in time linear in them, and return the first of them, if `from` has any.
fn move_children(
    nodes: &mut Arena,
    from: NodeIndex,
    parent: NodeIndex,
    before: Option<NodeIndex>,
) -> Option<NodeIndex> {
    let run = split_off(nodes, from, None)?;
    reparent(nodes, run, parent);
    link_run(nodes, parent, run, before);
    Some(run.0)
}

// Free `root` and every node under it, a detached subtree that nothing outside it links to, and
// empty their spelling entries, in time linear in it. `pending` is empty scratch storage, and is
// left so.
fn free_subtree(
    nodes: &mut Arena,
    syntax: &mut spellings::Spellings,
    root: NodeIndex,
    pending: &mut Vec<NodeIndex>,
) {
    pending.push(root);
    while let Some(id) = pending.pop() {
        let mut child = nodes[id.index()].first_child;
        while let Some(next) = child {
            pending.push(next);
            child = nodes[next.index()].next_sibling;
        }
        nodes.free(id.index());
        syntax.free(id);
    }
}

// Unlink the child `id` and link its children in its place, in time linear in them, and return
// the first of them, or the child after it where it has none.
fn unwrap_node(nodes: &mut Arena, id: NodeIndex) -> Option<NodeIndex> {
    let parent = nodes[id.index()].parent.expect("only a child is unwrapped");
    let before = previous_sibling(nodes.view(), id);
    let after = nodes[id.index()].next_sibling;
    unlink(nodes, id);
    move_children(nodes, id, parent, before).or(after)
}

// Add a constructed node to the arena as a child of `parent`, with an empty span, for the caller to link.
fn push_node(nodes: &mut Arena, kind: EventKind<'static>, parent: NodeIndex) -> NodeIndex {
    let id = NodeIndex::new(nodes.len());
    nodes.push(Node {
        kind,
        span: 0..0,
        parent: Some(parent),
        first_child: None,
        next_sibling: None,
        previous: None,
    });
    id
}

// Whether the value of a code block cannot be written where it is: it is not empty and has no final line ending, which only the last block of a document can lack, as the parser stores one for an unclosed fence or indented code that ends the source without one ([`EventKind::CodeBlock`]). `last` is whether the block is the last node of the document.
fn unwritten_block_value(value: &str, last: bool) -> bool {
    !(last || value.is_empty() || value.ends_with('\n'))
}

// The end condition `Document::close_html_blocks` adds to `id`, an HTML block of kinds 1–5 that
// its last line does not close, after which a block follows in its container, not counting
// separators.
fn unclosed_html_end(nodes: Nodes<'_>, id: NodeIndex, source: &str) -> Option<String> {
    let EventKind::Html { value, block: true } = &nodes[id.index()].kind else {
        return None;
    };
    core::iter::successors(nodes[id.index()].next_sibling, |&id| {
        nodes[id.index()].next_sibling
    })
    .find(|&id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))?;
    crate::block_parser::html_block_end(value.resolve(source).expect("document text is validated"))
}

// Close the code block `node`, as the writer writes it, if it is a fence the parser left unclosed with a sibling after it, which only an edit gives, as appending a block after `` ```\nx ``: an unclosed fence runs to the end of its container, and the renderer ends one with a line ending in place of the separator after a closed one, so with a sibling after it the HTML has a line ending more than the writer's closed fence reads back with (#478). Then add a final line ending to its value if it cannot be written without one, as `unwritten_block_value` says, given whether it is the last node of the document.
fn settle_code(nodes: &mut Arena, id: NodeIndex, source: &str, last: bool) {
    let followed = nodes[id.index()].next_sibling.is_some();
    if followed
        && matches!(
            nodes[id.index()].kind,
            EventKind::CodeBlock { unclosed: true, .. }
        )
    {
        nodes.repaired(RepairKind::CloseFence, id);
    }
    let EventKind::CodeBlock {
        value, unclosed, ..
    } = &mut nodes[id.index()].kind
    else {
        unreachable!("only code blocks are settled");
    };
    *unclosed &= !followed;
    let resolved = value.resolve(source).expect("document text is validated");
    if !unwritten_block_value(resolved, last) {
        return;
    }
    let mut written = String::with_capacity(resolved.len() + 1);
    written.push_str(resolved);
    written.push('\n');
    *value = Text::from(written);
    // The renderer ends a value without a final line ending with the output's line ending, which
    // is LF only where the document records LF.
    let lf = matches!(
        nodes[NodeIndex::ROOT.index()].kind,
        EventKind::Start(Tag::Document {
            line_ending: Some(crate::LineEnding::LineFeed),
            ..
        })
    );
    let kind = if lf {
        RepairKind::CodeFinalLineEnding
    } else {
        RepairKind::CodeFinalLineEndingNotLf
    };
    nodes.repaired(kind, id);
}

// How `normalize_label` changes a label.
enum LabelChange {
    // The label becomes this one.
    Set(String),
    // A link or image becomes a resource.
    Drop,
}

// The label of a node that has one that normalizing may change (`label_change`).
#[derive(Clone, Copy)]
enum Label<'k, 'a> {
    // A link's or image's reference.
    Reference {
        label: &'k Text<'a>,
        kind: crate::ReferenceKind,
        image: bool,
        // In a table cell, where `label_change` gives a full reference a resource where its
        // label binds there in no spelling.
        cell: bool,
    },
    Definition(&'k Text<'a>),
    // A footnote call's label, or its identifier where it has none, which is what it writes.
    Call(&'k Text<'a>),
}

// The label of `kind` that `label_change` may change, if it has one: a reference's, a
// definition's or a footnote call's, so that normalizing asks it of no other node.
#[inline]
fn label_of<'k, 'a>(kind: &'k EventKind<'a>, cell: bool) -> Option<Label<'k, 'a>> {
    match kind {
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
            target.reference().map(|reference| Label::Reference {
                label: &reference.label,
                kind: reference.kind,
                image: matches!(kind, EventKind::Start(Tag::Image(_))),
                cell,
            })
        }
        EventKind::Definition { label, .. } => Some(Label::Definition(label)),
        EventKind::FootnoteReference { identifier, label } => {
            Some(Label::Call(label.as_ref().unwrap_or(identifier)))
        }
        _ => None,
    }
}

// How `label` changes to get the shape that reads back wherever it is written, as `node_syntax::normalized_label` describes, where it is written on `one_line` or not, if it does. A link or image whose label still does not fit, which only a shortcut or collapsed reference's can be, becomes a resource, as does a full reference in a table cell whose label binds there in no spelling under `options` (`cell_label_binds_here`, #209), decided by the maintainer on 2026-12-30, and, with footnotes, a shortcut or collapsed image whose label starts with `^`, as `![^` starts no image (`node_syntax::caret_reference`), by the general rule of `design/spelling.md`'s *No spelling*, as whether it has a spelling depends on its binding: where nothing binds it, it is text already (`unbinds`), and with unbound references too no tree holds such an image (`EventKind::validate`).
fn label_change(
    label: Label<'_, '_>,
    source: &str,
    one_line: bool,
    options: &crate::ParseOptions,
) -> Option<LabelChange> {
    use crate::node_syntax::{label_fits, normalized_label};
    fn resolved<'v>(value: &'v Text<'_>, source: &'v str) -> &'v str {
        value.resolve(source).expect("document text is validated")
    }
    let resolve = |value| resolved(value, source);
    match label {
        Label::Reference {
            label,
            kind,
            image,
            cell,
        } => {
            let label = resolve(label);
            let normalized = normalized_label(label, one_line, false);
            let written = normalized.as_deref().unwrap_or(label);
            let full = kind == crate::ReferenceKind::Full;
            let binds = cell_label_binds_here(written, kind, image, cell, options);
            // A shortcut or collapsed image with a `^` label starts no image (#12); normalizing
            // changes only the lines of a label after its first, so its first is read as it is.
            let caret = image
                && !full
                && options.footnote
                && crate::node_syntax::caret_reference(label, kind, image);
            if label_fits(written) && binds && !caret {
                normalized.map(LabelChange::Set)
            } else {
                Some(LabelChange::Drop)
            }
        }
        Label::Definition(label) => {
            normalized_label(resolve(label), false, true).map(LabelChange::Set)
        }
        // A footnote call's label is at most as long as a full reference's, and it is no longer
        // on one line, so it always fits.
        Label::Call(label) => {
            normalized_label(resolve(label), one_line, false).map(LabelChange::Set)
        }
    }
}

// Whether a reference of `kind`, an image where `image`, whose label is written `written`, binds
// as itself where it is, in a table cell where `cell`: only a full one there whose label holds a
// `|` may not, as the parser takes the backslash out of `\|` in a cell before it reads the label
// (`markdown::cell_label_binds`, #209). Normalizing makes one that does not a resource, or its
// text where nothing binds it (`label_change`, `unbinds`).
fn cell_label_binds_here(
    written: &str,
    kind: crate::ReferenceKind,
    image: bool,
    cell: bool,
    options: &crate::ParseOptions,
) -> bool {
    !cell
        || kind != crate::ReferenceKind::Full
        || crate::markdown::cell_label_binds(written, image, options)
}

// Apply `change`, the `label_change` of node `id`. A reference that
// becomes a resource takes the destination and title of the definition it is bound to in the tree
// under `root`, looked up with `lookup`, made once the first such reference needs it. It is out
// of line, as normalizing checks every node's label and changes few.
#[inline(never)]
fn normalize_label(
    nodes: &mut Arena,
    root: NodeIndex,
    id: NodeIndex,
    lookup: &mut Option<crate::bindings::Lookup<'_>>,
    source: &str,
    change: LabelChange,
) {
    // A reference whose label is dropped becomes a resource to where it leads. A reference or call
    // that nothing binds renders its label as text (`DocumentEvents::named`), and no other label
    // renders: a call in a link that renders as a link, which renders so too, is text by now
    // (`remove_subtree`).
    let cx = crate::bindings::Context {
        source,
        nodes: &*nodes,
        root: NodeIndex::ROOT,
    };
    let new = || crate::bindings::Lookup::new(cx, root);
    let scratch = &mut crate::bindings::Scratch::default();
    let (repair, resource) = match (&nodes[id.index()].kind, &change) {
        (kind @ EventKind::Start(Tag::Link(_) | Tag::Image(_)), LabelChange::Drop) => {
            let definition = lookup
                .get_or_insert_with(new)
                .definition_of(cx, kind, scratch)
                .expect("normalizing leaves no unbound reference");
            let resource = match &nodes[definition.index()].kind {
                EventKind::Definition {
                    destination, title, ..
                } => Target::Resource {
                    destination: destination.clone(),
                    title: title.clone(),
                },
                _ => unreachable!("a binding is a definition"),
            };
            (RepairKind::LabelToResource, Some(resource))
        }
        (EventKind::Definition { .. }, _) => (RepairKind::ReshapeLabel, None),
        (kind, _) if lookup.get_or_insert_with(new).unbound(cx, kind, scratch) => {
            (RepairKind::ReshapeRenderedLabel, None)
        }
        _ => (RepairKind::ReshapeLabel, None),
    };
    nodes.repaired(repair, id);
    match (&mut nodes[id.index()].kind, change) {
        (EventKind::Start(Tag::Link(target) | Tag::Image(target)), LabelChange::Drop) => {
            *target = resource.expect("a dropped label leaves a resource");
        }
        (EventKind::Start(Tag::Link(target) | Tag::Image(target)), LabelChange::Set(label)) => {
            match target {
                Target::Reference(reference) => reference.label = Text::from(label),
                _ => unreachable!("a document stores a reference by name"),
            }
        }
        (EventKind::Definition { label, .. }, LabelChange::Set(value)) => {
            *label = Text::from(value);
        }
        (EventKind::FootnoteReference { identifier, label }, LabelChange::Set(value)) => {
            *label.as_mut().unwrap_or(identifier) = Text::from(value);
        }
        _ => unreachable!("only a link or image drops its label"),
    }
}

// Scratch storage for normalizing, reused across trees so that normalizing allocates it once.
#[derive(Default)]
struct Scratch {
    trailing: Trailing,
    blocks: Vec<NodeIndex>,
    // The chains of the blocks left whose parents are not yet left (`settle_chains`).
    chains: Vec<Chain>,
    // The code blocks met, whose values wait for the end of the walk.
    codes: Vec<NodeIndex>,
    unsettled: Vec<(NodeIndex, bool)>,
    // The lists made to start at 1 in the list being left, with the numbers they started at.
    numbered: Vec<(NodeIndex, u32)>,
    // With unbound references, the shortcuts and collapsed references that the tree held when its
    // names were unbound, which what normalizing removes can put directly before a link, or after
    // a footnote call (`unbind_shortcuts`).
    shortcuts: Vec<NodeIndex>,
    // Whether the tree may hold a caret definition that settling removes, as it holds a label that
    // starts with `^` and the options read footnotes, so that `enter_block` looks for one.
    caret_labels: bool,
    // Whether a definition whose label starts with `^` was removed (`removed_caret`).
    carets: bool,
    // The blocks whose first line may read as another block (`first_line_candidate`).
    firsts: Vec<NodeIndex>,
}

// A table that ends `owner`, or is it, through the last blocks of the items, lists and footnote
// definitions between them (`settle_chains`).
struct Chain {
    owner: NodeIndex,
    table: NodeIndex,
    // How many separators were after the table before its places were settled.
    after: usize,
    // Whether a list in the chain was made tight or loose.
    changed: bool,
}

// Scratch storage for moving whitespace out of the ends of nested attention, reused across child lists so normalizing allocates it once.
#[derive(Default)]
struct Trailing {
    // The children of each level searched that stay when the whitespace after them moves out.
    kept: Vec<NodeIndex>,
    // Each level searched, with where its kept children start.
    levels: Vec<(NodeIndex, usize)>,
}

// Move the whitespace at the start of `attention`, after `previous` in its parent, out of it and out of the attention nested at its start, to just before it, updating `previous` to the child now before it. Attention left empty is removed, and the whitespace takes its place. A hard break stays, but where `hard` is set (`leading_edge`). Returns whether anything changed.
fn move_leading(
    nodes: &mut Arena,
    source: &str,
    previous: &mut Option<NodeIndex>,
    attention_id: NodeIndex,
    hard: bool,
) -> bool {
    let parent = nodes[attention_id.index()]
        .parent
        .expect("attention with movable edges has a parent");
    let mut changed = false;
    let mut level = attention_id;
    loop {
        let Some(first) = nodes[level.index()].first_child else {
            // Every child of the level moved out: unlink it from the level that holds it, where it was the first child, and continue there.
            let up = nodes[level.index()]
                .parent
                .expect("a level below the attention has a parent");
            unlink(nodes, level);
            if level == attention_id {
                return true;
            }
            level = up;
            continue;
        };
        let edge = leading_edge(&nodes[first.index()].kind, source, hard);
        let moved = match (&mut nodes[first.index()].kind, edge) {
            (_, Edge::All) => {
                unlink(nodes, first);
                first
            }
            (EventKind::Text(text), Edge::Part(at)) => {
                let rest = split_text(text, at);
                let head = core::mem::replace(text, rest);
                push_node(nodes, EventKind::Text(head), parent)
            }
            _ => {
                if attention(&nodes[first.index()].kind) {
                    level = first;
                    continue;
                }
                return changed;
            }
        };
        nodes[moved.index()].parent = Some(parent);
        link_run(nodes, parent, (moved, moved), *previous);
        *previous = Some(moved);
        changed = true;
        if edge != Edge::All {
            return true;
        }
    }
}

// Move the whitespace at the end of `attention` out of it and out of the attention nested at its end, to just after it, keeping its order. Attention left empty is removed, and the whitespace takes its place. Hard breaks move too. Returns whether anything changed.
fn move_trailing(
    nodes: &mut Arena,
    source: &str,
    attention_id: NodeIndex,
    scratch: &mut Trailing,
) -> bool {
    let parent = nodes[attention_id.index()]
        .parent
        .expect("attention with movable edges has a parent");
    let Trailing { kept, levels } = scratch;
    kept.clear();
    levels.clear();
    let mut changed = false;
    let mut level = Some(attention_id);
    loop {
        if let Some(id) = level.take() {
            // Search the level once, keeping every child that does not move, so that if the last of them is emptied the one before it is at hand.
            levels.push((id, kept.len()));
            let mut child = nodes[id.index()].first_child;
            while let Some(current) = child {
                if trailing_edge(&nodes[current.index()].kind, source) != Edge::All {
                    kept.push(current);
                }
                child = nodes[current.index()].next_sibling;
            }
        }
        let &(id, start) = levels.last().expect("a level is being searched");
        let last = if kept.len() > start { kept.pop() } else { None };
        // Move the whitespace after the last child that stays out of the level, to just after the attention and before whitespace moved out of levels it holds.
        if let Some(run) = split_off(nodes, id, last) {
            reparent(nodes, run, parent);
            link_run(nodes, parent, run, Some(attention_id));
            changed = true;
        }
        let Some(child) = last else {
            // Every child of the level moved out: unlink it from the level that holds it, which now ends with it, and continue there.
            levels.pop();
            unlink(nodes, id);
            if levels.is_empty() {
                return true;
            }
            continue;
        };
        let edge = trailing_edge(&nodes[child.index()].kind, source);
        if let (EventKind::Text(text), Edge::Part(at)) = (&mut nodes[child.index()].kind, edge) {
            let tail = split_text(text, at);
            let moved = push_node(nodes, EventKind::Text(tail), parent);
            link_run(nodes, parent, (moved, moved), Some(attention_id));
            return true;
        }
        if !attention(&nodes[child.index()].kind) {
            return changed;
        }
        level = Some(child);
    }
}

// Where to continue normalizing the children of `parent` after whitespace moved out after `attention_id`, which followed `previous`: the last child linked and the child after it, from what moved.
fn resume(
    nodes: Nodes<'_>,
    parent: NodeIndex,
    attention_id: NodeIndex,
    previous: Option<NodeIndex>,
) -> (Option<NodeIndex>, Option<NodeIndex>) {
    let linked = if nodes[attention_id.index()].parent.is_some() {
        Some(attention_id)
    } else {
        previous
    };
    let current = match linked {
        Some(linked) => nodes[linked.index()].next_sibling,
        None => nodes[parent.index()].first_child,
    };
    (linked, current)
}

// Whether the phrasing of the task paragraph `paragraph` is only breaks, which normalizing removes, leaving an empty task.
fn only_breaks(nodes: Nodes<'_>, paragraph: NodeIndex) -> bool {
    core::iter::successors(nodes[paragraph.index()].first_child, |&id| {
        nodes[id.index()].next_sibling
    })
    .all(|id| {
        matches!(
            nodes[id.index()].kind,
            EventKind::SoftBreak(_) | EventKind::HardBreak
        )
    })
}

// The paragraph that the checkbox of the task item `item` is written before: its first child other than separators, if that is a paragraph, or `None` when `item` is not a task item.
fn task_paragraph(nodes: Nodes<'_>, item: NodeIndex) -> Option<NodeIndex> {
    if !task_item(&nodes[item.index()].kind) {
        return None;
    }
    core::iter::successors(nodes[item.index()].first_child, |&id| {
        nodes[id.index()].next_sibling
    })
    .find(|&id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
    .filter(|&id| {
        matches!(
            nodes[id.index()].kind,
            EventKind::Start(Tag::Paragraph { .. })
        )
    })
}

// Whether `block` is the paragraph that the checkbox of its parent, a task item, is written
// before, as `task_paragraph` finds: a paragraph that is the item's first child, past at most one
// separator, as `normalize` leaves none before an item's first block. An edit asks this of the
// block it changes, which so takes no time in the siblings before it (#615); in a tree that is
// not normalized, a paragraph after a longer run of separators counts as no task's.
pub(crate) fn is_task_paragraph(nodes: Nodes<'_>, block: NodeIndex) -> bool {
    let Some(item) = nodes[block.index()].parent else {
        return false;
    };
    let first = nodes[item.index()].first_child;
    let after_separator = first.is_some_and(|first| {
        matches!(nodes[first.index()].kind, EventKind::Separator { .. })
            && nodes[first.index()].next_sibling == Some(block)
    });
    task_item(&nodes[item.index()].kind)
        && matches!(
            nodes[block.index()].kind,
            EventKind::Start(Tag::Paragraph { .. })
        )
        && (first == Some(block) || after_separator)
}

// The kind of repair that removing empty phrasing from `parent` is, given `kind`, which
// `removed` gave: in the paragraph that a task's checkbox is written before, as the renderer finds
// it (`task_paragraph`), what comes first decides whether a space follows the checkbox.
#[cold]
fn in_task(nodes: Nodes<'_>, parent: NodeIndex, kind: RepairKind) -> RepairKind {
    let task = || {
        nodes[parent.index()]
            .parent
            .is_some_and(|item| task_paragraph(nodes, item) == Some(parent))
    };
    match kind {
        RepairKind::RemoveEmptyPhrasing if task() => RepairKind::RemoveEmptyPhrasingInTask,
        kind => kind,
    }
}

// Whether `kind` is a task item's.
fn task_item(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Item {
            checked: Some(_),
            ..
        })
    )
}

// Make `item` an ordinary item rather than a task item.
fn clear_task(nodes: &mut Arena, item: NodeIndex) {
    let EventKind::Start(Tag::Item { checked, .. }) = &mut nodes[item.index()].kind else {
        unreachable!("only task items are cleared");
    };
    *checked = None;
}

// Remove the soft breaks at either edge of the phrasing of `parent`, a paragraph, heading or table cell, and the hard breaks at its end, which the parser does not read there. `task` is whether `parent` is a task item's paragraph, whose checkbox is written before it: a soft break at its start stays, as the parser reads one there, unless the phrasing is only breaks, which all go, leaving an empty task.
fn trim_breaks(nodes: &mut Arena, parent: NodeIndex, task: bool) {
    let leading = !task || only_breaks(nodes.view(), parent);
    let mut trimmed = false;
    while let Some(first) = nodes[parent.index()].first_child.filter(|_| leading) {
        if !matches!(nodes[first.index()].kind, EventKind::SoftBreak(_)) {
            break;
        }
        trimmed = true;
        unlink(nodes, first);
    }
    // The last child that is not a break, found from the last child backward, if any is left.
    let first = nodes[parent.index()].first_child;
    let end = last_child(nodes.view(), parent);
    let mut last = end;
    while let Some(id) = last {
        if !matches!(
            nodes[id.index()].kind,
            EventKind::SoftBreak(_) | EventKind::HardBreak
        ) {
            break;
        }
        last = (Some(id) != first)
            .then(|| nodes[id.index()].previous)
            .flatten();
    }
    if trimmed || last != end {
        nodes.repaired(RepairKind::TrimBreaks, parent);
    }
    detach_after(nodes, parent, last);
}

impl<S: AsRef<str>> Document<S> {
    // The edit behind `Editor::normalize`, which documents it. What it removes it leaves
    // detached, listed where the arena lists what is unlinked, for `Editor::normalize` to free.
    // Every rule keeps the `previous` links, which each edit keeps too. The checks walk the
    // document's tree, never the arena, so that they take no time in what edits left detached.
    pub(crate) fn normalize(&mut self) {
        #[cfg(debug_assertions)]
        self.check_previous_links("normalize was given");
        self.normalize_pass();
        // Every rule must leave a tree that an edit could build (1.2).
        #[cfg(debug_assertions)]
        if let Err(error) = self.validate_tree() {
            unreachable!("normalize left an invalid tree: {:?}", error);
        }
        #[cfg(debug_assertions)]
        self.check_previous_links("normalize left");
    }

    // Panic unless each node of the document's tree has the `previous` link that the other links
    // make it, its previous sibling, or, for a first child, its parent's last child, in time
    // linear in the tree, naming `what` gave the tree.
    #[cfg(debug_assertions)]
    fn check_previous_links(&self, what: &str) {
        let root = NodeIndex::ROOT;
        assert!(
            self.nodes[root.index()].previous.is_none(),
            "{} the root a `previous` link",
            what
        );
        for parent in self.nodes().descendants(root) {
            let mut previous = self.nodes().children(parent).last();
            for child in self.nodes().children(parent) {
                let node = &self.nodes[child.index()];
                assert!(
                    node.previous == previous,
                    "{what} node {} a `previous` link of {:?}, where the other links make it {:?}",
                    child.index(),
                    node.previous,
                    previous
                );
                previous = Some(child);
            }
        }
    }

    // Open an editing session over the document, which lists the root of each tree it detaches,
    // each node unlinked from its parent or made without one, until the session's commit. A
    // document outside a session lists nothing, but after a `normalize` that panicked, a bug,
    // and whose panic was caught, whose list records nothing of the document.
    pub(crate) fn open_session(&mut self) {
        self.nodes.list_unlinked(true);
    }

    // Commit the session: where it `changed` the document, normalize the document's tree, if
    // `normalize`, filling in `report` with its repairs, which it empties first, and compact it
    // where the session or normalizing unlinked or made a node (`Document::compact`), which leaves
    // behind every tree they left detached and every node freed (`Editor::commit`). Otherwise the
    // arena is exactly its tree in document order already, as it was when the session opened, as
    // a parse and each commit leave it (`Arena::reshaped`).
    pub(crate) fn commit_session(
        &mut self,
        changed: bool,
        normalize: bool,
        report: Option<&mut Report>,
    ) {
        self.nodes.take_unlinked();
        let mut report = report;
        if let Some(report) = report.as_deref_mut() {
            report.entries.clear();
        }
        if changed {
            // What normalizing removed, the compaction leaves behind, so nothing lists it.
            if normalize {
                self.normalize_reporting(report);
            }
            if self.nodes.reshaped() {
                self.compact();
            }
            #[cfg(debug_assertions)]
            self.check_exact("the commit left");
        }
    }

    // Normalize the document's tree, recording each repair's kind, and fill in `report` with
    // them, by the top-level block each was made in, numbered in the tree that normalizing leaves,
    // before the compaction leaves its removed nodes behind. A report reads the root's children
    // before and after, and each repair's ancestors; without one, a repair records only its kind,
    // and only in debug builds, which check that a tree whose repairs were all transparent renders
    // as it did.
    fn normalize_reporting(&mut self, report: Option<&mut Report>) {
        let root = NodeIndex::ROOT;
        let blocks = report.as_ref().map(|_| {
            let blocks: Vec<NodeIndex> = self
                .nodes()
                .children(root)
                .filter(|&id| !separator(self.nodes.view(), Some(id)))
                .collect();
            (
                blocks,
                inline_root(self.nodes.view(), &self.nodes[root.index()]),
            )
        });
        #[cfg(debug_assertions)]
        let before = self.html_for_check();
        // Without a report, only the debug check reads what is recorded.
        #[cfg(debug_assertions)]
        self.nodes.record_repairs(report.is_some());
        #[cfg(not(debug_assertions))]
        if report.is_some() {
            self.nodes.record_repairs(true);
        }
        self.normalize();
        let repairs = self.nodes.take_repairs();
        #[cfg(debug_assertions)]
        if repairs.transparent() {
            let after = self.html_for_check();
            assert!(
                after == before,
                "transparent repairs {:?} changed the HTML from\n{before}\nto\n{after}",
                repairs.kinds()
            );
        }
        if let (Some(report), Some((blocks, inline))) = (report, blocks) {
            repairs.entries(self.nodes.view(), &blocks, inline, &mut report.entries);
        }
    }

    // The document's HTML, which the check of transparent repairs compares: with the default
    // options, and with each option that the renderer branches on the other way, and CRLF.
    #[cfg(debug_assertions)]
    fn html_for_check(&self) -> String {
        let default = crate::CompileOptions::default();
        let other = crate::CompileOptions {
            allow_any_img_src: !default.allow_any_img_src,
            allow_dangerous_html: !default.allow_dangerous_html,
            allow_dangerous_protocol: !default.allow_dangerous_protocol,
            default_line_ending: crate::LineEnding::CarriageReturnLineFeed,
            task_list_item_checkable: !default.task_list_item_checkable,
            tagfilter: !default.tagfilter,
            heading_ids: !default.heading_ids,
            ..crate::CompileOptions::default()
        };
        let mut html = String::new();
        for options in [&default, &other] {
            self.render_html(options, &mut html)
                .expect("a document renders into a string");
            html.push('\0');
        }
        html
    }

    // Panic unless the arena is exactly the document's tree, each node at its place in document
    // order, with no tombstone, and each node has its `previous` link (`check_previous_links`),
    // naming `what` gave the arena.
    #[cfg(debug_assertions)]
    fn check_exact(&self, what: &str) {
        let mut places = 0;
        for (place, id) in self.nodes().descendants(NodeIndex::ROOT).enumerate() {
            assert!(
                id.index() == place,
                "{what} node {} at place {place} in document order",
                id.index()
            );
            places += 1;
        }
        assert!(
            places == self.nodes.len() && self.nodes.live_len() == places,
            "{what} {} slots, {} of them live, for a tree of {places} nodes",
            self.nodes.len(),
            self.nodes.live_len()
        );
        self.check_previous_links(what);
    }

    // Keep only the document's tree, the nodes its root reaches, each numbered by its place in
    // document order, with its spelling, in time linear in the arena: so the document is exactly
    // its tree, and its arena holds no freed slot. The arena holds the tree and what the session
    // made and left, which the session's own edits paid for, as the last commit left none.
    fn compact(&mut self) {
        let mut kept = spellings::Spellings::default();
        let syntax = &mut self.syntax;
        let spelled = !syntax.is_empty();
        self.nodes.compact(|from, to| {
            if spelled {
                syntax.move_to(&mut kept, from, to);
            }
        });
        self.syntax = kept;
    }

    // Keep the session's list to the roots of its detached trees, `roots`, which its bindings'
    // walk of them found.
    pub(crate) fn settle_session(&mut self, roots: Vec<NodeIndex>) {
        self.nodes.settle_unlinked(roots);
    }

    // Compact the session's list where it has grown long, between edits (`Arena::unlinked`).
    pub(crate) fn compact_session(&mut self) {
        self.nodes.compact_unlinked_when_long();
    }

    // Normalize the document's tree during an editing session, which lists the root of each tree
    // it detaches, each node unlinked or made without a parent since it opened: normalizing is
    // given a list of its own, so that it frees only what it removes, and the session's list is
    // taken out before and given back after, with nothing added, with the limit it had, and
    // compacted if normalizing freed much of what it lists (`Arena::give_back_unlinked`), as what
    // normalizing unlinks it frees or links again (`Editor::normalize`). The pass itself holds
    // nothing of the session's, which its code would carry through every call it makes.
    pub(crate) fn normalize_in_session(&mut self) {
        let session = self.nodes.take_session_unlinked();
        self.nodes.list_unlinked(false);
        self.normalize();
        let unlinked = self.nodes.take_unlinked();
        self.free_detached(unlinked);
        self.nodes.give_back_unlinked(session);
    }

    // The walks of the commit over the tree under `root`, whose references `lookup` binds, or the
    // tree's own definitions where it is not given: the removals, unbinding and unwrapping
    // (`remove_subtree`), the child lists' rules, with what is written on one line settled
    // (`normalize_subtree`, which reads `task` as it does), and the shortcuts that what they
    // removed leaves reading back as text (`unbind_shortcuts`). It gives how many nodes the first
    // reached, and whether the tree holds a definition whose label starts with `^`. The commit
    // runs them on the document's tree (`normalize_pass`), and an operation of attention on a copy
    // of its block, whose definitions are the document's, to learn whether the commit repairs what
    // the operation would refuse. The commit's later steps settle blocks, which a block of
    // phrasing holds none of, make a reference bound to a definition whose label starts with `^`
    // a resource, and give a first line that would read as another block a leading space: the
    // operation's check refuses none of what they repair, so the copy needs only these walks.
    fn commit_walks(
        &mut self,
        root: NodeIndex,
        task: Option<NodeIndex>,
        lookup: Option<crate::bindings::Lookup<'_>>,
        scratch: &mut Scratch,
    ) -> (usize, bool) {
        let reached = self.remove_subtree(
            root,
            &mut scratch.blocks,
            Some(&mut scratch.shortcuts),
            lookup.clone(),
        );
        let mut carets =
            self.normalize_subtree(root, task, lookup.clone(), &mut scratch.trailing, true);
        // With unbound references, what normalizing removed can leave a link or footnote call
        // directly after an unbound shortcut, or an unbound shortcut or collapsed reference
        // directly after a call, which then reads back as text (`unbinds`).
        if self.unbind_shortcuts(root, &scratch.shortcuts, lookup.clone()) {
            carets = self.normalize_subtree(root, task, lookup, &mut scratch.trailing, true);
        }
        (reached, carets)
    }

    // Normalize the document's tree, the nodes its root reaches, in time linear in it, making each
    // reference in it that the document does not bind text, unless it reads back as itself so
    // (`unbinds`); what an edit detached is left as it is, and is not normalized.
    fn normalize_pass(&mut self) {
        let mut scratch = Scratch::default();
        let root = NodeIndex::ROOT;
        let (reached, carets) = self.commit_walks(root, None, None, &mut scratch);
        // Settling may remove a definition whose label starts with `^` (`removed_caret`), once
        // every reference bound to it is a resource, so the bindings are kept from before it,
        // where the tree holds one, as nothing else that settling does changes a binding.
        scratch.caret_labels = carets && self.options.footnote;
        let lookup = scratch
            .caret_labels
            .then(|| crate::bindings::Lookup::new(self.context(), root));
        // One judge for the blocks, which keeps the shape of each HTML block it reads by node, in
        // room and time linear in the tree that the first walk reached (`Spacing::new`). The shape
        // stays the block's, as the judge reads a block's shape first on leaving a list that holds
        // it, once every block in the list has been entered, where `close_html_blocks`, all that
        // changes one, changes it, closing it or joining the next into it. It
        // keeps by node whether attention writes nothing too, which stays so: the tree's phrasing
        // is normalized before the judge reads it, which leaves no attention that writes nothing,
        // and nothing after that empties any.
        let options = crate::MarkdownOptions::default();
        let spacing = Spacing::new(&options, self, root, reached);
        self.settle_blocks(root, &spacing, &mut scratch);
        if scratch.carets {
            let lookup = lookup.expect("a caret definition is found where labels are read");
            self.resource_caret_references(root, &lookup);
        }
        // Once the tree is settled, as the writer writes it, each block whose first line may read
        // as another block is written in its place, under each option that changes that line,
        // with the tree's bindings, made once for them, and where any write reads so, the block
        // starts with a space, which is written `&#x20;` (`first_line_reads_as_block`). The space
        // changes only its own block's first line.
        if !scratch.firsts.is_empty() {
            let table = crate::bindings::Table::new(self.source.as_ref(), self.nodes.view(), root);
            scratch
                .firsts
                .retain(|&block| crate::markdown::first_line_reads_as_block(self, block, &table));
            for &block in &scratch.firsts {
                self.nodes
                    .repaired(RepairKind::FirstLineReadsAsBlock, block);
                let space = push_node(&mut self.nodes, EventKind::Text(Text::Literal(" ")), block);
                link_run(&mut self.nodes, block, (space, space), None);
            }
        }
    }

    // Make each reference in the tree under `root` that `lookup`, its bindings before settling,
    // binds to a definition that settling removed, which only a caret definition is
    // (`removed_caret`), a resource with that definition's destination and title, which renders
    // as it did (`LabelToResource`), decided by the maintainer on 2026-12-30. A removed definition
    // has no parent, and every other is in the tree. This walks the tree once, which only a tree
    // that held a removed caret definition takes.
    fn resource_caret_references(&mut self, root: NodeIndex, lookup: &crate::bindings::Lookup<'_>) {
        let mut scratch = crate::bindings::Scratch::default();
        let cx = self.context();
        let bound: Vec<(NodeIndex, NodeIndex)> = self
            .nodes()
            .descendants(root)
            .filter_map(|id| {
                let kind = &self.nodes[id.index()].kind;
                if !names(kind) || matches!(kind, EventKind::FootnoteReference { .. }) {
                    return None;
                }
                let definition = lookup.definition_of(cx, kind, &mut scratch)?;
                self.nodes[definition.index()]
                    .parent
                    .is_none()
                    .then_some((id, definition))
            })
            .collect();
        for (id, definition) in bound {
            let EventKind::Definition {
                destination, title, ..
            } = &self.nodes[definition.index()].kind
            else {
                unreachable!("a binding is a definition");
            };
            let resource = Target::Resource {
                destination: destination.clone(),
                title: title.clone(),
            };
            self.nodes.repaired(RepairKind::LabelToResource, id);
            let EventKind::Start(Tag::Link(target) | Tag::Image(target)) =
                &mut self.nodes[id.index()].kind
            else {
                unreachable!("only a link or image is bound to a definition");
            };
            *target = resource;
        }
    }

    // Free what normalizing or an operation of attention left detached, in time linear in it plus
    // the nodes in `unlinked`, the list of what it unlinked or made without a parent: what
    // normalizing removed, joined, merged or unwrapped, or what an operation of attention replaced,
    // copied and merged away. A node leaves a tree only as one unlinked from its parent, or under
    // one, and a tree of its own starts only at a node made without a parent, both of which the
    // arena lists, so of those listed, each left without a parent, other than the root, is the root
    // of a subtree that it detached, as neither links anything into a tree that it did not detach,
    // and its whole subtree is freed. One that was moved has a parent again, and stays, and so does
    // one freed already, or listed twice. So every node that the tree held, or that was made, is in
    // the tree or freed.
    pub(crate) fn free_detached(&mut self, unlinked: Vec<NodeIndex>) {
        let mut pending = Vec::new();
        for id in unlinked {
            if self.nodes.detached_root(id) {
                free_subtree(&mut self.nodes, &mut self.syntax, id, &mut pending);
            }
        }
    }

    // Settle the blocks of the tree under `root` in one walk over them, each rule running where
    // what it reads is final: on entering a block, the rules that change its children from the
    // top down (`enter_block`), and on leaving it, those that read its subtree (`leave_block`).
    // Then every block's siblings are final, so each code block gets the final line ending it
    // needs where it is, unless it is the last node of the attached document, and a fence the
    // parser left unclosed with a sibling after it is closed (`settle_code`).
    fn settle_blocks(&mut self, root: NodeIndex, spacing: &Spacing<'_>, scratch: &mut Scratch) {
        let mut id = root;
        'walk: loop {
            self.enter_block(id, scratch);
            let node = &self.nodes[id.index()];
            if let Some(child) = node
                .first_child
                .filter(|_| crate::bindings::holds_blocks(&node.kind))
            {
                id = child;
                continue;
            }
            loop {
                self.leave_block(id, id == root, spacing, scratch);
                if id == root {
                    break 'walk;
                }
                let node = &self.nodes[id.index()];
                match node.next_sibling {
                    Some(next) => {
                        id = next;
                        continue 'walk;
                    }
                    None => id = node.parent.expect("a block below the root has a parent"),
                }
            }
        }
        // A chain the root starts has no list in it.
        scratch.chains.clear();
        let source = self.source.as_ref();
        for id in scratch.codes.drain(..) {
            let last = crate::bindings::next_after(self.nodes.view(), root, id).is_none();
            settle_code(&mut self.nodes, id, source, last);
        }
    }

    // On entering `id`, remove each of its children that is a paragraph without children, which is left once its phrasing is removed or its breaks are, as removing one empties nothing else. In an item of a tight list, then remove the leading empty items of each list after a paragraph, from the top down, as this reads the tightness of the item's list before it is settled on leaving it, and removing items can empty the lists below them. Once its children are removed, which nothing after this changes, close each of its HTML blocks that a block follows (`close_html_blocks`), and if it is a task item whose first block, other than separators, is not a paragraph, so that its checkbox cannot be written, make it an ordinary item, as nothing after this changes its first block.
    fn enter_block(&mut self, id: NodeIndex, scratch: &mut Scratch) {
        // A task item's checkbox renders only before a paragraph, so whether it is kept is read
        // before a caret definition first in it is removed, which would make a paragraph first.
        // Removing empty paragraphs keeps a first one in a task item, so it changes no first block.
        if matches!(
            self.nodes[id.index()].kind,
            EventKind::Start(Tag::Item {
                checked: Some(_),
                ..
            })
        ) && task_paragraph(self.nodes.view(), id).is_none()
        {
            self.nodes.repaired(RepairKind::ClearTask, id);
            clear_task(&mut self.nodes, id);
        }
        let node = &self.nodes[id.index()];
        if crate::bindings::holds_blocks(&node.kind) && node.first_child.is_some() {
            // Only a tree that holds a label that starts with `^` is looked through for a caret
            // definition, so nearly every tree pays nothing for it.
            if scratch.caret_labels {
                scratch.carets |= self.remove_empty_children(
                    id,
                    &mut scratch.blocks,
                    |nodes, node, before, source, options| {
                        empty_paragraph(nodes, node, before.is_none())
                            || removed_caret(nodes, node, before, source, options)
                    },
                );
            } else {
                self.remove_empty_children(id, &mut scratch.blocks, |nodes, node, before, _, _| {
                    empty_paragraph(nodes, node, before.is_none())
                });
            }
            if tight_item(self.nodes.view(), &self.nodes[id.index()]) {
                scratch.carets |= self.settle_lists_after_paragraphs(id, &mut scratch.blocks);
            }
            self.close_html_blocks(id);
        }
        if first_line_candidate(
            &self.syntax,
            self.source.as_ref(),
            &self.options,
            self.nodes.view(),
            id,
        ) {
            scratch.firsts.push(id);
        }
    }

    // On leaving `id`, whose subtree is final but for the separators after the tables that end
    // its blocks, which containers above settle (`settle_chains`): an ordered list after a
    // paragraph in an item of a list that stays tight is made to start at 1
    // (`number_lists_after_paragraphs`); a list and its items record the spacing that they read
    // back with (`Spacing`, contract 3.1, rule 11), and its items' places are settled, as its
    // tightness, which they read, is now final. Then any block settles its children's chains, and
    // its own places, but an item of a list, which its list settles.
    fn leave_block(
        &mut self,
        id: NodeIndex,
        at_root: bool,
        spacing: &Spacing<'_>,
        scratch: &mut Scratch,
    ) {
        let node = &self.nodes[id.index()];
        let mut changed = false;
        match node.kind {
            EventKind::CodeBlock { .. } => scratch.codes.push(id),
            EventKind::Start(Tag::Table { .. }) => scratch.chains.push(Chain {
                owner: id,
                table: id,
                after: core::iter::successors(node.next_sibling, |id| {
                    self.nodes[id.index()].next_sibling
                })
                .take_while(|&id| separator(self.nodes.view(), Some(id)))
                .count(),
                changed: false,
            }),
            EventKind::Start(Tag::List { tight, .. }) => {
                if tight {
                    self.number_lists_after_paragraphs(id, &mut scratch.numbered);
                }
                let loose = spacing.read_back(self, id, &mut scratch.unsettled);
                // A blank line can come before each of those lists in a loose one, so there they
                // keep their numbers.
                for (list, number) in scratch.numbered.drain(..) {
                    if !loose {
                        self.nodes.repaired(RepairKind::RenumberList, list);
                        continue;
                    }
                    let EventKind::Start(Tag::List { start, .. }) =
                        &mut self.nodes[list.index()].kind
                    else {
                        unreachable!("only lists are numbered");
                    };
                    *start = Some(number);
                }
                if loose == tight {
                    self.nodes.repaired(RepairKind::ListTightness, id);
                    self.set_tight(id, !loose);
                    // A table that ends one of its items gets the separator the parser gives one
                    // there (`settle_chains`), so that the tree has the events it reads back with.
                    changed = true;
                    // Whether its items are written as spread as they record depends on it.
                    scratch.unsettled.clear();
                    spacing.read_back(self, id, &mut scratch.unsettled);
                }
                for (item, written) in scratch.unsettled.drain(..) {
                    let EventKind::Start(Tag::Item { spread, .. }) =
                        &mut self.nodes[item.index()].kind
                    else {
                        unreachable!("only items are unsettled");
                    };
                    // Only an item whose spread changes is unsettled.
                    *spread = written;
                    self.nodes.repaired(RepairKind::ItemSpread, item);
                }
                let mut item = self.nodes[id.index()].first_child;
                while let Some(item_id) = item {
                    self.settle_place_children(item_id, false, &mut scratch.blocks);
                    item = self.nodes[item_id.index()].next_sibling;
                }
            }
            _ => {}
        }
        self.settle_chains(id, changed, &mut scratch.chains);
        let node = &self.nodes[id.index()];
        if !matches!(node.kind, EventKind::Start(Tag::Item { .. })) {
            self.settle_place_children(id, at_root, &mut scratch.blocks);
        }
    }

    // Give each place between and around the blocks of `parent`, which is the attached root when
    // `at_root`, what the parser puts there (`place`): the first of the separators already there
    // are kept, the others removed, and a new one added where one is missing between two blocks
    // that the parser parts, and each kept separator of another form than the parser gives there
    // takes the form it gives. Only a shape that an edit gives, which the parser never does,
    // changes. `kept` is scratch storage.
    fn settle_place_children(
        &mut self,
        parent: NodeIndex,
        at_root: bool,
        kept: &mut Vec<NodeIndex>,
    ) {
        if separators_settled(self.nodes.view(), self.source.as_ref(), parent, at_root) {
            return;
        }
        kept.clear();
        let root = at_root.then(|| frontmatter(self.nodes.view(), parent));
        // The block before the current place, and where its separators start in `kept`.
        let mut previous = None;
        let mut from = 0;
        let mut child = self.nodes[parent.index()].first_child;
        // Until `set_children` below, `parent`'s list is broken where a separator is dropped, so
        // nothing here may read it but forward from `child`: `place` reads only the blocks around.
        loop {
            let next = child;
            if let Some(id) = next {
                child = self.nodes[id.index()].next_sibling;
                if separator(self.nodes.view(), Some(id)) {
                    kept.push(id);
                    continue;
                }
            }
            let place = place(self.nodes.view(), root, previous, next);
            let keep = (kept.len() - from).clamp(*place.count.start(), *place.count.end());
            let mut changed = kept.len() - from != keep;
            // `set_children` relinks the others.
            for gone in kept.drain(from + keep.min(kept.len() - from)..) {
                let node = &mut self.nodes[gone.index()];
                (node.parent, node.next_sibling, node.previous) = (None, None, None);
                self.nodes.unlinked(gone);
            }
            let (value, conditional) = place.form;
            let source = self.source.as_ref();
            for &id in &kept[from..] {
                let EventKind::Separator {
                    value: old,
                    conditional: was,
                } = &self.nodes[id.index()].kind
                else {
                    unreachable!("a place holds separators");
                };
                if separator_form(old, *was, source) & place.forms == 0 {
                    changed = true;
                    self.nodes[id.index()].kind = EventKind::Separator {
                        value: Text::Literal(value),
                        conditional,
                    };
                }
            }
            while kept.len() < from + keep {
                let separator = self.new_separator(parent, value, conditional);
                kept.push(separator);
            }
            if changed {
                // A place among the root's children names a block beside it (`Repair::block`).
                let at = match parent {
                    NodeIndex::ROOT => next.or(previous).unwrap_or(parent),
                    _ => parent,
                };
                self.nodes.repaired(RepairKind::Separators, at);
            }
            let Some(id) = next else {
                break;
            };
            kept.push(id);
            previous = Some(id);
            from = kept.len();
        }
        self.set_children(parent, kept);
    }

    // Remove the children that are dropped without joining from each child list, from the bottom up, so that attention whose children are all removed is removed in turn, and the blocks that Markdown cannot write from each child list that does not hold phrasing, each with one separator beside it, so that an item left empty is empty before the rules that look at items run. No later rule makes a list empty without removing it, or makes HTML blank, so nothing removed here is left to remove again. Each removed node has no children left, and stays detached. `kept` is scratch storage for the children kept so far in a list.
    //
    // Where `shortcuts` is given, the walk also unbinds and unwraps, from the top down: each
    // reference and footnote call that no definition in the tree under `root` binds, other than
    // `root` itself, and each footnote call inside a link that renders as a link, becomes the text
    // it reads back as (`unbind_node`), those in a reference that nothing binds becoming text
    // before the walk first unwraps a link in it (`unbind_calls`), and each link inside another
    // link that is not written as an autolink is unwrapped, so that its children take its place and
    // are checked in turn; the shortcuts that stay are listed in `shortcuts`, for
    // `unbind_shortcuts`. These are done to a node's children when the walk first meets the node,
    // before it goes down into them, and the removals once it is back, so that what they leave,
    // such as attention left empty, is removed. Each child of a node is unbound before the node's
    // links are checked, so a link that an unbound reference held is no longer inside it. A node's
    // removals change only its own subtree, which the walk has left and no step on its way down
    // reads again, and never take a definition or footnote definition (`removed`,
    // `unwritable_block`, which debug builds check), so each of those steps reads what it would if
    // all of them came first, and the tree is the one that would give. Only the arena slots of new
    // nodes can differ: unbinding adds the text after a reference's children, and shaping a table,
    // which only an edit leaves unshaped, adds its parts, and each is numbered in the order the
    // walk meets it. The tree's definitions are found at its first reference or footnote call, in
    // one pass over its blocks, or are `lookup`'s where it is given, as for a detached copy of a
    // block, which holds none of the document's definitions.
    fn remove_subtree(
        &mut self,
        root: NodeIndex,
        kept: &mut Vec<NodeIndex>,
        mut shortcuts: Option<&mut Vec<NodeIndex>>,
        lookup: Option<crate::bindings::Lookup<'_>>,
    ) -> usize {
        let unbound_references = self.options.unbound_references;
        if let Some(shortcuts) = shortcuts.as_deref_mut() {
            shortcuts.clear();
        }
        let mut lookup = lookup;
        let mut scratch = crate::bindings::Scratch::default();
        // The strikethrough, emphasis, strong, links and cells that enclose `id`.
        let mut enclosing = Enclosing::default();
        // What the checks of calls and links inside links keep, which the walk itself never reads,
        // so that a tree with none pays nothing per node for them.
        let mut around = OutermostLinks::default();
        let mut id = root;
        let mut reached = 0;
        'walk: loop {
            reached += 1;
            let mut inner = enclosing;
            inner.enter(&self.nodes[id.index()].kind);
            if let Some(shortcuts) = shortcuts.as_deref_mut() {
                let mut child = self.nodes[id.index()].first_child;
                while let Some(link) = child {
                    let kind = &self.nodes[link.index()].kind;
                    if names(kind) {
                        let shortcut = unbound_references && text_reference(kind);
                        let cx = self.context();
                        let unbound = if matches!(kind, EventKind::FootnoteReference { .. }) {
                            self.call_unbinds(
                                (link, id),
                                inner,
                                &mut around,
                                &mut lookup,
                                root,
                                &mut scratch,
                            )
                        } else {
                            unbinds(
                                cx.nodes.view(),
                                link,
                                cx.source,
                                &self.options,
                                inner.cells > 0,
                            ) && lookup
                                .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root))
                                .unbound(cx, kind, &mut scratch)
                        };
                        if unbound {
                            // It becomes text, its children after it, which the loop meets next.
                            self.unbind_node(link);
                        } else if shortcut {
                            shortcuts.push(link);
                        }
                    }
                    child = self.nodes[link.index()].next_sibling;
                    if inner.links == 0
                        || !unwrapped(
                            &self.syntax,
                            self.source.as_ref(),
                            self.nodes.view(),
                            link,
                            inner,
                        )
                    {
                        continue;
                    }
                    // Link its children in its place, and continue from the first of them.
                    let kind = match self.nodes[link.index()].kind {
                        EventKind::Start(Tag::Link(_)) => RepairKind::UnwrapLinkInLink,
                        _ => RepairKind::UnwrapNestedAttention,
                    };
                    if kind == RepairKind::UnwrapLinkInLink {
                        self.before_unwrapping_link(
                            (id, inner.images),
                            &mut around,
                            &mut lookup,
                            root,
                            &mut scratch,
                        );
                    }
                    self.nodes.repaired(kind, link);
                    child = unwrap_node(&mut self.nodes, link);
                }
            }
            if let Some(child) = self.nodes[id.index()].first_child {
                enclosing = inner;
                id = child;
                continue;
            }
            loop {
                if self.nodes[id.index()].first_child.is_some() {
                    let node = &self.nodes[id.index()];
                    let phrasing =
                        inline_root(self.nodes.view(), node) || phrasing_container(&node.kind);
                    self.remove_children(id, phrasing);
                    if !phrasing {
                        self.remove_empty_children(id, kept, |nodes, node, _, _, _| {
                            unwritable_block(nodes, node)
                        });
                    }
                }
                let node = &self.nodes[id.index()];
                if matches!(node.kind, EventKind::Start(Tag::Table { .. }))
                    && !unwritable_block(self.nodes.view(), node)
                    && !table_shaped(self.source(), self.nodes.view(), node)
                {
                    self.nodes.repaired(RepairKind::ShapeTable, id);
                    self.shape_table(id, kept);
                }
                if id == root {
                    break 'walk reached;
                }
                let node = &self.nodes[id.index()];
                if let Some(next) = node.next_sibling {
                    id = next;
                    continue 'walk;
                }
                id = node
                    .parent
                    .expect("a descendant has a parent before its subtree root");
                enclosing.leave(&self.nodes[id.index()].kind);
            }
        }
    }

    // Rewrite each child of `parent`, which `inner` encloses, including `parent`, and which is written
    // on one line (`Enclosing::one_line`), that cannot be written there
    // (`stream::spells_on_one_line`, which the writer refuses by too), as decided by the
    // maintainer on 2026-12-30, once its children are joined, the breaks at the edges of a cell or
    // heading trimmed, as at a paragraph's, and those at the edges of the attention it holds moved
    // out of it, a hard break at its start too (`leading_edge`), so that no break that the trim
    // removes becomes text at an edge, though a hard break at a cell's or heading's start, which
    // it keeps, as at a paragraph's, does; what it makes joins what is beside it (`join_child`). A soft
    // break becomes text of its value, which it renders as (`SoftBreakToText`), or of a space in an
    // image's text in a cell, as it renders there, and of its value in one in a heading, as the
    // heading's anchor reads it (`HeadingAltSoftBreakToText`), and a hard break text of a line ending
    // (`HardBreakToText`). In a table cell, inline code with a `|` after an odd number of
    // backslashes, from which the parser takes the last backslash out before it reads the cell,
    // gets a space before each such `|` (`SpaceCellCodePipe`), as joining code does there (#494),
    // and inline HTML with a line ending, or in a cell such a `|`, is respelled
    // (`html_text::one_line_respelled`, `RespellInlineHtml`). It is run at the end of
    // `normalize_children`, and only in the commit's walk, not on the copy an operation of
    // attention plans on, which would make the repair the edit's, unreported.
    fn settle_one_line(&mut self, parent: NodeIndex, inner: Enclosing) {
        let source = self.source.as_ref();
        let namespaces = self.options.html_tag_namespaces;
        let cell = inner.cells > 0;
        let nodes = &mut self.nodes;
        let mut child = nodes[parent.index()].first_child;
        while let Some(id) = child {
            child = nodes[id.index()].next_sibling;
            let kind = &nodes[id.index()].kind;
            if crate::stream::spells_on_one_line(kind, source, cell) {
                continue;
            }
            let (repair, settled) = match kind {
                // In an image in a cell, a space, as the alternative text renders it; in one in a
                // heading, its line ending, as the heading's anchor reads it, decided by the
                // maintainer on 2026-12-30.
                EventKind::SoftBreak(_) if inner.images > 0 && cell => (
                    RepairKind::SoftBreakToText,
                    EventKind::Text(Text::Literal(" ")),
                ),
                EventKind::SoftBreak(value) if inner.images > 0 => (
                    RepairKind::HeadingAltSoftBreakToText,
                    EventKind::Text(value.clone()),
                ),
                EventKind::SoftBreak(value) => {
                    (RepairKind::SoftBreakToText, EventKind::Text(value.clone()))
                }
                EventKind::HardBreak => (
                    RepairKind::HardBreakToText,
                    EventKind::Text(Text::Literal("\n")),
                ),
                EventKind::Code { value, language } => (
                    RepairKind::SpaceCellCodePipe,
                    EventKind::Code {
                        value: Text::from(spaced_cell_code(text(value, source))),
                        language: language.clone(),
                    },
                ),
                EventKind::Html { value, .. } => (
                    RepairKind::RespellInlineHtml,
                    EventKind::Html {
                        value: Text::from(crate::util::html_text::one_line_respelled(
                            text(value, source),
                            namespaces,
                            cell,
                        )),
                        block: false,
                    },
                ),
                _ => unreachable!(
                    "only breaks, inline code and inline HTML have no spelling on one line"
                ),
            };
            nodes.repaired(repair, id);
            nodes[id.index()].kind = settled;
            // What it makes joins what is beside it as the children were joined before, a break
            // made text the text on either side.
            let joins = |nodes: &Arena, kept: NodeIndex, id: NodeIndex| {
                joined(Some(&nodes[kept.index()].kind), &nodes[id.index()].kind)
            };
            let mut kept = id;
            if let Some(previous) =
                previous_sibling(nodes.view(), id).filter(|&previous| joins(nodes, previous, id))
            {
                join_child(nodes, source, parent, previous, id, cell);
                kept = previous;
            }
            if let Some(next) = child.filter(|&next| joins(nodes, kept, next)) {
                child = nodes[next.index()].next_sibling;
                join_child(nodes, source, parent, kept, next, cell);
            }
        }
    }

    // Give a table with a row the shape the parser gives one: its rows, in order through its heads and bodies, become a head of the first row and a body of the others, reusing the first head and body. The first row then defines the columns, so the table gets an alignment for each of its cells, its own where it has one and none for the others, and loses those after its last column; and each row of no cells gets one empty cell, which renders as it did, as the renderer gives such a row the one cell that it is written with. No row changes otherwise, as each holds the cells written in it. The HTML changes where the rows' parts do: a first row that a body held becomes a row of header cells, rows of any head after the first become body rows, the heads and bodies merge into one of each, and empty ones go; and where the table had no first row in its first part, as when that part was empty, it declared no columns and rendered its rows as written, and now its first row defines them. Separators in the table are replaced with the ones the parser gives a table. `rows` is scratch storage.
    fn shape_table(&mut self, table: NodeIndex, rows: &mut Vec<NodeIndex>) {
        let nodes = &mut self.nodes;
        rows.clear();
        rows.extend(table_rows(nodes.view(), &nodes[table.index()]));
        let mut head = None;
        let mut body = None;
        let mut group = nodes[table.index()].first_child;
        while let Some(id) = group {
            group = nodes[id.index()].next_sibling;
            match nodes[id.index()].kind {
                EventKind::Start(Tag::TableHead) if head.is_none() => head = Some(id),
                EventKind::Start(Tag::TableBody) if body.is_none() => body = Some(id),
                _ => {}
            }
            detach_after(nodes, id, None);
        }
        detach_after(nodes, table, None);
        let (&first, _) = rows
            .split_first()
            .expect("a table that is shaped has a row");
        let cells = blocks(nodes.view(), nodes[first.index()].first_child).count();
        let EventKind::Start(Tag::Table { alignments }) = &mut nodes[table.index()].kind else {
            unreachable!("only a table is shaped");
        };
        // The first row, which becomes the head, defines the columns, of which a row of no cells
        // has one, as it is given a cell.
        let columns = cells.max(1);
        if alignments.len() != columns {
            let mut resized = core::mem::take(alignments).into_vec();
            resized.resize(columns, crate::AlignKind::None);
            *alignments = resized.into_boxed_slice();
        }
        // A row of no cells, which no Markdown writes, gets an empty one, which renders as it did.
        for &row in rows.iter() {
            if nodes[row.index()].first_child.is_none() {
                let id = push_node(nodes, EventKind::Start(Tag::TableCell), row);
                link_run(nodes, row, (id, id), None);
            }
        }
        // Link the head and body, with the separators the parser puts between rows and after the head, so they render alike.
        let line = || EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        };
        let head =
            head.unwrap_or_else(|| push_node(nodes, EventKind::Start(Tag::TableHead), table));
        nodes[head.index()].parent = Some(table);
        link_run(nodes, table, (head, head), None);
        let (&first, rest) = rows
            .split_first()
            .expect("a table that is shaped has a row");
        let after = push_node(nodes, line(), head);
        nodes[first.index()].parent = Some(head);
        link_run(nodes, head, (first, first), None);
        link_run(nodes, head, (after, after), Some(first));
        if rest.is_empty() {
            return;
        }
        let between = push_node(nodes, line(), table);
        let body =
            body.unwrap_or_else(|| push_node(nodes, EventKind::Start(Tag::TableBody), table));
        nodes[body.index()].parent = Some(table);
        link_run(nodes, table, (between, between), Some(head));
        link_run(nodes, table, (body, body), Some(between));
        let mut last = None;
        for &row in rest {
            if let Some(before) = last {
                let separator = push_node(nodes, line(), body);
                link_run(nodes, body, (separator, separator), Some(before));
                last = Some(separator);
            }
            nodes[row.index()].parent = Some(body);
            link_run(nodes, body, (row, row), last);
            last = Some(row);
        }
    }

    // Close each HTML block of kinds 1–5, or of kind 6 or 7 ending in one that continues it, among
    // the children of `parent`, that its last line does not close and a block follows in its
    // container, not counting separators, by adding a line of its end condition, as it would
    // otherwise take that block as more of its lines (#191). Then, under
    // `ParseOptions::html_block_blank_lines`, join the HTML blocks that read back as one
    // (`join_html_blocks`); closing comes first, as a closed block can continue to the next.
    fn close_html_blocks(&mut self, parent: NodeIndex) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        let mut child = nodes[parent.index()].first_child;
        while let Some(id) = child {
            child = nodes[id.index()].next_sibling;
            if let Some(end) = unclosed_html_end(nodes.view(), id, source) {
                nodes.repaired(RepairKind::CloseHtmlBlock, id);
                let EventKind::Html { value, .. } = &mut nodes[id.index()].kind else {
                    unreachable!("only HTML blocks are unclosed");
                };
                let value = value.to_mut(source);
                value.push('\n');
                value.push_str(&end);
            }
        }
        if self.options.html_block_blank_lines {
            self.join_html_blocks(parent);
        }
    }

    // Join each HTML block of kind 6 or 7 among the children of `parent` that one directly after
    // it, not counting separators, would continue over the blank line between them
    // (`HtmlBlockShape::continued_by`) into it: its value takes a line ending and the second's, and
    // the second goes with the separators between, decided by the maintainer on 2026-12-30. That
    // renders as it did where one separator of a line ending lay between them, as the renderer
    // writes that line ending between blocks (`JoinHtmlBlocks`); where none did, or more, or one
    // of `\r\n`, the separators' line endings in the HTML change, as rule 12 changes them
    // (`Separators`). A joined block ends as its last does, so three or more join in turn. Shapes
    // are read only for an HTML block directly after one, which the parser gives only after one of
    // kinds 1–5.
    fn join_html_blocks(&mut self, parent: NodeIndex) {
        let source = self.source.as_ref();
        let options = &self.options;
        let nodes = &mut self.nodes;
        let shape = |nodes: &Arena, id: NodeIndex| match &nodes[id.index()].kind {
            EventKind::Html { value, .. } => {
                crate::block_parser::HtmlBlockShape::of(text(value, source), options)
            }
            _ => unreachable!("only an HTML block has a shape"),
        };
        // The HTML block directly before the child, not counting separators, and its shape where
        // it has been read.
        let mut before: Option<(NodeIndex, Option<crate::block_parser::HtmlBlockShape>)> = None;
        let mut child = nodes[parent.index()].first_child;
        while let Some(id) = child {
            child = nodes[id.index()].next_sibling;
            match &nodes[id.index()].kind {
                EventKind::Separator { .. } => continue,
                EventKind::Html { block: true, .. } => {}
                _ => {
                    before = None;
                    continue;
                }
            }
            let Some((first, read)) = before else {
                before = Some((id, None));
                continue;
            };
            let next = shape(nodes, id);
            let continued = read
                .or_else(|| shape(nodes, first))
                .zip(next)
                .is_some_and(|(first, next)| first.continued_by(next, options));
            if !continued {
                before = Some((id, next));
                continue;
            }
            nodes.repaired(RepairKind::JoinHtmlBlocks, first);
            let mut between = 0;
            let mut line_feed = true;
            while let Some(at) = nodes[first.index()].next_sibling.filter(|&at| at != id) {
                let EventKind::Separator { value, .. } = &nodes[at.index()].kind else {
                    unreachable!("only separators are between the blocks joined");
                };
                line_feed &= text(value, source) == "\n";
                between += 1;
                unlink(nodes, at);
            }
            if between != 1 || !line_feed {
                nodes.repaired(RepairKind::Separators, first);
            }
            unlink(nodes, id);
            let removed = core::mem::replace(&mut nodes[id.index()].kind, EventKind::Rule);
            let (EventKind::Html { value: left, .. }, EventKind::Html { value: right, .. }) =
                (&mut nodes[first.index()].kind, &removed)
            else {
                unreachable!("only HTML blocks are joined");
            };
            let joined = left.to_mut(source);
            joined.push('\n');
            joined.push_str(text(right, source));
            nodes[id.index()].kind = removed;
            // The joined block ends as its last does.
            before = Some((first, next));
        }
    }

    // In the item `item` of a tight list, whose empty paragraphs are removed, remove the leading empty items of each list that directly follows a paragraph or link reference definition, not counting separators, as each next item becomes the first. A list left with no item is removed with one separator beside it, the one after it if there is one, so a list after it follows the paragraph in turn. `kept` is scratch storage.
    fn settle_lists_after_paragraphs(
        &mut self,
        item: NodeIndex,
        kept: &mut Vec<NodeIndex>,
    ) -> bool {
        let mut paragraph = false;
        let mut emptied = false;
        let mut carets = false;
        let mut child = self.nodes[item.index()].first_child;
        while let Some(id) = child {
            let node = &self.nodes[id.index()];
            child = node.next_sibling;
            if matches!(node.kind, EventKind::Separator { .. }) {
                continue;
            }
            if paragraph
                && starts_empty(self.nodes.view(), node, self.source.as_ref(), &self.options)
            {
                self.nodes.repaired(RepairKind::RemoveLeadingEmptyItems, id);
                carets |= self.remove_leading_empty_items(id);
                if self.nodes[id.index()].first_child.is_none() {
                    emptied = true;
                    continue;
                }
            }
            paragraph = reads_as_paragraph(&self.nodes[id.index()].kind);
        }
        if emptied {
            self.remove_empty_children(item, kept, |_, node, _, _, _| {
                matches!(node.kind, EventKind::Start(Tag::List { .. }))
                    && node.first_child.is_none()
            });
        }
        carets
    }

    // Make each ordered list directly after a paragraph or link reference definition in an item of `list` start at 1, the only number at which it can interrupt the paragraph, and push it onto `numbered` with the number it started at. Its items and text stay: only its numbering changes.
    fn number_lists_after_paragraphs(
        &mut self,
        list: NodeIndex,
        numbered: &mut Vec<(NodeIndex, u32)>,
    ) {
        let mut item = self.nodes[list.index()].first_child;
        while let Some(item_id) = item {
            item = self.nodes[item_id.index()].next_sibling;
            let mut paragraph = false;
            let mut child = self.nodes[item_id.index()].first_child;
            while let Some(id) = child {
                let node = &mut self.nodes[id.index()];
                child = node.next_sibling;
                match &mut node.kind {
                    EventKind::Separator { .. } => continue,
                    EventKind::Start(Tag::List {
                        start: Some(start), ..
                    }) if paragraph && *start != 1 => {
                        numbered.push((id, core::mem::replace(start, 1)));
                    }
                    _ => {}
                }
                paragraph = reads_as_paragraph(&node.kind);
            }
        }
    }

    // Remove the leading empty items of `list`, each with the separator after it if there is one, and any separators before the first, so that the list starts with an item that is not empty, or is left with no children, and return whether any held a caret definition (`removed_caret`), which goes with it. The empty paragraphs, caret definitions and separators of a removed item are detached from it, so each removed node has no children.
    fn remove_leading_empty_items(&mut self, list: NodeIndex) -> bool {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        let mut carets = false;
        let mut current = nodes[list.index()].first_child;
        while let Some(id) = current {
            let node = &nodes[id.index()];
            if !matches!(node.kind, EventKind::Separator { .. })
                && !empty_item(nodes.view(), node, source, &self.options)
            {
                break;
            }
            current = nodes[id.index()].next_sibling;
            let mut child = nodes[id.index()].first_child;
            while let Some(block) = child {
                child = nodes[block.index()].next_sibling;
                if matches!(nodes[block.index()].kind, EventKind::Definition { .. }) {
                    carets = true;
                    nodes.repaired(RepairKind::RemoveCaretDefinition, block);
                }
            }
            detach_after(nodes, id, None);
            unlink(nodes, id);
        }
        carets
    }

    // Make `list` tight or loose, which changes how the paragraphs of its items render, its only paragraphs that render differently. A separator after a paragraph made tight is removed, as the parser puts none there, and one is added after a paragraph made loose that a block follows, as the parser puts one there.
    fn set_tight(&mut self, list: NodeIndex, tight: bool) {
        let EventKind::Start(Tag::List { start, .. }) = self.nodes[list.index()].kind else {
            unreachable!("only a list is made tight or loose");
        };
        self.nodes[list.index()].kind = EventKind::Start(Tag::List { start, tight });
        let mut item = self.nodes[list.index()].first_child;
        while let Some(item_id) = item {
            let mut child = self.nodes[item_id.index()].first_child;
            while let Some(id) = child {
                if matches!(
                    self.nodes[id.index()].kind,
                    EventKind::Start(Tag::Paragraph { .. })
                ) {
                    // The parser puts no separator after a tight paragraph, so one after a
                    // paragraph made tight goes, as it would render a line ending of its own, and
                    // one after a loose paragraph that a block follows.
                    let next = self.nodes[id.index()].next_sibling;
                    if tight && separator(self.nodes.view(), next) {
                        unlink(&mut self.nodes, next.expect("a separator follows"));
                    } else if !tight && next.is_some() && !separator(self.nodes.view(), next) {
                        let added = self.new_separator(item_id, "\n", false);
                        link_run(&mut self.nodes, item_id, (added, added), Some(id));
                    }
                }
                child = self.nodes[id.index()].next_sibling;
            }
            item = self.nodes[item_id.index()].next_sibling;
        }
    }

    // Unlink each child of `parent` for which `unwritable` holds, given the child and the last child other than a separator kept before it, if any, with the document's source and options, with one separator next to it, the one after it if there is one, so that the blocks on either side stay separated once. A definition, which renders nothing and which the parser puts no separator after, goes alone, as the separators around it render as they did. The children of a removed child, which are separators of a list without items, are unlinked from it too. It returns whether a definition was removed, which only a caret definition is (`removed_caret`).
    fn remove_empty_children(
        &mut self,
        parent: NodeIndex,
        kept: &mut Vec<NodeIndex>,
        unwritable: impl Fn(Nodes<'_>, &Node, Option<NodeIndex>, &str, &crate::ParseOptions) -> bool,
    ) -> bool {
        let source = self.source.as_ref();
        let options = &self.options;
        let nodes = &mut self.nodes;
        kept.clear();
        // The last child other than a separator kept, so the next is not the first.
        let mut block = None;
        let mut carets = false;
        let mut current = nodes[parent.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling;
            if !unwritable(nodes.view(), &nodes[id.index()], block, source, options) {
                if !matches!(nodes[id.index()].kind, EventKind::Separator { .. }) {
                    block = Some(id);
                }
                kept.push(id);
                continue;
            }
            let kind = match nodes[id.index()].kind {
                EventKind::Start(Tag::Paragraph { .. }) => RepairKind::RemoveEmptyParagraph,
                EventKind::Start(Tag::Table { .. }) => RepairKind::RemoveEmptyTable,
                EventKind::Start(Tag::List { .. }) => RepairKind::RemoveEmptyList,
                EventKind::Definition { .. } => RepairKind::RemoveCaretDefinition,
                _ => unreachable!(
                    "only an empty paragraph, table or list, or a caret definition, is removed"
                ),
            };
            nodes.repaired(kind, id);
            detach_after(nodes, id, None);
            unlink(nodes, id);
            if kind == RepairKind::RemoveCaretDefinition {
                carets = true;
                continue;
            }
            let removed = if separator(nodes.view(), current) {
                current
            } else if separator(nodes.view(), kept.last().copied()) {
                kept.pop()
            } else {
                None
            };
            if let Some(removed) = removed {
                if Some(removed) == current {
                    current = nodes[removed.index()].next_sibling;
                }
                unlink(nodes, removed);
            }
        }
        carets
    }

    // Unlink each child of `parent` that is removed without joining, which holds phrasing when
    // `phrasing`. It is inlined into its one caller, `remove_subtree`, which calls it for each
    // container, as its repair's hook would otherwise leave it out of line.
    #[inline]
    fn remove_children(&mut self, parent: NodeIndex, phrasing: bool) {
        let nodes = &mut self.nodes;
        let mut current = nodes[parent.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling;
            let Some(kind) = removed(&nodes[id.index()], phrasing) else {
                continue;
            };
            // No removal takes a binding (`removed`).
            #[cfg(debug_assertions)]
            assert!(
                !holds_binding(nodes.view(), &nodes[id.index()]),
                "removing a child takes a binding"
            );
            nodes.repaired(in_task(nodes.view(), parent, kind), id);
            unlink(nodes, id);
        }
    }

    // Make text of each of `shortcuts`, those that the tree under `root` held when its names were
    // unbound (`remove_subtree`), that is still in it and that no definition binds, where
    // what normalizing removed has put a footnote call directly before it, or, for a shortcut, a
    // link or footnote call directly after it (`text_reference`), so that it reads
    // back as text (`unbinds`), and return whether any was. Only these are checked, so this takes
    // time linear in them. `lookup` is the bindings of the tree under `root` where they are known.
    fn unbind_shortcuts(
        &mut self,
        root: NodeIndex,
        shortcuts: &[NodeIndex],
        lookup: Option<crate::bindings::Lookup<'_>>,
    ) -> bool {
        let cx = self.context();
        let nodes = &self.nodes;
        let options = &self.options;
        // Made at the first that is unbound, as few or none are.
        let mut lookup = lookup;
        let mut scratch = crate::bindings::Scratch::default();
        let mut unbound = Vec::new();
        for &id in shortcuts {
            // What normalizing removed has no parent, and is no shortcut once it is text.
            let node = &nodes[id.index()];
            if node.parent.is_some()
                && text_reference(&node.kind)
                && unbinds_unbound(nodes.view(), id, cx.source, options, false)
                && lookup
                    .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root))
                    .unbound(cx, &node.kind, &mut scratch)
            {
                unbound.push(id);
            }
        }
        let replaced = !unbound.is_empty();
        for id in unbound {
            self.unbind_node(id);
        }
        replaced
    }

    // Settle the chains of the children of `container`, a list made tight or loose when `changed`.
    // A chain runs up from each table through the last blocks of items, lists and footnote
    // definitions to its top: the container of its first block that a block follows or that is
    // in none of those, or the root. There it is decided whether the parser puts a separator
    // after the table where it ends an item or footnote definition: only where a blank line
    // follows it in it, as the line is after the table's span. The writer puts one there before
    // the next item of a loose list, and before a block after the footnote definition or the
    // list, but in an item that records no spread, as it records before its list settles it, or
    // after an item or footnote definition that either ends, but not after a block quote, as the
    // line is outside it. Only where a list in the chain was made tight or loose, once each is
    // left, is the table given that separator, unless what was after it before its places were
    // settled could not be the parser's, two or more; the places keep the first one there, so
    // this gives the same before or after them. A chain whose top is above `container` passes up
    // to it, and at most one does, its last block's.
    fn settle_chains(&mut self, container: NodeIndex, changed: bool, chains: &mut Vec<Chain>) {
        let mut up = None;
        while let Some(mut chain) =
            chains.pop_if(|chain| self.nodes[chain.owner.index()].parent == Some(container))
        {
            chain.changed |= changed;
            let at = chain.owner;
            let after = self.block_after(at);
            let node = &self.nodes[container.index()];
            if !after
                && node.parent.is_some()
                && matches!(
                    node.kind,
                    EventKind::Start(
                        Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. }
                    )
                )
            {
                chain.owner = container;
                up = Some(chain);
                continue;
            }
            let wanted = after
                && if matches!(
                    self.nodes[at.index()].kind,
                    EventKind::Start(Tag::Item { .. })
                ) {
                    matches!(node.kind, EventKind::Start(Tag::List { tight: false, .. }))
                } else {
                    !matches!(node.kind, EventKind::Start(Tag::Item { spread: false, .. }))
                };
            let table = chain.table;
            match (chain.changed, chain.after, wanted) {
                (true, 1, false) => {
                    self.nodes.repaired(RepairKind::Separators, table);
                    let one = self.nodes[table.index()].next_sibling;
                    unlink(&mut self.nodes, one.expect("a separator follows"));
                }
                (true, 0, true) => {
                    self.nodes.repaired(RepairKind::Separators, table);
                    let parent = self.nodes[table.index()]
                        .parent
                        .expect("a table has a parent");
                    let separator = self.new_separator(parent, "\n", false);
                    link_run(&mut self.nodes, parent, (separator, separator), Some(table));
                }
                _ => {}
            }
        }
        chains.extend(up);
    }

    // Whether a sibling other than a separator follows `id`.
    fn block_after(&self, id: NodeIndex) -> bool {
        core::iter::successors(self.nodes[id.index()].next_sibling, |id| {
            self.nodes[id.index()].next_sibling
        })
        .any(|id| !separator(self.nodes.view(), Some(id)))
    }

    // A new separator of `value` in `parent`, to be linked by the caller.
    fn new_separator(
        &mut self,
        parent: NodeIndex,
        value: &'static str,
        conditional: bool,
    ) -> NodeIndex {
        push_node(
            &mut self.nodes,
            EventKind::Separator {
                value: Text::Literal(value),
                conditional,
            },
            parent,
        )
    }

    // Make `children`, in order, whose parent links lead to `parent`, the child list of
    // `parent`, in time linear in them.
    fn set_children(&mut self, parent: NodeIndex, children: &[NodeIndex]) {
        let nodes = &mut self.nodes;
        let mut next = None;
        for &id in children.iter().rev() {
            nodes[id.index()].next_sibling = next;
            if let Some(next) = next {
                nodes[next.index()].previous = Some(id);
            }
            next = Some(id);
        }
        nodes[parent.index()].first_child = next;
        if let (Some(&first), Some(&last)) = (children.first(), children.last()) {
            nodes[first.index()].previous = Some(last);
        }
    }

    // Whether `remove_subtree` makes the footnote call `call`, a child of `id`, which `inner`
    // encloses, text, as for any reference (`unbinds`), but in a link. A call in a link renders
    // as its text, as the parser reads no call there, decided by the maintainer on 2026-12-30, and
    // one that nothing binds does anywhere. But a reference that nothing binds renders as its
    // text, not as a link, so where it is the only link around a call that a footnote definition
    // binds, the call renders as a call and stays, and the writer refuses the reference, which no
    // spelling keeps around it (contract 3.3). A call in a link that renders as one inside it is
    // text by now (`unbind_calls`). Out of line, so that the walk's loop, which meets far fewer
    // calls than other nodes, keeps nothing of this: inline, the registers it took cost the loop's
    // other nodes enough that normalizing grew 0.5% over the workloads of `benchmark:instructions`
    // on 2026-12-31.
    #[inline(never)]
    fn call_unbinds(
        &self,
        (call, id): (NodeIndex, NodeIndex),
        inner: Enclosing,
        around: &mut OutermostLinks,
        lookup: &mut Option<crate::bindings::Lookup<'_>>,
        root: NodeIndex,
        scratch: &mut crate::bindings::Scratch,
    ) -> bool {
        let cx = self.context();
        let in_link = inner.links > 0;
        if !in_link
            && !unbinds(
                cx.nodes.view(),
                call,
                cx.source,
                &self.options,
                inner.cells > 0,
            )
        {
            return false;
        }
        let lookup = lookup.get_or_insert_with(|| crate::bindings::Lookup::new(cx, root));
        lookup.unbound(cx, &cx.nodes[call.index()].kind, scratch)
            || in_link && {
                let outer = around.outermost_link(cx.nodes.view(), id, inner.images);
                !lookup.unbound_reference(cx, &cx.nodes[outer.index()].kind, scratch)
            }
    }

    // Before `remove_subtree` unwraps a child of `id` that is a link inside a link, which `images`
    // images enclose, `id` among them: a link that renders as a link makes each call in it render
    // as its text, which it would no longer once it is unwrapped into a reference that nothing
    // binds, so before the first unwrapping in such a reference, its calls in links that render as
    // links become that text (`unbind_calls`). It looks at each outermost link once. Out of line,
    // as only an edit nests a link in a link.
    #[cold]
    #[inline(never)]
    fn before_unwrapping_link(
        &mut self,
        (id, images): (NodeIndex, usize),
        around: &mut OutermostLinks,
        lookup: &mut Option<crate::bindings::Lookup<'_>>,
        root: NodeIndex,
        scratch: &mut crate::bindings::Scratch,
    ) {
        let outer = around.outermost_link(self.nodes.view(), id, images);
        if around.looked_through == Some(outer) {
            return;
        }
        around.looked_through = Some(outer);
        let cx = self.context();
        let lookup = lookup.get_or_insert_with(|| crate::bindings::Lookup::new(cx, root));
        if lookup.unbound_reference(cx, &cx.nodes[outer.index()].kind, scratch) {
            self.unbind_calls(outer, lookup, scratch);
        }
    }

    // Below `link`, a reference that nothing binds, make each footnote call inside a link that
    // renders as a link the text it renders as (`UnbindFootnoteCall`), in one walk of the subtree
    // that counts those links around the node met, keeping nothing else. It looks up whether a
    // link renders as one on leaving it as on entering it, rather than keep what it found, as only
    // an edit gives a tree that this walks.
    #[cold]
    fn unbind_calls(
        &mut self,
        link: NodeIndex,
        lookup: &crate::bindings::Lookup<'_>,
        scratch: &mut crate::bindings::Scratch,
    ) {
        let renders = |this: &Self, id: NodeIndex, scratch: &mut crate::bindings::Scratch| {
            let cx = this.context();
            let kind = &cx.nodes[id.index()].kind;
            matches!(kind, EventKind::Start(Tag::Link(_)))
                && !lookup.unbound_reference(cx, kind, scratch)
        };
        let mut links = 0usize;
        let mut next = self.nodes[link.index()].first_child;
        while let Some(id) = next {
            if matches!(
                self.nodes[id.index()].kind,
                EventKind::FootnoteReference { .. }
            ) {
                if links > 0 {
                    self.unbind_node(id);
                }
            } else if renders(self, id, scratch) {
                links += 1;
            }
            next = self.nodes[id.index()].first_child;
            // Leave each node with nothing after it below, and the links among them.
            let mut at = id;
            while next.is_none() && at != link {
                if renders(self, at, scratch) {
                    links -= 1;
                }
                next = self.nodes[at.index()].next_sibling;
                at = self.nodes[at.index()]
                    .parent
                    .expect("a node below the link has a parent");
            }
        }
    }

    // Replace the reference or footnote call `id`, which has a parent, with the text it reads
    // back as, as `remove_subtree` does.
    fn unbind_node(&mut self, id: NodeIndex) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        let resolve = |value: &Text<'_>| -> String {
            String::from(value.resolve(source).expect("document text is validated"))
        };
        match &nodes[id.index()].kind {
            EventKind::FootnoteReference { identifier, label } => {
                let label = resolve(label.as_ref().unwrap_or(identifier));
                nodes.repaired(RepairKind::UnbindFootnoteCall, id);
                nodes[id.index()].kind =
                    EventKind::Text(Text::from(crate::bindings::unbound_footnote_text(&label)));
            }
            EventKind::Start(tag @ (Tag::Link(target) | Tag::Image(target))) => {
                let reference = target.reference().expect("only a reference is unbound");
                let (open, close) = crate::bindings::unbound_text(
                    reference.kind,
                    &resolve(&reference.label),
                    matches!(tag, Tag::Image(_)),
                );
                let parent = nodes[id.index()]
                    .parent
                    .expect("only the root has no parent");
                nodes.repaired(RepairKind::UnbindReference, id);
                let close = push_node(nodes, EventKind::Text(Text::from(close)), parent);
                link_run(nodes, parent, (close, close), Some(id));
                // Its children follow its opening bracket, and the closing text follows them.
                move_children(nodes, id, parent, Some(id));
                nodes[id.index()].kind = EventKind::Text(Text::Literal(open));
                self.syntax.set(id, spellings::Spelling::Source);
            }
            _ => unreachable!("only a reference or footnote call is unbound"),
        }
    }

    // Normalize each child list from the top down, so that children moved into attention are normalized with its own children, counting the strikethrough, emphasis, strong and table cells that enclose each node so that attention inside attention of its kind is unwrapped without searching ancestors. Each node met gets the label shape that reads back wherever it is written (`normalize_label`): no rule after this changes a label, or whether it is written on one line.
    // `task` is the paragraph of a task item that holds `root`, if `root` is that paragraph, and
    // `lookup` the bindings of the tree under `root` where they are known: only a reference whose
    // label is dropped looks up its binding, so otherwise they are made at the first one. It
    // returns whether the tree holds a definition whose label starts with `^`, which settling may
    // remove (`removed_caret`), found where each label is read.
    fn normalize_subtree(
        &mut self,
        root: NodeIndex,
        task: Option<NodeIndex>,
        lookup: Option<crate::bindings::Lookup<'_>>,
        scratch: &mut Trailing,
        settle: bool,
    ) -> bool {
        let mut lookup = lookup;
        let mut carets = false;
        let mut enclosing = Enclosing::default();
        let mut current = Some(root);
        // The paragraph of the task item last met. It is the item's first child other than separators, so no other item is met before it.
        let mut task = task;
        while let Some(id) = current {
            let source = self.source.as_ref();
            let kind = &self.nodes[id.index()].kind;
            if let Some(change) = label_of(kind, enclosing.cells > 0).and_then(|label| {
                if let Label::Definition(label) = label {
                    carets |= text(label, source).starts_with('^');
                }
                label_change(label, source, enclosing.one_line(), &self.options)
            }) {
                normalize_label(&mut self.nodes, root, id, &mut lookup, source, change);
            }
            if let Some(paragraph) = task_paragraph(self.nodes.view(), id) {
                task = Some(paragraph);
            }
            if self.nodes[id.index()].first_child.is_some() {
                let mut inner = enclosing;
                inner.enter(&self.nodes[id.index()].kind);
                self.normalize_children(id, inner, scratch, task == Some(id), settle);
            }
            current = next_enclosed(self.nodes.view(), root, id, &mut enclosing);
        }
        carets
    }

    // Normalize the children of `parent`, enclosed by `enclosing` including itself, in one pass: unwrap each strikethrough, emphasis or strong child inside attention of its kind in place, so its children are normalized next; unlink each child joined into the last child kept as it is met, merging attention first; once no more attention merges into the last kept attention, move whitespace out of its end and of the attention nested there, and continue from what moved after it; and move whitespace out of the start of each attention child and of the attention nested there, and continue from what moved before it. Then remove the breaks at the edges of a paragraph, heading or table cell, and, where `settle` is set, in the commit's walk, settle what is written on one line (`settle_one_line`). Empty children have already been removed, and paragraphs emptied by removing breaks are removed afterwards.
    fn normalize_children(
        &mut self,
        parent: NodeIndex,
        enclosing: Enclosing,
        scratch: &mut Trailing,
        task: bool,
        settle: bool,
    ) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        // What is written on one line is settled once its edges are (`settle_one_line`).
        let settle = settle && enclosing.one_line();

        // Attached attention has had whitespace moved out of its edges, and out of the children at its edges, by the parent that holds it.
        let covered =
            attention(&nodes[parent.index()].kind) && nodes[parent.index()].parent.is_some();
        // The last kept child that is not a separator, and the last kept child.
        let mut kept: Option<NodeIndex> = None;
        let mut linked: Option<NodeIndex> = None;
        // The attention child whose leading edge was last moved out, so that it is not searched again when met after what moved before it.
        let mut extracted: Option<NodeIndex> = None;
        // The last kept child if it is attention, with the child before it, whose trailing edge is moved out once no more attention merges into it.
        let mut pending: Option<(NodeIndex, Option<NodeIndex>)> = None;
        let mut current = nodes[parent.index()].first_child;
        loop {
            let Some(id) = current else {
                // The trailing edges of the last child of covered attention have been moved out already.
                match pending.take() {
                    Some((attention_id, previous))
                        if !covered && move_trailing(nodes, source, attention_id, scratch) =>
                    {
                        nodes.repaired(RepairKind::MoveWhitespaceOutOfAttention, parent);
                        (linked, current) = resume(nodes.view(), parent, attention_id, previous);
                        continue;
                    }
                    _ => break,
                }
            };
            current = nodes[id.index()].next_sibling;
            if nested(&nodes[id.index()].kind, enclosing) {
                // Link the children of the strikethrough in its place, and continue from the first of them.
                debug_assert!(
                    nodes[id.index()].first_child.is_some(),
                    "attention without children has been removed"
                );
                nodes.repaired(RepairKind::UnwrapNestedAttention, parent);
                current = unwrap_node(nodes, id);
                continue;
            }
            if !joined(
                kept.map(|kept| &nodes[kept.index()].kind),
                &nodes[id.index()].kind,
            ) {
                // No more attention merges into the pending attention: move its trailing edge out, after it, and continue from what moved.
                if let Some((attention_id, previous)) = pending.take() {
                    if move_trailing(nodes, source, attention_id, scratch) {
                        nodes.repaired(RepairKind::MoveWhitespaceOutOfAttention, parent);
                        (linked, current) = resume(nodes.view(), parent, attention_id, previous);
                        continue;
                    }
                }
                if attention(&nodes[id.index()].kind) {
                    // Move the leading edge out, before it, unless it is the first child of covered attention, and continue from what moved.
                    let mut previous = linked;
                    if extracted != Some(id)
                        && (!covered || linked.is_some())
                        && move_leading(nodes, source, &mut previous, id, settle)
                    {
                        nodes.repaired(RepairKind::MoveWhitespaceOutOfAttention, parent);
                        extracted = Some(id);
                        current = match linked {
                            Some(linked) => nodes[linked.index()].next_sibling,
                            None => nodes[parent.index()].first_child,
                        };
                        continue;
                    }
                    pending = Some((id, linked));
                }
                if !matches!(nodes[id.index()].kind, EventKind::Separator { .. }) {
                    kept = Some(id);
                }
                linked = Some(id);
                continue;
            }
            let kept = kept.expect("a joined child follows a kept child");
            debug_assert!(linked.is_some(), "a joined child follows a kept child");
            join_child(nodes, source, parent, kept, id, enclosing.cells > 0);
        }
        let block = block_phrasing(&nodes[parent.index()].kind)
            || inline_root(nodes.view(), &nodes[parent.index()]);
        if block {
            trim_breaks(nodes, parent, task);
        }
        // Its edges trimmed, and those of the attention it holds moved out, what is written on one
        // line is settled, so that no break that the trim removes becomes text at an edge; a hard
        // break at its start, which the trim keeps, does.
        if settle {
            self.settle_one_line(parent, enclosing);
        }
        let nodes = &mut self.nodes;
        let source = self.source.as_ref();
        // A copy that an operation of attention normalizes has no row (`Editor::attention`).
        if block
            && matches!(nodes[parent.index()].kind, EventKind::Start(Tag::TableCell))
            && nodes[parent.index()].parent.is_some()
            && previous_sibling(nodes.view(), parent).is_some()
        {
            drop_line_tabulations(nodes, parent, source);
        }
    }
}

// Join `id`, the child of `parent` after `kept`, into `kept`, which `joined` says it joins, and
// unlink it, reporting the join on `parent`: text and inline code are concatenated, code in a table
// cell (`cell`) with a space where the parser would read the join otherwise, a soft break joins
// into the break before it as it is, and attention gives its children to the kept attention.
fn join_child(
    nodes: &mut Arena,
    source: &str,
    parent: NodeIndex,
    kept: NodeIndex,
    id: NodeIndex,
    cell: bool,
) {
    let kind = match nodes[kept.index()].kind {
        EventKind::Text(_) => RepairKind::JoinText,
        EventKind::Code { .. } => RepairKind::JoinCode,
        EventKind::SoftBreak(_) | EventKind::HardBreak => RepairKind::JoinBreaks,
        _ => RepairKind::MergeAttention,
    };
    nodes.repaired(kind, parent);
    unlink(nodes, id);
    nodes[kept.index()].span = joined_span(&nodes[kept.index()].span, &nodes[id.index()].span);
    // Hold the removed node's value while joining it, so the kept node can be borrowed mutably.
    let removed = core::mem::replace(&mut nodes[id.index()].kind, EventKind::Rule);
    match (&mut nodes[kept.index()].kind, &removed) {
        (EventKind::Text(left), EventKind::Text(right)) => join_text(left, right, source),
        (EventKind::Code { value: left, .. }, EventKind::Code { value: right, .. }) => {
            let at = left.resolve(source).map_or(0, str::len);
            join_text(left, right, source);
            // Each value is one that what encloses it holds, but their join may not be, as `\\`
            // and `|` give `\\|`, which a table cell does not hold (1.2), and a space between them
            // gives one it holds (#494).
            if cell && !crate::stream::cell_join(left.resolve(source).unwrap_or_default(), at) {
                left.to_mut(source).insert(at, ' ');
            }
        }
        // A soft break joins into the break before it as it is.
        (EventKind::SoftBreak(_) | EventKind::HardBreak, _) => {}
        _ => {
            // Move the children of the removed attention to the end of the kept attention.
            let last = last_child(nodes.view(), kept);
            debug_assert!(
                last.is_some(),
                "attention without children has been removed"
            );
            move_children(nodes, id, kept, last);
        }
    }
    nodes[id.index()].kind = removed;
}

// Remove the line tabulations that start table cell `cell`, which is not its row's first, once
// its children are joined, so that they are text first in it: the pipe before the cell takes
// them as whitespace, and no reference spells one, as `&#xB;` reads as U+FFFD (#403), decided by
// the maintainer on 2026-12-30. Text of only them goes. Its breaks are text already
// (`settle_one_line`), so no break is left first, and the child after it is no text.
fn drop_line_tabulations(nodes: &mut Arena, cell: NodeIndex, source: &str) {
    let Some(first) = nodes[cell.index()].first_child else {
        return;
    };
    let EventKind::Text(text) = &nodes[first.index()].kind else {
        return;
    };
    let value = text.resolve(source).expect("document text is validated");
    let count = value.bytes().take_while(|&byte| byte == 0x0b).count();
    if count == 0 {
        return;
    }
    let all = count == value.len();
    nodes.repaired(RepairKind::DropCellLineTabulations, cell);
    if all {
        unlink(nodes, first);
        return;
    }
    let EventKind::Text(text) = &mut nodes[first.index()].kind else {
        unreachable!("the first child is text");
    };
    *text = split_text(text, count);
}

#[cfg(any(debug_assertions, test))]
impl<S: AsRef<str>> Document<S> {
    // Validate the complete arena forest, including detached nodes, in the random edit sweeps,
    // after each `normalize`, which checks only the tree it normalized. Each slot must be visited
    // exactly once.
    #[cfg(test)]
    fn validate_storage(&self) -> Result<(), StreamError> {
        self.validate_root()?;
        // A tombstone is seen already: a link that leads to one is refused (`validate_walk`).
        let mut seen: Vec<bool> = self.nodes.slots().map(|node| node.is_none()).collect();
        let mut pending = Vec::new();
        for (index, node) in self.nodes.live() {
            if node.parent.is_none() {
                if node.next_sibling.is_some() {
                    return Err(StreamError::Unbalanced);
                }
                pending.push((NodeIndex::new(index), None));
            }
        }
        self.validate_walk(pending, |id| {
            let seen = &mut seen[id.index()];
            if *seen {
                return Err(StreamError::Unbalanced);
            }
            *seen = true;
            Ok(())
        })?;
        if seen.iter().any(|visited| !*visited) {
            return Err(StreamError::Unbalanced);
        }
        self.syntax.validate(&self.nodes, self.source())
    }

    // Validate the document's tree, the nodes its root reaches, as normalizing must leave it, one
    // an edit could build (1.2), in time linear in the tree: detached nodes, which normalizing
    // leaves as they are, are not visited.
    #[cfg(debug_assertions)]
    fn validate_tree(&self) -> Result<(), StreamError> {
        let (root, source) = (NodeIndex::ROOT, self.source());
        // A node reached twice under one parent would be a cycle of siblings, so the walk visits
        // no more nodes than the arena holds.
        let mut visited = 0;
        self.validate_root()
            .and_then(|()| {
                self.validate_walk(alloc::vec![(root, None)], |_| {
                    visited += 1;
                    (visited <= self.nodes.len())
                        .then_some(())
                        .ok_or(StreamError::Unbalanced)
                })
            })
            .and_then(|()| {
                self.nodes()
                    .descendants(root)
                    .try_for_each(|id| self.syntax.validate_node(id, &self.nodes, source))
            })
    }

    // Whether the first slot holds the root, a document without a parent or siblings.
    fn validate_root(&self) -> Result<(), StreamError> {
        if !matches!(
            self.nodes.get(NodeIndex::ROOT).map(|node| &node.kind),
            Some(EventKind::Start(Tag::Document { .. }))
        ) {
            return Err(StreamError::Unbalanced);
        }
        if self.nodes[0].parent.is_some() || self.nodes[0].next_sibling.is_some() {
            return Err(StreamError::Unbalanced);
        }
        Ok(())
    }

    // Validate each node that `pending` leads to, each given with its parent, which its links
    // must match, through its children and later siblings, as `visit` sees each first.
    fn validate_walk(
        &self,
        mut pending: Vec<(NodeIndex, Option<NodeIndex>)>,
        mut visit: impl FnMut(NodeIndex) -> Result<(), StreamError>,
    ) -> Result<(), StreamError> {
        while let Some((id, parent)) = pending.pop() {
            let node = self.nodes().get(id).ok_or(StreamError::InvalidRange)?;
            if node.parent != parent {
                return Err(StreamError::Unbalanced);
            }
            visit(id)?;
            storable(&node.kind)?;
            Event {
                kind: borrow_kind(&node.kind),
                span: node.span.clone(),
            }
            .validate(Some(self.source()), Some(&self.options))?;
            let container = matches!(node.kind, EventKind::Start(_));
            if matches!(node.kind, EventKind::End(_))
                || (node.first_child.is_some() && !container)
                // The root is a document, checked above. Another detached document is a second
                // root; a nested one is a node that nothing holds, checked below.
                || (parent.is_none()
                    && id != NodeIndex::ROOT
                    && matches!(node.kind, EventKind::Start(Tag::Document { .. })))
            {
                return Err(StreamError::Unbalanced);
            }
            if let Some(parent) = parent {
                let first = self.nodes[parent.index()].first_child;
                self.check_nesting(parent, first, &node.kind)?;
            }
            if let Some(next) = node.next_sibling {
                pending.push((next, parent));
            }
            if let (Some(child), EventKind::Start(_)) = (node.first_child, &node.kind) {
                pending.push((child, Some(id)));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::stream::{EventKind, StreamError, Tag, Text};
    use crate::ParseOptions;

    // A document is finished checking its values against the source where `check` is set, as for
    // other producers in any build and for the built-in parser in debug builds, where an invalid
    // one, here a range of the source that holds NUL, which no event checked without the source,
    // is an error, and trusting them where it is not, as a release build trusts the parser's
    // (#212).
    #[test]
    fn values_are_checked_against_the_source_where_asked() {
        use crate::stream::{Event, TagKind};
        let build = |check: bool| {
            let events = alloc::vec![
                EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: None,
                }),
                EventKind::Start(Tag::Paragraph {}),
                EventKind::Text(Text::Source(0..2)),
                EventKind::End(TagKind::Paragraph),
                EventKind::End(TagKind::Document),
            ];
            let mut builder = super::DocumentBuilder::with_options(ParseOptions::default());
            let mut events = events.into_iter().map(|kind| {
                // An end event's span is empty, at the end of what it closes.
                let span = if matches!(kind, EventKind::End(_)) {
                    2..2
                } else {
                    0..2
                };
                Ok(Event { kind, span })
            });
            let consumed = builder.consume(&mut events, usize::MAX);
            assert!(consumed.is_ok(), "{:?}", consumed);
            builder.build("a\0", check).map(|_| ())
        };
        assert!(matches!(build(true), Err(StreamError::InvalidValue)));
        assert!(build(false).is_ok());
    }

    // A source whose text has another length on a later call than on the first, which
    // `Document` rules out, is refused with the error that its spans give: by `Document::parse`
    // in either profile, by the check of every span in debug builds and by the root's in release
    // builds, and by the root's alone where the parser's events are finished unchecked, as a
    // release build finishes them, in either.
    #[test]
    fn a_source_whose_text_changes_length_is_refused() {
        struct Shifting(core::cell::Cell<bool>);
        impl AsRef<str> for Shifting {
            fn as_ref(&self) -> &str {
                if self.0.replace(true) {
                    ""
                } else {
                    "[a](/u)\n"
                }
            }
        }
        let shifting = || Shifting(core::cell::Cell::new(false));
        let options = ParseOptions::default();
        let parsed = super::Document::parse(shifting(), &options);
        assert!(matches!(parsed, Err(StreamError::InvalidRange)));
        let source = shifting();
        let events = crate::EventParser::new(source.as_ref(), &options).names();
        let unchecked =
            super::DocumentBuilder::parsed(options.clone(), events, false).build(source, false);
        assert!(matches!(unchecked, Err(StreamError::InvalidRange)));
    }

    // The parser's events built unchecked, as a release build builds them, give the document
    // that checking each gives.
    #[test]
    fn parsed_events_build_the_same_document_unchecked() {
        let source = "# a\n\n> - [b][] *c* `d`\n\n[b]: /e\n\n| f |\n| - |\n| g[^h] |\n\n[^h]: i\n";
        let options = ParseOptions::gfm();
        let build = |check: bool| {
            let events = crate::EventParser::new(source, &options).names();
            let document = super::DocumentBuilder::parsed(options.clone(), events, check)
                .build(source, check)
                .unwrap();
            alloc::format!("{document:?}")
        };
        assert_eq!(build(false), build(true));
    }

    // The check of a document's whole arena, which the random edit sweeps run after each commit
    // (`validate_storage`), refuses each way of breaking it, so that a sweep sees an edit that
    // breaks one.
    #[test]
    fn a_broken_arena_is_refused() {
        use super::{Node, NodeIndex};
        use crate::stream::{Reference, Resolved, Target};
        use crate::ReferenceKind;
        use alloc::boxed::Box;
        type Breaking = fn(&mut super::Document<&'static str>);
        let refused = |breaking: Breaking| {
            // The root, then each paragraph and its text: 1 and 2, then 3 and 4.
            let mut document =
                super::Document::parse("a\n\nb\n", &ParseOptions::default()).unwrap();
            assert!(document.validate_storage().is_ok());
            breaking(&mut document);
            document.validate_storage().unwrap_err()
        };
        let cases: [(&str, Breaking, StreamError); 11] = [
            (
                "a root that is no document",
                |document| document.nodes[0].kind = EventKind::Start(Tag::Paragraph),
                StreamError::Unbalanced,
            ),
            (
                "a root with a sibling",
                |document| document.nodes[0].next_sibling = Some(NodeIndex::new(1)),
                StreamError::Unbalanced,
            ),
            (
                "a detached tree's root with a sibling",
                |document| document.nodes[1].parent = None,
                StreamError::Unbalanced,
            ),
            (
                "a node reached twice",
                |document| document.nodes[3].next_sibling = Some(NodeIndex::new(1)),
                StreamError::Unbalanced,
            ),
            (
                "a node that nothing reaches",
                |document| {
                    document.nodes.push(Node {
                        kind: EventKind::Start(Tag::Paragraph),
                        span: 0..1,
                        parent: Some(NodeIndex::new(0)),
                        first_child: None,
                        next_sibling: None,
                        previous: None,
                    });
                },
                StreamError::Unbalanced,
            ),
            (
                "a link that leads to a freed node",
                |document| {
                    document.nodes[4].parent = None;
                    document.nodes.free(4);
                },
                StreamError::InvalidRange,
            ),
            (
                "a node whose parent's links do not lead to it",
                |document| document.nodes[2].parent = Some(NodeIndex::new(3)),
                StreamError::Unbalanced,
            ),
            (
                "a resolved reference",
                |document| {
                    document.nodes[2].kind =
                        EventKind::Start(Tag::Link(Target::Resolved(Box::new(Resolved {
                            reference: Reference {
                                kind: ReferenceKind::Full,
                                label: Text::Literal("x"),
                            },
                            destination: Text::Literal("/v"),
                            title: None,
                        }))));
                },
                StreamError::InvalidValue,
            ),
            (
                "a value that its source cannot hold",
                |document| document.nodes[2].kind = EventKind::Text(Text::Source(0..100)),
                StreamError::InvalidRange,
            ),
            (
                "a child of a node that holds none",
                |document| document.nodes[2].first_child = Some(NodeIndex::new(4)),
                StreamError::Unbalanced,
            ),
            (
                "a node that its parent cannot hold",
                |document| document.nodes[2].kind = EventKind::Start(Tag::Paragraph),
                StreamError::InvalidNesting,
            ),
        ];
        for (case, breaking, error) in cases {
            let refusal = refused(breaking);
            assert_eq!(
                core::mem::discriminant(&refusal),
                core::mem::discriminant(&error),
                "{case}: {refusal:?}"
            );
        }
    }
}

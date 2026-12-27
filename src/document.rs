// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A source-backed arena document and its incremental pull consumer.
use crate::stream::{Event, EventKind, Resolved, StreamError, Target, Text};
use crate::{
    markdown::{angle_reads_back, Spacing},
    stream::{Tag, TagKind},
    NodeSyntax, Resolution,
};
use alloc::{borrow::Cow, collections::BTreeSet, string::String, vec::Vec};
use core::{num::NonZeroUsize, ops::Range};

pub(crate) use arena::{Arena, Nodes};

mod arena;
mod attention;
#[cfg(test)]
mod edit_tests;
mod insert;
mod spellings;
pub use insert::{InsertOptions, Inserted};

/// A stable index into a document's contiguous node arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NodeId(NonZeroUsize);

impl NodeId {
    pub(crate) fn new(index: usize) -> Self {
        Self(NonZeroUsize::new(index + 1).expect("an arena index cannot reach usize::MAX"))
    }
    pub(crate) fn index(self) -> usize {
        self.0.get() - 1
    }
}

/// A semantic AST node. Child and sibling lists use arena indices, not heap objects.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Node {
    /// Node meaning. Container nodes store their start tag.
    pub kind: EventKind<'static>,
    /// Source provenance, which remains unchanged when a value is edited.
    pub span: Range<usize>,
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    next_sibling: Option<NodeId>,
    // The previous sibling, or, for a first child, its parent's last child, so that finding the
    // sibling before a node or the last child of a parent takes constant time. `None` for a node
    // without a parent. It is derived from the other links, so it is not serialized.
    #[cfg_attr(feature = "serde", serde(skip))]
    previous: Option<NodeId>,
}

impl Node {
    /// What a freed node's slot holds: a node of an end tag, which no live node is, as a node
    /// stores a container's start, and neither an edit nor deserialization stores an end.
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

    /// Parent node, if any.
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }
    /// First child, if any.
    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }
    /// Next sibling, if any.
    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next_sibling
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
pub struct AstBuilder {
    nodes: Arena,
    open: Vec<NodeId>,
    // Only the active container needs a tail. Opening a child resets it; closing that child makes the child the parent's new tail.
    last_child: Option<NodeId>,
    complete: bool,
    failed: bool,
    // The options that the document is valid under, which it records.
    options: crate::ParseOptions,
    // The slots of the links and images given with their resolved targets, which the document
    // stores as names where they read so (`Document::store_resolved`), collected as they are
    // appended.
    resolved: Vec<usize>,
}

impl AstBuilder {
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
    /// Returns parser errors, [`StreamError::Unbalanced`] for malformed streams, [`StreamError::InvalidNesting`] for a node that its parent cannot hold, and [`StreamError::InvalidValue`] for an invalid value or one that the builder's options do not read ([`AstBuilder::with_options`]). A failed builder cannot be finished.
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
        let id = NodeId::new(self.nodes.len());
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

    /// Attach the original source after the stream has ended. The buffer is moved, not copied.
    ///
    /// # Errors
    /// Returns [`StreamError::Unbalanced`] if consumption failed or has not reached EOF, or [`StreamError::InvalidRange`] for invalid source-backed values.
    pub fn finish<S: AsRef<str>>(self, source: S) -> Result<Document<S>, StreamError> {
        self.build(source, true)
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
/// [The contract](crate::contract) states what a document holds and what normalizing, writing and rendering it guarantee.
///
/// The source `S` must give the same text from `as_ref` on every call: a document is parsed from
/// the text of one call and resolves its spans and values against the text of later ones, and a
/// parsed document's spans and values are trusted as the parser's output in release builds
/// (#212), so a source that gives other text later leaves spans and values that do not resolve
/// to what was parsed. [`Document::parse`] refuses one whose text has another length by then.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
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
    /// which is valid by construction, and checked only in debug builds, where a parser that gave
    /// a value invalid on its own would panic, and one that gave a span or value that the source
    /// shows invalid returns the error [`AstBuilder::finish`] would; the builder, deserialization
    /// and every edit check them in any build.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidRange`] where `source` gives text of another length on a
    /// later call of `as_ref` than on the first, which the source's contract rules out
    /// ([`Document`]); built-in Markdown parsing has no syntax errors.
    pub fn parse(source: S, options: &crate::ParseOptions) -> Result<Self, StreamError> {
        let events = crate::EventParser::new(source.as_ref(), options).names();
        let document = AstBuilder::parsed(options.clone(), events, cfg!(debug_assertions))
            .build(source, cfg!(debug_assertions))?;
        // The parser numbers each item in its source, so building it numbered none, and a parsed
        // document holds no explicit spelling.
        debug_assert!(document.syntax.is_empty(), "a parsed item has a number");
        Ok(document)
    }

    /// The options the document is valid under, which it records: every node is one that a parse
    /// with them could produce in its place. [`Document::parse`] records the options it parses
    /// with, [`AstBuilder::with_options`] those it is given, and a document deserialized without
    /// them [`ParseOptions::default`](crate::ParseOptions::default). Edits keep the document valid
    /// under them, [`Resolution::parse_children`] reads with them, and [`Document::insert_from`]
    /// and [`Document::replace_heading_section`] check each copy against them.
    pub fn parse_options(&self) -> &crate::ParseOptions {
        &self.options
    }

    /// Record other options for the document to be valid under, when every node, attached or
    /// detached, is valid under them: a node of a construct that they turn off, such as a table
    /// without [`ParseOptions::table`](crate::ParseOptions::table), or a value that they do not read,
    /// such as a namespaced tag without [`ParseOptions::html_tag_namespaces`](crate::ParseOptions::html_tag_namespaces),
    /// makes them invalid. Nothing is converted, so to move content to options
    /// that do not read it, change the nodes first. This takes time linear in the nodes.
    ///
    /// ```
    /// use base_markdown::{stream::StreamError, Document, ParseOptions};
    ///
    /// let mut document = Document::parse("a ~~b~~\n".to_owned(), &ParseOptions::gfm()).unwrap();
    /// // CommonMark reads no strikethrough.
    /// assert!(matches!(
    ///     document.set_parse_options(ParseOptions::commonmark()),
    ///     Err(StreamError::InvalidValue)
    /// ));
    /// assert_eq!(document.parse_options(), &ParseOptions::gfm());
    /// // The defaults do.
    /// document.set_parse_options(ParseOptions::default()).unwrap();
    /// ```
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidValue`] for a node that the options do not read. Nothing is
    /// changed when an error is returned.
    pub fn set_parse_options(&mut self, options: crate::ParseOptions) -> Result<(), StreamError> {
        let source = self.source.as_ref();
        // Options affect values. Check every slot, including detached trees.
        for (_, node) in self.nodes.live() {
            node.kind.validate(Some(source), Some(&options))?;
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
        AstBuilder::parsed(options.clone(), events, cfg!(debug_assertions))
            .build(source, cfg!(debug_assertions))
            .expect("the built-in Markdown producer yields a valid document")
    }

    /// The immutable source buffer.
    pub fn source(&self) -> &str {
        self.source.as_ref()
    }
    /// The arena, a slot for each node ever made, by its ID, each a node or a tombstone.
    pub(crate) fn arena(&self) -> &Arena {
        &self.nodes
    }
    /// The node that `id` names, which a link or a walk of a tree led to, so is live: only debug
    /// builds check, as a read through [`Document::node`] checks for a freed ID.
    #[inline]
    pub(crate) fn linked(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }
    /// Every arena slot, in the order of the IDs, each its node or `None` for a freed node, for
    /// tests and measurements of what is allocated: its length counts the nodes ever made.
    #[doc(hidden)]
    pub fn slots(&self) -> impl ExactSizeIterator<Item = Option<&Node>> + '_ {
        self.nodes.slots()
    }
    /// The document root. A finished document always has exactly one root.
    pub fn root(&self) -> NodeId {
        NodeId::new(0)
    }
    /// The node that `id` names, or `None` for one that [`Document::normalize`] freed, or an ID past
    /// the arena, in constant time.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index())
    }

    /// Replace a node's semantic value while preserving the arena's structure and provenance.
    ///
    /// The new value must hold the same content as the old one, so the node's children, and its
    /// place in its parent, stay valid without being checked: a container keeps its kind, except
    /// that emphasis, strong and strikethrough are interchangeable, and a leaf keeps its variant,
    /// with HTML staying a block or inline, and an inline root, whose children are phrasing,
    /// takes no frontmatter. So a heading can change its level, a link its
    /// destination, a code block its info and a list whether it is ordered, but a paragraph
    /// cannot become a heading, nor text inline code. Making a list tight or loose changes how its
    /// items' paragraphs render, which no node stores. The root keeps its syntax, such as its
    /// frontmatter fences; any other node's syntax is reset, and an item's new kind records its
    /// spread, and keeps its number. A list made ordered numbers none of its items: an item
    /// that has no number shows the list's start ([`NodeSyntax::Item`]), as `1.` `1.` `1.`
    /// renders as 1, 2, 3. Changing a node takes constant
    /// time: a heading given a level of 3 to 6, whose headings are ATX, one line, keeps the
    /// breaks it holds, which the writer refuses (contract 1.2).
    ///
    /// # Errors
    /// Rejects invalid IDs and source ranges with [`StreamError::InvalidRange`], invalid values,
    /// including a value that the document's [`Document::parse_options`] do not read, with
    /// [`StreamError::InvalidValue`], a heading level whose headings cannot hold the soft or hard
    /// break that the heading holds (see [`Tag::Heading`]), and any other change of kind, with
    /// [`StreamError::InvalidNesting`]. A definition or footnote definition may take a label or
    /// identifier that another of its kind has: the first in document order binds (contract
    /// 2.2). Nothing is changed when an error is returned.
    pub fn set_kind(&mut self, id: NodeId, kind: EventKind<'static>) -> Result<(), StreamError> {
        let kind = stored(kind);
        kind.validate(Some(self.source()), Some(&self.options))?;
        let node = self
            .nodes
            .get(id.index())
            .ok_or(StreamError::InvalidRange)?;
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
        if id != self.root()
            && !matches!(
                self.nodes[id.index()].kind,
                EventKind::Start(Tag::Item { .. })
            )
        {
            self.syntax.set(id, spellings::Spelling::Nothing);
        }
        Ok(())
    }

    /// Set the value of a text or soft break leaf to `value`, once it is checked as every path
    /// that adds a value checks one. Text holds any text but NUL, which the parser stores as
    /// U+FFFD, and a soft break holds `\n`, the line ending the parser stores for one
    /// ([`EventKind::Text`], [`EventKind::SoftBreak`]). The value of inline code, a code block,
    /// HTML or frontmatter must keep the form the parser stores, so give it a new value with
    /// [`Document::set_kind`].
    ///
    /// It takes time linear in `value`, to check it, and changes nothing else, as text binds
    /// nothing. To edit a value, read it from the node's `kind` and set the new one.
    ///
    /// ```
    /// use base_markdown::{stream::{EventKind, StreamError}, Document, ParseOptions};
    ///
    /// let mut document = Document::parse("a *b*\n".to_owned(), &ParseOptions::default()).unwrap();
    /// let text = document
    ///     .descendants(document.root())
    ///     .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Text(_)))
    ///     .unwrap();
    /// document.set_text(text, "a and ").unwrap();
    /// document.normalize();
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a and *b*\n");
    /// // A value holding NUL is rejected, and the node left as it was.
    /// assert!(matches!(
    ///     document.set_text(text, "\0"),
    ///     Err(StreamError::InvalidValue)
    /// ));
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a and *b*\n");
    /// ```
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidRange`] for an invalid node ID or a node other than text or
    /// a soft break, and [`StreamError::InvalidValue`] for a value that text or a soft break
    /// cannot hold, each changing nothing.
    pub fn set_text(&mut self, id: NodeId, value: impl Into<String>) -> Result<(), StreamError> {
        let node = self
            .nodes
            .get(id.index())
            .ok_or(StreamError::InvalidRange)?;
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
        match &self.nodes[self.root().index()].kind {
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
        DocumentEvents::new(self, Some(self.root()), None)
    }

    /// The bindings of the document's references, in each of its trees: a [`Resolution`], built
    /// in one pass over the arena, which the queries that need bindings are methods of. It
    /// borrows the document, so the document cannot be edited while it lives, and a resolution
    /// cannot be stale.
    ///
    /// ```compile_fail
    /// use base_markdown::{stream::{EventKind, Tag}, Document, ParseOptions};
    ///
    /// let mut document = Document::parse("[a]\n\n[a]: /u\n".to_owned(), &ParseOptions::default()).unwrap();
    /// let resolution = document.resolve();
    /// let root = document.root();
    /// // An edit needs the document mutably, which the resolution borrows.
    /// document.append_child(root, EventKind::Start(Tag::Paragraph)).unwrap();
    /// resolution.definition("a");
    /// ```
    pub fn resolve(&self) -> Resolution<'_, S> {
        Resolution::new(self)
    }

    // The root of the tree that holds `id`, the document's or that of its detached subtree, found
    // by climbing its ancestors, in time linear in its depth.
    pub(crate) fn tree_root(&self, mut id: NodeId) -> NodeId {
        while let Some(parent) = self.nodes[id.index()].parent {
            id = parent;
        }
        id
    }

    // What a lookup of this document reads.
    pub(crate) fn context(&self) -> crate::bindings::Context<'_> {
        crate::bindings::Context {
            source: self.source(),
            nodes: &self.nodes,
            root: self.root(),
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
            let lookup = crate::bindings::Lookup::new(cx, self.root());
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
#[cfg(any(debug_assertions, test, feature = "serde"))]
fn storable(kind: &EventKind<'_>) -> Result<(), StreamError> {
    match kind {
        EventKind::Start(Tag::Link(Target::Resolved(_)) | Tag::Image(Target::Resolved(_))) => {
            Err(StreamError::InvalidValue)
        }
        _ => Ok(()),
    }
}

// The `previous` link of every node as the other links make it, in time linear in the arena, as
// deserializing makes them.
#[cfg(feature = "serde")]
fn linked_previous(nodes: &Arena) -> Vec<Option<NodeId>> {
    let mut previous = alloc::vec![None; nodes.len()];
    for (index, node) in nodes.live() {
        let id = Some(NodeId::new(index));
        match (node.parent, node.next_sibling) {
            (None, _) => {}
            (Some(_), Some(next)) => previous[next.index()] = id,
            // The last child is the one that its parent's first child leads to.
            (Some(parent), None) => {
                let first = nodes[parent.index()]
                    .first_child
                    .expect("a child is in its parent's list");
                previous[first.index()] = id;
            }
        }
    }
    previous
}

// What `render_node` renders of the footnote definitions around a subtree: those appended after
// it, in order, and, sorted, the copies left out and the bindings whose calls are given as text.
#[derive(Default)]
struct FootnoteNotes {
    appended: Vec<NodeId>,
    skipped: Vec<NodeId>,
    as_text: Vec<NodeId>,
}

/// A pull traversal over the arena's parent/child/sibling links. It allocates nothing, except
/// that at the first reference or footnote call it meets it builds the bindings of the tree that
/// holds what it traverses, in one pass, to give each bound reference as
/// [`crate::stream::Target::Resolved`], with the destination and title of its definition, as the
/// parser's events do. A reference or footnote call that nothing binds is given as the text it
/// renders and reads back as, which [`Document::normalize`] makes it: an unbound reference as
/// text of its opening bracket, its children's events and text of what follows them, with its
/// label for a full reference, and an unbound footnote call as text of its call.
pub struct DocumentEvents<'a, S> {
    document: &'a Document<S>,
    current: Option<NodeId>,
    root: NodeId,
    closing: bool,
    names: Names<'a>,
    // Nodes below the root left out with what they hold, sorted.
    skipped: &'a [NodeId],
    // Footnote definitions whose calls are given as text, as unbound ones are, sorted.
    as_text: &'a [NodeId],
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
    // The events of the subtree under `current`, if any, looking references up with `lookup`,
    // that of the tree that holds it, or, where none is given, one of the tree under `current`,
    // which is a tree's root.
    fn new(
        document: &'a Document<S>,
        current: Option<NodeId>,
        lookup: Option<crate::bindings::Lookup<'a>>,
    ) -> Self {
        Self {
            document,
            current,
            root: current.unwrap_or(document.root()),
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
    fn binding(&mut self, kind: &EventKind<'_>) -> Option<NodeId> {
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
    fn next_named(&mut self, id: NodeId) -> Event<'a> {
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
    fn advance(&mut self, id: NodeId, node: &Node) {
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
// definition binds it: any but, with `ParseOptions::unbound_references`, one that reads back as
// itself unbound, a reference whose label fits once normalized, on more than one line where it may
// be, so that normalizing keeps its label (`label_change`), and a call whose identifier holds no
// whitespace.
// A shortcut directly before a link or footnote call, which the writer writes collapsed so that the
// two read back apart, reads back unbound as a collapsed one, which renders other text, so it is
// made text too, as is one that, with `task_list_item`, would read as an item's checkbox, which the
// writer writes collapsed too (`reads_as_checkbox`, #508, #627).
fn unbinds(
    nodes: Nodes<'_>,
    id: NodeId,
    source: &str,
    unbound_references: bool,
    task_list_item: bool,
) -> bool {
    use crate::node_syntax::{label_fits, normalized_label};
    fn resolved<'v>(value: &'v Text<'_>, source: &'v str) -> &'v str {
        value.resolve(source).expect("document text is validated")
    }
    let kind = &nodes[id.index()].kind;
    if !unbound_references {
        return true;
    }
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
            !label_fits(normalized.as_deref().unwrap_or(label))
                || reference.kind == crate::ReferenceKind::Shortcut
                    && (nodes[id.index()].next_sibling.is_some_and(|next| {
                        matches!(
                            nodes[next.index()].kind,
                            EventKind::Start(Tag::Link(_)) | EventKind::FootnoteReference { .. }
                        )
                    }) || checkbox_label(label)
                        && task_list_item
                        && matches!(kind, EventKind::Start(Tag::Link(_)))
                        && reads_as_checkbox(nodes, id, source))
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
// removes after this is asked (`settle_blocks`), its text is one character, and the parser reads
// `[text]` and what is written after it as a checkbox (`task_checked`): the end of the paragraph,
// a soft break, or text that starts with whitespace, where other phrasing starts with something
// else. What is before it
// is walked backward, so that each node is passed by one walk at most, that of the next node
// after it that writes something, and only that one walks forward, so linear in all asked. The
// cheapest tests come first, as nearly every shortcut, bound or not, is asked: most have text
// written before them.
fn reads_as_checkbox(nodes: Nodes<'_>, id: NodeId, source: &str) -> bool {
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
    // The paragraph is the first block of the item, past separators and empty paragraphs.
    let mut before = previous_sibling(nodes, paragraph);
    while let Some(sibling) = before {
        let node = &nodes[sibling.index()];
        if !matches!(node.kind, EventKind::Separator { .. }) && !empty_paragraph(nodes, node, false)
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
fn writes_nothing(nodes: Nodes<'_>, id: NodeId) -> bool {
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

// Whether `kind` is a shortcut reference, a link or image.
fn shortcut_reference(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Link(Target::Reference(reference)) | Tag::Image(Target::Reference(reference)))
            if reference.kind == crate::ReferenceKind::Shortcut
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

/// A stack-free iterator over a node's direct children.
#[derive(Clone)]
pub struct Children<'a> {
    nodes: &'a Arena,
    current: Option<NodeId>,
}
impl Iterator for Children<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let id = self.current?;
        self.current = self.nodes[id.index()].next_sibling;
        Some(id)
    }
}

/// A stack-free preorder traversal, including its starting node.
#[derive(Clone)]
pub struct Descendants<'a> {
    nodes: &'a Arena,
    root: NodeId,
    current: Option<NodeId>,
}
impl Iterator for Descendants<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let id = self.current?;
        self.current = next_descendant(self.nodes.view(), self.root, id);
        Some(id)
    }
}

pub(crate) fn next_descendant(nodes: Nodes<'_>, root: NodeId, id: NodeId) -> Option<NodeId> {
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
    /// Direct child IDs in sibling order. Invalid IDs yield an empty iterator.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            nodes: &self.nodes,
            current: self.node(id).and_then(Node::first_child),
        }
    }
    /// Preorder node IDs in a subtree, including `id`. Invalid IDs yield an empty iterator.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants {
            nodes: &self.nodes,
            root: id,
            current: self.node(id).map(|_| id),
        }
    }
    // The events of the subtree under `id`, without surrounding document events unless `id` is
    // the root, looking references up with `lookup`, that of the tree that holds it
    // (`Resolution::subtree_events`).
    pub(crate) fn events_with<'a>(
        &'a self,
        id: NodeId,
        lookup: crate::bindings::Lookup<'a>,
    ) -> DocumentEvents<'a, S> {
        DocumentEvents::new(self, self.node(id).map(|_| id), Some(lookup))
    }
    // The text of the subtree under `id`, looking references up with `lookup`, that of the tree
    // that holds it (`Resolution::text_content`).
    pub(crate) fn collect_text<'a, const HEADING: bool>(
        &'a self,
        id: NodeId,
        lookup: &mut Option<crate::bindings::Lookup<'a>>,
    ) -> String {
        let mut text = String::new();
        let mut events = DocumentEvents::new(self, self.node(id).map(|_| id), lookup.take());
        for event in events.by_ref() {
            crate::headings::append_text::<HEADING>(
                &event.expect("document traversal cannot fail").kind,
                self.source(),
                &mut text,
            );
        }
        *lookup = events.into_lookup();
        text
    }
    // The headings of the attached document, whose references `lookup` looks up
    // (`Resolution::headings`).
    pub(crate) fn headings_with<'a>(
        &'a self,
        options: crate::HeadingOptions,
        lookup: crate::bindings::Lookup<'a>,
    ) -> Vec<crate::HeadingEntry> {
        let mut anchors = crate::headings::AnchorGenerator::default();
        let mut entries = Vec::new();
        // Every heading is in the attached document, so they share its lookup.
        let mut lookup = Some(lookup);
        for id in self.descendants(self.root()) {
            if let EventKind::Start(Tag::Heading(level)) = self.nodes[id.index()].kind {
                let mut text = self.collect_text::<true>(id, &mut lookup);
                text.truncate(crate::util::line_ending::trim_terminal_ending(&text).len());
                let anchor = anchors.anchor_for(&text);
                if (options.minimum_level..=options.maximum_level).contains(&level) {
                    entries.push(crate::HeadingEntry {
                        node: id,
                        level,
                        text,
                        anchor,
                    });
                }
            }
        }
        entries
    }
    /// Optional authored syntax, inferred lazily from the original source unless explicitly
    /// overridden. Looking it up takes constant time.
    ///
    /// An item of an ordered list has its number, [`NodeSyntax::Item`]: the first item's is its
    /// list's start, with the leading zeros its source writes it with where it is its list's first
    /// item in the source and spells that number, as an edit that makes another item first, or
    /// gives the list another start, spells it from the start; and a later item's is the one an
    /// edit gave it, or else the one its source spells, or else its list's start. An item of a list
    /// that is not ordered, or with no list, has none. Its spread is in its kind ([`Tag::Item`]),
    /// which the parser records and edits leave alone, and [`Document::set_kind`] is the one way to
    /// change it.
    pub fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        let node = self.node(id)?;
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
    fn flow_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.children(id)
            .filter(move |id| !matches!(self.nodes[id.index()].kind, EventKind::Separator { .. }))
    }
    // The number of item `id` as its syntax. Kept out of `syntax`, which the writer calls for
    // other nodes, so that it stays small enough to be inlined there.
    #[inline(never)]
    fn item_syntax(&self, id: NodeId) -> Option<NodeSyntax<'static>> {
        self.syntax
            .item_number(self.nodes.view(), self.source(), id)
            .map(|(number, leading_zeros)| NodeSyntax::Item {
                number,
                leading_zeros,
            })
    }
    /// Override authored syntax. `None` disconnects the node from inferred source syntax.
    ///
    /// An item's syntax is its number, which shows only on an item of an ordered list after its
    /// first, as the first shows its list's start: so an item takes only a number, and only there.
    /// It keeps it until an edit numbers it again: one that places it or, once it is its list's
    /// first, that places an item before it. An explicit number has no leading zeros, so a number
    /// read with them is refused as it is. Its spread is in its kind, which [`Document::set_kind`]
    /// changes.
    ///
    /// # Errors
    /// Rejects invalid node IDs, source ranges, metadata for an incompatible node kind, `None`
    /// for an item, and a number for an item other than a later item of an ordered list with
    /// [`StreamError::InvalidRange`], and a number of more than nine digits, or with leading
    /// zeros, with [`StreamError::InvalidValue`].
    pub fn set_syntax(
        &mut self,
        id: NodeId,
        syntax: Option<NodeSyntax<'static>>,
    ) -> Result<(), StreamError> {
        let node = self.node(id).ok_or(StreamError::InvalidRange)?;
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
    // `lookup`, that of the tree that holds it (`Resolution::render_node`).
    pub(crate) fn render_node_with<'a>(
        &'a self,
        id: NodeId,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
        lookup: crate::bindings::Lookup<'a>,
    ) -> Result<(), StreamError> {
        if id == self.root() {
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
        let events = |root: NodeId| {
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
    fn called_outside(&self, id: NodeId, lookup: &crate::bindings::Lookup<'_>) -> FootnoteNotes {
        let nodes = &self.nodes;
        let calls =
            |id: NodeId| matches!(nodes[id.index()].kind, EventKind::FootnoteReference { .. });
        let mut plan = FootnoteNotes::default();
        if !self.descendants(id).any(calls) {
            return plan;
        }
        let cx = self.context();
        let source = self.source();
        let footnote = |id: NodeId| match &nodes[id.index()].kind {
            EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) => Some(identifier),
            _ => None,
        };
        let mut scratch = crate::bindings::Scratch::default();
        let mut binding = |identifier: &Text<'_>| {
            lookup.footnote_definition(cx, text(identifier, source), &mut scratch)
        };
        let stands_for = footnote(id).and_then(&mut binding);
        // The ancestors of the subtree, which nothing appended holds.
        let above: BTreeSet<NodeId> =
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
    fn fragment_table(&self, id: NodeId) -> crate::event_html_renderer::FragmentTable<'_> {
        let node = |id: NodeId| &self.nodes[id.index()];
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
                first_row.map(|row| self.children(row).count().max(1))
            },
            head,
            first_part: is_first_part,
            first_row: is_first_row,
        }
    }
    // The sibling before the child `id`, or `None` for a first child.
    pub(crate) fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        previous_sibling(self.nodes.view(), id)
    }
    // The last child of `parent` that is not a separator, found from its last child backward.
    pub(crate) fn last_flow_child(&self, parent: NodeId) -> Option<NodeId> {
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
    // than the node being placed is `first`. See `TagKind::holds`; callers check the ancestors'
    // rule with `reach`.
    fn check_nesting(
        &self,
        parent: NodeId,
        first: Option<NodeId>,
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
    /// Append a new semantic node. Its source provenance is empty; values may still reference the source buffer.
    ///
    /// Appending to any parent, in any order, finds the parent's last child without scanning its children, as its first child leads to it, so it takes constant time per node. An item appended to an ordered list after another is numbered one more than it ([`NodeSyntax::Item`]), which the table of explicit spellings holds by the node's index, so the first node given one can grow the table to its index once, as `set_syntax` can: over every call, appending takes time linear in the nodes. It checks the node against its parent alone, so a footnote reference below a link, or a break below a table cell or a heading of level 3 to 6, is added, and the writer refuses it (contract 1.2).
    ///
    /// # Errors
    /// Rejects a parent that is not in the arena, and invalid source ranges, with
    /// [`StreamError::InvalidRange`], a leaf parent and end events with
    /// [`StreamError::Unbalanced`], invalid values, including a value that the document's
    /// [`Document::parse_options`] do not read, with [`StreamError::InvalidValue`], and a node
    /// that the parent cannot hold, such as a document root, a block in a paragraph, an item
    /// outside a list or phrasing in a root that holds blocks, with
    /// [`StreamError::InvalidNesting`]. A node that a container above the parent cannot spell,
    /// such as a footnote reference inside a link, or a soft or hard break inside a table cell or
    /// a heading of level 3 to 6 (see [`Tag::Heading`]), is added, and the writer refuses it
    /// (contract 1.2). A definition or footnote definition whose label or identifier another of its
    /// kind in its tree has is added: the first in document order binds (contract 2.2). Nothing
    /// is changed when an error is returned.
    pub fn append_child(
        &mut self,
        parent: NodeId,
        kind: EventKind<'static>,
    ) -> Result<NodeId, StreamError> {
        let Some(node) = self.node(parent) else {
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
        parent: NodeId,
        id: NodeId,
        previous: Option<NodeId>,
        next: Option<NodeId>,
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
        parent: NodeId,
        kind: EventKind<'static>,
        previous: Option<NodeId>,
        next: Option<NodeId>,
    ) -> NodeId {
        let id = NodeId::new(self.nodes.len());
        self.nodes.push(Node {
            kind,
            span: 0..0,
            parent: None,
            first_child: None,
            next_sibling: None,
            previous: None,
        });
        self.link_child(parent, id, previous, next);
        id
    }
    /// Detach a subtree without moving its arena slots or invalidating IDs, as a tree of its own,
    /// which keeps the definitions, and copies of them, that it holds, and whose references they
    /// bind. This takes constant time.
    ///
    /// # Errors
    /// Rejects invalid IDs and detaching the document root.
    pub fn detach(&mut self, id: NodeId) -> Result<(), StreamError> {
        if id == self.root() {
            return Err(StreamError::Unbalanced);
        }
        let node = self.node(id).ok_or(StreamError::InvalidRange)?;
        if node.parent.is_some() {
            unlink(&mut self.nodes, id);
        }
        Ok(())
    }

    /// Move an existing subtree into a container, optionally before one of its children. No node or text allocation is required. Ruling out a cycle walks up from the new parent and through the subtree in turns, in time linear in the smaller of the parent's depth and the subtree's size, so attaching many nodes deep in a nest does not walk the nest each time. Nothing else is walked: a moved definition binds as the first of its label in document order wherever it lands (contract 2.2), and the subtree is checked against its new parent alone (contract 1.2).
    ///
    /// An item attached to an ordered list is numbered for where it lands ([`NodeSyntax::Item`]): after another, one more than it, and first, it shows the list's start, and the item that was first keeps the start it showed. No other item is renumbered, and an item attached where it is stays as it is.
    ///
    /// # Errors
    /// Rejects IDs that are not in the arena and positions that are not children of `parent`
    /// with [`StreamError::InvalidRange`], cycles, a leaf parent and root moves with
    /// [`StreamError::Unbalanced`], and a subtree that the parent cannot
    /// hold, as for [`Document::append_child`], or that holds a footnote reference when the parent
    /// is in a link, or a soft or hard break when it is in a table cell, with
    /// [`StreamError::InvalidNesting`], before modifying the tree. Moving a subtree out of its
    /// parent always leaves that parent valid, if not normalized. A root emptied of its children
    /// takes phrasing, which makes it an inline document, as [`Document::append_child`] does,
    /// and then takes no block or separator.
    pub fn attach(
        &mut self,
        parent: NodeId,
        id: NodeId,
        before: Option<NodeId>,
    ) -> Result<(), StreamError> {
        let parent_node = self.node(parent).ok_or(StreamError::InvalidRange)?;
        if id == self.root() || !matches!(parent_node.kind, EventKind::Start(_)) {
            return Err(StreamError::Unbalanced);
        }
        self.node(id).ok_or(StreamError::InvalidRange)?;
        if before.is_some_and(|before| {
            self.node(before)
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
    fn within(&self, node: NodeId, root: NodeId) -> bool {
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
    /// Detach all direct children, returning their stable IDs in order, each a tree of its own, as
    /// [`Document::detach`] leaves it, in time linear in the children.
    ///
    /// # Errors
    /// Rejects invalid node IDs.
    pub fn extract_children(&mut self, parent: NodeId) -> Result<Vec<NodeId>, StreamError> {
        self.node(parent).ok_or(StreamError::InvalidRange)?;
        let children: Vec<_> = self.children(parent).collect();
        for &id in &children {
            unlink(&mut self.nodes, id);
        }
        Ok(children)
    }
    /// Replace a heading section with another document's root children, materializing their source-backed values into this document.
    ///
    /// `heading_index` counts direct children, including separator nodes. With `remove_subsections`, the section extends through headings deeper than the selected heading. Detached original nodes retain their IDs and can still be inspected or reattached.
    ///
    /// The replacement's root children are copied as [`Document::insert_from`] copies them, items
    /// keeping their numbers in their lists, with the default [`InsertOptions`], as pasting its
    /// text would put them there: its references keep their names and its definitions are copied,
    /// which bind here as the first of their labels in document order (contract 2.2). The section's
    /// own definitions no longer bind once it is replaced. Frontmatter is not copied.
    ///
    /// # Errors
    /// Rejects invalid parent IDs with [`StreamError::InvalidRange`], and an inline replacement
    /// document, whose root holds phrasing, with [`StreamError::InvalidNesting`]. Returns `false`
    /// when the selected child is not a heading. Nothing is changed when an error is returned.
    pub fn replace_heading_section<T: AsRef<str>>(
        &mut self,
        parent: NodeId,
        heading_index: usize,
        replacement: &Document<T>,
        replace_heading: bool,
        remove_subsections: bool,
    ) -> Result<bool, StreamError> {
        self.node(parent).ok_or(StreamError::InvalidRange)?;
        let mut children = self.children(parent);
        let mut previous = children.by_ref().take(heading_index).last();
        let Some(heading) = children.next() else {
            return Ok(false);
        };
        let EventKind::Start(Tag::Heading(level)) = self.nodes[heading.index()].kind else {
            return Ok(false);
        };
        let first = if replace_heading {
            Some(heading)
        } else {
            self.nodes[heading.index()].next_sibling
        };
        let mut end = self.nodes[heading.index()].next_sibling;
        while let Some(id) = end {
            if matches!(self.nodes[id.index()].kind,EventKind::Start(Tag::Heading(next)) if !remove_subsections || next<=level)
            {
                break;
            }
            end = self.nodes[id.index()].next_sibling;
        }
        if !replace_heading {
            previous = Some(heading);
        }
        let plan = self.plan(
            parent,
            (previous, end),
            replacement,
            replacement.children(replacement.root()),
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
    // holds `parent` (`Resolution::parse_children`).
    pub(crate) fn parse_fragment_into(
        &self,
        parent: NodeId,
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
        let root = fragment.root();
        let children: Vec<NodeId> = content
            .map(|content| fragment.children(content).collect())
            .unwrap_or_default();
        fragment
            .extract_children(root)
            .expect("the root is a node of the fragment");
        for child in children {
            fragment
                .attach(root, child, None)
                .expect("an empty root takes phrasing");
        }
        Ok(fragment)
    }
    // Whether a node is a separator.
    fn separator(&self, id: NodeId) -> bool {
        matches!(self.nodes[id.index()].kind, EventKind::Separator { .. })
    }
    // Whether a node is an item of a tight list.
    fn tight_item(&self, id: NodeId) -> bool {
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
    fn phrasing_content(&self, cell: bool, link: bool) -> Option<Option<NodeId>> {
        // The one child of `id` other than separators, if it is a container of `kind`.
        let sole = |id: NodeId, kind: TagKind| {
            let mut children = self.children(id).filter(|&child| !self.separator(child));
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
        let root = self.root();
        let mut content = if cell {
            let table = sole(root, TagKind::Table)?;
            let head = sole(table, TagKind::TableHead)?;
            // The delimiter row has one column, so the head's one row has one cell.
            let row = self.flow_children(head).next();
            row.and_then(|row| self.flow_children(row).next())
                .expect("a table's head has a row of a cell")
        } else if self.children(root).all(|child| self.separator(child)) {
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
fn table_rows<'a>(nodes: Nodes<'a>, table: &'a Node) -> impl Iterator<Item = NodeId> + 'a {
    blocks(nodes, table.first_child)
        .flat_map(move |group| blocks(nodes, nodes.at(group.index()).first_child))
}

// Whether a table has the shape the parser gives one, so that it is written as it is: a head of
// one row with a cell for each of its columns, of which it has at least one, then at most one
// body of one row or more, each with at least one cell, with the separators of one line ending
// that the parser puts after the head's row, between the head and the body, and between rows.
fn table_shaped(source: &str, nodes: Nodes<'_>, table: &Node) -> bool {
    let kind = |id: NodeId| &nodes[id.index()].kind;
    let children =
        |first: Option<NodeId>| core::iter::successors(first, |id| nodes[id.index()].next_sibling);
    let line = |id: NodeId| {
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

// Whether a node is strikethrough, which cannot be written inside other strikethrough.
fn delete(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::Delete))
}

// Whether normalization removes a child, in a container that holds phrasing or not, without joining it into another: empty text, a separator, or HTML or code without a value, in phrasing, and attention without children.
// None of these is or holds a definition or footnote definition, which `remove_subtree` relies
// on, as it finds a tree's bindings after some of its removals (see its order argument), and debug
// builds check it where they are removed (`remove_children`).
fn removed(node: &Node, phrasing: bool) -> bool {
    empty_text(&node.kind)
        || (phrasing
            && (matches!(node.kind, EventKind::Separator { .. })
                || empty_html(&node.kind)
                || empty_code(&node.kind)))
        || (attention(&node.kind) && node.first_child.is_none())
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
fn blocks(nodes: Nodes<'_>, first: Option<NodeId>) -> impl Iterator<Item = NodeId> + '_ {
    let mut before = false;
    core::iter::successors(first, move |id| nodes[id.index()].next_sibling).filter(move |id| {
        let node = &nodes[id.index()];
        if matches!(node.kind, EventKind::Separator { .. }) {
            return false;
        }
        !empty_paragraph(nodes, node, !core::mem::replace(&mut before, true))
    })
}

// Whether a child of a list, an item, is empty once normalizing removes its empty paragraphs.
fn empty_item(nodes: Nodes<'_>, node: &Node) -> bool {
    blocks(nodes, node.first_child).next().is_none()
}

// Whether the parser puts a separator after the block `previous`, before another: after every
// block but a definition, a footnote definition, an item and a tight paragraph, and after a
// list too where a definition follows, as cmark ends a list's HTML with a line ending (#260).
fn parted(nodes: Nodes<'_>, previous: NodeId) -> bool {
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
    previous: Option<NodeId>,
    next: Option<NodeId>,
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
fn frontmatter(nodes: Nodes<'_>, root: NodeId) -> bool {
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
fn populated(nodes: Nodes<'_>, last: NodeId) -> bool {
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
fn separators_settled(nodes: Nodes<'_>, source: &str, parent: NodeId, at_root: bool) -> bool {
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
pub(crate) fn tight_paragraph(nodes: Nodes<'_>, id: NodeId) -> bool {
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
fn starts_empty(nodes: Nodes<'_>, node: &Node) -> bool {
    matches!(node.kind, EventKind::Start(Tag::List { .. }))
        && core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling)
            .find(|id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
            .is_some_and(|id| empty_item(nodes, &nodes[id.index()]))
}

// Whether a node is a separator between blocks.
fn separator(nodes: Nodes<'_>, id: Option<NodeId>) -> bool {
    id.is_some_and(|id| matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
}

// The last child of `parent`, which its first child's `previous` link leads to.
fn last_child(nodes: Nodes<'_>, parent: NodeId) -> Option<NodeId> {
    nodes[parent.index()]
        .first_child
        .and_then(|first| nodes[first.index()].previous)
}

// The sibling before the child `id`, or `None` for a first child.
fn previous_sibling(nodes: Nodes<'_>, id: NodeId) -> Option<NodeId> {
    let node = &nodes[id.index()];
    let parent = node.parent.expect("only a child has siblings");
    if nodes[parent.index()].first_child == Some(id) {
        None
    } else {
        node.previous
    }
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

// Whether a node is a table cell, where Markdown cannot write a hard break.
fn table_cell(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::TableCell))
}

// Whether a node is a heading of rank 3 or more, which only an ATX heading can write.
fn atx_heading(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::Heading(rank)) if *rank > 2)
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
    id: NodeId,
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
    let form = syntax
        .get(id)
        .or_infer(|| crate::node_syntax::infer(source, node.span.clone(), &node.kind));
    // Its text, joined as normalizing joins it.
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
    id: NodeId,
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
}

impl Enclosing {
    // Count a node as enclosing the nodes below it.
    fn enter(&mut self, kind: &EventKind<'_>) {
        self.deletes += usize::from(delete(kind));
        self.emphases += usize::from(matches!(kind, EventKind::Start(Tag::Emphasis)));
        self.strongs += usize::from(matches!(kind, EventKind::Start(Tag::Strong)));
        self.links += usize::from(matches!(kind, EventKind::Start(Tag::Link { .. })));
        self.cells += usize::from(table_cell(kind));
        self.headings += usize::from(atx_heading(kind));
    }
    // Stop counting a node once the nodes below it are passed.
    fn leave(&mut self, kind: &EventKind<'_>) {
        self.deletes -= usize::from(delete(kind));
        self.emphases -= usize::from(matches!(kind, EventKind::Start(Tag::Emphasis)));
        self.strongs -= usize::from(matches!(kind, EventKind::Start(Tag::Strong)));
        self.links -= usize::from(matches!(kind, EventKind::Start(Tag::Link { .. })));
        self.cells -= usize::from(table_cell(kind));
        self.headings -= usize::from(atx_heading(kind));
    }
    // Whether what this encloses is written on one line, where a line ending in a label cannot be.
    fn one_line(self) -> bool {
        self.cells > 0 || self.headings > 0
    }
}

// The node after `id` in document order within the subtree at `root`, keeping `enclosing` as the strikethrough, links and table cells that enclose the current node.
fn next_enclosed(
    nodes: Nodes<'_>,
    root: NodeId,
    id: NodeId,
    enclosing: &mut Enclosing,
) -> Option<NodeId> {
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

// The whitespace at the start of a child: a soft break, or text that starts with it.
fn leading_edge(kind: &EventKind<'_>, source: &str) -> Edge {
    match kind {
        EventKind::SoftBreak(_) => Edge::All,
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
// keeps every node's `previous` link what `linked_previous` makes it, in time linear in what it
// moves at most: the sibling before a child, or, for a first child, the last child, and none
// without a parent. So nothing remakes the links after `normalize`, and what it calls, such as the
// judge of spacing (`Spacing`), can find a last child in constant time. An edit that builds a copy
// to normalize without them, as the attention edits do, links it first (`relink_subtree`).

// Unlink the child `id` from its parent's list, in constant time, leaving it a tree of its own.
fn unlink(nodes: &mut Arena, id: NodeId) {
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
    parent: NodeId,
    (first, last): (NodeId, NodeId),
    before: Option<NodeId>,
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
fn split_off(nodes: &mut Arena, parent: NodeId, last: Option<NodeId>) -> Option<(NodeId, NodeId)> {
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
fn detach_after(nodes: &mut Arena, parent: NodeId, last: Option<NodeId>) {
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
fn reparent(nodes: &mut Arena, run: (NodeId, NodeId), parent: NodeId) {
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
    from: NodeId,
    parent: NodeId,
    before: Option<NodeId>,
) -> Option<NodeId> {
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
    root: NodeId,
    pending: &mut Vec<NodeId>,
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
fn unwrap_node(nodes: &mut Arena, id: NodeId) -> Option<NodeId> {
    let parent = nodes[id.index()].parent.expect("only a child is unwrapped");
    let before = previous_sibling(nodes.view(), id);
    let after = nodes[id.index()].next_sibling;
    unlink(nodes, id);
    move_children(nodes, id, parent, before).or(after)
}

// Add a constructed node to the arena as a child of `parent`, with an empty span, for the caller to link.
fn push_node(nodes: &mut Arena, kind: EventKind<'static>, parent: NodeId) -> NodeId {
    let id = NodeId::new(nodes.len());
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
fn unclosed_html_end(nodes: Nodes<'_>, id: NodeId, source: &str) -> Option<String> {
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
fn settle_code(node: &mut Node, source: &str, last: bool) {
    let followed = node.next_sibling.is_some();
    let EventKind::CodeBlock {
        value, unclosed, ..
    } = &mut node.kind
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
}

// How `normalize_label` changes a label.
enum LabelChange {
    // The label becomes this one.
    Set(String),
    // A link or image becomes a resource.
    Drop,
}

// How the label of a reference, definition or footnote call changes to get the shape that reads back wherever it is written, as `node_syntax::normalized_label` describes, where it is written on `one_line` or not, if it does. A link or image whose label still does not fit, which only a shortcut or collapsed reference's can be, becomes a resource.
fn label_change(kind: &EventKind<'_>, source: &str, one_line: bool) -> Option<LabelChange> {
    use crate::node_syntax::{label_fits, normalized_label};
    fn resolved<'v>(value: &'v Text<'_>, source: &'v str) -> &'v str {
        value.resolve(source).expect("document text is validated")
    }
    let resolve = |value| resolved(value, source);
    match kind {
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
            let reference = target.reference()?;
            let label = resolve(&reference.label);
            let normalized = normalized_label(label, one_line, false);
            if label_fits(normalized.as_deref().unwrap_or(label)) {
                normalized.map(LabelChange::Set)
            } else {
                Some(LabelChange::Drop)
            }
        }
        EventKind::Definition { label, .. } => {
            normalized_label(resolve(label), false, true).map(LabelChange::Set)
        }
        // A footnote call's label is at most as long as a full reference's, and it is no longer
        // on one line, so it always fits.
        EventKind::FootnoteReference { identifier, label } => {
            let written = label.as_ref().map_or_else(|| resolve(identifier), resolve);
            normalized_label(written, one_line, false).map(LabelChange::Set)
        }
        _ => None,
    }
}

// Apply `label_change` to node `id`. A reference that becomes a resource takes the destination
// and title of the definition it is bound to in the tree under `root`, looked up with `lookup`,
// made once the first such reference needs it.
fn normalize_label(
    nodes: &mut Arena,
    root: NodeId,
    id: NodeId,
    lookup: &mut Option<crate::bindings::Lookup<'_>>,
    source: &str,
    one_line: bool,
) {
    let Some(change) = label_change(&nodes[id.index()].kind, source, one_line) else {
        return;
    };
    // A reference whose label is dropped becomes a resource to where it leads.
    let resource = match (&nodes[id.index()].kind, &change) {
        (kind @ EventKind::Start(Tag::Link(_) | Tag::Image(_)), LabelChange::Drop) => {
            let cx = crate::bindings::Context {
                source,
                nodes: &*nodes,
                root: NodeId::new(0),
            };
            let definition = lookup
                .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root))
                .definition_of(cx, kind, &mut crate::bindings::Scratch::default())
                .expect("normalizing leaves no unbound reference");
            match &nodes[definition.index()].kind {
                EventKind::Definition {
                    destination, title, ..
                } => Some(Target::Resource {
                    destination: destination.clone(),
                    title: title.clone(),
                }),
                _ => unreachable!("a binding is a definition"),
            }
        }
        _ => None,
    };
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
    blocks: Vec<NodeId>,
    // The chains of the blocks left whose parents are not yet left (`settle_chains`).
    chains: Vec<Chain>,
    // The code blocks met, whose values wait for the end of the walk.
    codes: Vec<NodeId>,
    unsettled: Vec<(NodeId, bool)>,
    // The lists made to start at 1 in the list being left, with the numbers they started at.
    numbered: Vec<(NodeId, u32)>,
    // With unbound references, the shortcuts that the tree held when its names were unbound,
    // which what normalizing removes can put directly before a link (`unbind_shortcuts`).
    shortcuts: Vec<NodeId>,
}

// A table that ends `owner`, or is it, through the last blocks of the items, lists and footnote
// definitions between them (`settle_chains`).
struct Chain {
    owner: NodeId,
    table: NodeId,
    // How many separators were after the table before its places were settled.
    after: usize,
    // Whether a list in the chain was made tight or loose.
    changed: bool,
}

// Scratch storage for moving whitespace out of the ends of nested attention, reused across child lists so normalizing allocates it once.
#[derive(Default)]
struct Trailing {
    // The children of each level searched that stay when the whitespace after them moves out.
    kept: Vec<NodeId>,
    // Each level searched, with where its kept children start.
    levels: Vec<(NodeId, usize)>,
}

// Move the whitespace at the start of `attention`, after `previous` in its parent, out of it and out of the attention nested at its start, to just before it, updating `previous` to the child now before it. Attention left empty is removed, and the whitespace takes its place. A hard break stays. Returns whether anything changed.
fn move_leading(
    nodes: &mut Arena,
    source: &str,
    previous: &mut Option<NodeId>,
    attention_id: NodeId,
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
        let edge = leading_edge(&nodes[first.index()].kind, source);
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
    attention_id: NodeId,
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
    parent: NodeId,
    attention_id: NodeId,
    previous: Option<NodeId>,
) -> (Option<NodeId>, Option<NodeId>) {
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
fn only_breaks(nodes: Nodes<'_>, paragraph: NodeId) -> bool {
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
fn task_paragraph(nodes: Nodes<'_>, item: NodeId) -> Option<NodeId> {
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
pub(crate) fn is_task_paragraph(nodes: Nodes<'_>, block: NodeId) -> bool {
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
fn clear_task(nodes: &mut Arena, item: NodeId) {
    let EventKind::Start(Tag::Item { checked, .. }) = &mut nodes[item.index()].kind else {
        unreachable!("only task items are cleared");
    };
    *checked = None;
}

// Remove the soft breaks at either edge of the phrasing of `parent`, a paragraph, heading or table cell, and the hard breaks at its end, which the parser does not read there. `task` is whether `parent` is a task item's paragraph, whose checkbox is written before it: a soft break at its start stays, as the parser reads one there, unless the phrasing is only breaks, which all go, leaving an empty task.
fn trim_breaks(nodes: &mut Arena, parent: NodeId, task: bool) {
    let leading = !task || only_breaks(nodes.view(), parent);
    while let Some(first) = nodes[parent.index()].first_child.filter(|_| leading) {
        if !matches!(nodes[first.index()].kind, EventKind::SoftBreak(_)) {
            break;
        }
        unlink(nodes, first);
    }
    // The last child that is not a break, found from the last child backward.
    let Some(first) = nodes[parent.index()].first_child else {
        return;
    };
    let mut last = last_child(nodes.view(), parent);
    while let Some(id) = last {
        if !matches!(
            nodes[id.index()].kind,
            EventKind::SoftBreak(_) | EventKind::HardBreak
        ) {
            break;
        }
        last = (id != first).then(|| nodes[id.index()].previous).flatten();
    }
    detach_after(nodes, parent, last);
}

impl<S: AsRef<str>> Document<S> {
    /// Normalize every child list of the document's tree, the nodes its root reaches, in place, so that the tree is one the Markdown serializer can write correctly and stably, in time linear in the tree. A detached tree, what an edit left without a parent, is left as it is, and costs no time: attach a subtree before normalizing to write it normalized.
    ///
    /// What this guarantees, idempotence, the round trip and which HTML changes, is stated in [the contract](crate::contract), sections 3 and 4; this says how each rule works.
    ///
    /// Empty text is removed, and so is emphasis, strong or strikethrough that has no children once its own children are normalized, such as emphasis of empty text or strong that holds only empty emphasis. Strikethrough inside other strikethrough, at any depth, is unwrapped: its children take its place, since strikethrough cannot be written inside strikethrough and renders the same once. Emphasis inside emphasis, and strong inside strong, at any depth, through strikethrough, links and images, are unwrapped the same way, as they render as the emphasis or strong around them, and the writer has no spelling for many such shapes, as `<em>a <em>b</em> c</em>` becomes `<em>a b c</em>`; emphasis inside strong, and strong inside emphasis, stay, as they render differently. A link inside another link's text, at any depth, is unwrapped the same way, first of all, so its text stays and is normalized with what is around it, and one without children is removed, as the parser reads no link in a link's text other than an autolink: only a link stored as an autolink, `<…>`, without a title, whose children are text that reads back as an autolink to its destination, and in a table cell holds no `|` after an odd number of backslashes, stays: there each `|` is written escaped, which the parser reads back as `|`, as cmark-gfm does (#477), and one after an odd number of backslashes has no spelling. The serializer's `resource_link` option, which writes every link as a resource, is not known here, so such a link stays even when that option would write it as a resource that does not read back. A table is given the shape the parser gives one, so that it is written as it is: its rows, in order through its heads and bodies, become a head of the first row and a body of the others, if any; a row of no cells gets one empty cell, which renders as it did, as the renderer gives such a row the cell it is written with; the first row, which then defines the columns, keeps them, and the table gets an alignment for each, its own where it has one and none for the others, and loses those after the last column, which align nothing; and its separators are replaced with those the parser gives a table. No row changes otherwise, as each holds the cells it was written with, whatever the head's width (#342). So a table's cells render as they did but where their parts change: a first row that a body held becomes a row of header cells, rows of any head after the first become body rows, so their cells change between `<th>` and `<td>`, the heads and bodies merge into one `<thead>` and one `<tbody>`, and empty ones go; and a table whose first part holds no first row, as when it is empty, or starts with a separator, declares no columns, so its rows render as written, and normalizing makes its first row define them, which pads and cuts the others. A table without a row cannot be written, so it is removed with one separator beside it; one whose rows hold no cells is kept, each row given the one cell that it renders and is written with. Adjacent text is joined into the first text, adjacent inline code is joined into the first code when the second has no language of its own, as adjacent code spans cannot be written apart, with a space between in a table cell where the join would put a `|` after an odd number of backslashes, which a cell cannot hold, so `\` and `|` become `\ |` (#494), and a soft break after a soft or hard break is joined into it, as the parser never gives one, as a line ending after a line ending ends a paragraph (#492), and a hard break holds its own line ending ([`EventKind::HardBreak`]). Adjacent emphasis, strong or strikethrough of the same kind is merged by moving the children of the second to the end of the first.
    ///
    /// Markdown cannot write whitespace at the edges of emphasis, strong or strikethrough, so it moves out: Unicode whitespace in text and soft breaks at either edge, and hard breaks at the end, move out through any attention nested at that edge to just before or after the outermost attention whose edge they are. Attention left empty is removed, and what moved out takes its place. A hard break at the start of attention stays, and links and images keep whitespace at their edges. The parser reads no break at the edges of a paragraph, heading or table cell, so soft breaks at either edge of its phrasing are removed, and so are hard breaks at the end of a paragraph or heading, including those that moved out of attention; a hard break at the start stays. An inline document, whose root holds phrasing, is written as a paragraph's content, so its phrasing is normalized as a paragraph's: the breaks at its edges are removed so, and inline code and HTML without a value in it (#347).
    ///
    /// Children that meet where a node was removed, moved, unwrapped or merged are normalized in turn, so text, code or attention on either side is joined or merged too. A separator sits between blocks, where it is skipped when looking for an adjacent child. Then each list and item records the spacing it reads back with (contract 3.1, rule 11): the writer puts a blank line where they ask for one and one can go, and where two blocks need one, so a list made loose that no blank line shows loose, as one whose only item holds one block, is made tight, and an item records spread exactly where a blank line comes between two of its blocks. Once the rules here have run, each place in a container of blocks, before, between and after its blocks, gets the separators the parser puts there, whatever an edit left: none before the first block, but for at most one that only ends the output in a document that holds only frontmatter; between two blocks, a line ending, unless the first is a link reference definition, a footnote definition, an item or a paragraph in an item of a tight list, and then none, as the parser parts a list from a link reference definition after it too (#260); and none after the last block, but for at most one, where whether the parser puts one depends on the source: a line ending after a table that ends any other container, such as a block quote, an item or a footnote definition, which a blank line after it in the container gives, and at the end of the attached document, a line ending or one that only ends the output after a block whose last leaf, through block quotes, lists and items, is a paragraph, heading, table, rule, code block or HTML block, and one that only ends the output after any other, such as a link reference definition. The first separators already in a place stay, each taking the value and kind the parser gives there if it has another, as the renderer renders both, the others are removed, and a missing one between two blocks is added as a new line ending, so a root emptied of its children holds none and takes phrasing, so two separators that detaching a block between them leaves become one (#283), one appended at the end of an item or left at the start of the document goes (#216, #231), and blocks appended one after the other get the line ending the parser puts between them (#149), each changing the line endings that the HTML has between blocks as the written output reads back. A parsed document has these already. A paragraph with no children left, such as one of breaks alone, cannot be written, so it is removed with one separator beside it, the one after it if there is one, as the blocks around it render the same without it. Inline HTML without a value writes nothing, and inline code without one could be written only as a run of backticks, which is not code, so each is removed, before anything above, and what was on either side meets: text joins, attention merges, and attention or a paragraph it leaves empty is removed, so a link reference after it starts its paragraph and is escaped as such, `[r]\: /u` rather than `[r]: /u`, which reads back as a definition. An HTML block is never empty or blank, as its value is one block construct ([`EventKind::Html`]). A list without items, not counting separators, is written as nothing, or as a lone `-` where it is the only block of an item, so it is removed with one separator beside it, like an empty paragraph, and also before anything above, so the rules below see the items they leave empty: an item of `p` and a list whose only item holds a list without items is written `- p`, where `- p\n  -` read back as a heading. The parser produces none of these. An empty item cannot interrupt a paragraph, and a `-` alone under one is a setext underline, so in an item of a tight list, where no blank line can come between them, a list directly after a paragraph or a link reference definition, which is read from the front of a paragraph, not counting separators, cannot start with an empty item, one with no blocks once its empty paragraphs are removed: such a list's leading empty items are removed, as each next one becomes the first, so items of `p` and a list of an empty item and `a` are written `- p\n  - a`, where `- p\n  -` read back as a heading. Later empty items stay. A list left with no item is removed with one separator beside it, the one after it if there is one, and a list after it then follows the paragraph in turn. Only an ordered list that starts at 1 can interrupt a paragraph, so in an item of a tight list, an ordered list directly after a paragraph or link reference definition, not counting separators, that starts at another number, including one whose leading empty items were removed, is made to start at 1: `- p\n  3. a` reads back as text, so it is written `- p\n  1. a`. Its items and text stay; only its numbering changes. Where something else in the outer list needs a blank line, as below, that list is made loose, so a blank line can come before the ordered list too, which keeps its number. Some blocks in a row in an item of a tight list can be written apart only with a blank line between them, which makes the list loose, and the serializer decides which with the same rule: two paragraphs, two block quotes or two tables, which would otherwise read back as one; a link reference definition, a heading that only a setext heading can write, as it holds a soft or hard break, or an HTML block of kind 7, after a paragraph, which none of them can interrupt, and an HTML block of kind 7 after a link reference definition, for the same reason, and a paragraph, link reference definition or such a heading after a table, whose rows it would be read as, unless the parser ends the table after its last row, as it does once its rows lack more than 16,384 cells of its columns, which is how the parser gives one there; any block after an HTML block of kind 6 or 7, which ends only at a blank line, as it would take the block as more of its lines, so `- <div>\n  a` reads back as one HTML block; and a paragraph, table, link reference definition, such a heading or an HTML block of kind 7 after a list or footnote definition that ends in a paragraph or link reference definition, through the last blocks of any containers in it, which would otherwise continue it lazily, as the parser reads an HTML block of kind 7 there as more of the paragraph (#420). Such a list is made loose, with the paragraphs of all its items, and those blocks stay as they are, as what someone wrote does not change for a list's spacing: items of `a` and `b`, and `c`, are written `- a\n\n  b\n\n- c`, and an empty task and a paragraph `a` after it `- [ ]\n\n  a`. Any other heading there is written as an ATX heading, which interrupts a paragraph and ends the containers around it, with a line ending in its text written as `&#xA;`, so it leaves the list tight, as a parsed heading there always does; the serializer's options are not known here, so a heading with a soft break makes the list loose even when unwrapping would write it as a space. A block after a list that does not end in a paragraph or definition, such as one whose last item is empty or a heading, is written on the next line, a table after a paragraph or link reference definition is written on the next line, its head row escaped where it would read as a delimiter row, and a block after a block quote that ends in a paragraph or link reference definition, through the last blocks of any containers in it, is written after a line of `>`, which is a blank line in a list or footnote definition that ends the quote but makes no list outside the quote loose, as in cmark (#421), so these stay in a tight list. A task item's checkbox is written before its first block other than separators, which the parser reads only as a paragraph, as the GFM spec does, with the spaces and tabs after it, which are the marker's syntax, not text of the paragraph: the parser keeps none of them, and the serializer writes one space, so a built text that starts with a space or tab after it is written encoded. A checkbox with nothing after it is an empty task, which the parser reads where the marker ends its paragraph, so when that paragraph is only breaks, the breaks are removed as above and the paragraph is kept, the only empty paragraph that is: an item of a checkbox alone, or of a checkbox and a hard break, is written `- [ ]`. Attention holding only whitespace and breaks has none left by then, as they move out of it. Anything else after the checkbox keeps it, whitespace text too, which the serializer encodes, so a checkbox and text ` ` is written `- [ ] &#x20;`, and only trailing breaks are removed. Once the rules above have run, a task item whose first block other than separators is not a paragraph, such as one that starts with a definition, stops being a task item. No value is rewritten but as follows, as each already has the form the parser stores, so no character of one changes ([`EventKind`]). The parser stores the last line of a closed fence with its line ending, so a code block value that is not empty and has no final line ending gets LF added: `a` becomes `a\n`. A fence the parser left unclosed runs to the end of its container, so where an edit puts a block or separator after one, as after `` ```\na ``, it is closed, as the writer writes it: the renderer ends an unclosed fence with a line ending in place of the separator a closed one has (#478). An empty value stays, as `` ```\n``` `` reads back as one. An HTML block of kinds 1–5 whose last line does not hold its end condition takes every line after it in its container, blank or not, until one does, so one that a block follows in its container, not counting separators, which only an edit gives, gets a line of its end condition added, before the rules for tight items run, a copy counting as such a block like any other (#467), so that it ends where it did: `<pre>` becomes `<pre>\n</pre>`, with the name of the tag that opens it, and a comment, processing instruction, declaration or CDATA section gets `-->`, `?>`, `>` or `]]>` (#191). So does an HTML block of kind 6 or 7 that ends in a block of kinds 1–5 that continues it under [`ParseOptions::html_block_blank_lines`](crate::ParseOptions::html_block_blank_lines) and that its last line does not close, with the end condition of that block. The last node of the document, attached, keeps a value without a final line ending, as the parser stores one for an unclosed fence or indented code that ends the source without a line ending, such as `` ```\na ``, so normalizing a parsed document leaves it as it is. A label of a link, image, definition or footnote call is written as it is, so it is given the shape that reads back wherever it is written with the default parse options: a line of it after the first that would start a block there, such as `# b`, `> b`, a fence, a list item or an HTML block, which an edit can put in the label, or whose leading tabs would start one at some columns and not at others, or that could be a table's delimiter row under whatever line is written before it, has its leading whitespace written as four spaces, which starts none. An ATX heading or table cell cannot hold a line ending, so in a label there each run of whitespace that holds one becomes one space. A link or image whose label is longer than a full reference's can be, 1,000 bytes as the parser counts them, cannot be written as a reference, so it becomes a resource, with the destination and title of the definition it is bound to, which renders the same: only a shortcut or collapsed reference's can be, as a label is no longer on one line. Other lines are left as they are, so a parsed label changes only where one of these holds, such as a line `|-|` under a head of another number of cells, which a head of the right number, written before the label, would make a table. Nothing else changes: text keeps its value, as whitespace that moves out of attention is split off whole and keeps its characters, and the serializer encodes whitespace at the edges of a block, which the parser would otherwise trim.
    ///
    /// A reference is a name, and leads where the first definition of its label in document order does, so being normalized is a property of the whole document, not of each node: removing or relabelling a definition anywhere can leave references elsewhere unbound. A reference that no link reference definition in the document binds reads back as text, so before anything above it becomes that text: the reference keeps its ID, as text of its opening bracket, `[`, or `![` for an image, followed by its children and then new text of `]`, `][]` or `][` with its label and `]` after, for a shortcut, collapsed or full reference, with the label's character escapes and references decoded and each run of whitespace in it that holds a line ending written as one space, as the text around it is then normalized with it. A footnote call that no footnote definition in the document binds becomes text of `[^`, its label, or its identifier without one, decoded the same way, and `]`, with its ID. So `[b][x]` without a definition of `x` becomes text `[b][x]`, which the serializer writes `\[b]\[x]`. Under [`ParseOptions::unbound_references`](crate::ParseOptions::unbound_references), which the default options turn on, a reference or call that reads back as itself unbound stays, and is written as a bound one is: a reference whose label, once normalized, fits a full reference's, but a shortcut directly before a link or footnote call, which is written collapsed, and a footnote call whose identifier holds no whitespace. A tree may hold copies of a binding, later definitions or footnote definitions of a label or identifier, which a parsed, built or loaded document may have and no edit adds; they bind nothing and render nothing, and stay where they are, with what they hold: a copy's lines can be the only spelling of what is around it, as the continuation of a definition before it or the blank line that shows a list loose, so the tree stays written as its source writes it. A footnote definition binds its identifier when it is the first to end, so of one nested in another of its identifier, the nested one binds and the other is the copy. The renderer counts no footnote call in a copy, so a copy that holds calls changes no footnote number (#225).
    ///
    /// Call this before serializing a tree to Markdown, a parsed one too: a normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, though it never panics. [`Document::parse`] does not normalize, because joining text across a backslash escape or character reference would copy it out of the source: parsed text is split there, adjacent attention of the same kind, such as `*a*_b_`, stays separate, and strikethrough inside strikethrough, such as `~a~~b~~c~`, stays nested. Serializing a parsed document without normalizing it usually gives the same output, but is best effort too; [`crate::normalize_markdown`] normalizes before serializing.
    ///
    /// In debug builds, a dependent crate's too, `normalize` checks that what it leaves is a valid tree, one that edits could build ([the contract](crate::contract), section 1.2): each value, the content model of each parent, what the containers above each node allow and the document's record of them, which later edits check against, and panics if it is not, which would be a bug in one of its rules. Release builds do not check.
    ///
    /// The IDs of removed text, HTML, code, breaks, attention, links, paragraphs, items, lists, tables, table heads and bodies and separators, joined text and code, merged attention and unwrapped strikethrough, emphasis, strong and links no longer refer to nodes in the tree: each is freed, so [`Document::node`] gives `None` for it and every call that takes an ID refuses it, and no node takes its slot again. Whitespace split off the edge of a text node is a new node with an empty span, and the text node keeps its ID and span with the rest of its value. So are the cells, heads, bodies and separators added to a table, and the space added before a task item's text. A table's rows and cells keep their IDs. An unbound reference keeps its ID and span as the text of its opening bracket, and an unbound footnote call as its text, unless joined into text before them, and the text after a reference's children is a new node with an empty span. Whitespace and breaks that move whole keep their IDs, a code block given a final line ending keeps its ID and span, and so does an HTML block given its end condition. Other IDs stay valid.
    pub fn normalize(&mut self) {
        // Every rule keeps the `previous` links, which each edit keeps too. The checks walk the
        // document's tree, never the arena, so that they take no time in what edits left detached.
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
        let root = self.root();
        assert!(
            self.nodes[root.index()].previous.is_none(),
            "{} the root a `previous` link",
            what
        );
        for parent in self.descendants(root) {
            let mut previous = self.children(parent).last();
            for child in self.children(parent) {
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

    // Open an editing session over the document, which lists each node unlinked from its parent
    // until the session's commit, and give the arena's length, from which the nodes are the
    // session's. A document outside a session lists nothing, but after a `normalize` that
    // panicked, a bug, and whose panic was caught, whose list records nothing of the document.
    pub(crate) fn open_session(&mut self) -> usize {
        self.nodes.list_unlinked();
        self.nodes.len()
    }

    // Commit the session opened when the arena was `opened` long: where it `changed` the
    // document, free every tree that it left detached, of those it unlinked and those it made,
    // then normalize the document's tree (`Editor::commit`).
    pub(crate) fn commit_session(&mut self, opened: usize, changed: bool) {
        let unlinked = self.nodes.take_unlinked();
        if changed {
            self.free_detached(unlinked, opened, &mut Vec::new());
            self.normalize();
        }
    }

    // Normalize the document's tree during an editing session, which lists the nodes unlinked
    // since it opened: normalizing lists its own, so that it frees only what it removes, and the
    // session's list is taken out before and given back after, with nothing added, as what
    // normalizing unlinks it frees or links again (`Editor::normalize`). The pass itself holds
    // nothing of the session's, which its code would carry through every call it makes.
    pub(crate) fn normalize_in_session(&mut self) {
        let session = self.nodes.take_unlinked();
        self.normalize();
        self.nodes.resume_unlinked(session);
    }

    // Normalize the document's tree, the nodes its root reaches, in time linear in it, making each
    // reference in it that the document does not bind text, unless it reads back as itself so
    // (`unbinds`). What normalizing removes is freed (`free_detached`); what an edit detached is
    // left as it is, and is not normalized.
    fn normalize_pass(&mut self) {
        let mut scratch = Scratch::default();
        let root = self.root();
        let made = self.nodes.len();
        self.nodes.list_unlinked();
        let reached = self.remove_subtree(root, &mut scratch.blocks, Some(&mut scratch.shortcuts));
        self.normalize_subtree(root, None, None, &mut scratch.trailing);
        // With unbound references, what normalizing removed can leave a link or footnote call
        // directly after an unbound shortcut, which then reads back as text (`unbinds`).
        if self.unbind_shortcuts(root, &scratch.shortcuts, None) {
            self.normalize_subtree(root, None, None, &mut scratch.trailing);
        }
        // One judge for the blocks, which keeps the shape of each HTML block it reads by node, in
        // room and time linear in the tree that the first walk reached (`Spacing::new`). The shape
        // stays the block's, as the judge reads only blocks that end their container, and
        // `close_html_blocks`, all that changes one, changes only a block that another follows. It
        // keeps by node whether attention writes nothing too, which stays so: the tree's phrasing
        // is normalized before the judge reads it, which leaves no attention that writes nothing,
        // and nothing after that empties any.
        let options = crate::MarkdownOptions::default();
        let spacing = Spacing::new(&options, self, root, reached);
        self.settle_blocks(root, &spacing, &mut scratch);
        let unlinked = self.nodes.take_unlinked();
        // The blocks' scratch holds what the last list kept.
        self.free_detached(unlinked, made, &mut scratch.blocks);
    }

    // Free what normalizing, or an editing session, left detached, in time linear in it plus the
    // nodes in `unlinked`, those it unlinked, and those it made, from arena index `made` on: what
    // normalizing removed, joined, merged or unwrapped, or every tree that a session detached or
    // made and left detached. A node leaves a tree only as one unlinked from its parent, which the
    // arena lists, or under one, so of those unlinked and made, each left without a parent, other
    // than the root, is the root of a subtree that it detached, as neither links anything into a
    // tree that it did not detach, and its whole subtree is freed. One that was moved has a parent
    // again, and stays, and so does one freed already. So every node that the tree held, or that
    // was made, is in the tree or freed, and what edits left detached before stays as it was.
    // `pending` is scratch storage.
    pub(crate) fn free_detached(
        &mut self,
        unlinked: Vec<NodeId>,
        made: usize,
        pending: &mut Vec<NodeId>,
    ) {
        let root = self.root();
        let made = (made..self.nodes.len()).map(NodeId::new);
        pending.clear();
        for id in unlinked.into_iter().chain(made) {
            if id != root
                && self
                    .nodes
                    .get(id.index())
                    .is_some_and(|node| node.parent.is_none())
            {
                free_subtree(&mut self.nodes, &mut self.syntax, id, pending);
            }
        }
    }

    // Settle the blocks of the tree under `root` in one walk over them, each rule running where
    // what it reads is final: on entering a block, the rules that change its children from the
    // top down (`enter_block`), and on leaving it, those that read its subtree (`leave_block`).
    // Then every block's siblings are final, so each code block gets the final line ending it
    // needs where it is, unless it is the last node of the attached document, and a fence the
    // parser left unclosed with a sibling after it is closed (`settle_code`).
    fn settle_blocks(&mut self, root: NodeId, spacing: &Spacing<'_>, scratch: &mut Scratch) {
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
            settle_code(&mut self.nodes[id.index()], source, last);
        }
    }

    // On entering `id`, remove each of its children that is a paragraph without children, which is left once its phrasing is removed or its breaks are, as removing one empties nothing else. In an item of a tight list, then remove the leading empty items of each list after a paragraph, from the top down, as this reads the tightness of the item's list before it is settled on leaving it, and removing items can empty the lists below them. Once its children are removed, which nothing after this changes, close each of its HTML blocks that a block follows (`close_html_blocks`), and if it is a task item whose first block, other than separators, is not a paragraph, so that its checkbox cannot be written, make it an ordinary item, as nothing after this changes its first block.
    fn enter_block(&mut self, id: NodeId, scratch: &mut Scratch) {
        let node = &self.nodes[id.index()];
        if crate::bindings::holds_blocks(&node.kind) && node.first_child.is_some() {
            self.remove_empty_children(id, &mut scratch.blocks, empty_paragraph);
            if tight_item(self.nodes.view(), &self.nodes[id.index()]) {
                self.settle_lists_after_paragraphs(id, &mut scratch.blocks);
            }
            self.close_html_blocks(id);
        }
        if matches!(
            self.nodes[id.index()].kind,
            EventKind::Start(Tag::Item {
                checked: Some(_),
                ..
            })
        ) && task_paragraph(self.nodes.view(), id).is_none()
        {
            clear_task(&mut self.nodes, id);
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
        id: NodeId,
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
                for (list, number) in scratch.numbered.drain(..).filter(|_| loose) {
                    let EventKind::Start(Tag::List { start, .. }) =
                        &mut self.nodes[list.index()].kind
                    else {
                        unreachable!("only lists are numbered");
                    };
                    *start = Some(number);
                }
                if loose == tight {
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
                    *spread = written;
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
    fn settle_place_children(&mut self, parent: NodeId, at_root: bool, kept: &mut Vec<NodeId>) {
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
    // `root` itself, becomes the text it reads back as (`unbind_node`), and each link inside
    // another link that is not written as an autolink is unwrapped, so that its children take its
    // place and are checked in turn; the shortcuts that stay are listed in `shortcuts`, for
    // `unbind_shortcuts`. Both are done to a node's children when the walk first meets the node,
    // before it goes down into them, and the removals once it is back, so that what either leaves,
    // such as attention left empty, is removed. Each child of a node is unbound before the node's
    // links are checked, so a link that an unbound reference held is no longer inside it. A node's
    // removals change only its own subtree, which the walk has left and no step on its way down
    // reads again, and never take a definition or footnote definition (`removed`,
    // `unwritable_block`, which debug builds check), so each of those steps reads what it would
    // if all of them came first, and the tree is the one that would give. Only the arena slots of
    // new nodes can differ: unbinding adds the text after a reference's children, and shaping a
    // table, which only an edit leaves unshaped, adds its parts, and each is numbered in the order
    // the walk meets it. The tree's definitions are found at its first reference or footnote call,
    // in one pass over its blocks.
    fn remove_subtree(
        &mut self,
        root: NodeId,
        kept: &mut Vec<NodeId>,
        mut shortcuts: Option<&mut Vec<NodeId>>,
    ) -> usize {
        let unbound_references = self.options.unbound_references;
        if let Some(shortcuts) = shortcuts.as_deref_mut() {
            shortcuts.clear();
        }
        let mut lookup: Option<crate::bindings::Lookup<'static>> = None;
        let mut scratch = crate::bindings::Scratch::default();
        // The strikethrough, emphasis, strong, links and cells that enclose `id`.
        let mut enclosing = Enclosing::default();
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
                        let shortcut = unbound_references && shortcut_reference(kind);
                        let cx = self.context();
                        let unbound = unbinds(
                            cx.nodes.view(),
                            link,
                            cx.source,
                            unbound_references,
                            self.options.task_list_item,
                        ) && lookup
                            .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root))
                            .unbound(cx, kind, &mut scratch);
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
                        self.remove_empty_children(id, kept, |nodes, node, _| {
                            unwritable_block(nodes, node)
                        });
                    }
                }
                let node = &self.nodes[id.index()];
                if matches!(node.kind, EventKind::Start(Tag::Table { .. }))
                    && !unwritable_block(self.nodes.view(), node)
                    && !table_shaped(self.source(), self.nodes.view(), node)
                {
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

    // Give a table with a row the shape the parser gives one: its rows, in order through its heads and bodies, become a head of the first row and a body of the others, reusing the first head and body. The first row then defines the columns, so the table gets an alignment for each of its cells, its own where it has one and none for the others, and loses those after its last column; and each row of no cells gets one empty cell, which renders as it did, as the renderer gives such a row the one cell that it is written with. No row changes otherwise, as each holds the cells written in it. The HTML changes where the rows' parts do: a first row that a body held becomes a row of header cells, rows of any head after the first become body rows, the heads and bodies merge into one of each, and empty ones go; and where the table had no first row in its first part, as when that part was empty, it declared no columns and rendered its rows as written, and now its first row defines them. Separators in the table are replaced with the ones the parser gives a table. `rows` is scratch storage.
    fn shape_table(&mut self, table: NodeId, rows: &mut Vec<NodeId>) {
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
    // otherwise take that block as more of its lines (#191).
    fn close_html_blocks(&mut self, parent: NodeId) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        let mut child = nodes[parent.index()].first_child;
        while let Some(id) = child {
            child = nodes[id.index()].next_sibling;
            if let Some(end) = unclosed_html_end(nodes.view(), id, source) {
                let EventKind::Html { value, .. } = &mut nodes[id.index()].kind else {
                    unreachable!("only HTML blocks are unclosed");
                };
                let value = value.to_mut(source);
                value.push('\n');
                value.push_str(&end);
            }
        }
    }

    // In the item `item` of a tight list, whose empty paragraphs are removed, remove the leading empty items of each list that directly follows a paragraph or link reference definition, not counting separators, as each next item becomes the first. A list left with no item is removed with one separator beside it, the one after it if there is one, so a list after it follows the paragraph in turn. `kept` is scratch storage.
    fn settle_lists_after_paragraphs(&mut self, item: NodeId, kept: &mut Vec<NodeId>) {
        let mut paragraph = false;
        let mut emptied = false;
        let mut child = self.nodes[item.index()].first_child;
        while let Some(id) = child {
            let node = &self.nodes[id.index()];
            child = node.next_sibling;
            if matches!(node.kind, EventKind::Separator { .. }) {
                continue;
            }
            if paragraph && starts_empty(self.nodes.view(), node) {
                self.remove_leading_empty_items(id);
                if self.nodes[id.index()].first_child.is_none() {
                    emptied = true;
                    continue;
                }
            }
            paragraph = reads_as_paragraph(&self.nodes[id.index()].kind);
        }
        if emptied {
            self.remove_empty_children(item, kept, |_, node, _| {
                matches!(node.kind, EventKind::Start(Tag::List { .. }))
                    && node.first_child.is_none()
            });
        }
    }

    // Make each ordered list directly after a paragraph or link reference definition in an item of `list` start at 1, the only number at which it can interrupt the paragraph, and push it onto `numbered` with the number it started at. Its items and text stay: only its numbering changes.
    fn number_lists_after_paragraphs(&mut self, list: NodeId, numbered: &mut Vec<(NodeId, u32)>) {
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

    // Remove the leading empty items of `list`, each with the separator after it if there is one, and any separators before the first, so that the list starts with an item that is not empty, or is left with no children. The empty paragraphs and separators of a removed item are detached from it, so each removed node has no children.
    fn remove_leading_empty_items(&mut self, list: NodeId) {
        let nodes = &mut self.nodes;
        let mut current = nodes[list.index()].first_child;
        while let Some(id) = current {
            let node = &nodes[id.index()];
            if !matches!(node.kind, EventKind::Separator { .. }) && !empty_item(nodes.view(), node)
            {
                break;
            }
            current = nodes[id.index()].next_sibling;
            detach_after(nodes, id, None);
            unlink(nodes, id);
        }
    }

    // Make `list` tight or loose, which changes how the paragraphs of its items render, its only paragraphs that render differently. A separator after a paragraph made tight is removed, as the parser puts none there, and one is added after a paragraph made loose that a block follows, as the parser puts one there.
    fn set_tight(&mut self, list: NodeId, tight: bool) {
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

    // Unlink each child of `parent` for which `unwritable` holds, given the child and whether no child other than a separator is kept before it, with one separator next to it, the one after it if there is one, so that the blocks on either side stay separated once. The children of a removed child, which are separators of a list without items, are unlinked from it too.
    fn remove_empty_children(
        &mut self,
        parent: NodeId,
        kept: &mut Vec<NodeId>,
        unwritable: impl Fn(Nodes<'_>, &Node, bool) -> bool,
    ) {
        let nodes = &mut self.nodes;
        kept.clear();
        // Whether a child other than a separator has been kept, so the next is not the first.
        let mut block = false;
        let mut current = nodes[parent.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling;
            if !unwritable(nodes.view(), &nodes[id.index()], !block) {
                block |= !matches!(nodes[id.index()].kind, EventKind::Separator { .. });
                kept.push(id);
                continue;
            }
            detach_after(nodes, id, None);
            unlink(nodes, id);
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
    }

    // Unlink each child of `parent` that is removed without joining, which holds phrasing when
    // `phrasing`.
    fn remove_children(&mut self, parent: NodeId, phrasing: bool) {
        let nodes = &mut self.nodes;
        let mut current = nodes[parent.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling;
            if !removed(&nodes[id.index()], phrasing) {
                continue;
            }
            // No removal takes a binding (`removed`).
            #[cfg(debug_assertions)]
            assert!(
                !holds_binding(nodes.view(), &nodes[id.index()]),
                "removing a child takes a binding"
            );
            unlink(nodes, id);
        }
    }

    // Make text of each of `shortcuts`, those that the tree under `root` held when its names were
    // unbound (`remove_subtree`), that is still in it and that no definition binds, where
    // what normalizing removed has put a link or footnote call directly after it, so that it reads
    // back as text (`unbinds`), and return whether any was. Only these are checked, so this takes
    // time linear in them. `lookup` is the bindings of the tree under `root` where they are known.
    fn unbind_shortcuts(
        &mut self,
        root: NodeId,
        shortcuts: &[NodeId],
        lookup: Option<crate::bindings::Lookup<'_>>,
    ) -> bool {
        let cx = self.context();
        let nodes = &self.nodes;
        let task_list_item = self.options.task_list_item;
        // Made at the first that is unbound, as few or none are.
        let mut lookup = lookup;
        let mut scratch = crate::bindings::Scratch::default();
        let mut unbound = Vec::new();
        for &id in shortcuts {
            // What normalizing removed has no parent, and is no shortcut once it is text.
            let node = &nodes[id.index()];
            if node.parent.is_some()
                && shortcut_reference(&node.kind)
                && unbinds(nodes.view(), id, cx.source, true, task_list_item)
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
    fn settle_chains(&mut self, container: NodeId, changed: bool, chains: &mut Vec<Chain>) {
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
                    let one = self.nodes[table.index()].next_sibling;
                    unlink(&mut self.nodes, one.expect("a separator follows"));
                }
                (true, 0, true) => {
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
    fn block_after(&self, id: NodeId) -> bool {
        core::iter::successors(self.nodes[id.index()].next_sibling, |id| {
            self.nodes[id.index()].next_sibling
        })
        .any(|id| !separator(self.nodes.view(), Some(id)))
    }

    // A new separator of `value` in `parent`, to be linked by the caller.
    fn new_separator(&mut self, parent: NodeId, value: &'static str, conditional: bool) -> NodeId {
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
    fn set_children(&mut self, parent: NodeId, children: &[NodeId]) {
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

    // Replace the reference or footnote call `id`, which has a parent, with the text it reads
    // back as, as `remove_subtree` does.
    fn unbind_node(&mut self, id: NodeId) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        let resolve = |value: &Text<'_>| -> String {
            String::from(value.resolve(source).expect("document text is validated"))
        };
        match &nodes[id.index()].kind {
            EventKind::FootnoteReference { identifier, label } => {
                let label = resolve(label.as_ref().unwrap_or(identifier));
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
    // label is dropped looks up its binding, so otherwise they are made at the first one.
    fn normalize_subtree(
        &mut self,
        root: NodeId,
        task: Option<NodeId>,
        lookup: Option<crate::bindings::Lookup<'_>>,
        scratch: &mut Trailing,
    ) {
        let mut lookup = lookup;
        let mut enclosing = Enclosing::default();
        let mut current = Some(root);
        // The paragraph of the task item last met. It is the item's first child other than separators, so no other item is met before it.
        let mut task = task;
        while let Some(id) = current {
            normalize_label(
                &mut self.nodes,
                root,
                id,
                &mut lookup,
                self.source.as_ref(),
                enclosing.one_line(),
            );
            if let Some(paragraph) = task_paragraph(self.nodes.view(), id) {
                task = Some(paragraph);
            }
            if self.nodes[id.index()].first_child.is_some() {
                let mut inner = enclosing;
                inner.enter(&self.nodes[id.index()].kind);
                self.normalize_children(id, inner, scratch, task == Some(id));
            }
            current = next_enclosed(self.nodes.view(), root, id, &mut enclosing);
        }
    }

    // Normalize the children of `parent`, enclosed by `enclosing` including itself, in one pass: unwrap each strikethrough, emphasis or strong child inside attention of its kind in place, so its children are normalized next; unlink each child joined into the last child kept as it is met, merging attention first; once no more attention merges into the last kept attention, move whitespace out of its end and of the attention nested there, and continue from what moved after it; and move whitespace out of the start of each attention child and of the attention nested there, and continue from what moved before it. Then remove the breaks at the edges of a paragraph, heading or table cell. Empty children have already been removed, and paragraphs emptied by removing breaks are removed afterwards.
    fn normalize_children(
        &mut self,
        parent: NodeId,
        enclosing: Enclosing,
        scratch: &mut Trailing,
        task: bool,
    ) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;

        // Attached attention has had whitespace moved out of its edges, and out of the children at its edges, by the parent that holds it.
        let covered =
            attention(&nodes[parent.index()].kind) && nodes[parent.index()].parent.is_some();
        // The last kept child that is not a separator, and the last kept child.
        let mut kept: Option<NodeId> = None;
        let mut linked: Option<NodeId> = None;
        // The attention child whose leading edge was last moved out, so that it is not searched again when met after what moved before it.
        let mut extracted: Option<NodeId> = None;
        // The last kept child if it is attention, with the child before it, whose trailing edge is moved out once no more attention merges into it.
        let mut pending: Option<(NodeId, Option<NodeId>)> = None;
        let mut current = nodes[parent.index()].first_child;
        loop {
            let Some(id) = current else {
                // The trailing edges of the last child of covered attention have been moved out already.
                match pending.take() {
                    Some((attention_id, previous))
                        if !covered && move_trailing(nodes, source, attention_id, scratch) =>
                    {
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
                        (linked, current) = resume(nodes.view(), parent, attention_id, previous);
                        continue;
                    }
                }
                if attention(&nodes[id.index()].kind) {
                    // Move the leading edge out, before it, unless it is the first child of covered attention, and continue from what moved.
                    let mut previous = linked;
                    if extracted != Some(id)
                        && (!covered || linked.is_some())
                        && move_leading(nodes, source, &mut previous, id)
                    {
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
            unlink(nodes, id);
            nodes[kept.index()].span =
                joined_span(&nodes[kept.index()].span, &nodes[id.index()].span);
            // Hold the removed node's value while joining it, so the kept node can be borrowed mutably.
            let removed = core::mem::replace(&mut nodes[id.index()].kind, EventKind::Rule);
            match (&mut nodes[kept.index()].kind, &removed) {
                (EventKind::Text(left), EventKind::Text(right)) => join_text(left, right, source),
                (EventKind::Code { value: left, .. }, EventKind::Code { value: right, .. }) => {
                    let at = left.resolve(source).map_or(0, str::len);
                    join_text(left, right, source);
                    // Each value is one that what encloses it holds, but their join may not be,
                    // as `\\` and `|` give `\\|`, which a table cell does not hold (1.2), and a
                    // space between them gives one it holds (#494).
                    if enclosing.cells > 0
                        && !crate::stream::cell_join(left.resolve(source).unwrap_or_default(), at)
                    {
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
        if block_phrasing(&nodes[parent.index()].kind)
            || inline_root(nodes.view(), &nodes[parent.index()])
        {
            trim_breaks(nodes, parent, task);
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Document<String> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Stored {
            source: String,
            nodes: Vec<Option<Node>>,
            #[serde(default)]
            syntax: spellings::Spellings,
            #[serde(default)]
            options: crate::ParseOptions,
        }
        let stored = Stored::deserialize(deserializer)?;
        let mut document = Self {
            source: stored.source,
            nodes: Arena::from_slots(stored.nodes).map_err(serde::de::Error::custom)?,
            syntax: stored.syntax,
            options: stored.options,
        };
        document
            .validate_storage()
            .map_err(serde::de::Error::custom)?;
        let linked = linked_previous(&document.nodes);
        for (index, node) in document.nodes.live_mut() {
            node.previous = linked[index];
        }
        // It numbers no item, so a document loads with the numbers it was written with: a later
        // item with none shows its list's start, as one written before items had numbers does.
        Ok(document)
    }
}

#[cfg(any(debug_assertions, test, feature = "serde"))]
impl<S: AsRef<str>> Document<S> {
    // Validate the complete arena forest, including detached nodes, before public traversal can
    // observe deserialized links, and, in the random edit sweeps, after each `normalize`, which
    // checks only the tree it normalized. Each slot must be visited exactly once.
    #[cfg(any(test, feature = "serde"))]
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
                pending.push((NodeId::new(index), None));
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
        let (root, source) = (self.root(), self.source());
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
                self.descendants(root)
                    .try_for_each(|id| self.syntax.validate_node(id, &self.nodes, source))
            })
    }

    // Whether the first slot holds the root, a document without a parent or siblings.
    fn validate_root(&self) -> Result<(), StreamError> {
        if !matches!(
            self.nodes.get(0).map(|node| &node.kind),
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
        mut pending: Vec<(NodeId, Option<NodeId>)>,
        mut visit: impl FnMut(NodeId) -> Result<(), StreamError>,
    ) -> Result<(), StreamError> {
        while let Some((id, parent)) = pending.pop() {
            let node = self.node(id).ok_or(StreamError::InvalidRange)?;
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
                    && id != self.root()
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
            let mut builder = super::AstBuilder::with_options(ParseOptions::default());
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
            super::AstBuilder::parsed(options.clone(), events, false).build(source, false);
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
            let document = super::AstBuilder::parsed(options.clone(), events, check)
                .build(source, check)
                .unwrap();
            alloc::format!("{document:?}")
        };
        assert_eq!(build(false), build(true));
    }
}

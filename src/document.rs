// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A source-backed arena document and its incremental pull consumer.
use crate::stream::{Event, EventKind, Resolved, StreamError, Target, Text};
use crate::{
    bindings::Bindings,
    markdown::{angle_reads_back, heading_as_setext, needs_blank_line},
    stream::{Tag, TagKind},
    NodeSyntax,
};
use alloc::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec,
    vec::Vec,
};
use core::{num::NonZeroUsize, ops::Range};

#[cfg(test)]
mod call_tests;
#[cfg(test)]
mod edit_tests;
mod insert;
pub use insert::{FootnotePolicy, InsertOptions, Inserted};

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
    nodes: Vec<Node>,
    open: Vec<NodeId>,
    // The open containers that restrict what is below them at any depth.
    reach: crate::stream::Reach,
    // The reach of each node built, as the document keeps it, and the bits of `reach`, made again
    // only when a container that counts in it opens or closes.
    reaches: Vec<u8>,
    bits: u8,
    // Only the active container needs a tail. Opening a child resets it; closing that child makes the child the parent's new tail.
    last_child: Option<NodeId>,
    // The definitions and footnote definitions built, in the order they end, which the document
    // indexes.
    definitions: Vec<NodeId>,
    complete: bool,
    failed: bool,
    // The options that the document is valid under, which it records.
    options: crate::ParseOptions,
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
            nodes: Vec::with_capacity(nodes),
            reaches: Vec::with_capacity(nodes),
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
            if let Err(error) = self.append(event) {
                self.failed = true;
                return Err(error);
            }
        }
        Ok(BuildProgress::Pending)
    }

    fn append(&mut self, event: Event<'_>) -> Result<(), StreamError> {
        event.validate(None, Some(&self.options))?;
        let event = Event {
            kind: event.kind.map_text(Text::owned),
            span: event.span,
        };
        if let EventKind::End(kind) = event.kind {
            let id = self.open.pop().ok_or(StreamError::Unbalanced)?;
            let node = &mut self.nodes[id.index()];
            if !matches!(&node.kind, EventKind::Start(tag) if tag.kind() == kind) {
                return Err(StreamError::Unbalanced);
            }
            self.reach.leave(kind);
            if matches!(kind, TagKind::Link | TagKind::TableCell | TagKind::Heading) {
                self.bits = reach_bits(self.reach);
            }
            if event.span.end < node.span.end {
                return Err(StreamError::InvalidRange);
            }
            node.span.end = event.span.end;
            // A footnote definition is in the order definitions end, as the renderer shows the
            // first to end of an identifier's, which is one nested in another before it.
            if matches!(node.kind, EventKind::Start(Tag::FootnoteDefinition { .. })) {
                self.definitions.push(id);
            }
            // The first child leads to the last, which is only known once the container closes.
            if let (Some(first), Some(last)) = (node.first_child, self.last_child) {
                self.nodes[first.index()].previous = Some(last);
            }
            self.last_child = Some(id);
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
            if !event.kind.nests_in(tag, first) || !self.reach.allows(&event.kind, None) {
                return Err(StreamError::InvalidNesting);
            }
        } else if !self.nodes.is_empty()
            || !matches!(&event.kind, EventKind::Start(tag) if tag.kind() == TagKind::Document)
        {
            return Err(StreamError::Unbalanced);
        }
        let id = NodeId::new(self.nodes.len());
        let parent = self.open.last().copied();
        let start = matches!(event.kind, EventKind::Start(_));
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
        if matches!(self.nodes[id.index()].kind, EventKind::Definition { .. }) {
            self.definitions.push(id);
        }
        if let EventKind::Start(tag) = &self.nodes[id.index()].kind {
            self.reach.enter(tag);
            if matches!(tag, Tag::Link(_) | Tag::TableCell { .. } | Tag::Heading(_)) {
                self.bits = reach_bits(self.reach);
            }
            self.open.push(id);
        }
        // The open containers are the node and its ancestors.
        self.reaches.push(self.bits);
        Ok(())
    }

    /// Attach the original source after the stream has ended. The buffer is moved, not copied.
    ///
    /// # Errors
    /// Returns [`StreamError::Unbalanced`] if consumption failed or has not reached EOF, or [`StreamError::InvalidRange`] for invalid source-backed values.
    pub fn finish<S: AsRef<str>>(self, source: S) -> Result<Document<S>, StreamError> {
        self.build(source, false)
    }

    // Finish a document from the stream of the built-in parser when `parsed` is set, which binds
    // every name it gives.
    fn build<S: AsRef<str>>(self, source: S, parsed: bool) -> Result<Document<S>, StreamError> {
        if self.failed || !self.complete {
            return Err(StreamError::Unbalanced);
        }
        let mut document = Document {
            source,
            nodes: self.nodes,
            syntax: BTreeMap::new(),
            trees: crate::bindings::Trees::default(),
            settled: false,
            reaches: Vec::new(),
            chained: Vec::new(),
            pinned: Vec::new(),
            options: self.options,
        };
        // Public producers can supply arbitrary offsets. Validate their contract once before
        // exposing the document, node by node, as the events of the document would be. The
        // values the built-in parser gives are valid by construction, so they are trusted as its
        // output and checked against the source only in debug builds, which tests and fuzzing
        // run, where a parser that gives an invalid one fails as any producer does (#212). Each
        // build has only its own path, so neither leaves code the other never runs; the release
        // one is linted and tested by the `release` job in CI.
        let source = document.source.as_ref();
        let options = &document.options;
        let reaches = &self.reaches;
        let check_values = |node: &Node| {
            node.kind.validate(Some(source), Some(options))?;
            // A value that the stream gave as a range of the source is checked against what is
            // above it once the source is known.
            if let Some(parent) = node.parent {
                let bits = reaches[parent.index()];
                let reach = crate::stream::Reach::of(
                    bits & LINK_REACH != 0,
                    bits & CELL_REACH != 0,
                    bits & HEADING_REACH != 0,
                );
                if !reach.allows(&node.kind, Some(source)) {
                    return Err(StreamError::InvalidNesting);
                }
            }
            Ok(())
        };
        let mut resolved = Vec::new();
        // The references by name and footnote calls, which may be unbound.
        let mut names = Vec::new();
        for (index, node) in document.nodes.iter().enumerate() {
            if node.span.start > node.span.end || source.get(node.span.clone()).is_none() {
                return Err(StreamError::InvalidRange);
            }
            #[cfg(debug_assertions)]
            check_values(node)?;
            #[cfg(not(debug_assertions))]
            if !parsed {
                check_values(node)?;
            }
            if matches!(
                node.kind,
                EventKind::Start(Tag::Link(Target::Resolved(_)) | Tag::Image(Target::Resolved(_)))
            ) {
                resolved.push(index);
            }
            if matches!(
                node.kind,
                EventKind::Start(
                    Tag::Link(Target::Reference(_)) | Tag::Image(Target::Reference(_))
                ) | EventKind::FootnoteReference { .. }
            ) {
                names.push(index);
            }
        }
        document.reaches = self.reaches;
        // A built document is one tree, all attached, whose calls are among its names.
        let mut tree = crate::bindings::Tree {
            index: crate::bindings::Index::new(source, &document.nodes, &self.definitions),
            calls: crate::bindings::Calls::default(),
        };
        for &index in &names {
            tree.calls
                .insert(&document.nodes, NodeId::new(index), source);
        }
        document.trees = crate::bindings::Trees::attached(document.nodes.len(), tree);
        document.store_resolved(&resolved);
        // The parser gives a name only when a definition binds it.
        document.settled = parsed || document.bound(&names);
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
/// the text of one call and resolves its values against the text of later ones, and a parsed
/// document's values are trusted as the parser's output in release builds (#212), so a source
/// that gives other text later leaves values that do not resolve to what was parsed.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Document<S = String> {
    source: S,
    nodes: Vec<Node>,
    syntax: BTreeMap<NodeId, Option<NodeSyntax<'static>>>,
    // Which tree each node is in, and every definition and footnote definition of each tree, by
    // key, and every footnote call of each tree, counted by identifier, kept as the document is
    // edited, wherever a node is added, moved, detached or changed, and made again by
    // normalizing, so that neither a lookup nor finding whether a call names an identifier walks
    // a tree, attached or detached.
    #[cfg_attr(feature = "serde", serde(skip))]
    trees: crate::bindings::Trees,
    // Whether every reference and footnote call, in every tree, is known to be bound: set for a
    // built document whose references all came resolved and bound, and by normalizing, and
    // cleared by any edit of the tree, so that normalizing an unedited document looks up none.
    #[cfg_attr(feature = "serde", serde(skip))]
    settled: bool,
    // For each node of the arena, which of the containers that restrict what is below them are
    // it or above it: a link, a table cell, a heading of level 3 to 6, as the bits of `reach`,
    // so that what may go below a node takes constant time to find, not a walk of its
    // ancestors (#233). Kept by each edit that adds, moves or changes a node, for the nodes
    // whose containers change, and made again by building, deserializing and normalizing.
    #[cfg_attr(feature = "serde", serde(skip))]
    reaches: Vec<u8>,
    // For each node of the arena, whether the item that its chain of last blocks ends in records
    // no syntax but a disconnection or syntax set by hand (`Document::disconnect_chain`), so that
    // edits below it climb no further, which keeps an edit from taking time in the depth of its
    // ancestors. Grown as nodes are marked, and empty after building, deserializing or
    // normalizing, which only costs a climb.
    #[cfg_attr(feature = "serde", serde(skip))]
    chained: Vec<bool>,
    // For each item, whether its syntax is a spread read from a source and pinned, by normalizing
    // or by copying, rather than set by hand, so that an edit of a chain of last blocks that its
    // spread reads through disconnects it as it does an inferred spread. Grown as items are
    // pinned, and empty after building or deserializing, so a pin read back is as if set by hand.
    #[cfg_attr(feature = "serde", serde(skip))]
    pinned: Vec<bool>,
    // The options the document is valid under: what some parse with them could produce.
    options: crate::ParseOptions,
}

impl<S: AsRef<str>> Document<S> {
    /// Parse an owned or borrowed UTF-8 buffer into an arena document, which records `options`
    /// as its [`Document::parse_options`].
    ///
    /// The values the parser gives, as text and labels, are trusted as its own output, which is
    /// valid by construction, and checked against the source only in debug builds, where a
    /// parser that gave an invalid one returns the error [`AstBuilder::finish`] would; the
    /// builder, deserialization and every edit check them in any build.
    ///
    /// # Errors
    /// Returns stream validation errors; built-in Markdown parsing has no syntax errors.
    pub fn parse(source: S, options: &crate::ParseOptions) -> Result<Self, StreamError> {
        let mut builder = AstBuilder::with_options(options.clone());
        let mut events = crate::EventParser::new(source.as_ref(), options).names();
        if builder.consume(&mut events, usize::MAX).is_err() {
            unreachable!("the built-in Markdown producer yields a balanced semantic stream");
        }
        builder.build(source, true)
    }

    /// The options the document is valid under, which it records: every node is one that a parse
    /// with them could produce in its place. [`Document::parse`] records the options it parses
    /// with, [`AstBuilder::with_options`] those it is given, and a document deserialized without
    /// them [`ParseOptions::default`](crate::ParseOptions::default). Edits keep the document valid
    /// under them, [`Document::parse_children`] reads with them, and [`Document::insert_from`]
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
    /// Returns [`StreamError::InvalidValue`] for a node that the options do not read, and, for
    /// options that turn footnotes on, for a link reference definition whose label would then
    /// read as a footnote definition's, as `[^n]` does, with no link reference definition right
    /// before it, not counting separators, as it has no spelling but as the continuation line
    /// of one (#281).
    /// Nothing is changed when an error is returned.
    pub fn set_parse_options(&mut self, options: crate::ParseOptions) -> Result<(), StreamError> {
        let source = self.source.as_ref();
        // Options affect values, and where a definition with a caret label can go. Check every
        // slot, including detached trees.
        let footnotes_on = options.footnote && !self.options.footnote;
        for (index, node) in self.nodes.iter().enumerate() {
            node.kind.validate(Some(source), Some(&options))?;
            // Turning footnotes on makes such a definition one that only the continuation line of
            // the definition before it writes. With footnotes on already, one that an edit left
            // elsewhere stays, as it does under any options (#281). Each run of separators is
            // passed once, by the node after it.
            if footnotes_on
                && node.parent.is_some()
                && !caret_placed(
                    &node.kind,
                    || {
                        block_before(&self.nodes, NodeId::new(index))
                            .map(|id| &self.nodes[id.index()].kind)
                    },
                    source,
                    &options,
                )
            {
                return Err(StreamError::InvalidValue);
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
        let mut builder = AstBuilder::with_options(options.clone());
        let text = source.as_ref();
        let definitions = crate::definitions::Definitions::outside(outside);
        let (blocks, definitions) =
            crate::block_parser::Blocks::parse_seeded(text, options, definitions);
        let raw = crate::util::line_ending::needs_normalizing(text);
        let mut events =
            crate::EventParser::from_blocks(text, options, blocks, definitions, raw).names();
        if builder.consume(&mut events, usize::MAX).is_err() {
            unreachable!("the built-in Markdown producer yields a balanced semantic stream");
        }
        builder
            .build(source, true)
            .expect("the built-in Markdown producer yields a valid document")
    }

    /// The immutable source buffer.
    pub fn source(&self) -> &str {
        self.source.as_ref()
    }
    /// All nodes in stable arena order.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    /// The document root. A finished document always has exactly one root.
    pub fn root(&self) -> NodeId {
        NodeId::new(0)
    }
    /// Access a node by stable index.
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
    /// frontmatter fences; any other node's syntax is reset. Changing a node takes constant
    /// time, except that giving a heading of level 1 or 2 a level of 3 to 6, whose headings
    /// cannot hold a break, scans its content for one, and moving a heading between levels 1–2
    /// and 3–6 either way walks its content again to keep what may go below each node, so these
    /// take time linear in the nodes involved.
    ///
    /// # Errors
    /// Rejects invalid IDs and source ranges with [`StreamError::InvalidRange`], invalid values,
    /// including a value that the document's [`Document::parse_options`] do not read, with
    /// [`StreamError::InvalidValue`], a heading level whose headings cannot hold the soft or hard
    /// break that the heading holds (see [`Tag::Heading`]), and any other change of kind, with
    /// [`StreamError::InvalidNesting`]. Giving a definition or footnote definition a label or
    /// identifier that another definition of its kind in its tree, the attached document or a
    /// detached tree, already has is rejected with [`StreamError::InvalidValue`] too, as an edit
    /// adds no copy of a binding to a tree. With footnotes, relabelling a link reference
    /// definition to a label that would read as a footnote definition's, as `[^n]` does, is
    /// rejected with [`StreamError::InvalidNesting`] unless a link reference definition is right
    /// before it, not counting separators, as it has no spelling but as the continuation line
    /// of one (#281); one that has such a label already keeps it wherever another edit left
    /// it, and the writer refuses it there.
    /// Nothing is changed when an error is returned.
    pub fn set_kind(&mut self, id: NodeId, kind: EventKind<'static>) -> Result<(), StreamError> {
        self.edit(|document| document.set_kind_unsettled(id, kind))
    }

    // [`Document::set_kind`], which `edit` marks unsettled.
    fn set_kind_unsettled(
        &mut self,
        id: NodeId,
        kind: EventKind<'static>,
    ) -> Result<(), StreamError> {
        let kind = stored(kind);
        kind.validate(Some(self.source()), Some(&self.options))?;
        let node = self
            .nodes
            .get(id.index())
            .ok_or(StreamError::InvalidRange)?;
        if !interchangeable(&node.kind, &kind) {
            return Err(StreamError::InvalidNesting);
        }
        // A value that the containers above the node do not allow, such as inline HTML that
        // would end a table cell (#257).
        if crate::stream::Reach::restricted(&kind)
            && node
                .parent
                .is_some_and(|parent| !self.reach(parent).allows(&kind, Some(self.source())))
        {
            return Err(StreamError::InvalidNesting);
        }
        // A heading of some levels holds no break, which its content may have.
        if let EventKind::Start(tag @ Tag::Heading(_)) = &kind {
            if self.holds_disallowed(id, tag) {
                return Err(StreamError::InvalidNesting);
            }
        }
        // Frontmatter makes a root hold blocks, so an inline root cannot take it.
        if let (EventKind::Start(tag), Some(first)) = (&kind, node.first_child) {
            if !self.nodes[first.index()].kind.nests_in(tag, None) {
                return Err(StreamError::InvalidNesting);
            }
        }
        // Relabelling a definition to a label that would read as a footnote definition's needs a
        // definition before it, of whose line it is written as the continuation (#281). One
        // that has such a label already keeps it wherever another edit left it.
        let source = self.source.as_ref();
        if caret_placed(&node.kind, || None, source, &self.options)
            && !caret_placed(
                &kind,
                || block_before(&self.nodes, id).map(|id| &self.nodes[id.index()].kind),
                source,
                &self.options,
            )
        {
            return Err(StreamError::InvalidNesting);
        }
        // A definition's key is indexed in its tree, and an edit adds no copy of a key to a tree.
        // A definition stays one, as only interchangeable kinds replace each other.
        let tree = self.trees.root(id);
        let rekeyed = defines(&kind) && {
            let source = self.source.as_ref();
            let new = crate::bindings::kind_key(&kind, source);
            if crate::bindings::kind_key(&node.kind, source) == new {
                false
            } else if self
                .trees
                .index(tree)
                .is_none_or(|index| index.admits(&[new], |_| false))
            {
                true
            } else {
                return Err(StreamError::InvalidValue);
            }
        };
        let (source, nodes) = (self.source.as_ref(), &mut self.nodes);
        // A call keeps its variant, but may change its identifier.
        let named = rekeyed || calls(&nodes[id.index()].kind) || calls(&kind);
        if named {
            self.trees.edit(tree, |names| {
                if rekeyed {
                    names.index.remove(source, nodes, id);
                }
                names.calls.remove(nodes, id, source);
                nodes[id.index()].kind = kind;
                names.calls.insert(nodes, id, source);
                if rekeyed {
                    names.index.insert(source, nodes, id);
                }
            });
        } else {
            nodes[id.index()].kind = kind;
        }
        // A heading may change whether its level holds a break, and so what is below it.
        self.refresh_reach(id);
        if id != self.root() {
            self.syntax.insert(id, None);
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

    /// The bindings of the attached document's references: which definition each label names.
    /// This takes time linear in the size of the document; see [`Bindings`], which covers the
    /// attached document only.
    pub fn bindings(&self) -> Bindings<'_> {
        Bindings::new(self.source(), &self.nodes, self.root())
    }

    /// The link reference definition that a reference labelled `label` leads to in the attached
    /// document: the first in document order whose label matches, as the parser matches labels.
    /// A document keeps an index of its definitions by label as it is edited, with the binding
    /// of each label first, filed by a hash of the label with an overflow ordered by label, so
    /// this takes constant time usually and at most time logarithmic in the number of labels,
    /// whatever they are and whatever copies of a binding there are.
    pub fn definition(&self, label: &str) -> Option<NodeId> {
        crate::bindings::Lookup::Tree(self.root()).definition(
            self.context(),
            label,
            &mut crate::bindings::Scratch::default(),
        )
    }

    /// The footnote definition that a footnote call with the normalized identifier `identifier`
    /// calls in the attached document: the first with that identifier to end, which is the
    /// first in document order unless one is nested in another of its identifier, as that one
    /// is the one rendered. This takes time like [`Document::definition`].
    pub fn footnote_definition(&self, identifier: &str) -> Option<NodeId> {
        crate::bindings::Lookup::Tree(self.root()).footnote_definition(
            self.context(),
            identifier,
            &mut crate::bindings::Scratch::default(),
        )
    }

    /// The destination and title that link or image `id` leads to: its own for a resource, and
    /// for a reference those of the definition it is bound to, in the tree that holds it, which
    /// is the document when it is attached and the detached subtree otherwise, as it renders.
    /// `None` for an unbound reference or a node that is not a link or image. This takes time
    /// like [`Document::definition`], whatever the depth of `id`, in the attached document or a
    /// detached tree, as the document keeps an index of the definitions of each tree.
    pub fn destination(&self, id: NodeId) -> Option<(&str, Option<&str>)> {
        let kind = &self.node(id)?.kind;
        let cx = self.context();
        crate::bindings::destination(self.source(), &self.nodes, kind, |label| {
            crate::bindings::Lookup::Tree(self.tree_of(id)).definition(
                cx,
                label,
                &mut crate::bindings::Scratch::default(),
            )
        })
    }

    // What a lookup of this document reads.
    pub(crate) fn context(&self) -> crate::bindings::Context<'_> {
        crate::bindings::Context {
            source: self.source(),
            nodes: &self.nodes,
            trees: &self.trees,
            root: self.root(),
        }
    }

    // Whether `id` is in the attached document.
    fn attached(&self, id: NodeId) -> bool {
        self.trees.is_attached(id)
    }

    // The root of the tree that holds `id`, the document's or that of its detached subtree, at
    // once.
    pub(crate) fn tree_of(&self, id: NodeId) -> NodeId {
        self.trees.root(id)
    }

    // Put each node added to the arena since the last mark in its parent's tree, in arena order,
    // as a node is added after its parent, and count its footnote call.
    fn mark_added(&mut self) {
        for index in self.trees.len()..self.nodes.len() {
            self.trees
                .add(self.source.as_ref(), &self.nodes, NodeId::new(index));
            let node = &self.nodes[index];
            let above = node.parent.map_or(0, |parent| self.reaches[parent.index()]);
            self.reaches.push(reach_of(&node.kind) | above);
        }
    }

    // Make the reach of the subtree under `id` again, after `id` was moved, detached or
    // changed. A node's reach is its own with its parent's, so where a node's is unchanged, so is
    // that of each node below it, which is passed over: this takes time linear in the nodes
    // whose reach changes, so that unbinding nested links one by one makes each node lose a
    // link once, not once for each link above it.
    fn refresh_reach(&mut self, id: NodeId) {
        let nodes = &self.nodes;
        let reach_at = |at: NodeId, reaches: &[u8]| {
            let above = nodes[at.index()]
                .parent
                .map_or(0, |parent| reaches[parent.index()]);
            reach_of(&nodes[at.index()].kind) | above
        };
        // Most edits leave the subtree's own reach as it was.
        let reach = reach_at(id, &self.reaches);
        if self.reaches[id.index()] == reach {
            return;
        }
        self.reaches[id.index()] = reach;
        let mut current = nodes[id.index()].first_child;
        while let Some(at) = current {
            let reach = reach_at(at, &self.reaches);
            current = if self.reaches[at.index()] == reach {
                crate::bindings::next_after(nodes, id, at)
            } else {
                self.reaches[at.index()] = reach;
                next_descendant(nodes, id, at)
            };
        }
    }

    // Make the subtree under `id`, which has just been unlinked from its parent, a tree of its
    // own.
    fn detached(&mut self, id: NodeId) {
        self.trees.detached(self.source.as_ref(), &self.nodes, id);
    }

    // Whether each reference by name and footnote call at `names` in the arena, all attached, is bound.
    fn bound(&self, names: &[usize]) -> bool {
        let cx = self.context();
        let mut lookup = crate::bindings::Lookup::new(cx, cx.root);
        let mut scratch = crate::bindings::Scratch::default();
        names
            .iter()
            .all(|&index| !lookup.unbound(cx, &self.nodes[index].kind, &mut scratch))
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
            let mut lookup = crate::bindings::Lookup::new(cx, self.root());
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
                                crate::bindings::definition_target(nodes, definition);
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

// Whether `kind` is a footnote call, which the calls of its tree count.
fn calls(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::FootnoteReference { .. })
}

// Whether `kind` is a definition or footnote definition, which the index of a document holds.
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
#[cfg(any(debug_assertions, feature = "serde"))]
fn storable(kind: &EventKind<'_>) -> Result<(), StreamError> {
    match kind {
        EventKind::Start(Tag::Link(Target::Resolved(_)) | Tag::Image(Target::Resolved(_))) => {
            Err(StreamError::InvalidValue)
        }
        _ => Ok(()),
    }
}

// The bits of a node's reach: whether a link, a table cell, or a heading of level 3 to 6, which
// cannot hold a footnote call, a break, or a break, is the node or above it. No container that
// restricts what is below it holds anything but phrasing, so these are all the node's ancestors
// up to and including the first that is not phrasing.
const LINK_REACH: u8 = 1;
const CELL_REACH: u8 = 2;
const HEADING_REACH: u8 = 4;

// The bits of `reach`.
fn reach_bits(reach: crate::stream::Reach) -> u8 {
    (u8::from(reach.link()) * LINK_REACH)
        | (u8::from(reach.cell()) * CELL_REACH)
        | (u8::from(reach.heading()) * HEADING_REACH)
}

// What a node of `kind` adds to the reach of the nodes below it, and its own.
fn reach_of(kind: &EventKind<'_>) -> u8 {
    match kind {
        EventKind::Start(Tag::Link(_)) => LINK_REACH,
        EventKind::Start(Tag::TableCell { .. }) => CELL_REACH,
        EventKind::Start(Tag::Heading(level)) if *level > 2 => HEADING_REACH,
        _ => 0,
    }
}

// The reach of every node of `nodes`, which `visit` makes as the trees are walked, a parent
// before its children, as a parent may come after its children in an edited arena.
fn reach_of_node(nodes: &[Node], reaches: &mut [u8], id: NodeId) {
    let node = &nodes[id.index()];
    let above = node.parent.map_or(0, |parent| reaches[parent.index()]);
    reaches[id.index()] = reach_of(&node.kind) | above;
}

// Make the `previous` link of every node from the other links, in time linear in the arena.
fn relink(nodes: &mut [Node]) {
    for index in 0..nodes.len() {
        let id = Some(NodeId::new(index));
        match (nodes[index].parent, nodes[index].next_sibling) {
            (None, _) => nodes[index].previous = None,
            (Some(_), Some(next)) => nodes[next.index()].previous = id,
            // The last child is the one that its parent's first child leads to.
            (Some(parent), None) => {
                let first = nodes[parent.index()]
                    .first_child
                    .expect("a child is in its parent's list");
                nodes[first.index()].previous = id;
            }
        }
    }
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
    names: Names,
    // Nodes below the root left out with what they hold, sorted.
    skipped: &'a [NodeId],
    // Footnote definitions whose calls are given as text, as unbound ones are, sorted.
    as_text: &'a [NodeId],
}

// What a traversal knows of the references and footnote calls it meets.
#[derive(Default)]
struct Names {
    // Where the tree that holds the traversal looks bindings up, from the first reference or
    // footnote call.
    lookup: Option<crate::bindings::Lookup>,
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
    // that of the tree that holds it, once made.
    fn new(
        document: &'a Document<S>,
        current: Option<NodeId>,
        lookup: Option<crate::bindings::Lookup>,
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
            .get_or_insert_with(|| crate::bindings::Lookup::new(cx, document.tree_of(root)));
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
                    crate::bindings::definition_target(&self.document.nodes, definition);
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
    fn into_lookup(self) -> Option<crate::bindings::Lookup> {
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
    nodes: &'a [Node],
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
    nodes: &'a [Node],
    root: NodeId,
    current: Option<NodeId>,
}
impl Iterator for Descendants<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let id = self.current?;
        self.current = next_descendant(self.nodes, self.root, id);
        Some(id)
    }
}

// Find the next preorder node using the existing links, bounded by the requested subtree.
// Whether a node of `kind` is a list, item or footnote definition, through whose last blocks
// whether a block ends with a blank line is read (`Document::ends_with_blank_line`).
fn chain_kind(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. })
    )
}

pub(crate) fn next_descendant(nodes: &[Node], root: NodeId, id: NodeId) -> Option<NodeId> {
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
    /// A subtree's events, without surrounding document events unless `id` is the root.
    pub fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, S> {
        DocumentEvents::new(self, self.node(id).map(|_| id), None)
    }
    /// Plain semantic text, including image alternative text, code and raw HTML, with each
    /// reference or footnote call that nothing binds as the text it renders as, as
    /// [`Document::subtree_events`] gives it.
    pub fn text_content(&self, id: NodeId) -> String {
        self.collect_text::<false>(id, &mut None)
    }
    // The text of the subtree under `id`, looking references up with `lookup`, that of the tree
    // that holds it, once made.
    fn collect_text<const HEADING: bool>(
        &self,
        id: NodeId,
        lookup: &mut Option<crate::bindings::Lookup>,
    ) -> String {
        let mut text = String::new();
        // In a settled document every reference is bound, so its text is that of its nodes, as
        // it would be given as an event, and no lookup is needed.
        if self.settled && self.node(id).is_some() && self.attached(id) {
            for child in self.descendants(id) {
                crate::headings::append_text::<HEADING>(
                    &self.nodes[child.index()].kind,
                    self.source(),
                    &mut text,
                );
            }
            return text;
        }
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
    /// Extract headings and anchors using the HTML writer's rules. Filtered headings still reserve their anchors.
    pub fn headings(&self, options: &crate::HeadingOptions) -> Vec<crate::HeadingEntry> {
        let mut anchors = crate::headings::AnchorGenerator::default();
        let mut entries = Vec::new();
        // Every heading is in the attached document, so they share its lookup.
        let mut lookup = None;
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
    /// Optional authored syntax, inferred lazily from the original source unless explicitly overridden.
    ///
    /// An item whose child list an edit changes by a block, by adding, moving or removing one, as
    /// [`Document::append_child`], [`Document::attach`], [`Document::detach`],
    /// [`Document::extract_children`], [`Document::parse_children`], [`Document::insert_from`],
    /// [`Document::replace_heading_section`] and [`Document::normalize`] can, has no authored
    /// syntax after, as after [`Document::set_kind`]: its spread was read from the source between
    /// its blocks, which no longer separates them as it did. Adding or removing a separator keeps
    /// it, and so does normalizing an item that only loses copies of definitions. Set it again with
    /// [`Document::set_syntax`] once the item's blocks are in.
    ///
    /// Whether a block of an item ends with a blank line is read through the last blocks of the
    /// lists, items and footnote definitions that it ends in, so an edit that changes the last
    /// block of one of them disconnects the item that reads its spread through it too, where that
    /// spread is read from the source: inferred, or pinned by [`Document::normalize`] or by copying
    /// an item, as [`Document::insert_from`] does. Appending a paragraph to the inner item of
    /// `- - a\n\n  b` leaves the outer item with none. Syntax set with [`Document::set_syntax`]
    /// stays through such edits, as it says nothing of the source. Pins are not serialized, so a
    /// pinned spread read back from JSON is as if set by hand, and stays through them too, as does
    /// its copy in another document, which [`Document::insert_from`] gives the syntax as set by
    /// hand where the original has it so.
    ///
    /// Syntax is not part of the events, so a document that
    /// [`AstBuilder`](crate::AstBuilder) builds from [`Document::events`] reads every item's spread
    /// from the source again, undoing what an edit disconnected; serializing a document keeps it.
    pub fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        let node = self.node(id)?;
        if let Some(value) = self.syntax.get(&id) {
            return value.as_ref().map(NodeSyntax::borrowed);
        }
        if matches!(node.kind, EventKind::Start(Tag::Item { .. })) {
            return Some(NodeSyntax::ListItem {
                spread: self.inferred_spread(id),
            });
        }
        crate::node_syntax::infer(self.source(), node.span.clone(), &node.kind)
    }
    // Whether the source has a blank line between two blocks of the item `id`.
    fn inferred_spread(&self, id: NodeId) -> bool {
        let mut previous: Option<NodeId> = None;
        for child in self.flow_children(id) {
            if let Some(previous) = previous {
                let end = self.nodes[previous.index()].span.end;
                let start = self.nodes[child.index()].span.start;
                if self.blank_line_between(end, start) || self.ends_with_blank_line(previous) {
                    return true;
                }
            }
            previous = Some(child);
        }
        false
    }
    // The children of `id` other than separators.
    fn flow_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.children(id)
            .filter(move |id| !matches!(self.nodes[id.index()].kind, EventKind::Separator { .. }))
    }
    // Whether the source from `end` to `start` holds a whole line, which between two blocks of a container is a blank line in it. A block's span ends after its last line ending, or for a table, a definition or an HTML block, just before it.
    fn blank_line_between(&self, end: usize, start: usize) -> bool {
        let Some(gap) = self.source().get(end..start) else {
            return false;
        };
        let ended = self
            .source()
            .as_bytes()
            .get(end.wrapping_sub(1))
            .is_some_and(|byte| matches!(byte, b'\r' | b'\n'));
        crate::util::line_ending::line_endings(gap)
            .nth(usize::from(!ended))
            .is_some()
    }
    // Whether the block `id` ends with a blank line, as the parser counts one before the next block of the item that holds it, which makes the item spread and its list loose. A list, item or footnote definition takes in the blank lines after its last block, or after its first line when it has none, so they are in its span and not between it and the next block; CommonMark looks through the last child of lists and items for them in the same way. Those lines hold only whitespace and the `>` of block quotes around them, so lines of a block detached from its end do not count. A block quote never ends with a blank line, though a list in it may take in a line of `>` alone: as in cmark, a blank line in a block quote makes no list outside it loose (#421). Each block is on this path of at most one block that is not the last of its item, as the path goes through last children only, so all items together take time linear in the size of the tree.
    fn ends_with_blank_line(&self, mut id: NodeId) -> bool {
        loop {
            let node = &self.nodes[id.index()];
            if !matches!(
                node.kind,
                EventKind::Start(
                    Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. }
                )
            ) {
                return false;
            }
            let last = self.flow_children(id).last();
            let end = match last {
                Some(last) => Some(self.nodes[last.index()].span.end),
                None => self.source().get(node.span.clone()).and_then(|span| {
                    crate::util::line_ending::line_endings(span)
                        .next()
                        .map(|ending| node.span.start + ending.end)
                }),
            };
            if end.is_some_and(|end| {
                self.blank_line_between(end, node.span.end)
                    && self.source().as_bytes()[end..node.span.end]
                        .iter()
                        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'>'))
            }) {
                return true;
            }
            let Some(last) = last else {
                return false;
            };
            id = last;
        }
    }
    /// Override authored syntax. `None` disconnects the node from inferred source syntax.
    ///
    /// An item's syntax set here lasts through edits below the item, as of the last block of a list,
    /// item or footnote definition that its spread reads through, but an edit of the item's own
    /// blocks disconnects it ([`Document::syntax`]), so set it once the item's blocks are in.
    ///
    /// # Errors
    /// Rejects invalid node IDs, source ranges and metadata for an incompatible node kind with
    /// [`StreamError::InvalidRange`].
    pub fn set_syntax(
        &mut self,
        id: NodeId,
        syntax: Option<NodeSyntax<'static>>,
    ) -> Result<(), StreamError> {
        let node = self.node(id).ok_or(StreamError::InvalidRange)?;
        if let Some(value) = &syntax {
            value.validate(&node.kind, self.source())?;
        }
        self.syntax.insert(id, syntax);
        if let Some(pinned) = self.pinned.get_mut(id.index()) {
            *pinned = false;
        }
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
    /// Render one subtree through the shared event HTML writer.
    ///
    /// A row, or a table's head or body, is rendered by its table's columns, which its head row,
    /// the first row of its first part, defines, and which finding takes constant time and
    /// counting time linear in them: padded with an empty cell for each column it lacks, aligned
    /// as its column, and without its cells after the last column, or as written where the table
    /// declares no columns. The bound on the cells the renderer adds to a table's rows counts from the
    /// subtree's first row, so a row past it is padded alone where rendering its table gives it
    /// one cell (see [`Tag::Table`]). A cell alone has no column, as finding its place in its row
    /// would walk the cells before it, so it is rendered without an alignment, and with its
    /// content even when it is after the last column, which rendering its table or row leaves
    /// out. It is a header cell in a head.
    ///
    /// A footnote call is bound in the subtree's tree, as a reference is, so the footnote
    /// definitions that the subtree's calls bind outside it, and those that the calls in those
    /// bind in turn, are rendered as its own, after it, in the footnotes section, each alone, and
    /// left out where another of them holds it, so that none renders twice; a copy in the
    /// subtree of a definition bound outside it renders nothing, and the binding
    /// renders, but for the subtree's root, which is never left out: a root that is a
    /// footnote definition stands for its identifier, so the calls bound to that identifier's
    /// binding go to it, and no other definition of it renders. A call whose binding
    /// holds the subtree is rendered as its text, as an unbound one is, since its definition
    /// cannot follow the subtree without rendering it twice. The subtree renders as a document
    /// holding it and then those definitions would, numbered and counted by the calls as they
    /// are rendered (#221). As there, only the calls that are rendered count, so a footnote
    /// definition is rendered only where a call outside footnote definitions, or in one that is
    /// rendered, binds it, but for one in an image's alternative text, which renders only text
    /// (#225): a footnote definition rendered alone renders nothing.
    ///
    /// So a subtree that is its document's only block beside definitions renders as the
    /// document does when no footnote definition holds a footnote call. When one does, numbers
    /// can differ: the document numbers the calls in footnote definitions in its order, and
    /// `render_node` in the order in which it renders those definitions, by their first calls.
    ///
    /// Finding the definitions walks the subtree and each of them once, and takes time linear in
    /// the nodes passed, times a logarithmic factor for the sets of nodes it keeps, with a lookup
    /// in the tree's index for each call and footnote definition passed.
    ///
    /// # Errors
    /// Rejects invalid node IDs, before writing anything, and propagates output writer errors.
    pub fn render_node(
        &self,
        id: NodeId,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        if self.node(id).is_none() {
            return Err(StreamError::InvalidRange);
        }
        if id == self.root() {
            return self.render_html(options, output);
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
            _ => tight_paragraph(&self.nodes, id),
        };
        // The footnote definitions that calls in the subtree, and in those, bind outside it, which
        // render as the subtree's own, after it, so that each call has its entry.
        let plan = self.called_outside(id);
        let events = |root: NodeId| {
            let mut events = self.subtree_events(root);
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
    // the tree's index for each call and each footnote definition passed.
    fn called_outside(&self, id: NodeId) -> FootnoteNotes {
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
        let mut lookup = crate::bindings::Lookup::new(cx, self.tree_of(id));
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
                        current = crate::bindings::next_after(nodes, root, at);
                        continue;
                    }
                    if !walked.insert(at) {
                        current = crate::bindings::next_after(nodes, root, at);
                        continue;
                    }
                    if root == id {
                        inside.insert(at);
                    }
                }
                if let EventKind::FootnoteReference { identifier, .. } = &nodes[at.index()].kind {
                    called.extend(binding(identifier).filter(|&bound| met.insert(bound)));
                }
                current = next_descendant(nodes, root, at);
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
    // Run the edit `edit`, after which an edit may have unbound a reference, or added one that
    // nothing binds, so the document is no longer settled, unless it is rejected, which changes
    // nothing at all.
    fn edit<T>(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<T, StreamError>,
    ) -> Result<T, StreamError> {
        let settled = core::mem::replace(&mut self.settled, false);
        let result = edit(self);
        if result.is_err() {
            self.settled = settled;
        }
        result
    }
    // The sibling before the child `id`, or `None` for a first child.
    fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        let node = &self.nodes[id.index()];
        let parent = node.parent.expect("only a child has siblings");
        if self.nodes[parent.index()].first_child == Some(id) {
            None
        } else {
            node.previous
        }
    }
    // The last child of `parent`, which its first child's `previous` link leads to.
    fn last_child(&self, parent: NodeId) -> Option<NodeId> {
        self.nodes[parent.index()]
            .first_child
            .and_then(|first| self.nodes[first.index()].previous)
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
    // The containers that restrict what can be below them at any depth among `id`, a container,
    // and its ancestors, which the document keeps for each node.
    fn reach(&self, id: NodeId) -> crate::stream::Reach {
        let reach = self.reaches[id.index()];
        crate::stream::Reach::of(
            reach & LINK_REACH != 0,
            reach & CELL_REACH != 0,
            reach & HEADING_REACH != 0,
        )
    }
    // Whether a node below `id` is one that `id` cannot hold at any depth if it were `tag`: at
    // once when `tag` restricts nothing, such as a heading of level 1 or 2, or when what is below
    // `id` is already kept from it, as under a heading of level 3 to 6, and otherwise in time
    // linear in the subtree.
    fn holds_disallowed(&self, id: NodeId, tag: &Tag<'_>) -> bool {
        let mut reach = crate::stream::Reach::default();
        reach.enter(tag);
        if reach.is_empty() || self.reaches[id.index()] & reach_bits(reach) == reach_bits(reach) {
            return false;
        }
        self.descendants(id)
            .skip(1)
            .any(|id| !reach.allows(&self.nodes[id.index()].kind, Some(self.source())))
    }
    /// Append a new semantic node. Its source provenance is empty; values may still reference the source buffer.
    ///
    /// Appending to any parent, in any order, finds the parent's last child without scanning its children, as its first child leads to it, so it takes constant time per node, besides one lookup in the document's index of definitions for a definition or footnote definition, and, for a link reference definition whose label reads as a footnote definition's, a walk back through the separators right before it (#281). Whether a link encloses a footnote reference, or a table cell or heading a break, is kept for each node, so it takes constant time to check however deep the parent is in phrasing.
    ///
    /// # Errors
    /// Rejects a parent that is not in the arena, and invalid source ranges, with
    /// [`StreamError::InvalidRange`], a leaf parent and end events with
    /// [`StreamError::Unbalanced`], invalid values, including a value that the document's
    /// [`Document::parse_options`] do not read, with [`StreamError::InvalidValue`], and a node
    /// that the parent cannot hold, such as a document root, a block in a paragraph, an item
    /// outside a list, phrasing in a root that holds blocks, a footnote reference inside a link,
    /// or a soft or hard break inside a table cell or a heading that cannot hold one (see
    /// [`Tag::Heading`]), with [`StreamError::InvalidNesting`]. Appending a
    /// definition or footnote definition to a tree, the attached document or a detached tree,
    /// whose label or identifier another definition of its kind there already has is rejected
    /// with [`StreamError::InvalidValue`], as an edit adds no copy of a binding to a tree. With
    /// footnotes, a link reference definition whose label would read as a footnote
    /// definition's, as `[^n]` does, is rejected with [`StreamError::InvalidNesting`] unless the
    /// parent's last child, not counting separators, is a link reference definition, as it has
    /// no spelling but as the continuation line of one (#281). Nothing is changed when an error
    /// is returned.
    pub fn append_child(
        &mut self,
        parent: NodeId,
        kind: EventKind<'static>,
    ) -> Result<NodeId, StreamError> {
        self.edit(|document| document.append_child_unsettled(parent, kind))
    }

    // [`Document::append_child`], which `edit` marks unsettled.
    fn append_child_unsettled(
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
        if crate::stream::Reach::restricted(&kind)
            && !self.reach(parent).allows(&kind, Some(self.source()))
        {
            return Err(StreamError::InvalidNesting);
        }
        // An edit adds no copy of a binding to a tree.
        let tree = self.trees.root(parent);
        let indexed = defines(&kind);
        if indexed
            && self.trees.index(tree).is_some_and(|index| {
                !index.admits(
                    &[crate::bindings::kind_key(&kind, self.source.as_ref())],
                    |_| false,
                )
            })
        {
            return Err(StreamError::InvalidValue);
        }
        let last = self.last_child(parent);
        if !caret_placed(
            &kind,
            || {
                last.and_then(|last| block_at_or_before(&self.nodes, last))
                    .map(|id| &self.nodes[id.index()].kind)
            },
            self.source.as_ref(),
            &self.options,
        ) {
            return Err(StreamError::InvalidNesting);
        }
        let id = self.insert_child(parent, kind, last, None);
        if indexed {
            let (source, nodes) = (self.source.as_ref(), &self.nodes);
            self.trees
                .edit(tree, |names| names.index.insert(source, nodes, id));
        }
        self.disconnect_item(Some(parent), id, true);
        Ok(id)
    }
    // Link `id` into `parent` between `previous` and `next`, which are adjacent children of it,
    // or the ends of its list. Callers validate the semantic content and insertion position
    // before changing links.
    fn link_child(
        &mut self,
        parent: NodeId,
        id: NodeId,
        previous: Option<NodeId>,
        next: Option<NodeId>,
    ) {
        let nodes = &mut self.nodes;
        nodes[id.index()].parent = Some(parent);
        nodes[id.index()].next_sibling = next;
        if let Some(previous) = previous {
            nodes[previous.index()].next_sibling = Some(id);
            nodes[id.index()].previous = Some(previous);
        } else {
            // A first child leads to the last, which the old first child led to, or is itself.
            nodes[id.index()].previous = next.map_or(Some(id), |next| nodes[next.index()].previous);
            nodes[parent.index()].first_child = Some(id);
        }
        if let Some(next) = next {
            nodes[next.index()].previous = Some(id);
        } else {
            let first = nodes[parent.index()]
                .first_child
                .expect("the parent holds the linked child");
            nodes[first.index()].previous = Some(id);
        }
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
        self.mark_added();
        id
    }
    /// Detach a subtree without moving its arena slots or invalidating IDs, as a tree of its own,
    /// which keeps the definitions, and copies of them, that it holds. This takes time linear in
    /// the subtree when it was attached, to mark its nodes and move its definitions and footnote
    /// calls from the attached document's index and counts to its own, and, from a detached
    /// tree, time linear in the smaller of the subtree and the rest of that tree, whichever it
    /// renumbers, so detaching each node of a nest from the outside in takes linear time, and
    /// taking a tree apart in any order time `n log n` for the renumbering. When the subtree
    /// leaves a link, a table cell or a heading of level 3 to 6, what may go below each of its
    /// nodes is made again too, in time linear in the nodes whose containers that changes,
    /// whether it was attached or not.
    ///
    /// # Errors
    /// Rejects invalid IDs and detaching the document root.
    pub fn detach(&mut self, id: NodeId) -> Result<(), StreamError> {
        self.edit(|document| document.detach_unsettled(id))
    }

    // [`Document::detach`], which `edit` marks unsettled.
    fn detach_unsettled(&mut self, id: NodeId) -> Result<(), StreamError> {
        if id == self.root() {
            return Err(StreamError::Unbalanced);
        }
        let node = self.node(id).ok_or(StreamError::InvalidRange)?;
        let Some(parent) = node.parent else {
            return Ok(());
        };
        let last = self.last_block(id);
        self.disconnect_item(Some(parent), id, last);
        self.unlink_child(id, parent);
        self.detached(id);
        self.refresh_reach(id);
        Ok(())
    }
    // Disconnect the syntax of `parent` where it is an item whose child list an edit changes by
    // adding, moving or removing `child`, unless that is a separator, as `set_kind` disconnects a
    // node's: an item's spread is read from the source between its blocks (`inferred_spread`),
    // which no longer separates them as it did once a block joins or leaves them, so an edited
    // item has no authored syntax. A separator is no block, so an item keeps what was read. Where
    // `child` is or was the last block of `parent`, the items whose spread reads through it are
    // disconnected too (`disconnect_chain`). `last` says whether it is, or was before it left.
    pub(crate) fn disconnect_item(&mut self, parent: Option<NodeId>, child: NodeId, last: bool) {
        let Some(parent) = parent else {
            return;
        };
        if matches!(self.nodes[child.index()].kind, EventKind::Separator { .. }) {
            return;
        }
        if matches!(
            self.nodes[parent.index()].kind,
            EventKind::Start(Tag::Item { .. })
        ) {
            self.syntax.insert(parent, None);
        }
        if last {
            self.disconnect_chain(parent);
        }
    }

    // Disconnect the syntax of the item whose spread reads through the last block of `id`, now
    // that it changed, where that syntax is read from a source: inferred, or pinned by normalizing
    // or copying (`pinned`). Syntax set by hand stays, as it says nothing of the source, though an
    // edit of the item's own blocks disconnects it as it does any. Whether a block of an item ends
    // with a blank line is read through the last blocks of the lists, items and footnote
    // definitions it ends in (`ends_with_blank_line`), so the item where a chain of last blocks up
    // from `id` starts as a block before the last would read its spread from source that no
    // longer ends that chain. The climb marks each node it passes in `chained` and stops at a
    // marked one, whose chain's item records no syntax read from a source, as every change to a
    // chain is a change of some last block on it, which climbs from there, and only normalizing,
    // which clears the marks, pins an item's spread, while copying pins only new items: so each
    // node is passed once between normalizings, and an edit takes no time in the depth of its
    // ancestors.
    pub(crate) fn disconnect_chain(&mut self, id: NodeId) {
        let mut at = id;
        while chain_kind(&self.nodes[at.index()].kind) {
            if self.chained.get(at.index()).copied().unwrap_or(false) {
                return;
            }
            if self.chained.len() <= at.index() {
                self.chained.resize(self.nodes.len(), false);
            }
            self.chained[at.index()] = true;
            let Some(up) = self.nodes[at.index()].parent else {
                return;
            };
            if !self.last_block(at) {
                if matches!(
                    self.nodes[up.index()].kind,
                    EventKind::Start(Tag::Item { .. })
                ) && self.read_from_source(up)
                {
                    self.syntax.insert(up, None);
                }
                return;
            }
            at = up;
        }
    }

    // Whether the syntax of `id` is read from a source: inferred, as no syntax is recorded, or a
    // spread pinned by normalizing or copying.
    pub(crate) fn read_from_source(&self, id: NodeId) -> bool {
        match self.syntax.get(&id) {
            None => true,
            Some(None) => false,
            Some(Some(_)) => self.pinned.get(id.index()).copied().unwrap_or(false),
        }
    }

    // Record `syntax`, an item's spread read from a source, as pinned: so an edit of a chain of
    // last blocks that the item's spread reads through disconnects it (`disconnect_chain`).
    pub(crate) fn pin_syntax(&mut self, id: NodeId, syntax: NodeSyntax<'static>) {
        self.syntax.insert(id, Some(syntax));
        if self.pinned.len() <= id.index() {
            self.pinned.resize(self.nodes.len(), false);
        }
        self.pinned[id.index()] = true;
    }

    // Whether `id` is the last child of its parent but separators, in time linear in the
    // separators after it, each of which follows one block.
    pub(crate) fn last_block(&self, id: NodeId) -> bool {
        core::iter::successors(self.nodes[id.index()].next_sibling, |id| {
            self.nodes[id.index()].next_sibling
        })
        .all(|id| matches!(self.nodes[id.index()].kind, EventKind::Separator { .. }))
    }
    // Unlink `id` from its parent `parent`, in constant time.
    fn unlink_child(&mut self, id: NodeId, parent: NodeId) {
        let nodes = &mut self.nodes;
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
    }
    /// Move an existing subtree into a container, optionally before one of its children. No node or text allocation is required. Ruling out a cycle walks up from the new parent and through the subtree in turns, in time linear in the smaller of the parent's depth and the subtree's size, so attaching many nodes deep in a nest does not walk the nest each time. Moving a subtree into or out of the attached document takes time linear in the subtree too, to mark its nodes and to move its definitions and footnote calls between the trees' indexes and counts, and moving one between detached trees takes time linear in the smaller of the subtree, and the tree it joins with the rest of the tree it leaves, whichever it renumbers, so wrapping a tree in one new container after another takes constant time a move. Moving a subtree within its tree walks none of it, unless the tree holds a copy of a definition: then it checks each definition moved for copies, which would reorder, by a walk of the containers of blocks in the subtree, so re-wrapping a nest of block quotes in such a tree again and again takes quadratic time until `normalize` removes the copies, a known gap (#357). Whether a link, a table cell or a heading of level 3 to 6 is above the new parent is kept for each node, so it takes constant time to find however deep the parent is in phrasing; when one is, the move scans the subtree, and where the containers above the subtree's nodes change, what may go below them is made again, in time linear in those nodes.
    ///
    /// # Errors
    /// Rejects IDs that are not in the arena and positions that are not children of `parent`
    /// with [`StreamError::InvalidRange`], cycles, a leaf parent and root moves with
    /// [`StreamError::Unbalanced`], and a subtree that the parent cannot
    /// hold, as for [`Document::append_child`], or that holds a footnote reference when the parent
    /// is in a link, or a soft or hard break when it is in a table cell, with
    /// [`StreamError::InvalidNesting`], before modifying the tree. As an edit
    /// adds no copy of a binding, it rejects with [`StreamError::InvalidValue`], before modifying
    /// the tree, moving a subtree into another tree, the attached document or a detached tree,
    /// when the subtree holds two definitions, or footnote definitions, of one label or
    /// identifier, or one whose label or identifier a definition of its kind in that tree already
    /// has, and moving a subtree within its tree when it holds a definition or footnote
    /// definition of a label or identifier that the tree defines more than once, which
    /// [`Document::normalize`] makes once except where it keeps a copy that carries a caret
    /// definition: each tree's index keeps a label's definitions in document order, the first
    /// binding, so such a move could reorder them and change which one binds. Detaching a
    /// definition first unbinds it, so the only definition of its label can be detached and
    /// attached again, but one that has a copy elsewhere cannot. Moving a subtree out of its
    /// parent always leaves that parent valid, if not normalized. A root emptied of its children
    /// takes phrasing, which makes it an inline document, as [`Document::append_child`] does,
    /// and then takes no block or separator.
    pub fn attach(
        &mut self,
        parent: NodeId,
        id: NodeId,
        before: Option<NodeId>,
    ) -> Result<(), StreamError> {
        self.edit(|document| document.attach_unsettled(parent, id, before))
    }

    // [`Document::attach`], which `edit` marks unsettled.
    fn attach_unsettled(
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
        let reach = self.reach(parent);
        if !reach.is_empty()
            && self
                .descendants(id)
                .any(|child| !reach.allows(&self.nodes[child.index()].kind, Some(self.source())))
        {
            return Err(StreamError::InvalidNesting);
        }
        if before == Some(id) {
            return Ok(());
        }
        let former_parent = self.nodes[id.index()].parent;
        // Its definitions are indexed in its tree, wherever in the tree it is, and an edit adds no
        // copy of a binding to a tree, nor moves one within it, which would reorder it.
        let (from, to) = (self.trees.root(id), self.trees.root(parent));
        let source = self.source.as_ref();
        let trees = &self.trees;
        let admitted = if from == to {
            trees
                .index(to)
                .is_none_or(|index| index.movable(source, &self.nodes, id))
        } else {
            match trees.index(from) {
                // A tree without definitions moves none.
                None => true,
                Some(own) if own.is_empty() => true,
                // A whole tree without copies brings the keys of its own index.
                Some(own) if from == id && !own.has_copies() => {
                    trees.index(to).is_none_or(|index| index.admits_index(own))
                }
                Some(_) => {
                    crate::bindings::tree_keys(source, &self.nodes, id).is_some_and(|keys| {
                        trees
                            .index(to)
                            .is_none_or(|index| index.admits(&keys, |_| false))
                    })
                }
            }
        };
        if !admitted {
            return Err(StreamError::InvalidValue);
        }
        // Whether it was the last block of the parent it leaves.
        let was_last = former_parent.is_some() && self.last_block(id);
        if let Some(parent) = former_parent {
            self.unlink_child(id, parent);
        }
        self.trees
            .attaching(self.source.as_ref(), &self.nodes, id, parent);
        let previous = match before {
            Some(before) => self.previous_sibling(before),
            None => self.last_child(parent),
        };
        self.link_child(parent, id, previous, before);
        self.disconnect_item(former_parent, id, was_last);
        let last = self.last_block(id);
        self.disconnect_item(Some(parent), id, last);
        self.refresh_reach(id);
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
            match next_descendant(&self.nodes, root, down) {
                Some(next) => down = next,
                None => return false,
            }
            up = self.nodes[id.index()].parent;
        }
        false
    }
    /// Detach all direct children, returning their stable IDs in order, each a tree of its own, as
    /// [`Document::detach`] leaves it, in time linear in their subtrees when `parent` is attached,
    /// and otherwise in time linear in the smaller of each child's subtree and the rest of its
    /// tree, so extracting the children down a nest takes linear time, and, when `parent` is or is
    /// in a link, a table cell or a heading of level 3 to 6, which the children leave, in time
    /// linear in the nodes below them whose containers that changes.
    ///
    /// # Errors
    /// Rejects invalid node IDs.
    pub fn extract_children(&mut self, parent: NodeId) -> Result<Vec<NodeId>, StreamError> {
        self.edit(|document| document.extract_children_unsettled(parent))
    }

    // [`Document::extract_children`], which `edit` marks unsettled.
    fn extract_children_unsettled(&mut self, parent: NodeId) -> Result<Vec<NodeId>, StreamError> {
        self.node(parent).ok_or(StreamError::InvalidRange)?;
        let children: Vec<_> = self.children(parent).collect();
        // Each child leaves in turn, so the rest of the tree is what its parent still holds.
        for &id in &children {
            let last = self.last_block(id);
            self.disconnect_item(Some(parent), id, last);
            self.unlink_child(id, parent);
            self.detached(id);
            self.refresh_reach(id);
        }
        Ok(children)
    }
    /// Replace a heading section with another document's root children, materializing their source-backed values into this document.
    ///
    /// `heading_index` counts direct children, including separator nodes. With `remove_subsections`, the section extends through headings deeper than the selected heading. Detached original nodes retain their IDs and can still be inspected or reattached.
    ///
    /// The replacement's root children are copied as [`Document::insert_from`] copies them with
    /// the default [`InsertOptions`]: they render as they render in the replacement, so its link
    /// reference definitions are not copied, as a reference bound there becomes a resource to
    /// where it leads, and its footnote definitions are copied only when the copies call them,
    /// after them, with a fresh identifier when one outside the replaced section binds theirs.
    /// The section's own definitions no longer bind once it is replaced. Frontmatter is not
    /// copied.
    ///
    /// # Errors
    /// Rejects invalid parent IDs with [`StreamError::InvalidRange`], and an inline replacement
    /// document, whose root holds phrasing, with [`StreamError::InvalidNesting`], and a fresh
    /// footnote identifier too long to be one with [`StreamError::InvalidValue`]. Returns `false`
    /// when the selected child is not a heading. Nothing is changed when an error is returned.
    pub fn replace_heading_section<T: AsRef<str>>(
        &mut self,
        parent: NodeId,
        heading_index: usize,
        replacement: &Document<T>,
        replace_heading: bool,
        remove_subsections: bool,
    ) -> Result<bool, StreamError> {
        let settled = self.settled;
        let replaced = self.edit(|document| {
            document.replace_heading_section_unsettled(
                parent,
                heading_index,
                replacement,
                (replace_heading, remove_subsections),
            )
        })?;
        // A child that is not a heading is not replaced, which changes nothing.
        if !replaced {
            self.settled = settled;
        }
        Ok(replaced)
    }

    // [`Document::replace_heading_section`], which `edit` marks unsettled.
    fn replace_heading_section_unsettled<T: AsRef<str>>(
        &mut self,
        parent: NodeId,
        heading_index: usize,
        replacement: &Document<T>,
        (replace_heading, remove_subsections): (bool, bool),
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
        // The section's definitions no longer bind once it is replaced, so a copied footnote
        // definition may take an identifier that only the section had.
        let mut leaving = Vec::new();
        let mut replacing = Vec::new();
        let mut at = first;
        while at != end {
            let id = at.expect("the section ends in the selected sibling chain");
            leaving.extend(crate::bindings::definitions(&self.nodes, id));
            replacing.push(id);
            at = self.nodes[id.index()].next_sibling;
        }
        leaving.sort_unstable();
        replacing.sort_unstable();
        if !replace_heading {
            previous = Some(heading);
        }
        let plan = self.plan(
            parent,
            (previous, end),
            replacement,
            replacement.children(replacement.root()),
            &InsertOptions::default(),
            (&replacing, &leaving),
        )?;
        // Each child of the section leaves in turn, keeping its ID, as an independent detached
        // subtree, so the rest of the tree is what the parent still holds.
        let mut at = first;
        while at != end {
            let id = at.expect("the section ends in the selected sibling chain");
            at = self.nodes[id.index()].next_sibling;
            let last = self.last_block(id);
            self.disconnect_item(Some(parent), id, last);
            self.unlink_child(id, parent);
            self.detached(id);
            self.refresh_reach(id);
        }
        self.apply(&plan, parent, previous, end, replacement);
        Ok(true)
    }
    /// Parse Markdown into a node's children, replacing all of them.
    ///
    /// `markdown` is read with the document's [`Document::parse_options`], so the children are
    /// what a parse of the document could produce, but for frontmatter, as below.
    ///
    /// The parent decides how `markdown` is read, as it would be read written there. A paragraph,
    /// heading, table cell, emphasis, strong, strikethrough, link or image holds phrasing, so
    /// `markdown` is read as the content of one paragraph: it must parse into one paragraph, or
    /// into nothing, such as an empty or blank fragment, which leaves the parent empty. In a table
    /// cell, or phrasing inside one, it is read as the content of a cell, which is one line and
    /// ends at a `|` that is not escaped, and in a link, or phrasing inside one, as the text of a
    /// link, where literal autolinks do not form and whitespace at the edges stays, so `a\|b` in
    /// a cell is `a|b`, and `www.a.com` and `# h` in a link are text, as they read back. It must
    /// then parse into the content of one cell or link: a fragment such as `a | b` or `a\nb` in a
    /// cell, or one that holds a link, such as `[b](/u)` or a reference, or whose brackets would
    /// take the link's own, such as `[a` or `a\`, in a link, which the parser would read as ending
    /// the cell or the link, or as a link in place of the one around it, is rejected. The document
    /// root, a block quote, an item or a footnote definition holds blocks, so `markdown` is read as
    /// a document's blocks. The parser writes some separators only at the root, so in a container
    /// other than the root, the separators after the fragment's last block are left out, and so
    /// are those after a paragraph that an item of a tight list makes tight, except before
    /// another paragraph. An item then has no authored syntax, as after any edit of its blocks
    /// ([`Document::syntax`]).
    ///
    /// A reference or footnote call in `markdown` is a name, as in a parsed document, which the
    /// parser reads as one where a definition binds its label: one of the fragment's own, or one
    /// of this document's outside the replaced children, in the tree that holds `parent`, the
    /// attached document or a detached subtree, as it will when the document is written and read
    /// back. One that nothing binds stays text. Inside a link, which cannot hold a footnote
    /// reference, a footnote call stays text. A block fragment's own definitions become nodes of
    /// this document, binding their labels for the rest of it, and the definitions among the
    /// replaced children no longer bind theirs.
    ///
    /// `markdown` is read as though it were not at the start of a document, so frontmatter is
    /// never read: `---` fences read as thematic breaks or setext underlines, as they would
    /// anywhere else, and the document's own frontmatter is kept. Parsed values are owned, so
    /// `markdown` can be dropped afterwards. The replaced children are detached, keeping their
    /// IDs, as [`Document::extract_children`] leaves them.
    ///
    /// `markdown` is parsed once, in time linear in its size and in the size of the replaced
    /// children, plus, for each label of a reference or footnote call in it that the fragment
    /// does not define, one lookup in the index of the tree that holds `parent`, attached or
    /// detached, which passes over the replaced children's definitions of that label. Into a
    /// phrasing parent, whether a link, a table cell or a heading of level 3 to 6 is above, which
    /// decides how the fragment is read, is kept for each node, so it takes constant time to
    /// find however deep the parent is.
    ///
    /// ```
    /// use base_markdown::{stream::{EventKind, Tag, Target}, to_markdown, Document, ParseOptions};
    ///
    /// let options = ParseOptions::gfm();
    /// let mut document = Document::parse("Old text.\n".to_owned(), &options).unwrap();
    /// let paragraph = document.children(document.root()).next().unwrap();
    /// document
    ///     .parse_children(paragraph, "Visit www.google.com for more details.")
    ///     .unwrap();
    ///
    /// // The literal autolink is parsed into a link.
    /// let link = document.children(paragraph).nth(1).unwrap();
    /// assert!(matches!(
    ///     &document.node(link).unwrap().kind,
    ///     EventKind::Start(Tag::Link(Target::Resource { destination, .. }))
    ///         if destination.resolve(document.source()).ok() == Some("https://www.google.com")
    /// ));
    /// document.normalize();
    /// assert_eq!(
    ///     to_markdown(&document).unwrap(),
    ///     "Visit www.google.com for more details.\n"
    /// );
    /// ```
    ///
    /// # Errors
    /// Rejects an invalid parent ID with [`StreamError::InvalidRange`] and a leaf parent with
    /// [`StreamError::Unbalanced`]. Rejects with [`StreamError::InvalidNesting`] a list, table,
    /// table head, table body or table row parent, which holds no Markdown that parses on its own,
    /// and, for a parent that holds phrasing, a fragment that parses into anything other than one
    /// paragraph, such as `# h`, `a\n\nb`, `- x`, a setext heading or a definition, as its
    /// blocks cannot be in the parent, or, in a table cell or link, into anything other than the
    /// content of one cell or link, as above, or, in a heading that cannot hold a break (see
    /// [`Tag::Heading`]), a paragraph with a soft or hard break. As an edit adds no copy of a binding, it rejects with
    /// [`StreamError::InvalidValue`], into any tree, a fragment that defines a label, or footnote
    /// identifier, twice, or one that a definition of its kind in the tree outside the replaced
    /// children already has, such as `[a]: /x` into a block quote when `[a]: /y` is
    /// after it. Nothing is changed when an error is returned.
    pub fn parse_children(&mut self, parent: NodeId, markdown: &str) -> Result<(), StreamError> {
        self.edit(|document| document.parse_children_unsettled(parent, markdown))
    }

    // [`Document::parse_children`], which `edit` marks unsettled.
    fn parse_children_unsettled(
        &mut self,
        parent: NodeId,
        markdown: &str,
    ) -> Result<(), StreamError> {
        let EventKind::Start(tag) = &self.node(parent).ok_or(StreamError::InvalidRange)?.kind
        else {
            return Err(StreamError::Unbalanced);
        };
        let phrasing = match tag.kind().content() {
            crate::stream::Content::Phrasing => true,
            crate::stream::Content::Root | crate::stream::Content::Blocks => false,
            _ => return Err(StreamError::InvalidNesting),
        };
        let reach = self.reach(parent);
        // A blank fragment holds nothing, which needs no cell or link around it.
        let blank = markdown
            .bytes()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'));
        let (cell, link) = (
            phrasing && !blank && reach.cell(),
            phrasing && !blank && reach.link(),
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
        // The definitions of the replaced children, which a parent that holds phrasing has none
        // of, no longer bind.
        let mut leaving = Vec::new();
        if !phrasing {
            for child in self.children(parent) {
                leaving.extend(crate::bindings::definitions(&self.nodes, child));
            }
            leaving.sort_unstable();
        }
        let tree = self.trees.root(parent);
        let fragment = {
            let mut outside = Around {
                index: self.trees.index(tree),
                leaving: &leaving,
                footnotes: !reach.link(),
            };
            Document::parse_fragment(text, &options, &mut outside)
        };
        // A block quote, an item and a footnote definition hold the blocks and separators that a
        // document's root holds, so a flow parent holds every child of the fragment's root.
        let from = if phrasing {
            fragment
                .phrasing_content(cell, link)
                .ok_or(StreamError::InvalidNesting)?
        } else {
            Some(fragment.root())
        };
        // A heading of some levels holds no break, which a cell or link, read in one, has none of.
        if let Some(from) = from {
            if fragment
                .descendants(from)
                .skip(1)
                .any(|id| !reach.allows(&fragment.nodes[id.index()].kind, Some(fragment.source())))
            {
                return Err(StreamError::InvalidNesting);
            }
        }
        // An edit adds no copy of a binding to a tree: the fragment's definitions may have only
        // keys that no definition of the tree outside the replaced children has.
        let keys = crate::bindings::tree_keys(fragment.source(), &fragment.nodes, fragment.root())
            .ok_or(StreamError::InvalidValue)?;
        if self
            .trees
            .index(tree)
            .is_some_and(|index| !index.admits(&keys, |id| leaving.binary_search(&id).is_ok()))
        {
            return Err(StreamError::InvalidValue);
        }
        self.extract_children_unsettled(parent)
            .expect("the parent is a node of this document");
        let nested = parent != self.root();
        let tight = nested && self.tight_item(parent);
        let last = from.and_then(|from| {
            fragment
                .children(from)
                .filter(|&id| !fragment.separator(id))
                .last()
        });
        let mut previous = None;
        let mut copying = last.is_some();
        let mut after_paragraph = false;
        for child in from.into_iter().flat_map(|from| fragment.children(from)) {
            let separator = fragment.separator(child);
            // Two paragraphs are apart only with a separator between them, as in a loose list.
            let skip = separator
                && nested
                && (!copying || tight && after_paragraph && !fragment.before_paragraph(child));
            copying &= Some(child) != last;
            after_paragraph = matches!(
                fragment.nodes[child.index()].kind,
                EventKind::Start(Tag::Paragraph { .. })
            );
            if skip {
                continue;
            }
            // The fragment's references keep their names, which bind here as they were read.
            let copy = self.copy_subtree(&fragment, child, parent, previous, None);
            let (source, nodes) = (self.source.as_ref(), &self.nodes);
            self.trees
                .edit(tree, |names| names.index.insert_tree(source, nodes, copy));
            previous = Some(copy);
        }
        // An item's blocks are replaced, so it has no authored syntax, nor has one whose spread
        // reads through its last block (`disconnect_item`).
        if matches!(
            self.nodes[parent.index()].kind,
            EventKind::Start(Tag::Item { .. })
        ) {
            self.syntax.insert(parent, None);
        }
        self.disconnect_chain(parent);
        Ok(())
    }
    // Whether a node is a separator.
    fn separator(&self, id: NodeId) -> bool {
        matches!(self.nodes[id.index()].kind, EventKind::Separator { .. })
    }
    // Whether the next sibling of `id` other than separators is a paragraph.
    fn before_paragraph(&self, id: NodeId) -> bool {
        core::iter::successors(self.nodes[id.index()].next_sibling, |next| {
            self.nodes[next.index()].next_sibling
        })
        .find(|&next| !self.separator(next))
        .is_some_and(|next| {
            matches!(
                self.nodes[next.index()].kind,
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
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
    // Copy the subtree at `root` of `source` into `parent`, after `previous` and before `before`,
    // owning its values and syntax. Its references keep their names, which the caller has read
    // as this document binds them.
    fn copy_subtree<T: AsRef<str>>(
        &mut self,
        source: &Document<T>,
        root: NodeId,
        mut parent: NodeId,
        mut previous: Option<NodeId>,
        before: Option<NodeId>,
    ) -> NodeId {
        let copied_root = NodeId::new(self.nodes.len());
        let mut original_parent = source.nodes[root.index()].parent;
        for original in source.descendants(root) {
            let node = &source.nodes[original.index()];
            // Source and destination parent links describe the same copied path; ascending them together needs no mapping stack.
            while original_parent != node.parent {
                previous = Some(parent);
                parent = self.nodes[parent.index()]
                    .parent
                    .expect("a copied descendant has a copied parent");
                original_parent = source.nodes[original_parent
                    .expect("subtree traversal stays below its original parent")
                    .index()]
                .parent;
            }
            let kind =
                borrow_kind(&node.kind).map_text(|value| value.materialized(source.source()));
            let next = if original == root { before } else { None };
            let id = self.insert_child(parent, kind, previous, next);
            // An item's spread and a link's form describe only the copied node, so they survive,
            // an item's spread pinned, as the fragment is parsed, so its spread is read from the
            // source (`pin_syntax`). Frontmatter is on the root, which is never copied.
            match source.syntax(original) {
                Some(NodeSyntax::ListItem { spread }) => {
                    self.pin_syntax(id, NodeSyntax::ListItem { spread });
                }
                Some(NodeSyntax::Link { form }) => {
                    self.syntax.insert(id, Some(NodeSyntax::Link { form }));
                }
                _ => {}
            }
            if node.first_child.is_some() {
                original_parent = Some(original);
                parent = id;
                previous = None;
            } else {
                previous = Some(id);
            }
        }
        self.mark_added();
        copied_root
    }
}

// The definitions of a document outside the children of a parent, which a fragment parsed into
// it replaces, for the fragment's references and footnote calls: those of `index`, that of the
// tree that holds the parent, if it has any, but for `leaving`, the definitions of the replaced
// children, sorted, and but for footnote definitions when not `footnotes`, as the parent is in a
// link, which holds no footnote reference.
#[derive(Debug)]
struct Around<'d> {
    index: Option<&'d crate::bindings::Index>,
    leaving: &'d [NodeId],
    footnotes: bool,
}

impl crate::definitions::Outside for Around<'_> {
    fn binds(&mut self, footnote: bool, key: &str) -> bool {
        if footnote && !self.footnotes {
            return false;
        }
        let leaving = |id: NodeId| self.leaving.binary_search(&id).is_ok();
        self.index
            .is_some_and(|index| index.binds(footnote, key, leaving))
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
fn unwritable_block(nodes: &[Node], node: &Node) -> bool {
    match &node.kind {
        EventKind::Start(Tag::List { .. }) => {
            core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling)
                .all(|id| matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
        }
        EventKind::Start(Tag::Table { .. }) => table_rows(nodes, node).next().is_none(),
        _ => false,
    }
}

// The rows of a table, through its heads and bodies, in order.
fn table_rows<'a>(nodes: &'a [Node], table: &'a Node) -> impl Iterator<Item = NodeId> + 'a {
    blocks(nodes, table.first_child)
        .flat_map(move |group| blocks(nodes, nodes[group.index()].first_child))
}

// Whether a table has the shape the parser gives one, so that it is written as it is: a head of
// one row with a cell for each of its columns, of which it has at least one, then at most one
// body of one row or more, each with at least one cell, with the separators of one line ending
// that the parser puts after the head's row, between the head and the body, and between rows.
fn table_shaped(source: &str, nodes: &[Node], table: &Node) -> bool {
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
fn removed(node: &Node, phrasing: bool) -> bool {
    empty_text(&node.kind)
        || (phrasing
            && (matches!(node.kind, EventKind::Separator { .. })
                || empty_html(&node.kind)
                || empty_code(&node.kind)))
        || (attention(&node.kind) && node.first_child.is_none())
}

// Whether a node is a paragraph without children, which Markdown cannot write, unless it is the paragraph of a task item, its first block, as `first` tells, which is written as the checkbox alone, an empty task.
fn empty_paragraph(nodes: &[Node], node: &Node, first: bool) -> bool {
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

// Whether `list` is loose with one item that holds fewer than two blocks, not counting separators or the empty paragraphs normalizing removes, nor a definition whose label would read as a footnote definition's under `options` after another definition, which is written as that one's continuation line, so with it as one block (#281). No blank line can be written between its items or between the blocks of its item, so it reads back tight.
#[inline]
fn reads_back_tight(
    nodes: &[Node],
    list: &Node,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    matches!(list.kind, EventKind::Start(Tag::List { tight: false, .. }))
        && lone_item_reads_back_tight(nodes, list, source, options)
}

// Whether `list`, loose, has one item that holds fewer than two blocks, as `reads_back_tight`
// counts them.
fn lone_item_reads_back_tight(
    nodes: &[Node],
    list: &Node,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    let mut items = blocks(nodes, list.first_child);
    let (Some(item), None) = (items.next(), items.next()) else {
        return false;
    };
    holds_one_block(nodes, item, source, options, |_| true)
}

// Whether `item` holds fewer than two blocks that `held` holds, as `reads_back_tight` counts them.
fn holds_one_block(
    nodes: &[Node],
    item: NodeId,
    source: &str,
    options: &crate::ParseOptions,
    held: impl Fn(NodeId) -> bool,
) -> bool {
    let mut previous: Option<NodeId> = None;
    blocks(nodes, nodes[item.index()].first_child)
        .filter(|&id| held(id))
        .filter(|&id| {
            let continued = previous.is_some_and(|previous| {
                matches!(nodes[previous.index()].kind, EventKind::Definition { .. })
            }) && matches!(
                &nodes[id.index()].kind,
                EventKind::Definition { label, .. }
                    if crate::block_parser::caret_definition_label(
                        label.resolve(source).expect("document text is validated"),
                        options,
                    )
            );
            previous = Some(id);
            !continued
        })
        .nth(1)
        .is_none()
}

// The children from `first`, a first child, on, without separators or the empty paragraphs normalizing removes.
fn blocks(nodes: &[Node], first: Option<NodeId>) -> impl Iterator<Item = NodeId> + '_ {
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
fn empty_item(nodes: &[Node], node: &Node) -> bool {
    blocks(nodes, node.first_child).next().is_none()
}

// The blocks of each item before normalizing, but separators and what was in a copy the item was
// not in: an item whose blocks normalizing changes, as by joining or removing them, has no
// authored syntax after, as after an edit of its blocks (`Document::disconnect_item`), while one
// that only loses copies, or gains a definition that a copy held in its place, keeps the spread
// that normalizing pins before removing them, as copies render nothing, so a parsed document keeps
// its own. So too for the item whose spread reads through the last block of a list, item or
// footnote definition (`Document::disconnect_chain`): where normalizing changes that block, but
// for a copy, the item is disconnected, while an item above a copy that goes has its spread
// pinned, as every item above a copy does. Listing them and comparing them after takes time
// linear in the nodes.
struct ItemBlocks {
    // Each item, and where its blocks are in `blocks`.
    items: Vec<(NodeId, usize, usize)>,
    blocks: Vec<NodeId>,
    // Each list, item and footnote definition, and its last block, as `ItemBlocks::blocks` gives.
    lasts: Vec<(NodeId, Option<NodeId>)>,
    // The innermost copy each node was in, or was, before normalizing, or nothing when there was
    // no copy.
    copy_of: Vec<Option<NodeId>>,
}

impl ItemBlocks {
    fn of<S: AsRef<str>>(document: &Document<S>) -> Self {
        let mut copy_of = Vec::new();
        for index in 0..document.nodes.len() {
            if document.nodes[index].parent.is_some() {
                continue;
            }
            let copies = document.copies(NodeId::new(index));
            if copies.is_empty() {
                continue;
            }
            copy_of.resize(document.nodes.len(), None);
            for copy in copies {
                copy_of[copy.index()] = Some(copy);
            }
            // In document order, each node after its parent.
            for id in document.descendants(NodeId::new(index)) {
                if copy_of[id.index()] != Some(id) {
                    copy_of[id.index()] = document.nodes[id.index()]
                        .parent
                        .and_then(|parent| copy_of[parent.index()]);
                }
            }
        }
        let mut items = Vec::new();
        let mut blocks = Vec::new();
        let mut lasts = Vec::new();
        for (index, node) in document.nodes.iter().enumerate() {
            if !chain_kind(&node.kind) {
                continue;
            }
            let id = NodeId::new(index);
            lasts.push((id, Self::blocks(document, &copy_of, id).last()));
            if matches!(node.kind, EventKind::Start(Tag::Item { .. })) {
                let start = blocks.len();
                blocks.extend(Self::blocks(document, &copy_of, id));
                items.push((id, start, blocks.len()));
            }
        }
        Self {
            items,
            blocks,
            lasts,
            copy_of,
        }
    }

    // The children of `item`, but separators and what was in a copy that `item` was not in. A
    // node that normalizing adds was in none.
    fn blocks<'d, S: AsRef<str>>(
        document: &'d Document<S>,
        copy_of: &'d [Option<NodeId>],
        item: NodeId,
    ) -> impl Iterator<Item = NodeId> + 'd {
        let of = move |id: NodeId| copy_of.get(id.index()).copied().flatten();
        document
            .flow_children(item)
            .filter(move |&id| of(id) == of(item))
    }

    // Disconnect the syntax of each item whose blocks, or the last block of whose chain, are not
    // what they were.
    fn disconnect_changed<S: AsRef<str>>(&self, document: &mut Document<S>) {
        let item = |document: &Document<S>, id: NodeId| {
            matches!(
                document.nodes[id.index()].kind,
                EventKind::Start(Tag::Item { .. })
            )
        };
        for &(id, start, end) in &self.items {
            // An item that normalizing removed is no item any more, and has no syntax.
            let changed = item(document, id)
                && !Self::blocks(document, &self.copy_of, id)
                    .eq(self.blocks[start..end].iter().copied());
            if changed {
                document.syntax.insert(id, None);
            }
        }
        for &(id, last) in &self.lasts {
            if chain_kind(&document.nodes[id.index()].kind)
                && Self::blocks(document, &self.copy_of, id).last() != last
            {
                document.disconnect_chain(id);
            }
        }
    }
}

// How `normalize` decides whether a copy carries a block whose first line would start an HTML
// block, which is known only once that block has its final shape (#193).
#[derive(Clone, Copy)]
enum Carry<'a> {
    // Each that a paragraph follows might, before the trial decides.
    Might,
    // From the block's shape, which is final in a normalized tree.
    Exact,
    // Those that the trial found, or none in the trial.
    Decided(&'a BTreeSet<NodeId>),
}

// Whether `id` is a paragraph that renders without `<p>`, as its parent is an item of a tight
// list, which the renderer finds the same way.
// Whether `kind` may follow the block before it, if any, which `previous` finds, under `options`: a link
// reference definition whose label would read as a footnote definition's, as `[^n]` does with
// footnotes, has no spelling but as the continuation line of the link reference definition
// before it, so it may follow only one (#281). Any other node may follow anything.
// The block right before the child `id`, through the separators before it, which the writer
// writes nothing for between definitions, or `None` when nothing but separators is before it:
// a first child's `previous` link leads to its parent's last child, not to a sibling before it.
// This takes time linear in the separators passed.
fn block_before(nodes: &[Node], id: NodeId) -> Option<NodeId> {
    let parent = nodes[id.index()].parent?;
    let first = nodes[parent.index()].first_child;
    let mut at = id;
    loop {
        if first == Some(at) {
            return None;
        }
        at = nodes[at.index()]
            .previous
            .expect("a child after the first has a sibling before it");
        if !matches!(nodes[at.index()].kind, EventKind::Separator { .. }) {
            return Some(at);
        }
    }
}

// `id`, a child, if it is not a separator, or else the block before it, as `block_before` finds.
fn block_at_or_before(nodes: &[Node], id: NodeId) -> Option<NodeId> {
    if matches!(nodes[id.index()].kind, EventKind::Separator { .. }) {
        block_before(nodes, id)
    } else {
        Some(id)
    }
}

fn caret_placed<'k>(
    kind: &EventKind<'_>,
    previous: impl FnOnce() -> Option<&'k EventKind<'k>>,
    source: &str,
    options: &crate::ParseOptions,
) -> bool {
    match kind {
        EventKind::Definition { label, .. } if options.footnote => {
            // The block before is looked for only for such a label, so that other nodes, as
            // separators appended one after another, cost nothing more.
            !crate::block_parser::caret_definition_label(
                label.resolve(source).expect("document text is validated"),
                options,
            ) || matches!(previous(), Some(EventKind::Definition { .. }))
        }
        _ => true,
    }
}

// Whether the parser puts a separator after the block `previous`, before another: after every
// block but a definition, a footnote definition, an item and a tight paragraph, and after a
// list too where a definition follows, as cmark ends a list's HTML with a line ending (#260).
fn parted(nodes: &[Node], previous: NodeId) -> bool {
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
    nodes: &[Node],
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
fn frontmatter(nodes: &[Node], root: NodeId) -> bool {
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
fn populated(nodes: &[Node], last: NodeId) -> bool {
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

// The separators met so far in a child list of a container of blocks, in one pass over it,
// which is the attached root when `at_root`, to tell whether each place holds what `place`
// says the parser puts there. A container that holds phrasing, an inline document, has no
// blocks to part, and passes.
struct Places {
    // Whether the root has frontmatter, if the container is the attached root.
    root: Option<bool>,
    // The block before the current place, and how many separators the place holds so far, and
    // of which forms.
    previous: Option<NodeId>,
    count: usize,
    forms: u8,
    settled: bool,
    phrasing: bool,
}

impl Places {
    fn new(nodes: &[Node], parent: NodeId, at_root: bool) -> Self {
        Self {
            root: at_root.then(|| frontmatter(nodes, parent)),
            previous: None,
            count: 0,
            forms: 0,
            settled: true,
            phrasing: false,
        }
    }

    // Meet the child `id`.
    fn see(&mut self, nodes: &[Node], source: &str, id: NodeId) {
        match &nodes[id.index()].kind {
            EventKind::Separator { value, conditional } => {
                self.count += 1;
                self.forms |= separator_form(value, *conditional, source);
            }
            kind => {
                self.phrasing |= kind.class() == crate::stream::Class::Phrasing;
                self.settled &= self.fits(nodes, Some(id));
                self.previous = Some(id);
                self.count = 0;
                self.forms = 0;
            }
        }
    }

    // Whether the current place, before `next`, holds what the parser puts there.
    fn fits(&self, nodes: &[Node], next: Option<NodeId>) -> bool {
        let place = place(nodes, self.root, self.previous, next);
        place.count.contains(&self.count) && self.forms & !place.forms == 0
    }

    // Whether every place held what the parser puts there, once each child is met.
    fn settled(&self, nodes: &[Node]) -> bool {
        self.phrasing || (self.settled && self.fits(nodes, None))
    }
}

// Whether each place in the child list of `parent`, which is the attached root when `at_root`,
// holds what `place` says the parser puts there, or `parent` holds no blocks to part.
fn separators_settled(nodes: &[Node], source: &str, parent: NodeId, at_root: bool) -> bool {
    if !crate::bindings::holds_blocks(&nodes[parent.index()].kind) {
        return true;
    }
    let mut places = Places::new(nodes, parent, at_root);
    let mut child = nodes[parent.index()].first_child;
    while let Some(id) = child {
        places.see(nodes, source, id);
        child = nodes[id.index()].next_sibling;
    }
    places.settled(nodes)
}

pub(crate) fn tight_paragraph(nodes: &[Node], id: NodeId) -> bool {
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
fn tight_item(nodes: &[Node], node: &Node) -> bool {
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
fn starts_empty(nodes: &[Node], node: &Node) -> bool {
    matches!(node.kind, EventKind::Start(Tag::List { .. }))
        && core::iter::successors(node.first_child, |id| nodes[id.index()].next_sibling)
            .find(|id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
            .is_some_and(|id| empty_item(nodes, &nodes[id.index()]))
}

// Whether a node is an ordered list that starts at a number other than 1. In an item of a tight list, such a list cannot be written after a paragraph: only an ordered list that starts at 1 can interrupt a paragraph.
fn misnumbered(node: &Node) -> bool {
    matches!(node.kind, EventKind::Start(Tag::List { start: Some(start), .. }) if start != 1)
}

// Whether the item at `node` is of a tight list and holds a list for which `unwritable` holds directly after a paragraph, not counting separators.
fn list_after_paragraph(nodes: &[Node], node: &Node, unwritable: impl Fn(&Node) -> bool) -> bool {
    if !tight_item(nodes, node) {
        return false;
    }
    let mut paragraph = false;
    for id in blocks(nodes, node.first_child) {
        let child = &nodes[id.index()];
        if paragraph && unwritable(child) {
            return true;
        }
        paragraph = reads_as_paragraph(&child.kind);
    }
    false
}

// Whether the item at `node` is of a tight list and holds a list that starts with an empty item directly after a paragraph, not counting separators.
fn empty_item_after_paragraph(nodes: &[Node], node: &Node) -> bool {
    list_after_paragraph(nodes, node, |child| starts_empty(nodes, child))
}

// Whether the item at `node` is of a tight list and holds an ordered list that starts at a number other than 1 directly after a paragraph, not counting separators.
fn misnumbered_after_paragraph(nodes: &[Node], node: &Node) -> bool {
    list_after_paragraph(nodes, node, misnumbered)
}

// Whether the item at `node` is of a tight list and holds two blocks in a row, not counting separators, for which `pair` holds.
fn tight_item_pair(nodes: &[Node], node: &Node, pair: impl Fn(NodeId, NodeId) -> bool) -> bool {
    if !tight_item(nodes, node) {
        return false;
    }
    let mut left = None;
    for right in blocks(nodes, node.first_child) {
        if left.is_some_and(|left| pair(left, right)) {
            return true;
        }
        left = Some(right);
    }
    false
}

// Whether the item `item` is of a tight list and holds two blocks in a row, not counting separators, that can be written apart only with a blank line between them, which makes the list loose, as the serializer decides with `needs_blank_line`, other than two paragraphs, which normalizing joins instead. A heading counts as written setext only when it holds a soft or hard break: the serializer writes any other heading there ATX, whatever its options, and options that write one with a break ATX too, such as unwrapping, write the list loose once it is.
fn loosens<S: AsRef<str>>(document: &Document<S>, item: NodeId) -> bool {
    let nodes = &document.nodes;
    let paragraph = |id: NodeId| {
        matches!(
            nodes[id.index()].kind,
            EventKind::Start(Tag::Paragraph { .. })
        )
    };
    tight_item_pair(nodes, &nodes[item.index()], |left, right| {
        !(paragraph(left) && paragraph(right))
            && needs_blank_line(document, left, right, |heading| {
                heading_as_setext(document, heading, false, true)
            })
    })
}

// Whether the item at `node` is of a tight list and holds two paragraphs in a row, not counting separators.
fn adjacent_paragraphs(nodes: &[Node], node: &Node) -> bool {
    let paragraph = |node: &Node| matches!(node.kind, EventKind::Start(Tag::Paragraph { .. }));
    tight_item_pair(nodes, node, |left, right| {
        paragraph(&nodes[left.index()]) && paragraph(&nodes[right.index()])
    })
}

// Whether a node is a separator between blocks.
fn separator(nodes: &[Node], id: Option<NodeId>) -> bool {
    id.is_some_and(|id| matches!(nodes[id.index()].kind, EventKind::Separator { .. }))
}

// The last child of the paragraph `id`, or `None` where it is empty, which only an empty task's
// paragraph is once empty paragraphs are removed.
fn last_child(nodes: &[Node], id: NodeId) -> Option<NodeId> {
    core::iter::successors(nodes[id.index()].first_child, |id| {
        nodes[id.index()].next_sibling
    })
    .last()
}

// The first node of the subtree at `id` in post-order: its deepest first descendant.
fn first_leaf(nodes: &[Node], mut id: NodeId) -> NodeId {
    while let Some(child) = nodes[id.index()].first_child {
        id = child;
    }
    id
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

// Whether normalization joins `kind` into the child kept before it: text after text, inline code after inline code that has no language of its own, and attention after attention of the same kind.
fn joined(kept: Option<&EventKind<'_>>, kind: &EventKind<'_>) -> bool {
    kept.is_some_and(|kept| {
        matches!(
            (kept, kind),
            (EventKind::Text(_), EventKind::Text(_))
                | (
                    EventKind::Code { .. },
                    EventKind::Code { language: None, .. }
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
fn inline_root(nodes: &[Node], node: &Node) -> bool {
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
    syntax: &BTreeMap<NodeId, Option<NodeSyntax<'static>>>,
    source: &str,
    nodes: &[Node],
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
    let form = match syntax.get(&id) {
        Some(stored) => stored.clone(),
        None => crate::node_syntax::infer(source, node.span.clone(), &node.kind),
    };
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
    syntax: &BTreeMap<NodeId, Option<NodeSyntax<'static>>>,
    source: &str,
    nodes: &[Node],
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
    nodes: &[Node],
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

// Whether the first and last children of `node` have no whitespace that normalization moves out of attached attention, and no break that it removes from the edges of a paragraph, heading, table cell or inline document, which `inline` says `node` is. A soft break that starts the paragraph of a task item, after its checkbox, stays, as the parser reads it there; `task` is whether `node` is one.
fn edges_normalized(
    node: &Node,
    inline: bool,
    first: &EventKind<'_>,
    last: &EventKind<'_>,
    task: bool,
    source: &str,
) -> bool {
    if attention(&node.kind) && node.parent.is_some() {
        leading_edge(first, source) == Edge::None && trailing_edge(last, source) == Edge::None
    } else if inline || block_phrasing(&node.kind) {
        (task || !matches!(first, EventKind::SoftBreak(_)))
            && !matches!(last, EventKind::SoftBreak(_) | EventKind::HardBreak)
    } else {
        true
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

// Marks of the children kept when copies are removed: a copy went, or a node moved in, just
// before the child; the child is a separator that came just after a copy; and the child moved
// in from a copy.
const CHANGED: u8 = 1;
const AFTER_COPY: u8 = 2;
const MOVED: u8 = 4;

// Add a constructed node to the arena as a child of `parent`, with an empty span, for the caller to link.
fn push_node(nodes: &mut Vec<Node>, kind: EventKind<'static>, parent: NodeId) -> NodeId {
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
fn unclosed_html_end(nodes: &[Node], id: NodeId, source: &str) -> Option<String> {
    let EventKind::Html { value, block: true } = &nodes[id.index()].kind else {
        return None;
    };
    core::iter::successors(nodes[id.index()].next_sibling, |&id| {
        nodes[id.index()].next_sibling
    })
    .find(|&id| !matches!(nodes[id.index()].kind, EventKind::Separator { .. }))?;
    crate::block_parser::html_block_end(value.resolve(source).expect("document text is validated"))
}

// Add a final line ending to the value of a code block that cannot be written without one, as `unwritten_block_value` says.
fn write_block_value(kind: &mut EventKind<'static>, source: &str, last: bool) {
    let EventKind::CodeBlock { value, .. } = kind else {
        return;
    };
    let resolved = value.resolve(source).expect("document text is validated");
    if !unwritten_block_value(resolved, last) {
        return;
    }
    let mut written = String::with_capacity(resolved.len() + 1);
    written.push_str(resolved);
    written.push('\n');
    *value = Text::from(written);
}

// Whether `node` is a fence the parser leaves unclosed with a sibling after it, which the parser
// never gives: an unclosed fence runs to the end of its container, at the root to the end of the
// source, so neither a block nor a separator follows it. Only an edit gives one, as appending a
// block after `` ```\nx ``. The renderer ends an unclosed fence with a line ending of its own, in
// place of the separator the parser puts after a closed one, so with one after it the HTML has a
// line ending more than the writer's closed fence reads back with (#478).
fn unclosed_before_sibling(node: &Node) -> bool {
    matches!(node.kind, EventKind::CodeBlock { unclosed: true, .. }) && node.next_sibling.is_some()
}

// Close a fence that `unclosed_before_sibling` finds, as the writer writes it.
fn close_code(node: &mut Node) {
    let followed = node.next_sibling.is_some();
    if let EventKind::CodeBlock { unclosed, .. } = &mut node.kind {
        *unclosed &= !followed;
    }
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
// and title of the definition it is bound to in the tree under `root`, looked up with `lookup`
// once the first such reference makes it, in `trees`, those of the document.
fn normalize_label(
    nodes: &mut [Node],
    trees: &crate::bindings::Trees,
    root: NodeId,
    id: NodeId,
    lookup: &mut Option<crate::bindings::Lookup>,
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
                trees,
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

// Whether `normalize_label` would change nothing.
fn label_normalized(kind: &EventKind<'_>, source: &str, one_line: bool) -> bool {
    label_change(kind, source, one_line).is_none()
}

// Scratch storage for normalizing, reused across trees so that normalizing allocates it once.
#[derive(Default)]
struct Scratch {
    trailing: Trailing,
    blocks: Vec<NodeId>,
    copies: Copies,
    // The lists made tight or loose.
    lists: Vec<NodeId>,
}

// Scratch storage for removing copies: which nodes are copies and which containers hold one at
// some depth, by index, and the indices set, which alone are cleared once a tree is done, so
// that each tree costs what it touches, not the size of the arena.
#[derive(Default)]
struct Copies {
    copy: Vec<bool>,
    above: Vec<bool>,
    // The containers a table at the end of a list or footnote definition was looked for through.
    passed: Vec<bool>,
    touched: Vec<usize>,
    // The nodes of a copy still to be dismantled.
    dismantled: Vec<NodeId>,
}

impl Copies {
    fn reserve(&mut self, len: usize) {
        if self.copy.len() < len {
            self.copy.resize(len, false);
            self.above.resize(len, false);
            self.passed.resize(len, false);
        }
    }

    fn clear(&mut self) {
        for index in self.touched.drain(..) {
            self.copy[index] = false;
            self.above[index] = false;
            self.passed[index] = false;
        }
    }
}

// Scratch storage for moving whitespace out of the ends of nested attention, reused across child lists so normalizing allocates it once.
#[derive(Default)]
struct Trailing {
    // The children of each level searched that stay when the whitespace after them moves out, with the child before each.
    kept: Vec<(NodeId, Option<NodeId>)>,
    // Each level searched, with the child before it and where its kept children start.
    levels: Vec<(NodeId, Option<NodeId>, usize)>,
}

// Move the whitespace at the start of `attention`, after `previous` in its parent, out of it and out of the attention nested at its start, to just before it, updating `previous` to the child now before it. Attention left empty is removed, and the whitespace takes its place. A hard break stays. Returns whether anything changed.
fn move_leading(
    nodes: &mut Vec<Node>,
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
            let next = nodes[level.index()].next_sibling.take();
            match (level == attention_id).then_some(*previous).flatten() {
                Some(before) => nodes[before.index()].next_sibling = next,
                None => nodes[up.index()].first_child = next,
            }
            nodes[level.index()].parent = None;
            if level == attention_id {
                return true;
            }
            level = up;
            continue;
        };
        let edge = leading_edge(&nodes[first.index()].kind, source);
        let moved = match (&mut nodes[first.index()].kind, edge) {
            (_, Edge::All) => {
                nodes[level.index()].first_child = nodes[first.index()].next_sibling;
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
        nodes[moved.index()].next_sibling = Some(attention_id);
        match *previous {
            Some(before) => nodes[before.index()].next_sibling = Some(moved),
            None => nodes[parent.index()].first_child = Some(moved),
        }
        *previous = Some(moved);
        changed = true;
        if edge != Edge::All {
            return true;
        }
    }
}

// Move the whitespace at the end of `attention`, after `previous` in its parent, out of it and out of the attention nested at its end, to just after it, keeping its order. Attention left empty is removed, and the whitespace takes its place. Hard breaks move too. Returns whether anything changed.
fn move_trailing(
    nodes: &mut Vec<Node>,
    source: &str,
    previous: Option<NodeId>,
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
    let mut level = Some((attention_id, previous));
    loop {
        if let Some((id, before)) = level.take() {
            // Search the level once, keeping every child that does not move, so that if the last of them is emptied the one before it is at hand.
            levels.push((id, before, kept.len()));
            let mut previous = None;
            let mut child = nodes[id.index()].first_child;
            while let Some(current) = child {
                if trailing_edge(&nodes[current.index()].kind, source) != Edge::All {
                    kept.push((current, previous));
                }
                previous = Some(current);
                child = nodes[current.index()].next_sibling;
            }
        }
        let &(id, before, start) = levels.last().expect("a level is being searched");
        let last = if kept.len() > start { kept.pop() } else { None };
        // Move the whitespace after the last child that stays out of the level, to just after the attention and before whitespace moved out of levels it holds.
        let run = match last {
            Some((child, _)) => nodes[child.index()].next_sibling.take(),
            None => nodes[id.index()].first_child.take(),
        };
        if let Some(first) = run {
            let mut end = first;
            loop {
                nodes[end.index()].parent = Some(parent);
                match nodes[end.index()].next_sibling {
                    Some(next) => end = next,
                    None => break,
                }
            }
            nodes[end.index()].next_sibling = nodes[attention_id.index()].next_sibling;
            nodes[attention_id.index()].next_sibling = Some(first);
            changed = true;
        }
        let Some((child, child_before)) = last else {
            // Every child of the level moved out: unlink it from the level that holds it, which now ends with it, and continue there.
            levels.pop();
            let up = nodes[id.index()]
                .parent
                .expect("a level below the attention has a parent");
            let next = nodes[id.index()].next_sibling.take();
            match before {
                Some(before) => nodes[before.index()].next_sibling = next,
                None => nodes[up.index()].first_child = next,
            }
            nodes[id.index()].parent = None;
            if levels.is_empty() {
                return true;
            }
            continue;
        };
        let edge = trailing_edge(&nodes[child.index()].kind, source);
        if let (EventKind::Text(text), Edge::Part(at)) = (&mut nodes[child.index()].kind, edge) {
            let tail = split_text(text, at);
            let moved = push_node(nodes, EventKind::Text(tail), parent);
            nodes[moved.index()].next_sibling = nodes[attention_id.index()].next_sibling;
            nodes[attention_id.index()].next_sibling = Some(moved);
            return true;
        }
        if !attention(&nodes[child.index()].kind) {
            return changed;
        }
        level = Some((child, child_before));
    }
}

// Where to continue normalizing the children of `parent` after whitespace moved out after `attention_id`, which followed `previous`: the last child linked and the child after it, from what moved.
fn resume(
    nodes: &[Node],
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
fn only_breaks(nodes: &[Node], paragraph: NodeId) -> bool {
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
fn task_paragraph(nodes: &[Node], item: NodeId) -> Option<NodeId> {
    if !matches!(
        nodes[item.index()].kind,
        EventKind::Start(Tag::Item {
            checked: Some(_),
            ..
        })
    ) {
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

// Make `item` an ordinary item rather than a task item.
fn clear_task(nodes: &mut [Node], item: NodeId) {
    let EventKind::Start(Tag::Item { checked, .. }) = &mut nodes[item.index()].kind else {
        unreachable!("only task items are cleared");
    };
    *checked = None;
}

// Remove the soft breaks at either edge of the phrasing of `parent`, a paragraph, heading or table cell, and the hard breaks at its end, which the parser does not read there. `task` is whether `parent` is a task item's paragraph, whose checkbox is written before it: a soft break at its start stays, as the parser reads one there, unless the phrasing is only breaks, which all go, leaving an empty task.
fn trim_breaks(nodes: &mut [Node], parent: NodeId, task: bool) {
    let leading = !task || only_breaks(nodes, parent);
    while let Some(first) = nodes[parent.index()].first_child.filter(|_| leading) {
        if !matches!(nodes[first.index()].kind, EventKind::SoftBreak(_)) {
            break;
        }
        nodes[parent.index()].first_child = nodes[first.index()].next_sibling.take();
        nodes[first.index()].parent = None;
    }
    let mut last = None;
    let mut child = nodes[parent.index()].first_child;
    while let Some(id) = child {
        if !matches!(
            nodes[id.index()].kind,
            EventKind::SoftBreak(_) | EventKind::HardBreak
        ) {
            last = Some(id);
        }
        child = nodes[id.index()].next_sibling;
    }
    let mut child = match last {
        Some(last) => nodes[last.index()].next_sibling.take(),
        None => nodes[parent.index()].first_child.take(),
    };
    while let Some(id) = child {
        child = nodes[id.index()].next_sibling.take();
        nodes[id.index()].parent = None;
    }
}

impl<S: AsRef<str>> Document<S> {
    /// Normalize every child list in place, so that the tree is one the Markdown serializer can write correctly and stably, in time linear in the size of the arena.
    ///
    /// What this guarantees, idempotence, the round trip and which HTML changes, is stated in [the contract](crate::contract), sections 3 and 4; this says how each rule works.
    ///
    /// Empty text is removed, and so is emphasis, strong or strikethrough that has no children once its own children are normalized, such as emphasis of empty text or strong that holds only empty emphasis. Strikethrough inside other strikethrough, at any depth, is unwrapped: its children take its place, since strikethrough cannot be written inside strikethrough and renders the same once. Emphasis inside emphasis, and strong inside strong, at any depth, through strikethrough, links and images, are unwrapped the same way, as they render as the emphasis or strong around them, and the writer has no spelling for many such shapes, as `<em>a <em>b</em> c</em>` becomes `<em>a b c</em>`; emphasis inside strong, and strong inside emphasis, stay, as they render differently. A link inside another link's text, at any depth, is unwrapped the same way, first of all, so its text stays and is normalized with what is around it, and one without children is removed, as the parser reads no link in a link's text other than an autolink: only a link stored as an autolink, `<…>`, without a title, whose children are text that reads back as an autolink to its destination, and in a table cell holds no `|` after an odd number of backslashes, stays: there each `|` is written escaped, which the parser reads back as `|`, as cmark-gfm does (#477), and one after an odd number of backslashes has no spelling. The serializer's `resource_link` option, which writes every link as a resource, is not known here, so such a link stays even when that option would write it as a resource that does not read back. A table is given the shape the parser gives one, so that it is written as it is: its rows, in order through its heads and bodies, become a head of the first row and a body of the others, if any; a row of no cells gets one empty cell, which renders as it did, as the renderer gives such a row the cell it is written with; the first row, which then defines the columns, keeps them, and the table gets an alignment for each, its own where it has one and none for the others, and loses those after the last column, which align nothing; and its separators are replaced with those the parser gives a table. No row changes otherwise, as each holds the cells it was written with, whatever the head's width (#342). So a table's cells render as they did but where their parts change: a first row that a body held becomes a row of header cells, rows of any head after the first become body rows, so their cells change between `<th>` and `<td>`, the heads and bodies merge into one `<thead>` and one `<tbody>`, and empty ones go; and a table whose first part holds no first row, as when it is empty, or starts with a separator, declares no columns, so its rows render as written, and normalizing makes its first row define them, which pads and cuts the others. A table without a row cannot be written, so it is removed with one separator beside it; one whose rows hold no cells is kept, each row given the one cell that it renders and is written with. Adjacent text is joined into the first text, adjacent inline code is joined into the first code when the second has no language of its own, as adjacent code spans cannot be written apart. Adjacent emphasis, strong or strikethrough of the same kind is merged by moving the children of the second to the end of the first.
    ///
    /// Markdown cannot write whitespace at the edges of emphasis, strong or strikethrough, so it moves out: Unicode whitespace in text and soft breaks at either edge, and hard breaks at the end, move out through any attention nested at that edge to just before or after the outermost attention whose edge they are. Attention left empty is removed, and what moved out takes its place. A hard break at the start of attention stays, and links and images keep whitespace at their edges. The parser reads no break at the edges of a paragraph, heading or table cell, so soft breaks at either edge of its phrasing are removed, and so are hard breaks at the end of a paragraph or heading, including those that moved out of attention; a hard break at the start stays. An inline document, whose root holds phrasing, is written as a paragraph's content, so its phrasing is normalized as a paragraph's: the breaks at its edges are removed so, and inline code and HTML without a value in it (#347).
    ///
    /// Children that meet where a node was removed, moved, unwrapped or merged are normalized in turn, so text, code or attention on either side is joined or merged too. A separator sits between blocks, where it is skipped when looking for an adjacent child. Once the rules here have run, each place in a container of blocks, before, between and after its blocks, gets the separators the parser puts there, whatever an edit left: none before the first block, but for at most one that only ends the output in a document that holds only frontmatter; between two blocks, a line ending, unless the first is a link reference definition, a footnote definition, an item or a paragraph in an item of a tight list, and then none, as the parser parts a list from a link reference definition after it too (#260); and none after the last block, but for at most one, where whether the parser puts one depends on the source: a line ending after a table that ends any other container, such as a block quote, an item or a footnote definition, which a blank line after it in the container gives, and at the end of the attached document, a line ending or one that only ends the output after a block whose last leaf, through block quotes, lists and items, is a paragraph, heading, table, rule, code block or HTML block, and one that only ends the output after any other, such as a link reference definition. The first separators already in a place stay, each taking the value and kind the parser gives there if it has another, as the renderer renders both, the others are removed, and a missing one between two blocks is added as a new line ending, so a root emptied of its children holds none and takes phrasing, so two separators that detaching a block between them leaves become one (#283), one appended at the end of an item or left at the start of the document goes (#216, #231), and blocks appended one after the other get the line ending the parser puts between them (#149), each changing the line endings that the HTML has between blocks as the written output reads back. A parsed document has these already. A paragraph with no children left, such as one of breaks alone, cannot be written, so it is removed with one separator beside it, the one after it if there is one, as the blocks around it render the same without it. Inline HTML without a value writes nothing, and inline code without one could be written only as a run of backticks, which is not code, so each is removed, before anything above, and what was on either side meets: text joins, attention merges, and attention or a paragraph it leaves empty is removed, so a link reference after it starts its paragraph and is escaped as such, `[r]\: /u` rather than `[r]: /u`, which reads back as a definition. An HTML block is never empty or blank, as its value is one block construct ([`EventKind::Html`]). A list without items, not counting separators, is written as nothing, or as a lone `-` where it is the only block of an item, so it is removed with one separator beside it, like an empty paragraph, and also before anything above, so the rules below see the items they leave empty: an item of `p` and a list whose only item holds a list without items is written `- p`, where `- p\n  -` read back as a heading. The parser produces none of these. A loose list whose only item is left with fewer than two blocks, not counting separators, nor a definition whose label would read as a footnote definition's after another definition, which is written as that one's continuation line (#281), cannot be written loose, as no blank line can be written between its items or its item's blocks, so it is made tight, which changes only how that item's paragraph renders; a lone item with two blocks or more is written with a blank line between them instead, and a list with other items is written with blank lines between them. An empty item cannot interrupt a paragraph, and a `-` alone under one is a setext underline, so in an item of a tight list, where no blank line can come between them, a list directly after a paragraph or a link reference definition, which is read from the front of a paragraph, not counting separators, cannot start with an empty item, one with no blocks once its empty paragraphs are removed: such a list's leading empty items are removed, as each next one becomes the first, so items of `p` and a list of an empty item and `a` are written `- p\n  - a`, where `- p\n  -` read back as a heading. Later empty items stay. A list left with no item is removed with one separator beside it, the one after it if there is one, and a list after it then follows the paragraph in turn. Only an ordered list that starts at 1 can interrupt a paragraph, so in an item of a tight list, an ordered list directly after a paragraph or link reference definition, not counting separators, that starts at another number, including one whose leading empty items were removed, is made to start at 1: `- p\n  3. a` reads back as text, so it is written `- p\n  1. a`. Its items and text stay; only its numbering changes. In an item of a tight list, two paragraphs in a row, not counting separators, cannot be written either, as the blank line between them would make the list loose, so once the rules above have run, each run of them is joined into its first paragraph, with a soft break between each, and the separators between them are removed: a tight list has no `<p>`, so this renders almost the same, and items of `a` and `b` are written `- a\n  b`. An empty task's paragraph, the item's first block, takes the children of the paragraph after it with no soft break, as nothing comes before them, so they follow the checkbox on its line and render as they did: a task of an empty paragraph and `a` is written `- [ ] a` (#448). Some blocks in a row in an item of a tight list can be written apart only with a blank line between them, which makes the list loose, and the serializer decides which with the same rule: two block quotes or two tables, which would otherwise read back as one; a link reference definition, a heading that only a setext heading can write, as it holds a soft or hard break, or an HTML block of kind 7, after a paragraph, which none of them can interrupt, and an HTML block of kind 7 after a link reference definition, for the same reason, and a paragraph, link reference definition or such a heading after a table, whose rows it would be read as, unless the parser ends the table after its last row, as it does once its rows lack more than 16,384 cells of its columns, which is how the parser gives one there, and a definition hoisted out of a copy can be one anywhere; any block after an HTML block of kind 6 or 7, which ends only at a blank line, as it would take the block as more of its lines, so `- <div>\n  a` reads back as one HTML block; and a paragraph, table, link reference definition, such a heading or an HTML block of kind 7 after a list or footnote definition that ends in a paragraph or link reference definition, through the last blocks of any containers in it, which would otherwise continue it lazily, as the parser reads an HTML block of kind 7 there as more of the paragraph (#420). Such a list is made loose, with the paragraphs of all its items, and its paragraphs in a row are then left apart. Any other heading there is written as an ATX heading, which interrupts a paragraph and ends the containers around it, with a line ending in its text written as `&#xA;`, so it leaves the list tight, as a parsed heading there always does; the serializer's options are not known here, so a heading with a soft break makes the list loose even when unwrapping would write it as a space. A block after a list that does not end in a paragraph or definition, such as one whose last item is empty or a heading, is written on the next line, a table after a paragraph or link reference definition is written on the next line, its head row escaped where it would read as a delimiter row, and a block after a block quote that ends in a paragraph or link reference definition, through the last blocks of any containers in it, is written after a line of `>`, which is a blank line in a list or footnote definition that ends the quote but makes no list outside the quote loose, as in cmark (#421), so these stay in a tight list. A task item's checkbox is written before its first block other than separators, which the parser reads only as a paragraph, as the GFM spec does, with the spaces and tabs after it, which are the marker's syntax, not text of the paragraph: the parser keeps none of them, and the serializer writes one space, so a built text that starts with a space or tab after it is written encoded. A checkbox with nothing after it is an empty task, which the parser reads where the marker ends its paragraph, so when that paragraph is only breaks, the breaks are removed as above and the paragraph is kept, the only empty paragraph that is: an item of a checkbox alone, or of a checkbox and a hard break, is written `- [ ]`. Attention holding only whitespace and breaks has none left by then, as they move out of it. Anything else after the checkbox keeps it, whitespace text too, which the serializer encodes, so a checkbox and text ` ` is written `- [ ] &#x20;`, and only trailing breaks are removed. Once the rules above have run, a task item whose first block other than separators is not a paragraph, such as one that starts with a definition, stops being a task item. No value is rewritten but as follows, as each already has the form the parser stores, so no character of one changes ([`EventKind`]). The parser stores the last line of a closed fence with its line ending, so a code block value that is not empty and has no final line ending gets LF added: `a` becomes `a\n`. A fence the parser left unclosed runs to the end of its container, so where an edit puts a block or separator after one, as after `` ```\na ``, it is closed, as the writer writes it: the renderer ends an unclosed fence with a line ending in place of the separator a closed one has (#478). An empty value stays, as `` ```\n``` `` reads back as one. An HTML block of kinds 1–5 whose last line does not hold its end condition takes every line after it in its container, blank or not, until one does, so one that a block follows in its container, not counting separators, which only an edit gives, gets a line of its end condition added, before the rules for tight items run, a copy counting as such a block whether it stays or not (#467), so that it ends where it did: `<pre>` becomes `<pre>\n</pre>`, with the name of the tag that opens it, and a comment, processing instruction, declaration or CDATA section gets `-->`, `?>`, `>` or `]]>` (#191). So does an HTML block of kind 6 or 7 that ends in a block of kinds 1–5 that continues it under [`ParseOptions::html_block_blank_lines`](crate::ParseOptions::html_block_blank_lines) and that its last line does not close, with the end condition of that block. The last node of the document, attached, keeps a value without a final line ending, as the parser stores one for an unclosed fence or indented code that ends the source without a line ending, such as `` ```\na ``, so normalizing a parsed document leaves it as it is. A label of a link, image, definition or footnote call is written as it is, so it is given the shape that reads back wherever it is written with the default parse options: a line of it after the first that would start a block there, such as `# b`, `> b`, a fence, a list item or an HTML block, which an edit can put in the label, or whose leading tabs would start one at some columns and not at others, or that could be a table's delimiter row under whatever line is written before it, has its leading whitespace written as four spaces, which starts none. An ATX heading or table cell cannot hold a line ending, so in a label there each run of whitespace that holds one becomes one space. A link or image whose label is longer than a full reference's can be, 1,000 bytes as the parser counts them, cannot be written as a reference, so it becomes a resource, with the destination and title of the definition it is bound to, which renders the same: only a shortcut or collapsed reference's can be, as a label is no longer on one line. Other lines are left as they are, so a parsed label changes only where one of these holds, such as a line `|-|` under a head of another number of cells, which a head of the right number, written before the label, would make a table. Nothing else changes: text keeps its value, as whitespace that moves out of attention is split off whole and keeps its characters, and the serializer encodes whitespace at the edges of a block, which the parser would otherwise trim. Detached subtrees are normalized too, though the root of a detached subtree is never removed or unwrapped, and a detached root that is attention keeps whitespace at its own edges.
    ///
    /// A reference is a name, and leads where the first definition of its label in document order does, so being normalized is a property of the whole document, not of each node: removing or relabelling a definition anywhere can leave references elsewhere unbound. A reference that no link reference definition in its tree binds, the document for an attached node and its own detached subtree for a detached one, reads back as text, so before anything above it becomes that text: the reference keeps its ID, as text of its opening bracket, `[`, or `![` for an image, followed by its children and then new text of `]`, `][]` or `][` with its label and `]` after, for a shortcut, collapsed or full reference, with the label's character escapes and references decoded and each run of whitespace in it that holds a line ending written as one space, as the text around it is then normalized with it. A footnote call that no footnote definition in its tree binds becomes text of `[^`, its label, or its identifier without one, decoded the same way, and `]`, with its ID. The root of a detached subtree stays, like any other node there. So `[b][x]` without a definition of `x` becomes text `[b][x]`, which the serializer writes `\[b]\[x]`. A tree may hold copies of a binding, later definitions or footnote definitions of a label or identifier, which a parsed, built or loaded document may have and no edit adds; they bind nothing and render nothing, so each is removed, before anything above, and each tree then defines each label once, but for a carrier: a copy of a link reference definition whose next block, not counting separators, is a link reference definition whose label starts with `^` and would read as a footnote definition's under the document's options, unless that one is a copy that goes too, stays, as that definition can be written only as a continuation line of the definition before it; and, under [`ParseOptions::html_block_blank_lines`](crate::ParseOptions::html_block_blank_lines), so does the first copy of a run of copies, not counting separators, between an HTML block of kind 6 or 7 and another in its container, as without it the first would continue over the blank line to the second, which then has no spelling; and so does a copy of a link reference definition whose next block, not counting separators, is a paragraph whose first line would start an HTML block once normalized, as one can be written only as the continuation line of a definition, indented: one whose first child is inline HTML of kinds 1–6, such as `<div>` or a comment, or a complete tag that nothing follows, so `> [x]: /1\n\n> [x]: /2\n> <b>\n` keeps its second `[x]`, and `<b> x`, `<b>` before a soft break, written `<b>&#xA;` whatever the writer's options, before a hard break, written `<b>\\`, or a heading would not, as unwrapping writes one that has to be written setext as ATX, which needs none, and the rule depends on no option of the writer's (#193). As that is known only once the block has its final shape, where some copy might carry one, a copy of the document is normalized first without those copies, and the document then keeping each whose block still starts an HTML block there, so that none is kept for a block that the rules below join to the paragraph before it, and the copies that go feed none of those rules. So does a copy without which a loose list would have no spelling: the writer shows a list loose by a blank line between two items, but not after one that ends, through its last blocks outside block quotes, in an HTML block of kinds 1–5 that no line closes, which takes that line in, or else by a blank line between two blocks of an item that does not follow one that takes it; where the copies that go would leave neither, the first item that can hold two blocks and such a join with the fewest of its own copies keeps them, unless the list has one item that would hold fewer than two blocks, which is made tight, so `- <pre>\n- [^a]: y\n\n  [^a]: z\n` keeps its second `[^a]`, with the blank line between them, and so does `- - <pre>\n\n  [^1]: f\n\n  [^1]: f\n` (#273). Each place a copy leaves, or a definition hoisted out of one fills, is given the separators the parser puts there between the blocks then beside it, or at the end of the document, so that the output reads back as the tree, unless those already there could not be the parser's, as an edit leaves them, which are settled with every other place, as above; and an item above it keeps the spread it had, which is otherwise read from the source between its blocks, where the copy's lines would count as blank. A footnote definition binds its identifier when it is the first to end, so of one nested in another of its identifier, the nested one binds and the other is the copy. A definition or footnote definition in a footnote definition that is a copy, which is not a copy itself, binds its own label, so it takes the place of the copy, where it stays in document order, with what it holds, the copies in which go in turn. Everything else a copy holds goes with it, as removed nodes do. This is one pass from the root in document order, and one more over a copy of the document where a copy might carry a block starting an HTML block (#193), so the result depends on the tree alone, and it takes time linear in the copies, the containers above them and their children, and what the copies hold, however deeply copies nest in copies. The root of a detached subtree is never a copy, as it comes first in its tree, so a footnote definition detached from a copy of itself stays and loses the copy it holds. The HTML stays the same but for the four exceptions of [section 3.4 of the contract](crate::contract), such as a loose list made tight; the renderer counts no footnote call in a copy, so removing one that holds calls changes no footnote number (#225).
    ///
    /// Call this before serializing a tree to Markdown, a parsed one too: a normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, though it never panics. [`Document::parse`] does not normalize, because joining text across a backslash escape or character reference would copy it out of the source: parsed text is split there, adjacent attention of the same kind, such as `*a*_b_`, stays separate, and strikethrough inside strikethrough, such as `~a~~b~~c~`, stays nested. Serializing a parsed document without normalizing it usually gives the same output, but is best effort too; [`crate::normalize_markdown`] normalizes before serializing.
    ///
    /// In debug builds, a dependent crate's too, `normalize` checks that what it leaves is a valid tree, one that edits could build ([the contract](crate::contract), section 1.2): each value, the content model of each parent, what the containers above each node allow and the document's record of them, which later edits check against, and panics if it is not, which would be a bug in one of its rules. Release builds do not check.
    ///
    /// The IDs of removed text, HTML, code, breaks, attention, links, paragraphs, items, lists, tables, table heads and bodies, separators, and copies, with everything a copy holds other than the definitions and footnote definitions taken out of it, joined text, code and paragraphs, merged attention and unwrapped strikethrough, emphasis, strong and links no longer refer to nodes in the tree. Their arena slots remain, detached, but their contents are unspecified. Whitespace split off the edge of a text node is a new node with an empty span, and the text node keeps its ID and span with the rest of its value. The soft break between joined paragraphs is a new node with an empty span too, and the first paragraph keeps its ID, and so are the cells, heads, bodies and separators added to a table, and the space added before a task item's text. A table's rows and cells keep their IDs. An unbound reference keeps its ID and span as the text of its opening bracket, and an unbound footnote call as its text, unless joined into text before them, and the text after a reference's children is a new node with an empty span. Whitespace and breaks that move whole keep their IDs, a code block given a final line ending keeps its ID and span, and so does an HTML block given its end condition. Other IDs stay valid.
    pub fn normalize(&mut self) {
        let blocks = ItemBlocks::of(self);
        self.normalize_carried();
        self.chained.clear();
        blocks.disconnect_changed(self);
        // Normalizing pins the spread of the items above copies, which the marks would pass by,
        // and moves blocks without a climb, so none is kept (`disconnect_chain`), which also
        // leaves a normalized document the same however it was marked.
        self.chained.clear();
        // Every rule must leave a tree that an edit could build (1.2).
        #[cfg(debug_assertions)]
        if let Err(error) = self.validate_storage() {
            unreachable!("normalize left an invalid tree: {:?}", error);
        }
    }

    // Normalize every tree, deciding first which copies carry a block.
    fn normalize_carried(&mut self) {
        // Whether a copy carries a block whose first line would start an HTML block is known only
        // once that block has its final shape, so where some copy might, a copy of the document
        // is normalized without those copies, and the document then keeping each whose block
        // still starts one there, so that none is kept for a block that the rules join to the
        // one before it, and a copy that goes feeds none of the rules that follow (#193).
        // The copies of every tree, found in one walk of the arena's roots.
        let copies: Vec<NodeId> = (0..self.nodes.len())
            .filter(|&index| self.nodes[index].parent.is_none())
            .flat_map(|index| self.copies(NodeId::new(index)))
            .collect();
        let candidates = self.carry_candidates(&copies);
        let carried: Option<BTreeSet<NodeId>> = (!candidates.is_empty()).then(|| {
            let mut trial = self.trial();
            let none = BTreeSet::new();
            trial.normalize_pass(Carry::Decided(&none), None);
            candidates
                .into_iter()
                .filter(|&(copy, next, parent)| {
                    trial.nodes[next.index()].parent == parent
                        && trial.carries_html(copy, next, Carry::Exact)
                })
                .map(|(copy, _, _)| copy)
                .collect()
        });
        let carry = carried.as_ref().map_or(Carry::Exact, Carry::Decided);
        // Which copies a loose list needs to be written loose is known only once the blocks
        // around them have their final shape too, as the rules after copies are removed take
        // blocks out, such as an empty list, which would otherwise show a join that the list then
        // lacks. So where a copy is in an item of a loose list, a copy of the document is
        // normalized keeping those copies, and the document then keeping those that its result
        // needs (`loose_carriers`), which it needs again once normalized, so one call reaches the
        // fixed point (#467).
        let loose: BTreeSet<NodeId> = copies
            .into_iter()
            .filter(|&copy| self.in_loose_item(copy))
            .collect();
        if loose.is_empty() {
            self.normalize_pass(carry, None);
            return;
        }
        let mut trial = self.trial();
        trial.normalize_pass(carry, Some(&loose));
        let mut kept = BTreeSet::new();
        for index in 0..trial.nodes.len() {
            if trial.nodes[index].parent.is_none() {
                let copies = trial.copies(NodeId::new(index));
                kept.extend(
                    trial
                        .carriers(&copies, carry, None)
                        .into_iter()
                        .filter(|id| loose.contains(id)),
                );
            }
        }
        self.normalize_pass(carry, Some(&kept));
    }

    // A copy of the document to normalize as a trial, borrowing its source.
    fn trial(&self) -> Document<&str> {
        Document {
            source: self.source.as_ref(),
            nodes: self.nodes.clone(),
            syntax: self.syntax.clone(),
            trees: self.trees.clone(),
            settled: self.settled,
            reaches: self.reaches.clone(),
            chained: self.chained.clone(),
            pinned: self.pinned.clone(),
            options: self.options.clone(),
        }
    }

    // Whether `id` is a block of an item of a loose list.
    fn in_loose_item(&self, id: NodeId) -> bool {
        self.nodes[id.index()]
            .parent
            .filter(|&item| {
                matches!(
                    self.nodes[item.index()].kind,
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .and_then(|item| self.nodes[item.index()].parent)
            .is_some_and(|list| {
                matches!(
                    self.nodes[list.index()].kind,
                    EventKind::Start(Tag::List { tight: false, .. })
                )
            })
    }

    // The copies of a definition that a paragraph follows, which might carry it, each with that
    // paragraph and their parent.
    fn carry_candidates(&self, copies: &[NodeId]) -> Vec<(NodeId, NodeId, Option<NodeId>)> {
        copies
            .iter()
            .copied()
            .filter(|&copy| matches!(self.nodes[copy.index()].kind, EventKind::Definition { .. }))
            .filter_map(|copy| {
                let next = self.next_block(copy)?;
                self.carries_html(copy, next, Carry::Might).then_some((
                    copy,
                    next,
                    self.nodes[copy.index()].parent,
                ))
            })
            .collect()
    }

    // The block after `id`, not counting separators.
    fn next_block(&self, id: NodeId) -> Option<NodeId> {
        core::iter::successors(self.nodes[id.index()].next_sibling, |&next| {
            self.nodes[next.index()].next_sibling
        })
        .find(|&next| !matches!(self.nodes[next.index()].kind, EventKind::Separator { .. }))
    }

    // Normalize every tree, keeping as carriers the copies that `carry` says carry a block whose
    // first line would start an HTML block, and, of those in items of loose lists, those in
    // `loose`, or those that `loose_carriers` finds where that is `None`.
    fn normalize_pass(&mut self, carry: Carry<'_>, loose: Option<&BTreeSet<NodeId>>) {
        let mut scratch = Scratch::default();
        // The trees are normalized in the order of their roots in the arena, and what normalizing
        // one removes is left without a parent, a tree of its own, which the walk reaches later
        // where its slot comes after that root, and is normalized at once where it comes before,
        // so that every tree is normalized when this returns (#452). The nodes of each tree whose
        // slots come before the walk's are listed before it is normalized, so this takes time
        // linear in those trees; the document's root comes first, so its tree lists none.
        let mut before = Vec::new();
        let mut pending = Vec::new();
        for index in 0..self.nodes.len() {
            if self.nodes[index].parent.is_some() {
                continue;
            }
            let mut root = NodeId::new(index);
            loop {
                before.clear();
                if index > 0 {
                    before.extend(
                        self.descendants(root)
                            .skip(1)
                            .filter(|id| id.index() < index),
                    );
                }
                self.normalize_tree(root, !self.settled, carry, loose, &mut scratch);
                pending.extend(
                    before
                        .iter()
                        .copied()
                        .filter(|&id| self.nodes[id.index()].parent.is_none()),
                );
                match pending.pop() {
                    Some(next) => root = next,
                    None => break,
                }
            }
        }
        self.write_values();
        relink(&mut self.nodes);
        let (source, nodes) = (self.source.as_ref(), &self.nodes);
        let mut reaches = vec![0; nodes.len()];
        self.trees
            .retree(source, nodes, |id| reach_of_node(nodes, &mut reaches, id));
        self.reaches = reaches;
        // What normalizing leaves of a tree binds its references, and what it removes holds none.
        self.settled = true;
    }

    // Normalize the tree under `root`, making each reference in it that its tree does not bind
    // text when `unbind` holds.
    fn normalize_tree(
        &mut self,
        root: NodeId,
        unbind: bool,
        carry: Carry<'_>,
        loose: Option<&BTreeSet<NodeId>>,
        scratch: &mut Scratch,
    ) {
        // An HTML block that a copy follows is closed whether or not the copy stays, so that
        // which copies stay does not decide it (#467).
        self.close_html_before_copies(root);
        let end = self.drop_copies(root, carry, loose, &mut scratch.copies);
        // What a tree binds is what it keeps of its definitions, the first of each key, so its
        // references are looked up once its copies are gone, and only in what it keeps.
        if unbind {
            self.unbind(root);
        }
        self.unwrap_links(root);
        self.remove_subtree(root, &mut scratch.blocks);
        self.normalize_subtree(root, &mut scratch.trailing);
        self.remove_empty_paragraphs(root, &mut scratch.blocks, &mut scratch.lists);
        self.close_html_blocks(root);
        self.join_tight_items(root, &mut scratch.lists);
        self.settle_list_tables(root, &mut scratch.lists);
        self.settle_tasks(root);
        // The last leaf is only known once the rules above have run.
        if let Some(parsed) = end {
            self.settle_final_separator(parsed);
        }
        self.settle_places(root, &mut scratch.blocks);
    }

    // Give each place between and around the blocks of each container under `root` what the
    // parser puts there (`place`): the first of the separators already there are kept, the
    // others removed, and a new one added where one is missing between two blocks that the
    // parser parts, and each kept separator of another form than the parser gives there takes
    // the form it gives. Only a shape that an edit gives, which the parser never does, changes.
    // `kept` is scratch storage.
    fn settle_places(&mut self, root: NodeId, kept: &mut Vec<NodeId>) {
        let attached = root == self.root();
        let mut current = Some(root);
        while let Some(id) = current {
            let at_root = attached && id == root;
            if !separators_settled(&self.nodes, self.source.as_ref(), id, at_root) {
                self.settle_place_children(id, at_root, kept);
            }
            current = crate::bindings::next_block(&self.nodes, root, id);
        }
    }

    // Settle the separators in the child list of `parent`, as `settle_places` does.
    fn settle_place_children(&mut self, parent: NodeId, at_root: bool, kept: &mut Vec<NodeId>) {
        kept.clear();
        let root = at_root.then(|| frontmatter(&self.nodes, parent));
        // The block before the current place, and where its separators start in `kept`.
        let mut previous = None;
        let mut from = 0;
        let mut child = self.nodes[parent.index()].first_child;
        loop {
            let next = child;
            if let Some(id) = next {
                child = self.nodes[id.index()].next_sibling;
                if separator(&self.nodes, Some(id)) {
                    kept.push(id);
                    continue;
                }
            }
            let place = place(&self.nodes, root, previous, next);
            let keep = (kept.len() - from).clamp(*place.count.start(), *place.count.end());
            for gone in kept.drain(from + keep.min(kept.len() - from)..) {
                self.nodes[gone.index()].parent = None;
                self.nodes[gone.index()].next_sibling = None;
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

    // Give code block values the final line ending they need where they are, and labels the shape that reads back wherever they are written, and close a fence that has a sibling after it (`close_code`), in every subtree, attached or detached, once its child lists are normalized.
    fn write_values(&mut self) {
        let source = self.source.as_ref();
        let (nodes, trees) = (&mut self.nodes, &self.trees);
        for index in 0..nodes.len() {
            if nodes[index].parent.is_some() {
                continue;
            }
            let root = NodeId::new(index);
            // Only a reference whose label is dropped looks up its binding, so the tree's
            // lookup is made at the first one.
            let mut lookup = None;
            let mut enclosing = Enclosing::default();
            let mut current = Some(root);
            while let Some(id) = current {
                normalize_label(
                    nodes,
                    trees,
                    root,
                    id,
                    &mut lookup,
                    source,
                    enclosing.one_line(),
                );
                current = next_enclosed(nodes, root, id, &mut enclosing);
                let last = current.is_none() && index == 0;
                write_block_value(&mut nodes[id.index()].kind, source, last);
                close_code(&mut nodes[id.index()]);
            }
        }
    }

    /// Whether [`Document::normalize`] would change nothing: no reference or footnote call, other than the root of a detached subtree, is unbound in its tree, which depends on the definitions anywhere in that tree; no tree holds two definitions, or two footnote definitions, of one label or identifier, but for a carrier, as [`Document::normalize`] keeps; no child list, attached or detached, has empty text, attention without children, adjacent text, adjacent inline code where the second has no language, adjacent attention of the same kind, HTML or code without a value in phrasing, or, outside phrasing, a list without items, not counting separators, or a table without a row; no strikethrough, emphasis or strong is inside other attention of its kind; no link is inside another link's text unless it is written as an autolink; no table with a cell has another shape than the one the parser gives a table; no attached emphasis, strong or strikethrough starts or ends with whitespace or a soft break, or ends with a hard break; no paragraph, heading, table cell or inline document starts or ends with a soft break, or ends with a hard break; no task item's checkbox is written before anything but a paragraph; no label of a link, image, definition or footnote call has a line whose leading tabs start a block at some columns only, or a line ending in an ATX heading or table cell, and no shortcut or collapsed reference has a label longer than a full reference's can be; no code block has a value that is not empty and has no final line ending, unless it is the last node of the document, and no fence the parser left unclosed has a block or separator after it; no HTML block of kinds 1–5, or of kind 6 or 7 ending in one that continues it, whose last line does not hold its end condition has a block after it in its container; no attached paragraph is empty; no loose list has only one item with fewer than two blocks, counting a definition written as the continuation line of the one before it as part of that one; no item of a tight list holds a list that starts with an empty item, or an ordered list that starts at a number other than 1, directly after a paragraph or link reference definition; no item of a tight list holds two blocks in a row, not counting separators, that can be written apart only with a blank line between them, as [`Document::normalize`] lists, or two paragraphs in a row; and no container of blocks holds a separator before its first block, but for one that only ends the output in a document that holds only frontmatter, more than one between two blocks, one between two blocks that the parser does not part or none between two it parts, or one after its last block but a table or the last block of the attached document, after which it holds at most one, nor a separator of another value or kind than the parser gives in its place, as [`Document::normalize`] lists. This takes time linear in the size of the arena; see [the contract](crate::contract), section 3.2.
    pub fn is_normalized(&self) -> bool {
        let cx = self.context();
        let source = self.source.as_ref();
        let nodes = &self.nodes;
        (0..nodes.len())
            .filter(|&index| nodes[index].parent.is_none())
            .all(|index| {
                let root = NodeId::new(index);
                // Each label is defined once.
                let copies = self.copies(root);
                if copies.len() > self.carriers(&copies, Carry::Exact, None).len() {
                    return false;
                }
                // Made at the first reference or footnote call, as a tree may have none.
                let mut lookup = None;
                let mut scratch = crate::bindings::Scratch::default();
                let mut enclosing = Enclosing::default();
                let mut current = Some(root);
                // The paragraph of the task item last met, as in `normalize_subtree`.
                let mut task = None;
                while let Some(id) = current {
                    let node = &nodes[id.index()];
                    if let EventKind::Start(Tag::Item {
                        checked: Some(_), ..
                    }) = node.kind
                    {
                        match task_paragraph(nodes, id) {
                            Some(paragraph) => task = Some(paragraph),
                            None => return false,
                        }
                    }
                    if (!self.settled
                        && id != root
                        && names(&node.kind)
                        && lookup
                            .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root))
                            .unbound(cx, &node.kind, &mut scratch))
                        || unwrapped(&self.syntax, source, nodes, id, enclosing)
                        || !label_normalized(&node.kind, source, enclosing.one_line())
                    {
                        return false;
                    }
                    if unclosed_html_end(nodes, id, source).is_some() {
                        return false;
                    }
                    if let EventKind::CodeBlock { value, .. } = &node.kind {
                        let mut after = enclosing;
                        let last =
                            index == 0 && next_enclosed(nodes, root, id, &mut after).is_none();
                        let value = value.resolve(source).expect("document text is validated");
                        if unwritten_block_value(value, last) || unclosed_before_sibling(node) {
                            return false;
                        }
                    }
                    let inline = inline_root(nodes, node);
                    let phrasing = inline || phrasing_container(&node.kind);
                    let mut kept: Option<&EventKind<'_>> = None;
                    let mut last = None;
                    // The separators of a container of blocks, met with its children.
                    let mut places = crate::bindings::holds_blocks(&node.kind)
                        .then(|| Places::new(nodes, id, index == 0 && id == root));
                    let mut child = node.first_child;
                    while let Some(id) = child {
                        if let Some(places) = &mut places {
                            places.see(nodes, source, id);
                        }
                        let node = &nodes[id.index()];
                        if removed(node, phrasing)
                            || joined(kept, &node.kind)
                            || empty_paragraph(nodes, node, kept.is_none())
                            || (!phrasing && unwritable_block(nodes, node))
                        {
                            return false;
                        }
                        if !matches!(node.kind, EventKind::Separator { .. }) {
                            kept = Some(&node.kind);
                        }
                        last = Some(&node.kind);
                        child = node.next_sibling;
                    }
                    if (matches!(node.kind, EventKind::Start(Tag::Table { .. }))
                        && !unwritable_block(nodes, node)
                        && !table_shaped(self.source(), nodes, node))
                        || reads_back_tight(nodes, node, source, &self.options)
                        || empty_item_after_paragraph(nodes, node)
                        || misnumbered_after_paragraph(nodes, node)
                        || loosens(self, id)
                        || adjacent_paragraphs(nodes, node)
                        || places.is_some_and(|places| !places.settled(nodes))
                    {
                        return false;
                    }
                    if let (Some(first), Some(last)) = (node.first_child, last) {
                        if !edges_normalized(
                            node,
                            inline,
                            &nodes[first.index()].kind,
                            last,
                            task == Some(id),
                            source,
                        ) {
                            return false;
                        }
                    }
                    current = next_enclosed(nodes, root, id, &mut enclosing);
                }
                true
            })
    }

    // Remove the children that are dropped without joining from each child list, from the bottom up, so that attention whose children are all removed is removed in turn, and the blocks that Markdown cannot write from each child list that does not hold phrasing, each with one separator beside it, so that an item left empty is empty before the rules that look at items run. No later rule makes a list empty without removing it, or makes HTML blank, so nothing removed here is left to remove again. Each removed node has no children left, so it stays detached and normalized. `kept` is scratch storage for the children kept so far in a list.
    fn remove_subtree(&mut self, root: NodeId, kept: &mut Vec<NodeId>) {
        let mut id = first_leaf(&self.nodes, root);
        loop {
            if self.nodes[id.index()].first_child.is_some() {
                let node = &self.nodes[id.index()];
                let phrasing = inline_root(&self.nodes, node) || phrasing_container(&node.kind);
                self.remove_children(id, phrasing);
                if !phrasing {
                    self.remove_empty_children(id, kept, |nodes, node, _| {
                        unwritable_block(nodes, node)
                    });
                }
            }
            let node = &self.nodes[id.index()];
            if matches!(node.kind, EventKind::Start(Tag::Table { .. }))
                && !unwritable_block(&self.nodes, node)
                && !table_shaped(self.source(), &self.nodes, node)
            {
                self.shape_table(id, kept);
            }
            if id == root {
                return;
            }
            let node = &self.nodes[id.index()];
            id = match node.next_sibling {
                Some(next) => first_leaf(&self.nodes, next),
                None => node
                    .parent
                    .expect("a descendant has a parent before its subtree root"),
            };
        }
    }

    // Give a table with a row the shape the parser gives one: its rows, in order through its heads and bodies, become a head of the first row and a body of the others, reusing the first head and body. The first row then defines the columns, so the table gets an alignment for each of its cells, its own where it has one and none for the others, and loses those after its last column; and each row of no cells gets one empty cell, which renders as it did, as the renderer gives such a row the one cell that it is written with. No row changes otherwise, as each holds the cells written in it. The HTML changes where the rows' parts do: a first row that a body held becomes a row of header cells, rows of any head after the first become body rows, the heads and bodies merge into one of each, and empty ones go; and where the table had no first row in its first part, as when that part was empty, it declared no columns and rendered its rows as written, and now its first row defines them. Separators in the table are replaced with the ones the parser gives a table. `rows` is scratch storage.
    fn shape_table(&mut self, table: NodeId, rows: &mut Vec<NodeId>) {
        let nodes = &mut self.nodes;
        rows.clear();
        rows.extend(table_rows(nodes, &nodes[table.index()]));
        let mut head = None;
        let mut body = None;
        let mut group = nodes[table.index()].first_child.take();
        while let Some(id) = group {
            group = nodes[id.index()].next_sibling.take();
            nodes[id.index()].parent = None;
            match nodes[id.index()].kind {
                EventKind::Start(Tag::TableHead) if head.is_none() => head = Some(id),
                EventKind::Start(Tag::TableBody) if body.is_none() => body = Some(id),
                _ => {}
            }
            let mut child = nodes[id.index()].first_child.take();
            while let Some(id) = child {
                child = nodes[id.index()].next_sibling.take();
                nodes[id.index()].parent = None;
            }
        }
        let (&first, _) = rows
            .split_first()
            .expect("a table that is shaped has a row");
        let cells = blocks(nodes, nodes[first.index()].first_child).count();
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
                nodes[row.index()].first_child = Some(id);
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
        nodes[table.index()].first_child = Some(head);
        let (&first, rest) = rows
            .split_first()
            .expect("a table that is shaped has a row");
        let after = push_node(nodes, line(), head);
        nodes[head.index()].first_child = Some(first);
        nodes[first.index()].parent = Some(head);
        nodes[first.index()].next_sibling = Some(after);
        let Some((&next, _)) = rest.split_first() else {
            return;
        };
        let between = push_node(nodes, line(), table);
        let body =
            body.unwrap_or_else(|| push_node(nodes, EventKind::Start(Tag::TableBody), table));
        nodes[body.index()].parent = Some(table);
        nodes[head.index()].next_sibling = Some(between);
        nodes[between.index()].next_sibling = Some(body);
        nodes[body.index()].first_child = Some(next);
        for pair in rest.windows(2) {
            let separator = push_node(nodes, line(), body);
            nodes[pair[0].index()].next_sibling = Some(separator);
            nodes[separator.index()].next_sibling = Some(pair[1]);
        }
        for &row in rest {
            nodes[row.index()].parent = Some(body);
        }
    }

    // Remove each paragraph without children, which is left once its phrasing is removed or its breaks are, from the top down, as removing one empties nothing else. A loose list that reads back tight once they are gone is made tight first. `kept` is scratch storage for the children kept so far in a list.
    fn remove_empty_paragraphs(
        &mut self,
        root: NodeId,
        kept: &mut Vec<NodeId>,
        lists: &mut Vec<NodeId>,
    ) {
        let mut current = Some(root);
        while let Some(id) = current {
            if reads_back_tight(
                &self.nodes,
                &self.nodes[id.index()],
                self.source.as_ref(),
                &self.options,
            ) {
                self.set_tight(id, true, lists);
            }
            if self.nodes[id.index()].first_child.is_some() {
                self.remove_empty_children(id, kept, empty_paragraph);
                if empty_item_after_paragraph(&self.nodes, &self.nodes[id.index()]) {
                    self.remove_empty_items_after_paragraphs(id, kept);
                }
                if misnumbered_after_paragraph(&self.nodes, &self.nodes[id.index()]) {
                    self.renumber_lists_after_paragraphs(id);
                }
            }
            current = next_descendant(&self.nodes, root, id);
        }
    }

    // Once the rules above have run, make each task item whose checkbox cannot be written an ordinary item: one whose first block is not a paragraph.
    fn settle_tasks(&mut self, root: NodeId) {
        let nodes = &mut self.nodes;
        let mut current = Some(root);
        while let Some(id) = current {
            current = next_descendant(nodes, root, id);
            if !matches!(
                nodes[id.index()].kind,
                EventKind::Start(Tag::Item {
                    checked: Some(_),
                    ..
                })
            ) {
                continue;
            }
            if task_paragraph(nodes, id).is_none() {
                clear_task(nodes, id);
            }
        }
    }

    // Close each HTML block of kinds 1–5, or of kind 6 or 7 ending in one that continues it, that
    // its last line does not close and a block follows in its container, not counting separators,
    // by adding a line of its end condition, as it would otherwise take that block as more of its
    // lines (#191).
    fn close_html_blocks(&mut self, root: NodeId) {
        let source = self.source.as_ref();
        let nodes = &mut self.nodes;
        let mut current = Some(root);
        while let Some(id) = current {
            current = next_descendant(nodes, root, id);
            if let Some(end) = unclosed_html_end(nodes, id, source) {
                let EventKind::Html { value, .. } = &mut nodes[id.index()].kind else {
                    unreachable!("only HTML blocks are unclosed");
                };
                let value = value.to_mut(source);
                value.push('\n');
                value.push_str(&end);
            }
        }
    }

    // Close each HTML block of the tree under `root` whose next block, not counting separators, is
    // a copy, as `close_html_blocks` closes one that a block follows, before the copies are
    // decided: a copy that goes would otherwise leave it unclosed, so that it takes the blank
    // line after it, and one that stays closed, so that it does not, and which copies a loose
    // list needs depends on that (#467). Each container of a copy is walked once.
    fn close_html_before_copies(&mut self, root: NodeId) {
        let copies = self.copies(root);
        if copies.is_empty() {
            return;
        }
        let copy: BTreeSet<NodeId> = copies.iter().copied().collect();
        let mut parents: Vec<NodeId> = copies
            .iter()
            .filter_map(|&id| self.nodes[id.index()].parent)
            .collect();
        parents.sort_unstable();
        parents.dedup();
        let source = self.source.as_ref();
        for parent in parents {
            let mut before: Option<NodeId> = None;
            let mut at = self.nodes[parent.index()].first_child;
            while let Some(id) = at {
                at = self.nodes[id.index()].next_sibling;
                if matches!(self.nodes[id.index()].kind, EventKind::Separator { .. }) {
                    continue;
                }
                if let Some(html) = before.filter(|_| copy.contains(&id)) {
                    let EventKind::Html { value, block: true } = &mut self.nodes[html.index()].kind
                    else {
                        unreachable!("only an HTML block is kept as before");
                    };
                    if let Some(end) = crate::block_parser::html_block_end(
                        value.resolve(source).expect("document text is validated"),
                    ) {
                        let value = value.to_mut(source);
                        value.push('\n');
                        value.push_str(&end);
                    }
                }
                before = matches!(
                    self.nodes[id.index()].kind,
                    EventKind::Html { block: true, .. }
                )
                .then_some(id);
            }
        }
    }

    // Once the rules above have run, make each tight list loose that has an item with two blocks in a row, not counting separators, that can be written apart only in a loose list, and in each other tight list join each run of paragraphs in a row in an item, not counting separators, into its first paragraph, with a soft break between each. Removing empty paragraphs and lists can leave paragraphs in a row, and a block quote that ends in a list in a paragraph only once those rules have run in it, so this is a pass of its own. Making a list loose and joining paragraphs change no block before or after them, so a list visited later is decided the same.
    fn join_tight_items(&mut self, root: NodeId, lists: &mut Vec<NodeId>) {
        let mut current = Some(root);
        while let Some(id) = current {
            if matches!(
                self.nodes[id.index()].kind,
                EventKind::Start(Tag::List { tight: true, .. })
            ) {
                let items = || {
                    core::iter::successors(self.nodes[id.index()].first_child, |id| {
                        self.nodes[id.index()].next_sibling
                    })
                };
                if items().any(|item| loosens(self, item)) {
                    self.set_tight(id, false, lists);
                } else {
                    let mut item = self.nodes[id.index()].first_child;
                    while let Some(item_id) = item {
                        item = self.nodes[item_id.index()].next_sibling;
                        if adjacent_paragraphs(&self.nodes, &self.nodes[item_id.index()]) {
                            self.join_paragraphs(item_id);
                        }
                    }
                }
            }
            current = next_descendant(&self.nodes, root, id);
        }
    }

    // In the item `item` of a tight list, whose empty paragraphs are removed but for an empty task's, join each paragraph that follows another, not counting separators, into it: a soft break and its children are appended to the other's children, and it and the separators between them are detached. An empty task's paragraph, which is the item's first block, takes the children of the paragraph after it without a soft break, as nothing comes before them, so they are written on the checkbox's line, `- [ ] a`, and render as they did, after the checkbox and its space (#448). Each paragraph's children are walked once, when it starts a run or is joined into one.
    fn join_paragraphs(&mut self, item: NodeId) {
        let nodes = &mut self.nodes;
        // The paragraph that the next one joins, and its last child, if it has any.
        let mut open: Option<(NodeId, Option<NodeId>)> = None;
        let mut current = nodes[item.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling;
            match nodes[id.index()].kind {
                EventKind::Separator { .. } => continue,
                EventKind::Start(Tag::Paragraph { .. }) => {}
                _ => {
                    open = None;
                    continue;
                }
            }
            let Some((paragraph, last)) = open else {
                open = Some((id, last_child(nodes, id)));
                continue;
            };
            let mut between = nodes[paragraph.index()].next_sibling;
            while let Some(separator) = between {
                between = nodes[separator.index()].next_sibling.take();
                if separator == id {
                    break;
                }
                nodes[separator.index()].parent = None;
            }
            nodes[paragraph.index()].next_sibling = current;
            nodes[id.index()].parent = None;
            let mut child = nodes[id.index()].first_child.take();
            let mut last = if let Some(last) = last {
                let soft_break =
                    push_node(nodes, EventKind::SoftBreak(Text::Literal("\n")), paragraph);
                nodes[last.index()].next_sibling = Some(soft_break);
                nodes[soft_break.index()].next_sibling = child;
                Some(soft_break)
            } else {
                // An empty task's paragraph takes the children as its own.
                nodes[paragraph.index()].first_child = child;
                None
            };
            while let Some(child_id) = child {
                nodes[child_id.index()].parent = Some(paragraph);
                last = Some(child_id);
                child = nodes[child_id.index()].next_sibling;
            }
            open = Some((paragraph, last));
        }
    }

    // In the item `item` of a tight list, whose empty paragraphs are removed, remove the leading empty items of each list that directly follows a paragraph, not counting separators, as each next item becomes the first. A list left with no item is removed with one separator beside it, the one after it if there is one, so a list after it follows the paragraph in turn. `kept` is scratch storage for the children of `item` kept so far.
    fn remove_empty_items_after_paragraphs(&mut self, item: NodeId, kept: &mut Vec<NodeId>) {
        kept.clear();
        let mut paragraph = false;
        let mut current = self.nodes[item.index()].first_child;
        while let Some(id) = current {
            current = self.nodes[id.index()].next_sibling;
            let node = &self.nodes[id.index()];
            if matches!(node.kind, EventKind::Separator { .. }) {
                kept.push(id);
                continue;
            }
            if !(paragraph && starts_empty(&self.nodes, node)) {
                paragraph = reads_as_paragraph(&node.kind);
                kept.push(id);
                continue;
            }
            self.remove_leading_empty_items(id);
            let nodes = &mut self.nodes;
            if nodes[id.index()].first_child.is_some() {
                paragraph = false;
                kept.push(id);
                continue;
            }
            nodes[id.index()].parent = None;
            nodes[id.index()].next_sibling = None;
            let removed = if separator(nodes, current) {
                current
            } else if separator(nodes, kept.last().copied()) {
                kept.pop()
            } else {
                None
            };
            if let Some(removed) = removed {
                if Some(removed) == current {
                    current = nodes[removed.index()].next_sibling;
                }
                nodes[removed.index()].parent = None;
                nodes[removed.index()].next_sibling = None;
            }
            let last = *kept.last().expect("a paragraph comes before the list");
            nodes[last.index()].next_sibling = current;
        }
    }

    // In the item `item` of a tight list, whose empty paragraphs and leading empty items of lists after paragraphs are removed, make each ordered list that directly follows a paragraph, not counting separators, start at 1, the only number at which it can interrupt the paragraph. Its nodes and text stay; only its numbering changes.
    fn renumber_lists_after_paragraphs(&mut self, item: NodeId) {
        let mut paragraph = false;
        let mut current = self.nodes[item.index()].first_child;
        while let Some(id) = current {
            let node = &mut self.nodes[id.index()];
            current = node.next_sibling;
            match &mut node.kind {
                EventKind::Separator { .. } => continue,
                EventKind::Start(Tag::List {
                    start: Some(start), ..
                }) if paragraph => *start = 1,
                _ => {}
            }
            paragraph = reads_as_paragraph(&node.kind);
        }
    }

    // Remove the leading empty items of `list`, each with the separator after it if there is one, and any separators before the first, so that the list starts with an item that is not empty, or is left with no children. The empty paragraphs and separators of a removed item are detached from it, so each removed node has no children.
    fn remove_leading_empty_items(&mut self, list: NodeId) {
        let nodes = &mut self.nodes;
        let mut current = nodes[list.index()].first_child;
        while let Some(id) = current {
            let node = &nodes[id.index()];
            if !matches!(node.kind, EventKind::Separator { .. }) && !empty_item(nodes, node) {
                break;
            }
            current = nodes[id.index()].next_sibling;
            let mut child = nodes[id.index()].first_child.take();
            while let Some(child_id) = child {
                child = nodes[child_id.index()].next_sibling.take();
                nodes[child_id.index()].parent = None;
            }
            nodes[id.index()].parent = None;
            nodes[id.index()].next_sibling = None;
        }
        nodes[list.index()].first_child = current;
    }

    // Make `list` tight or loose, which changes how the paragraphs of its items render, its only paragraphs that render differently, and push it to `lists`. A separator after a paragraph made tight is removed, as the parser puts none there, and one is added after a paragraph made loose that a block follows, as the parser puts one there.
    fn set_tight(&mut self, list: NodeId, tight: bool, lists: &mut Vec<NodeId>) {
        let EventKind::Start(Tag::List { start, .. }) = self.nodes[list.index()].kind else {
            unreachable!("only a list is made tight or loose");
        };
        self.nodes[list.index()].kind = EventKind::Start(Tag::List { start, tight });
        lists.push(list);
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
                    if tight && separator(&self.nodes, next) {
                        let gone = next.expect("a separator follows");
                        self.nodes[id.index()].next_sibling =
                            self.nodes[gone.index()].next_sibling.take();
                        self.nodes[gone.index()].parent = None;
                    } else if !tight && next.is_some() && !separator(&self.nodes, next) {
                        let added = self.new_separator(item_id, "\n", false);
                        self.nodes[added.index()].next_sibling = next;
                        self.nodes[id.index()].next_sibling = Some(added);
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
        unwritable: fn(&[Node], &Node, bool) -> bool,
    ) {
        let nodes = &mut self.nodes;
        kept.clear();
        // Whether a child other than a separator has been kept, so the next is not the first.
        let mut block = false;
        let mut current = nodes[parent.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling.take();
            if !unwritable(nodes, &nodes[id.index()], !block) {
                block |= !matches!(nodes[id.index()].kind, EventKind::Separator { .. });
                nodes[id.index()].next_sibling = current;
                kept.push(id);
                continue;
            }
            nodes[id.index()].parent = None;
            let mut child = nodes[id.index()].first_child.take();
            while let Some(child_id) = child {
                child = nodes[child_id.index()].next_sibling.take();
                nodes[child_id.index()].parent = None;
            }
            let removed = if separator(nodes, current) {
                current
            } else if separator(nodes, kept.last().copied()) {
                kept.pop()
            } else {
                None
            };
            if let Some(removed) = removed {
                if Some(removed) == current {
                    current = nodes[removed.index()].next_sibling;
                }
                nodes[removed.index()].parent = None;
                nodes[removed.index()].next_sibling = None;
            }
            match kept.last() {
                Some(&last) => nodes[last.index()].next_sibling = current,
                None => nodes[parent.index()].first_child = current,
            }
        }
    }

    // Unlink each child of `parent` that is removed without joining, which holds phrasing when
    // `phrasing`.
    fn remove_children(&mut self, parent: NodeId, phrasing: bool) {
        let nodes = &mut self.nodes;
        let mut linked: Option<NodeId> = None;
        let mut current = nodes[parent.index()].first_child;
        while let Some(id) = current {
            current = nodes[id.index()].next_sibling;
            if !removed(&nodes[id.index()], phrasing) {
                linked = Some(id);
                continue;
            }
            match linked {
                Some(linked) => nodes[linked.index()].next_sibling = current,
                None => nodes[parent.index()].first_child = current,
            }
            nodes[id.index()].parent = None;
            nodes[id.index()].next_sibling = None;
        }
    }

    // Unwrap each link inside another link that is not written as an autolink, from the top down, so that its children take its place and are checked in turn, before anything else is normalized, so that what it leaves, such as whitespace at the edge of attention or attention left empty, is normalized too.
    fn unwrap_links(&mut self, root: NodeId) {
        let mut enclosing = Enclosing::default();
        let mut current = Some(root);
        while let Some(id) = current {
            let mut inner = enclosing;
            inner.enter(&self.nodes[id.index()].kind);
            if inner.links > 0 {
                let mut linked: Option<NodeId> = None;
                let mut child = self.nodes[id.index()].first_child;
                while let Some(link) = child {
                    child = self.nodes[link.index()].next_sibling;
                    if !unwrapped(&self.syntax, self.source.as_ref(), &self.nodes, link, inner) {
                        linked = Some(link);
                        continue;
                    }
                    let nodes = &mut self.nodes;
                    nodes[link.index()].parent = None;
                    nodes[link.index()].next_sibling = None;
                    // Link its children in its place, and continue from the first of them.
                    let first = nodes[link.index()].first_child.take();
                    let mut last = first;
                    while let Some(node) = last {
                        nodes[node.index()].parent = Some(id);
                        last = nodes[node.index()].next_sibling;
                        if last.is_none() {
                            nodes[node.index()].next_sibling = child;
                        }
                    }
                    if first.is_some() {
                        child = first;
                    }
                    match linked {
                        Some(linked) => nodes[linked.index()].next_sibling = child,
                        None => nodes[id.index()].first_child = child,
                    }
                }
            }
            current = next_enclosed(&self.nodes, root, id, &mut enclosing);
        }
    }

    // Replace each reference and footnote call in the tree under `root`, other than `root` itself,
    // that no definition in that tree binds with the text it reads back as: a reference keeps its
    // ID, as text of its opening bracket, followed by its children and then new text of what
    // follows them, and a footnote call becomes text, with its ID too. One pass finds them and
    // another replaces, so this takes time linear in the size of the tree.
    fn unbind(&mut self, root: NodeId) {
        let cx = self.context();
        let nodes = &self.nodes;
        // Made at the first reference or footnote call, as a tree may have none.
        let mut lookup = None;
        let mut scratch = crate::bindings::Scratch::default();
        let mut unbound = Vec::new();
        let mut current = next_descendant(nodes, root, root);
        while let Some(id) = current {
            let kind = &nodes[id.index()].kind;
            if names(kind)
                && lookup
                    .get_or_insert_with(|| crate::bindings::Lookup::new(cx, root))
                    .unbound(cx, kind, &mut scratch)
            {
                unbound.push(id);
            }
            current = next_descendant(nodes, root, id);
        }
        for id in unbound {
            self.unbind_node(id);
        }
    }

    // The copies of the tree under `root`, from its index, in time linear in its keys and copies,
    // or at once when it has none, as most trees do.
    fn copies(&self, root: NodeId) -> Vec<NodeId> {
        match self.trees.index(root) {
            Some(index) if index.has_copies() => index.copies(),
            _ => Vec::new(),
        }
    }

    // The carriers among `copies`, which `normalize` keeps: a copy of a definition whose next
    // block is a definition whose label would read as a footnote definition's, which is written
    // as the carrier's continuation line, unless that definition is a copy that goes too, or a
    // paragraph or heading whose first line would start an HTML block, which can be written only
    // as the carrier's continuation line, indented (#193). Each
    // copy is looked at once, in time linear in the copies but for the logarithmic lookups of
    // a map of them, so many trees with copies each take time in theirs alone.
    fn carriers(
        &self,
        copies: &[NodeId],
        carry: Carry<'_>,
        loose: Option<&BTreeSet<NodeId>>,
    ) -> BTreeSet<NodeId> {
        // Whether each copy is a carrier, once decided.
        let mut decided: BTreeMap<NodeId, Option<bool>> =
            copies.iter().map(|&id| (id, None)).collect();
        let source = self.source.as_ref();
        let caret = |id: NodeId| {
            matches!(
                &self.nodes[id.index()].kind,
                EventKind::Definition { label, .. }
                    if crate::block_parser::caret_definition_label(
                        label.resolve(source).unwrap_or_default(),
                        &self.options,
                    )
            )
        };
        let mut chain = Vec::new();
        for &id in copies {
            if decided[&id].is_some() {
                continue;
            }
            chain.clear();
            chain.push(id);
            let mut at = id;
            let kept = loop {
                let definition =
                    matches!(self.nodes[at.index()].kind, EventKind::Definition { .. });
                let next = core::iter::successors(self.nodes[at.index()].next_sibling, |&next| {
                    self.nodes[next.index()].next_sibling
                })
                .find(|&next| {
                    !matches!(self.nodes[next.index()].kind, EventKind::Separator { .. })
                });
                match next {
                    Some(next) if definition && self.carries_html(at, next, carry) => break true,
                    Some(next) if definition && caret(next) => match decided.get(&next) {
                        Some(None) => {
                            chain.push(next);
                            at = next;
                        }
                        Some(Some(kept)) => break *kept,
                        None => break true,
                    },
                    _ => break false,
                }
            };
            for id in &chain {
                decided.insert(*id, Some(kept));
            }
        }
        let mut carriers: BTreeSet<NodeId> = decided
            .into_iter()
            .filter_map(|(id, kept)| (kept == Some(true)).then_some(id))
            .collect();
        self.html_carriers(copies, &mut carriers);
        match loose {
            Some(loose) => carriers.extend(
                copies
                    .iter()
                    .filter(|&id| loose.contains(id) && self.in_loose_item(*id)),
            ),
            None => self.loose_carriers(copies, &mut carriers),
        }
        carriers
    }

    // Add to `carriers` the copies that a loose list needs to be written loose, as a copy renders
    // nothing. The writer shows that a list is loose by a blank line between two items, but not
    // after an item that takes the blank line, which is then more of an HTML block of kinds 1–5
    // that no line closes at its end; else by writing the first item of two blocks or more with a
    // blank line at each of its joins, which shows it only at a join after a block that does not
    // take it (3.3, #273). Where the copies that go would leave neither, the first item that can
    // hold, with the fewest of its own copies, two blocks and such a join between them keeps
    // those, and it is then the first of two blocks or more: one copy where one gives such a
    // join (`fewest_loose_carriers`), or else two. So `- - <pre>\n\n  [^1]: f\n\n  [^1]: f\n`
    // keeps its second `[^1]`. A list of one item that would hold fewer than two blocks keeps
    // none, as it is made tight (`reads_back_tight`). `normalize` asks this of a trial normalized
    // keeping these copies, whose blocks have their final shape (#467). Each list of a copy is
    // walked once, with each
    // item's blocks and last blocks, in time linear in those lists and items and the depth of
    // their last blocks.
    fn loose_carriers(&self, copies: &[NodeId], carriers: &mut BTreeSet<NodeId>) {
        let item = |id: NodeId| {
            matches!(
                self.nodes[id.index()].kind,
                EventKind::Start(Tag::Item { .. })
            )
        };
        let mut lists: Vec<NodeId> = copies
            .iter()
            .filter(|id| !carriers.contains(id))
            .filter_map(|&id| self.nodes[id.index()].parent.filter(|&parent| item(parent)))
            .filter_map(|item| self.nodes[item.index()].parent)
            .filter(|list| {
                matches!(
                    self.nodes[list.index()].kind,
                    EventKind::Start(Tag::List { tight: false, .. })
                )
            })
            .collect();
        if lists.is_empty() {
            return;
        }
        lists.sort_unstable();
        lists.dedup();
        let gone: BTreeSet<NodeId> = copies
            .iter()
            .copied()
            .filter(|id| !carriers.contains(id))
            .collect();
        // Whether blocks written in a row with a blank line at each join show one.
        let shown = |blocks: &[NodeId]| {
            blocks
                .windows(2)
                .any(|pair| !self.takes_blank_line(pair[0], &gone))
        };
        for list in lists {
            let items: Vec<NodeId> =
                blocks(&self.nodes, self.nodes[list.index()].first_child).collect();
            if !items
                .windows(2)
                .all(|pair| self.takes_blank_line(pair[0], &gone))
            {
                continue;
            }
            // A loose list of one item that holds fewer than two blocks is made tight.
            if let [item] = items[..] {
                if self.lone_item_tight(item, &gone) {
                    continue;
                }
            }
            for &item in &items {
                let blocks: Vec<NodeId> =
                    blocks(&self.nodes, self.nodes[item.index()].first_child).collect();
                let held = blocks.iter().filter(|id| !gone.contains(id)).count();
                if held >= 2
                    && shown(
                        &blocks
                            .iter()
                            .copied()
                            .filter(|id| !gone.contains(id))
                            .collect::<Vec<_>>(),
                    )
                {
                    break;
                }
                let keep = self.fewest_loose_carriers(&blocks, &gone);
                // The writer writes the first item of two blocks or more spread, so where none of
                // its copies give it such a join, no copy after it would either.
                if keep.is_some() || held >= 2 {
                    carriers.extend(keep.into_iter().flatten());
                    break;
                }
            }
        }
    }

    // The fewest of the copies among `blocks`, an item's, that it can keep to show a join that
    // does not follow a block that takes the blank line, as `loose_carriers` needs, or none where
    // no copies can. Keeping one copy gives the joins before and after it, and none other changes
    // that shows one, as the item's kept blocks show none: so one copy is enough where it does not
    // take the blank line and a kept block follows it, or the kept block before it does not take
    // it. Otherwise two are where the first does not take the blank line, the second following it
    // with no kept block between them, as one would be enough then; and more show no join that
    // two do not. A copy is a definition, which takes no blank line, but for a footnote definition
    // that ends in an HTML block that no line closes. This walks `blocks` once, with the last
    // blocks of each, in time linear in them and their depth.
    fn fewest_loose_carriers(
        &self,
        blocks: &[NodeId],
        gone: &BTreeSet<NodeId>,
    ) -> Option<Vec<NodeId>> {
        let last_kept = blocks.iter().rposition(|id| !gone.contains(id));
        // Whether the kept block before shows a join after it, and the copy that can start two.
        let mut shows_after = false;
        let mut first: Option<NodeId> = None;
        let mut pair = None;
        for (at, &id) in blocks.iter().enumerate() {
            let takes = self.takes_blank_line(id, gone);
            if !gone.contains(&id) {
                shows_after = !takes;
                continue;
            }
            if shows_after || !takes && last_kept.is_some_and(|last| at < last) {
                return Some(Vec::from([id]));
            }
            if let Some(first) = first.filter(|_| pair.is_none()) {
                pair = Some(Vec::from([first, id]));
            }
            if !takes && first.is_none() {
                first = Some(id);
            }
        }
        pair
    }

    // Whether `item`, the only item of a loose list, holds fewer than two blocks but those in
    // `gone`, as `lone_item_reads_back_tight` counts them, so that normalizing makes the list
    // tight.
    fn lone_item_tight(&self, item: NodeId, gone: &BTreeSet<NodeId>) -> bool {
        holds_one_block(
            &self.nodes,
            item,
            self.source.as_ref(),
            &self.options,
            |id| !gone.contains(&id),
        )
    }

    // Whether `id`, a list, item or footnote definition, ends, through the last blocks in it, but
    // those in `gone`, outside any block quote, in an HTML block of kinds 1–5 that no line
    // closes, which takes a blank line after it as more of itself, as the writer reads it
    // (`takes_blank_line`).
    fn takes_blank_line(&self, mut id: NodeId, gone: &BTreeSet<NodeId>) -> bool {
        if !matches!(
            self.nodes[id.index()].kind,
            EventKind::Start(Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. })
        ) {
            return false;
        }
        let mut quoted = false;
        while let Some(last) = blocks(&self.nodes, self.nodes[id.index()].first_child)
            .filter(|id| !gone.contains(id))
            .last()
        {
            quoted |= matches!(
                self.nodes[id.index()].kind,
                EventKind::Start(Tag::BlockQuote)
            );
            id = last;
        }
        !quoted
            && matches!(&self.nodes[id.index()].kind, EventKind::Html { value, block: true }
                if crate::block_parser::HtmlBlockShape::of(
                    value.resolve(self.source.as_ref()).expect("document text is validated"),
                    &self.options,
                )
                .is_some_and(|shape| shape.unclosed))
    }

    // Whether `copy` carries the block `id` after it, as the first line of `id`, a paragraph, would
    // start an HTML block where a block starts, which the writer refuses there (#193). A heading
    // has no carrier: one that has to be written setext is written ATX under
    // `LineWrapping::Unwrap`, which needs none, so a carrier would read back as a copy that goes,
    // and the rule may depend on no option of the writer's, which `normalize` does not know; the
    // parser gives no such heading, as it reads its line as an HTML block. Its first child is
    // inline HTML of kinds 1–6, or a complete tag, kind 7, that nothing follows: a tag that a
    // break or text follows is not alone on its line once written, as the writer writes a soft
    // break after it as `&#xA;`, a hard break as `\\` and whitespace as `&#x20;`, and that holds
    // whatever its options, which `normalize` does not know, as unwrapping writes a soft break as
    // a space. This holds of the shape `normalize` gives, so `carry` says how it is decided.
    fn carries_html(&self, copy: NodeId, id: NodeId, carry: Carry<'_>) -> bool {
        let node = &self.nodes[id.index()];
        if !matches!(node.kind, EventKind::Start(Tag::Paragraph)) {
            return false;
        }
        match carry {
            Carry::Might => return true,
            Carry::Decided(carried) => return carried.contains(&copy),
            Carry::Exact => {}
        }
        let Some(first) = node.first_child else {
            return false;
        };
        let EventKind::Html {
            value,
            block: false,
        } = &self.nodes[first.index()].kind
        else {
            return false;
        };
        let value = value
            .resolve(self.source.as_ref())
            .expect("document text is validated")
            .as_bytes();
        crate::block_parser::html_interrupts_paragraph(value)
            || crate::block_parser::starts_html_block(value, &self.options)
                && self.nodes[first.index()].next_sibling.is_none()
    }

    // Add to `carriers` the first copy of each run of copies, not counting separators, between
    // an HTML block of kind 6 or 7 and one of kind 6 or 7 under
    // `ParseOptions::html_block_blank_lines`. Without them, the first block would continue over
    // the blank line to the second, which the parser never reads apart in one container, so they
    // could not be written; and a copy renders nothing. Each container of a copy is walked once.
    fn html_carriers(&self, copies: &[NodeId], carriers: &mut BTreeSet<NodeId>) {
        if !self.options.html_block_blank_lines {
            return;
        }
        let source = self.source.as_ref();
        let continued = |id: NodeId| match &self.nodes[id.index()].kind {
            EventKind::Html { value, block: true } => crate::block_parser::HtmlBlockShape::of(
                value.resolve(source).expect("document text is validated"),
                &self.options,
            )
            .is_some_and(crate::block_parser::HtmlBlockShape::starts_blank_terminated),
            _ => false,
        };
        let copy: BTreeSet<NodeId> = copies.iter().copied().collect();
        let mut parents: Vec<NodeId> = copies
            .iter()
            .filter_map(|&id| self.nodes[id.index()].parent)
            .collect();
        parents.sort_unstable();
        parents.dedup();
        for parent in parents {
            // Whether the last block that is no copy is such a block, and the first copy since.
            let mut after = false;
            let mut first = None;
            for id in self.flow_children(parent) {
                if copy.contains(&id) {
                    if after {
                        first = first.or(Some(id));
                    }
                    continue;
                }
                if let Some(first) = first.take() {
                    if continued(id) {
                        carriers.insert(first);
                    }
                }
                after = continued(id);
            }
        }
    }

    // Remove each definition and footnote definition of the tree under `root` that is a copy, one
    // after the first of its label or identifier there, which binds nothing and renders nothing, but for a carrier
    // of a definition that would read as a footnote definition, which stays (`carriers`).
    // Each place a copy goes from, or a definition moves into, is given the separators the
    // parser puts there, so that the output reads back as the tree, and the end of the document
    // once normalizing is done, which can add or remove a line ending in the HTML (exception 4
    // of `normalize`). A definition or footnote definition in a footnote definition that is a copy,
    // which is not a copy itself, binds, so it takes the place of the copy, in document order,
    // with what it holds. An item above a copy keeps the spread it has, which is inferred from
    // the source between its blocks, where a removed copy's lines would read as blank.
    //
    // One pass from the root, in document order, rebuilds the child list of each container that
    // holds a copy, once, and of each container of a copy that a definition leaves, so the result
    // depends on the tree alone. The copies are found in the index or one walk of the tree, and
    // what binds in each copy in a walk of the copy, which then dismantles what is left of it, so
    // this takes time linear in the copies, the containers above them and their children, and
    // what the copies hold.
    fn drop_copies(
        &mut self,
        root: NodeId,
        carry: Carry<'_>,
        loose: Option<&BTreeSet<NodeId>>,
        scratch: &mut Copies,
    ) -> Option<bool> {
        let attached = root == self.root();
        let mut copies = self.copies(root);
        if copies.is_empty() {
            return None;
        }
        // A carrier stays, in the index too.
        let carriers = self.carriers(&copies, carry, loose);
        copies.retain(|id| !carriers.contains(id));
        self.trees
            .edit(root, |names| names.index.drop_copies(&carriers));
        if copies.is_empty() {
            return None;
        }
        scratch.reserve(self.nodes.len());
        let Copies {
            copy,
            // The containers that hold a copy at some depth.
            above,
            passed,
            touched,
            dismantled,
        } = &mut *scratch;
        for &id in &copies {
            copy[id.index()] = true;
            touched.push(id.index());
            let mut at = self.nodes[id.index()].parent;
            while let Some(parent) = at {
                if core::mem::replace(&mut above[parent.index()], true) {
                    break;
                }
                touched.push(parent.index());
                at = self.nodes[parent.index()].parent;
            }
        }
        debug_assert!(!copy[root.index()], "a tree's root is the first of its key");
        let mut kept = Vec::new();
        let mut moved = Vec::new();
        let mut marks = Vec::new();
        let mut settled = Vec::new();
        let mut tails = Vec::new();
        let mut pending = vec![root];
        // The container whose last block ends the document, through block quotes, lists and
        // items, as the parser picks the separator that ends it, and whether a copy went from
        // the end of one of them.
        let mut end_chain = attached.then_some(root);
        let mut ends_changed = false;
        // Whether the separators at the end of the document could be the parser's.
        let mut end_parsed = true;
        while let Some(parent) = pending.pop() {
            kept.clear();
            // The item's blocks change below, so its spread is pinned first, as its descendants
            // are only changed after it.
            if matches!(
                self.nodes[parent.index()].kind,
                EventKind::Start(Tag::Item { .. })
            ) && !self.syntax.contains_key(&parent)
            {
                let spread = self.inferred_spread(parent);
                self.pin_syntax(parent, NodeSyntax::ListItem { spread });
            }
            // Whether a copy went or a node moved in just before each node kept, and after the
            // last.
            marks.clear();
            let mut changed = false;
            // Whether the last node was a copy.
            let mut after = false;
            let mut current = self.nodes[parent.index()].first_child;
            while let Some(id) = current {
                current = self.nodes[id.index()].next_sibling.take();
                if !copy[id.index()] {
                    let after_copy = after && separator(&self.nodes, Some(id));
                    kept.push(id);
                    marks.push(
                        if core::mem::take(&mut changed) {
                            CHANGED
                        } else {
                            0
                        } | if after_copy { AFTER_COPY } else { 0 },
                    );
                    after = false;
                    continue;
                }
                changed = true;
                after = true;
                self.nodes[id.index()].parent = None;
                // What a copy holds that binds stays, and the rest of it goes.
                self.bound_in_copy(id, copy, &mut moved);
                self.dismantle(id, dismantled);
                for &inner in &moved {
                    self.nodes[inner.index()].parent = Some(parent);
                    kept.push(inner);
                    marks.push(CHANGED | MOVED);
                }
                after &= moved.is_empty();
                moved.clear();
            }
            // The arena grows only below, so the marks cover every node kept.
            pending.extend(kept.iter().rev().filter(|id| above[id.index()]));
            let document_end = Some(parent) == end_chain;
            let (end, parsed) =
                self.settle_separators(parent, &mut kept, &marks, changed, &mut settled);
            core::mem::swap(&mut kept, &mut settled);
            if parent == root && attached {
                end_parsed = parsed;
            }
            if document_end {
                ends_changed |= end;
                end_chain = kept
                    .iter()
                    .rev()
                    .find(|&&id| !separator(&self.nodes, Some(id)))
                    .copied()
                    .filter(|&id| {
                        matches!(
                            self.nodes[id.index()].kind,
                            EventKind::Start(Tag::BlockQuote | Tag::List { .. } | Tag::Item { .. })
                        )
                    });
            }
            // No rendering hint changes: a paragraph's context is its parent and theirs, which
            // stay for each node kept.
            self.set_children(parent, &kept);
            tails.extend_from_slice(&kept);
        }
        // What follows a list or footnote definition kept above may have changed, so the
        // separator after a table that ends it, in an item, is settled again, once the arena
        // the marks cover is no longer read.
        if passed.len() < self.nodes.len() {
            passed.resize(self.nodes.len(), false);
        }
        for &id in &tails {
            self.settle_table_tail(id, passed, touched);
        }
        scratch.clear();
        ends_changed.then_some(end_parsed)
    }

    // Give each place in `kept`, the children of `parent`, where a copy went or a node moved in
    // the separators the parser puts there, into `settled`, so that the written blocks read
    // back as they are. `marks` marks each node kept with `CHANGED` when such a place is just
    // before it, `AFTER_COPY` when it is a separator that came just after a copy and `MOVED`
    // when it moved in from a copy, and `tail` says whether a place is after the last. Between
    // two blocks, the parser puts one separator unless `parted` says otherwise; at the end of a
    // container, one only where `table_line_after` says. The separators there are left as they
    // are when the parser could not have given them, as only an edit leaves: two in one place,
    // or, except at the end of the document, one after a copy. The end of the document is
    // settled once normalizing is done, as it depends on its last leaf; this returns whether
    // what is after its last block changed or the block moved in, and whether the separators
    // after it could be the parser's.
    fn settle_separators(
        &mut self,
        parent: NodeId,
        kept: &mut Vec<NodeId>,
        marks: &[u8],
        tail: bool,
        settled: &mut Vec<NodeId>,
    ) -> (bool, bool) {
        settled.clear();
        let mut last = None;
        let mut last_moved = false;
        let mut from = 0;
        let mut touched = false;
        // Separators in the current place, and whether those since the last block could be
        // the parser's, but for one after a copy.
        let mut place = 0;
        let mut parsed = true;
        let mut after_copy = false;
        for (&id, &change) in kept.iter().zip(marks) {
            let changed = change & CHANGED != 0;
            touched |= changed;
            if separator(&self.nodes, Some(id)) {
                if changed {
                    place = 0;
                }
                place += 1;
                parsed &= place == 1;
                after_copy |= change & AFTER_COPY != 0;
                settled.push(id);
                continue;
            }
            if let Some(last) = last.filter(|_| touched && parsed && !after_copy) {
                let wanted = self.parted(last);
                self.settle(parent, settled, from, wanted);
            }
            last_moved = change & MOVED != 0;
            touched = false;
            place = 0;
            parsed = true;
            after_copy = false;
            settled.push(id);
            last = Some(id);
            from = settled.len();
        }
        let end = touched || tail;
        if parent != self.root() {
            if let Some(last) = last.filter(|_| end && parsed && !after_copy) {
                let wanted = self.table_line_after(parent, last);
                self.settle(parent, settled, from, wanted);
            }
        }
        kept.clear();
        (end || last_moved, parsed)
    }

    // Whether the parser puts a separator after `last`, the last block of `parent`: only after
    // a table in an item or footnote definition that a blank line follows in it, as the line is
    // after the table's span. The writer puts one there before the next item of a loose list,
    // and before a block after the footnote definition or the list, but in an item that
    // records no spread, or after an item or footnote definition that either ends, but not
    // after a block quote, as the line is outside it.
    fn table_line_after(&self, parent: NodeId, last: NodeId) -> bool {
        if !matches!(
            self.nodes[last.index()].kind,
            EventKind::Start(Tag::Table { .. })
        ) || !matches!(
            self.nodes[parent.index()].kind,
            EventKind::Start(Tag::Item { .. } | Tag::FootnoteDefinition { .. })
        ) {
            return false;
        }
        let mut at = parent;
        loop {
            let next = core::iter::successors(self.nodes[at.index()].next_sibling, |id| {
                self.nodes[id.index()].next_sibling
            })
            .find(|&id| !separator(&self.nodes, Some(id)));
            let container = self.nodes[at.index()].parent;
            if next.is_some() {
                return if matches!(
                    self.nodes[at.index()].kind,
                    EventKind::Start(Tag::Item { .. })
                ) {
                    container.is_some_and(|list| {
                        matches!(
                            self.nodes[list.index()].kind,
                            EventKind::Start(Tag::List { tight: false, .. })
                        )
                    })
                } else {
                    !container.is_some_and(|container| self.unspread_item(container))
                };
            }
            at = match container {
                Some(container)
                    if matches!(
                        self.nodes[container.index()].kind,
                        EventKind::Start(
                            Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. }
                        )
                    ) =>
                {
                    container
                }
                _ => return false,
            };
        }
    }

    // Whether `id` is an item that records no spread, whose blocks are written without a blank
    // line between them: one whose syntax is not spread, or that has none, as after an edit of its
    // blocks, as the writer reads it (`records_spread`).
    fn unspread_item(&self, id: NodeId) -> bool {
        matches!(
            self.nodes[id.index()].kind,
            EventKind::Start(Tag::Item { .. })
        ) && !matches!(self.syntax(id), Some(NodeSyntax::ListItem { spread: true }))
    }

    // Give the table that ends `block`, a list or footnote definition, through the last items
    // and footnote definitions in it, the separator after it that `table_line_after` says the
    // parser puts there, unless what is after it could not be the parser's, two or more. Each
    // container gone through is marked in `passed`, its index pushed to `touched`, and the
    // search stops at one already passed, whose table is settled, so that the blocks of a
    // tree's containers are each searched once, however deeply they nest.
    fn settle_table_tail(&mut self, block: NodeId, passed: &mut [bool], touched: &mut Vec<usize>) {
        let mut at = block;
        loop {
            let kind = &self.nodes[at.index()].kind;
            if !matches!(
                kind,
                EventKind::Start(
                    Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. }
                )
            ) || (at == block && matches!(kind, EventKind::Start(Tag::Item { .. })))
            {
                return;
            }
            if core::mem::replace(&mut passed[at.index()], true) {
                return;
            }
            touched.push(at.index());
            let Some(last) = self.flow_children(at).last() else {
                return;
            };
            if !matches!(
                self.nodes[last.index()].kind,
                EventKind::Start(Tag::Table { .. })
            ) {
                at = last;
                continue;
            }
            self.settle_table_end(at, last);
            return;
        }
    }

    // Give `last`, the last block of `parent`, if it is a table, the separator after it that
    // `table_line_after` says the parser puts there, unless what is after it could not be the
    // parser's, two or more.
    fn settle_table_end(&mut self, parent: NodeId, last: NodeId) {
        let tail = self.nodes[last.index()].next_sibling;
        let wanted = self.table_line_after(parent, last);
        match tail {
            Some(one) if !wanted && self.nodes[one.index()].next_sibling.is_none() => {
                self.nodes[last.index()].next_sibling = None;
                self.nodes[one.index()].parent = None;
            }
            None if wanted => {
                let separator = self.new_separator(parent, "\n", false);
                self.nodes[last.index()].next_sibling = Some(separator);
            }
            _ => {}
        }
    }

    // Give each table under `root` that ends an item or footnote definition the separator after
    // it that `table_line_after` says the parser puts there, where one of `lists`, the lists made
    // tight or loose, decides whether a blank line follows it, and clear `lists`. Only the lists
    // that the table ends a block of, through last blocks, or that hold the item it then ends,
    // decide, so each container is passed once, from the one table below it that it ends with.
    fn settle_list_tables(&mut self, root: NodeId, lists: &mut Vec<NodeId>) {
        if lists.is_empty() {
            return;
        }
        lists.sort_unstable();
        let mut current = Some(root);
        while let Some(id) = current {
            current = next_descendant(&self.nodes, root, id);
            if !matches!(
                self.nodes[id.index()].kind,
                EventKind::Start(Tag::Table { .. })
            ) {
                continue;
            }
            let parent = self.nodes[id.index()].parent.filter(|parent| {
                matches!(
                    self.nodes[parent.index()].kind,
                    EventKind::Start(Tag::Item { .. } | Tag::FootnoteDefinition { .. })
                )
            });
            if let Some(parent) = parent {
                if !self.block_after(id) && self.ends_in_lists(parent, lists) {
                    self.settle_table_end(parent, id);
                }
            }
        }
        lists.clear();
    }

    // Whether a sibling other than a separator follows `id`.
    fn block_after(&self, id: NodeId) -> bool {
        core::iter::successors(self.nodes[id.index()].next_sibling, |id| {
            self.nodes[id.index()].next_sibling
        })
        .any(|id| !separator(&self.nodes, Some(id)))
    }

    // Whether one of `lists`, sorted, holds `block` or a block that `block` ends, through last
    // blocks of lists, items and footnote definitions, up to the first with a block after it.
    fn ends_in_lists(&self, block: NodeId, lists: &[NodeId]) -> bool {
        let mut at = block;
        while let Some(container) = self.nodes[at.index()].parent {
            if lists.binary_search(&container).is_ok() {
                return true;
            }
            if self.block_after(at)
                || !matches!(
                    self.nodes[container.index()].kind,
                    EventKind::Start(
                        Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. }
                    )
                )
            {
                break;
            }
            at = container;
        }
        false
    }

    // Leave one separator at the end of `settled`, after its index `from`, if `wanted`, and
    // none otherwise.
    fn settle(&mut self, parent: NodeId, settled: &mut Vec<NodeId>, from: usize, wanted: bool) {
        let keep = from + usize::from(wanted);
        if settled.len() < keep {
            let separator = self.new_separator(parent, "\n", false);
            settled.push(separator);
        }
        for gone in settled.drain(keep..) {
            self.nodes[gone.index()].parent = None;
            self.nodes[gone.index()].next_sibling = None;
        }
    }

    // Whether the parser puts a separator after the block `previous`, before another: after every
    // block but a definition, a footnote definition, an item and a tight paragraph, and after a
    // list too where a definition follows, as cmark ends a list's HTML with a line ending (#260).
    fn parted(&self, previous: NodeId) -> bool {
        parted(&self.nodes, previous)
    }

    // Give the document the separator the parser puts after its last block as it is written:
    // none after a definition, a line ending after a block whose last leaf, through block
    // quotes, lists and items, holds content, and otherwise one that only ends the output.
    // `parsed` says whether the separators there could be the parser's; if not, which only an
    // edit leaves, they stay.
    fn settle_final_separator(&mut self, parsed: bool) {
        let root = self.root();
        let mut last = None;
        let mut separators = Vec::new();
        for id in self.children(root) {
            if separator(&self.nodes, Some(id)) {
                separators.push(id);
            } else {
                last = Some(id);
                separators.clear();
            }
        }
        let last = last.expect("the binding of a copy removed stays");
        if !parsed {
            return;
        }
        let wanted = self.final_separator(last);
        let keep = usize::from(wanted.is_some()).min(separators.len());
        for &gone in &separators[keep..] {
            self.nodes[gone.index()].parent = None;
            self.nodes[gone.index()].next_sibling = None;
        }
        match (separators.first(), wanted) {
            (None, Some((value, conditional))) => {
                let separator = self.new_separator(root, value, conditional);
                self.nodes[last.index()].next_sibling = Some(separator);
            }
            (Some(_), None) => self.nodes[last.index()].next_sibling = None,
            (Some(&one), Some((value, conditional))) => {
                self.nodes[one.index()].next_sibling = None;
                let EventKind::Separator {
                    value: old,
                    conditional: was,
                } = &self.nodes[one.index()].kind
                else {
                    unreachable!("a separator was found");
                };
                let same = *was == conditional
                    && old
                        .resolve(self.source.as_ref())
                        .expect("document text is validated")
                        == value;
                if !same {
                    self.nodes[one.index()].kind = EventKind::Separator {
                        value: Text::Literal(value),
                        conditional,
                    };
                }
            }
            (None, None) => {}
        }
    }

    // The separator the parser puts after `last`, the last block of a document, as it is
    // written; see `settle_final_separator`.
    fn final_separator(&self, last: NodeId) -> Option<(&'static str, bool)> {
        if matches!(self.nodes[last.index()].kind, EventKind::Definition { .. }) {
            return None;
        }
        let mut leaf = last;
        while matches!(
            self.nodes[leaf.index()].kind,
            EventKind::Start(Tag::BlockQuote | Tag::List { .. } | Tag::Item { .. })
        ) {
            let Some(child) = self.flow_children(leaf).last() else {
                break;
            };
            leaf = child;
        }
        let populated = matches!(
            self.nodes[leaf.index()].kind,
            EventKind::Start(Tag::Paragraph { .. } | Tag::Heading(_) | Tag::Table { .. })
                | EventKind::Rule
                | EventKind::CodeBlock { .. }
                | EventKind::Html { block: true, .. }
        );
        Some(if populated { ("\n", false) } else { ("", true) })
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

    // Take out of the copy `copy` each definition and footnote definition in it that binds, the
    // outermost of each nesting, into `moved`, in document order: each that is not a copy, as
    // the copies in it go with it. The child list of each container it leaves is rebuilt once.
    fn bound_in_copy(&mut self, copy: NodeId, copies: &[bool], moved: &mut Vec<NodeId>) {
        let nodes = &self.nodes;
        if !crate::bindings::holds_blocks(&nodes[copy.index()].kind) {
            return;
        }
        let mut current = nodes[copy.index()].first_child;
        let mut holders = Vec::new();
        while let Some(id) = current {
            let kind = &nodes[id.index()].kind;
            let definition = matches!(
                kind,
                EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
            );
            if definition && !copies[id.index()] {
                let holder = nodes[id.index()]
                    .parent
                    .expect("a definition in a copy has a parent in it");
                if holders.last() != Some(&holder) {
                    holders.push(holder);
                }
                moved.push(id);
                current = crate::bindings::next_after(nodes, copy, id);
            } else {
                current = crate::bindings::next_block(nodes, copy, id);
            }
        }
        self.take_out_of(moved, holders);
    }

    // Take each of `moved` out of its parent, one of `holders`.
    fn take_out_of(&mut self, moved: &[NodeId], mut holders: Vec<NodeId>) {
        // A node that leaves is marked by having no parent until it is given its new one.
        for &id in moved {
            self.nodes[id.index()].parent = None;
        }
        holders.sort_unstable();
        holders.dedup();
        let mut children = Vec::new();
        for holder in holders {
            children.clear();
            let nodes = &self.nodes;
            children.extend(
                self.children(holder)
                    .filter(|id| nodes[id.index()].parent.is_some()),
            );
            self.set_children(holder, &children);
        }
    }

    // Dismantle `copy`, a copy removed from its tree, once what binds in it is taken out: each
    // node left in it becomes a detached root of empty text, which binds and refers to nothing,
    // is normalized and is in no index, as the copies in it already left the index. `stack` is
    // scratch storage, left empty.
    fn dismantle(&mut self, copy: NodeId, stack: &mut Vec<NodeId>) {
        stack.push(copy);
        while let Some(id) = stack.pop() {
            let node = &mut self.nodes[id.index()];
            let mut child = node.first_child.take();
            node.parent = None;
            node.next_sibling = None;
            node.kind = EventKind::Text(Text::Literal(""));
            while let Some(inner) = child {
                child = self.nodes[inner.index()].next_sibling;
                stack.push(inner);
            }
            self.syntax.remove(&id);
        }
    }

    // Make `children`, in order, the child list of `parent`.
    fn set_children(&mut self, parent: NodeId, children: &[NodeId]) {
        let mut next = None;
        for &id in children.iter().rev() {
            self.nodes[id.index()].next_sibling = next;
            next = Some(id);
        }
        self.nodes[parent.index()].first_child = next;
    }

    // Replace the reference or footnote call `id`, which has a parent, with the text it reads
    // back as, as `unbind` does.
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
                let after = nodes[id.index()].next_sibling;
                nodes[close.index()].next_sibling = after;
                // Its children follow its opening bracket, and what follows them, them.
                let mut last = id;
                let mut child = nodes[id.index()].first_child.take();
                nodes[id.index()].next_sibling = child;
                if let Some(first) = child {
                    nodes[first.index()].previous = Some(id);
                }
                while let Some(node) = child {
                    nodes[node.index()].parent = Some(parent);
                    last = node;
                    child = nodes[node.index()].next_sibling;
                }
                nodes[last.index()].next_sibling = Some(close);
                // `normalize` makes the `previous` links again once it is done, but an insert
                // keeps them.
                nodes[close.index()].previous = Some(last);
                let head = nodes[parent.index()]
                    .first_child
                    .expect("the parent holds the reference");
                nodes[after.unwrap_or(head).index()].previous = Some(close);
                nodes[id.index()].kind = EventKind::Text(Text::Literal(open));
                self.syntax.remove(&id);
            }
            _ => unreachable!("only a reference or footnote call is unbound"),
        }
    }

    // Normalize each child list from the top down, so that children moved into attention are normalized with its own children, counting the strikethrough, emphasis, strong and table cells that enclose each node so that attention inside attention of its kind is unwrapped without searching ancestors.
    fn normalize_subtree(&mut self, root: NodeId, scratch: &mut Trailing) {
        let mut enclosing = Enclosing::default();
        let mut current = Some(root);
        // The paragraph of the task item last met. It is the item's first child other than separators, so no other item is met before it.
        let mut task = None;
        while let Some(id) = current {
            if let Some(paragraph) = task_paragraph(&self.nodes, id) {
                task = Some(paragraph);
            }
            if self.nodes[id.index()].first_child.is_some() {
                let mut inner = enclosing;
                inner.enter(&self.nodes[id.index()].kind);
                self.normalize_children(id, inner, scratch, task == Some(id));
            }
            current = next_enclosed(&self.nodes, root, id, &mut enclosing);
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
        // Attention that children were moved into, and its last child, so that moving more children does not walk its children again.
        let mut tail: Option<(NodeId, NodeId)> = None;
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
                        if !covered
                            && move_trailing(nodes, source, previous, attention_id, scratch) =>
                    {
                        (linked, current) = resume(nodes, parent, attention_id, previous);
                        continue;
                    }
                    _ => break,
                }
            };
            current = nodes[id.index()].next_sibling;
            if nested(&nodes[id.index()].kind, enclosing) {
                // Link the children of the strikethrough in its place, and continue from the first of them.
                let first = nodes[id.index()]
                    .first_child
                    .take()
                    .expect("attention without children has been removed");
                let mut last = first;
                loop {
                    nodes[last.index()].parent = Some(parent);
                    match nodes[last.index()].next_sibling {
                        Some(next) => last = next,
                        None => break,
                    }
                }
                nodes[last.index()].next_sibling = current;
                match linked {
                    Some(linked) => nodes[linked.index()].next_sibling = Some(first),
                    None => nodes[parent.index()].first_child = Some(first),
                }
                nodes[id.index()].parent = None;
                nodes[id.index()].next_sibling = None;
                current = Some(first);
                continue;
            }
            if !joined(
                kept.map(|kept| &nodes[kept.index()].kind),
                &nodes[id.index()].kind,
            ) {
                // No more attention merges into the pending attention: move its trailing edge out, after it, and continue from what moved.
                if let Some((attention_id, previous)) = pending.take() {
                    if move_trailing(nodes, source, previous, attention_id, scratch) {
                        (linked, current) = resume(nodes, parent, attention_id, previous);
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
            let linked = linked.expect("a joined child follows a kept child");
            nodes[linked.index()].next_sibling = current;
            nodes[id.index()].parent = None;
            nodes[id.index()].next_sibling = None;
            nodes[kept.index()].span =
                joined_span(&nodes[kept.index()].span, &nodes[id.index()].span);
            // Hold the removed node's value while joining it, so the kept node can be borrowed mutably.
            let removed = core::mem::replace(&mut nodes[id.index()].kind, EventKind::Rule);
            match (&mut nodes[kept.index()].kind, &removed) {
                (EventKind::Text(left), EventKind::Text(right))
                | (EventKind::Code { value: left, .. }, EventKind::Code { value: right, .. }) => {
                    join_text(left, right, source);
                }
                _ => {
                    // Move the children of the removed attention to the end of the kept attention.
                    let mut last = match tail {
                        Some((attention, last)) if attention == kept => last,
                        _ => core::iter::successors(nodes[kept.index()].first_child, |&child| {
                            nodes[child.index()].next_sibling
                        })
                        .last()
                        .expect("attention without children has been removed"),
                    };
                    let mut child = nodes[id.index()].first_child.take();
                    nodes[last.index()].next_sibling = child;
                    while let Some(moved) = child {
                        nodes[moved.index()].parent = Some(kept);
                        last = moved;
                        child = nodes[moved.index()].next_sibling;
                    }
                    tail = Some((kept, last));
                }
            }
            nodes[id.index()].kind = removed;
        }
        if block_phrasing(&nodes[parent.index()].kind) || inline_root(nodes, &nodes[parent.index()])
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
            nodes: Vec<Node>,
            #[serde(default)]
            syntax: BTreeMap<NodeId, Option<NodeSyntax<'static>>>,
            #[serde(default)]
            options: crate::ParseOptions,
        }
        let stored = Stored::deserialize(deserializer)?;
        let mut document = Self {
            source: stored.source,
            nodes: stored.nodes,
            syntax: stored.syntax,
            trees: crate::bindings::Trees::default(),
            settled: false,
            reaches: Vec::new(),
            chained: Vec::new(),
            pinned: Vec::new(),
            options: stored.options,
        };
        document
            .validate_storage()
            .map_err(serde::de::Error::custom)?;
        relink(&mut document.nodes);
        let mut reaches = vec![0; document.nodes.len()];
        document.trees =
            crate::bindings::Trees::of_arena(&document.source, &document.nodes, |id| {
                reach_of_node(&document.nodes, &mut reaches, id);
            });
        document.reaches = reaches;
        Ok(document)
    }
}

#[cfg(any(debug_assertions, feature = "serde"))]
impl<S: AsRef<str>> Document<S> {
    // Validate the complete arena forest, including detached nodes: before public traversal can
    // observe deserialized links, and, in debug builds, after normalizing, which must leave a
    // valid tree (1.2). Each slot must be visited exactly once.
    fn validate_storage(&self) -> Result<(), StreamError> {
        if !matches!(
            self.nodes.first().map(|node| &node.kind),
            Some(EventKind::Start(Tag::Document { .. }))
        ) {
            return Err(StreamError::Unbalanced);
        }
        if self.nodes[0].parent.is_some() || self.nodes[0].next_sibling.is_some() {
            return Err(StreamError::Unbalanced);
        }
        let mut seen = alloc::vec![false;self.nodes.len()];
        let mut pending = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if node.parent.is_none() {
                if node.next_sibling.is_some() {
                    return Err(StreamError::Unbalanced);
                }
                pending.push((NodeId::new(index), None, crate::stream::Reach::default(), 0));
            }
        }
        // Each pending node comes with its parent and the containers above it that restrict what
        // is below them, as `Reach` and as the bits of the document's record of them, which edits
        // check against (`Document::reach`): where the document keeps one, as deserializing makes
        // it only after this, each node's must be its own with its parent's, as its links must
        // match.
        while let Some((id, parent, reach, above)) = pending.pop() {
            let node = self.node(id).ok_or(StreamError::InvalidRange)?;
            if seen[id.index()] || node.parent != parent {
                return Err(StreamError::Unbalanced);
            }
            seen[id.index()] = true;
            let bits = reach_of(&node.kind) | above;
            storable(&node.kind)?;
            Event {
                kind: borrow_kind(&node.kind),
                span: node.span.clone(),
            }
            .validate(Some(self.source()), Some(&self.options))?;
            let container = matches!(node.kind, EventKind::Start(_));
            if self.reaches.get(id.index()).is_some_and(|&cached| cached != bits)
                || matches!(node.kind, EventKind::End(_))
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
                if !reach.allows(&node.kind, Some(self.source())) {
                    return Err(StreamError::InvalidNesting);
                }
            }
            if let Some(next) = node.next_sibling {
                pending.push((next, parent, reach, above));
            }
            if let (Some(child), EventKind::Start(tag)) = (node.first_child, &node.kind) {
                let mut reach = reach;
                reach.enter(tag);
                pending.push((child, Some(id), reach, bits));
            }
        }
        if seen.iter().any(|visited| !*visited) {
            return Err(StreamError::Unbalanced);
        }
        for (&id, value) in &self.syntax {
            let node = self.node(id).ok_or(StreamError::InvalidRange)?;
            if let Some(value) = value {
                value.validate(&node.kind, self.source())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, NodeId};
    use crate::stream::{EventKind, StreamError, Tag, Text};
    use crate::ParseOptions;
    use alloc::borrow::ToOwned;

    // The values of a document built from the parser's own events are trusted as its output in
    // release builds and checked against the source in debug builds, where an invalid one, here
    // a range of the source that holds NUL, which no event checked without the source, is the
    // error it is from any other producer, which is checked in any build (#212).
    #[test]
    fn parsed_values_are_checked_in_debug_builds() {
        use crate::stream::{Event, TagKind};
        let build = |parsed: bool| {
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
            builder.build("a\0", parsed).map(|_| ())
        };
        assert!(matches!(build(false), Err(StreamError::InvalidValue)));
        #[cfg(debug_assertions)]
        assert!(matches!(build(true), Err(StreamError::InvalidValue)));
        #[cfg(not(debug_assertions))]
        assert!(build(true).is_ok());
    }

    // A rejected edit changes nothing at all, so a settled document stays settled, while an edit
    // that succeeds makes it unsettled.
    #[test]
    fn rejected_edits_keep_the_document_settled() {
        let mut document =
            Document::parse("[a]\n\n[a]: /1\n\n> q\n".to_owned(), &ParseOptions::gfm()).unwrap();
        let root = document.root();
        let paragraph = document.children(root).next().unwrap();
        let missing = NodeId::new(document.nodes.len());
        let definition = || EventKind::Definition {
            label: Text::Literal("a"),
            destination: Text::Literal("/2"),
            title: None,
        };
        assert!(document.settled);
        let rejected: [&dyn Fn(&mut Document) -> StreamError; 6] = [
            &|document| document.set_kind(paragraph, EventKind::Rule).unwrap_err(),
            &|document| document.append_child(root, definition()).unwrap_err(),
            &|document| document.detach(root).unwrap_err(),
            &|document| document.attach(root, root, None).unwrap_err(),
            &|document| document.extract_children(missing).unwrap_err(),
            &|document| {
                let replacement = document.clone();
                document
                    .replace_heading_section(missing, 0, &replacement, true, true)
                    .unwrap_err()
            },
        ];
        for edit in rejected {
            edit(&mut document);
            assert!(document.settled);
        }
        document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        assert!(!document.settled);
    }
}

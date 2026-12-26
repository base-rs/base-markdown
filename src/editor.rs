// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Edits in Markdown's terms, made in an editing session (`design/semantic-api.md`).
use crate::bindings::Table;
use crate::document::{Document, InsertOptions, Inserted, NodeId};
use crate::markdown::Options as MarkdownOptions;
use crate::message::Message;
use crate::node_syntax::NodeSyntax;
use crate::resolution::{Bindings, Resolution};
use crate::stream::{EventKind, StreamError, Tag};
use alloc::{borrow::Cow, string::String, vec::Vec};
use core::convert::TryFrom;
use core::ops::Range;

/// Why a semantic operation of an [`Editor`] changed nothing: a reason, in the form of the
/// writer's messages, and the node in the way, where there is one.
///
/// The message's `source` is `editor`, and its `rule_id` the kind of refusal: `no-phrasing`,
/// where the block is not a paragraph, heading or table cell; `empty-range`; `outside-range`,
/// where the range ends after the block's visible text; `nothing-visible`, where it holds only
/// whitespace, breaks and the brackets of references that nothing binds, which attention leaves
/// out; `end-inside`, where an end falls inside inline code, an autolink's text, an image,
/// inline HTML, a footnote call or a full reference's label, none of which has a spelling cut in
/// two, or, taking attention out, inside a full reference that nothing binds and that the
/// attention holds, with its brackets and label; and `code-language`, where the range covers
/// inline code with a language. Where the block would have no spelling, it is the writer's own
/// message, `unwritable-node`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Why.
    pub message: Message,
    /// The node in the way, where there is one.
    pub node: Option<NodeId>,
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.message.fmt(f)
    }
}

/// An editing session over a document, which [`Document::edit`] starts: it holds the document's
/// only mutable borrow, the [`MarkdownOptions`] that its edits are for, and the bindings of a
/// [`Resolution`], which it keeps valid across its edits, so that a loop of edits that read them
/// takes time linear in what it touches, not in the document each time round.
///
/// **Call [`Document::normalize`] once after editing**, before rendering the tree or saving its
/// Markdown. An edit leaves whether each list is loose as the tree records it, though it can take
/// the blank line that shows it, so until then the tree can render a list's paragraphs in `<p>`
/// where its Markdown reads back without.
///
/// ```
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let source = "- [a]: /u\n\n  *<div>* x\n";
/// let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
/// let list = document.children(document.root()).next().unwrap();
/// let item = document.children(list).next().unwrap();
/// let paragraph = document.children(item).last().unwrap();
/// let mut editor = document.edit(MarkdownOptions::default());
/// editor.unemphasize(paragraph, 0..1).unwrap();
/// drop(editor);
/// let render = |document: &Document<&str>| {
///     let mut html = String::new();
///     document.render_html(&Default::default(), &mut html).unwrap();
///     html
/// };
/// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "- [a]: /u\n      <div> x\n");
/// assert!(render(&document).contains("<p>"));
/// document.normalize();
/// assert!(!render(&document).contains("<p>"));
/// ```
///
/// It offers the tree's edits, which forward to the document's, with their checks and errors.
/// One that adds a node, or sets a kind or text, where no definition or footnote definition is
/// among what it adds or changes, or becomes one, keeps the bindings, filing a new node in the
/// tree that holds its parent; every other one marks them, to be rebuilt, in one pass over the
/// arena, by the next read of them. So a batch of edits that change bindings, then a batch that
/// read them, cost one rebuild. Dropping the editor ends the borrow, and leaves the document
/// holding only data.
#[derive(Debug)]
pub struct Editor<'d, S = String> {
    document: &'d mut Document<S>,
    options: MarkdownOptions,
    bindings: Bindings,
    // Whether `bindings` are to be rebuilt before they are read, as they are before the first.
    stale: bool,
    // The tree in `bindings` with no definitions, if one has been added, in which an operation
    // files what it detaches.
    empty: Option<u32>,
}

impl<S: AsRef<str>> Document<S> {
    /// Start an editing session over the document, whose edits are for `options`, the options
    /// it will be written with. The session holds the document's mutable borrow, so nothing can
    /// edit, render or resolve the document past it while it lives; it lends the document, and a
    /// resolution, for reading. Its bindings are built when first read, in one pass over the
    /// arena.
    ///
    /// ```
    /// use base_markdown::stream::{EventKind, Tag, Text};
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let mut document = Document::parse("[a]\n\n[a]: /u\n", &ParseOptions::default()).unwrap();
    /// let root = document.root();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// let paragraph = editor.append_child(root, EventKind::Start(Tag::Paragraph)).unwrap();
    /// editor.append_child(paragraph, EventKind::Text(Text::Literal("b"))).unwrap();
    /// assert_eq!(editor.resolution().definition("a"), Some(editor.document().children(root).nth(2).unwrap()));
    /// drop(editor);
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "[a]\n\n[a]: /u\n\nb\n");
    /// ```
    ///
    /// While the session lives, the document cannot be edited directly:
    ///
    /// ```compile_fail
    /// use base_markdown::stream::{EventKind, Tag};
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let mut document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let root = document.root();
    /// let block = document.children(root).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// document.append_child(root, EventKind::Start(Tag::Paragraph)).unwrap();
    /// editor.emphasize(block, 0..1).unwrap();
    /// ```
    ///
    /// nor rendered:
    ///
    /// ```compile_fail
    /// use base_markdown::{CompileOptions, Document, MarkdownOptions, ParseOptions};
    ///
    /// let mut document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let block = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// let mut html = String::new();
    /// document.render_html(&CompileOptions::default(), &mut html).unwrap();
    /// editor.emphasize(block, 0..1).unwrap();
    /// ```
    pub fn edit(&mut self, options: MarkdownOptions) -> Editor<'_, S> {
        Editor {
            document: self,
            options,
            bindings: Bindings::default(),
            stale: true,
            empty: None,
        }
    }
}

// Whether `kind` is a definition or footnote definition, which a tree's bindings file.
fn defines(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}

impl<S: AsRef<str>> Editor<'_, S> {
    /// The options that the session's edits are for.
    pub fn options(&self) -> &MarkdownOptions {
        &self.options
    }

    /// The document, for reading.
    pub fn document(&self) -> &Document<S> {
        self.document
    }

    /// A resolution of the document over the session's bindings, rebuilt first if an edit has
    /// marked them, which gives what [`Document::resolve`] would.
    pub fn resolution(&mut self) -> Resolution<'_, S> {
        self.refresh();
        Resolution::with(self.document, Cow::Borrowed(&self.bindings))
    }

    // Rebuild the bindings if an edit marked them.
    fn refresh(&mut self) {
        if self.stale {
            self.bindings = Bindings::new(self.document);
            self.stale = false;
            self.empty = None;
        }
    }

    /// Emphasize the characters `range` of the visible text of `block`, a paragraph, heading or
    /// table cell, so that they render inside `<em>`, or refuse, changing nothing.
    ///
    /// Call [`Document::normalize`] after editing, before rendering the tree or saving its Markdown:
    /// until then the two can differ in the spacing of a list, which an operation leaves as it is
    /// recorded.
    ///
    /// A range is in characters, Unicode scalar values, of the block's visible text, what it
    /// renders as characters, in document order: each character of text and of inline code's
    /// value counts as one, and so does a soft or hard break. A task item's checkbox is the
    /// item's, not visible text of its paragraph. A reference that nothing binds, in the
    /// session's bindings, renders as its text, so its brackets count, `[` or `![` before its
    /// children and what follows them, with a full reference's label. A full reference's brackets
    /// and label are syntax, which stays outside the emphasis, so a range across one is split
    /// there, as at a link's edge. A shortcut or collapsed reference's label is its text, so
    /// emphasis holds it whole or not at all: a range that covers it, brackets included, wraps it
    /// whole, as `Use the [x] flag.` emphasized becomes `*Use the [x] flag.*`, and a range with an
    /// end inside it is refused. A bound reference, or a link with a destination of its own,
    /// shows only its children. An
    /// image, bound or with a destination of its own, and inline HTML count as one character
    /// each, as an editor counts an embedded object. A footnote call that nothing binds, or one
    /// inside a link, which renders as its text, counts as that text, `[^x]`; a bound one
    /// elsewhere, which renders a number, counts as one character, which is an open proposal
    /// (`design/semantic-api.md`). An end inside a grapheme cluster is accepted.
    ///
    /// Emphasis is a style of characters, and the tree decides how many nodes it takes: a link
    /// holds emphasis rather than emphasis a link, so `a [b c](u) d` with `b c d` emphasized
    /// becomes `a [*b c*](u) *d*`. It merges rather than nests, by the rules that
    /// [`Document::normalize`] has for phrasing, which run on the block, so emphasizing `b` of
    /// `*a*b*c*` gives `*abc*`, and whitespace at the edges of each span is left outside it. A
    /// normalized block changes only inside the range. A block that is not normalized has its
    /// phrasing normalized too, which changes its form, not which characters outside the range
    /// have attention, but for whitespace and breaks that move out of attention's edges: adjacent
    /// attention of a kind merges, so `*a*_b_ x` with `x` emphasized gives `*ab* *x*`, and
    /// attention nested in attention of its kind is unwrapped; a shortcut that nothing binds
    /// directly before a link or footnote call, anywhere in the block, becomes text, which
    /// renders the same, as [`Document::normalize`] makes it; and what no Markdown reads back as
    /// is removed, empty nodes and breaks at the block's edges.
    /// Inline code that the range covers whole is emphasized as a unit, but for code with a
    /// language. The block that this changes is written under the session's options in its
    /// place, as its container writes it after what comes before it, and put back as it was where
    /// it has no spelling there, so it has one, and the attached tree of a normalized
    /// document stays normalized, but for the spacing of its lists, which an operation leaves as
    /// they record it; the block's old children, which it detaches, stay as they were.
    /// The block's children are new nodes; its old ones are detached. Emphasis changes no
    /// binding, so the session's bindings stay valid.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let mut document = Document::parse("a [b c](u) d\n", &ParseOptions::default()).unwrap();
    /// let block = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// editor.emphasize(block, 2..7).unwrap();
    /// let refusal = editor.emphasize(block, 0..0).unwrap_err();
    /// assert_eq!(refusal.message.rule_id, "empty-range");
    /// drop(editor);
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a [*b c*](u) *d*\n");
    /// ```
    ///
    /// # Errors
    /// A [`Refusal`] of a kind it lists, each changing nothing.
    pub fn emphasize(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, false), &Tag::Emphasis)
    }

    /// Make the characters `range` of the visible text of `block` strong, as
    /// [`Editor::emphasize`] emphasizes them; as there, call [`Document::normalize`]
    /// after editing.
    ///
    /// # Errors
    /// As [`Editor::emphasize`].
    pub fn strong(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, false), &Tag::Strong)
    }

    /// Strike the characters `range` of the visible text of `block` through, as
    /// [`Editor::emphasize`] emphasizes them; as there, call [`Document::normalize`]
    /// after editing.
    ///
    /// # Errors
    /// As [`Editor::emphasize`].
    pub fn strike(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, false), &Tag::Delete)
    }

    /// Take the characters `range` of the visible text of `block` out of emphasis, so that they
    /// render outside `<em>`, keeping it on the characters around them, or refuse, changing
    /// nothing. The inverse of [`Editor::emphasize`], with its coordinates and refusals, and its
    /// merge: a node of emphasis that holds characters of the range is unwrapped, and what it
    /// holds outside the range is wrapped again, so `*a b c*` with `b` unemphasized becomes
    /// `*a* b *c*`, whitespace at the new edges of a span being left outside it, wherever they
    /// are: a span cut at a link that the range cuts ends before the link, so
    /// `*[a  b](/ab) [x y z](/u)*` with `z` unemphasized becomes `*[a  b](/ab)* [*x y* z](/u)`.
    /// A range need not be emphasized, and may be whitespace or cover inline code with a
    /// language, which taking attention out of leaves spelled.
    ///
    /// Call [`Document::normalize`] after editing, before rendering the tree or saving its Markdown:
    /// until then the two can differ in the spacing of a list, which an operation leaves as it is
    /// recorded.
    ///
    /// It can change how the block's first line starts, as `*<div>* a` becomes `<div> a`, which
    /// starts an HTML block where a block starts, as inline HTML of any of kinds 1 to 7 can: so
    /// the block is checked in its place, as its container writes it after what comes before it,
    /// where it has a spelling on the line after a definition, which it continues, or after a
    /// task item's checkbox. Text that would start
    /// another block, as `*1.* a` becomes `1. a`, is escaped by the writer. A block that comes to
    /// continue a definition loses the blank line between them, which can leave its list to read
    /// back tight: the tree records so once [`Document::normalize`] is called.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let mut document = Document::parse("*a b c*\n", &ParseOptions::default()).unwrap();
    /// let block = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// editor.unemphasize(block, 2..3).unwrap();
    /// drop(editor);
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "*a* b *c*\n");
    /// ```
    ///
    /// # Errors
    /// A [`Refusal`] of a kind [`Editor::emphasize`] lists, but `nothing-visible` and
    /// `code-language`, or one of its own, each changing nothing: `in-label` where the range
    /// holds emphasis inside a shortcut or collapsed reference that nothing binds, whose label is
    /// its text. A block that has no spelling in its place is refused with the writer's message.
    pub fn unemphasize(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, true), &Tag::Emphasis)
    }

    /// Take the characters `range` of the visible text of `block` out of strong, as
    /// [`Editor::unemphasize`] takes them out of emphasis; as there, call
    /// [`Document::normalize`] after editing.
    ///
    /// # Errors
    /// As [`Editor::unemphasize`].
    pub fn unstrong(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, true), &Tag::Strong)
    }

    /// Take the characters `range` of the visible text of `block` out of strikethrough, as
    /// [`Editor::unemphasize`] takes them out of emphasis; as there, call
    /// [`Document::normalize`] after editing.
    ///
    /// # Errors
    /// As [`Editor::unemphasize`].
    pub fn unstrike(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, true), &Tag::Delete)
    }

    // Wrap the range in attention of `kind`, and keep the bindings: the block's subtree in the
    // tree that holds it, and what the operation detached, its old children and what merging
    // left over, in a tree with no definitions, as phrasing holds none.
    fn attend(
        &mut self,
        block: NodeId,
        range: (Range<usize>, bool),
        kind: &Tag<'static>,
    ) -> Result<(), Refusal> {
        self.refresh();
        let lookup = match self.document.node(block) {
            Some(_) => self.bindings.lookup(block),
            None => crate::bindings::Lookup::Owned(alloc::boxed::Box::default()),
        };
        let old = self
            .document
            .attend(block, range, kind, lookup, &self.options)?;
        let empty = if let Some(empty) = self.empty {
            empty
        } else {
            let empty = u32::try_from(self.bindings.tables.len())
                .expect("an arena holds fewer trees than u32::MAX");
            self.bindings.tables.push(Table::default());
            self.empty = Some(empty);
            empty
        };
        let trees = &mut self.bindings.trees;
        trees.resize(self.document.arena().len(), empty);
        for &child in &old {
            for id in self.document.descendants(child) {
                trees[id.index()] = empty;
            }
        }
        let tree = trees[block.index()];
        for id in self.document.descendants(block) {
            trees[id.index()] = tree;
        }
        Ok(())
    }

    // Keep the bindings after an edit that changed none: file each node it added in the tree
    // that holds its parent, which an earlier slot holds, as an edit adds a node after its parent.
    fn keep(&mut self) {
        if self.stale {
            return;
        }
        let nodes = self.document.arena();
        for node in nodes.slots_from(self.bindings.trees.len()) {
            let node = node.expect("an edit adds no freed node");
            let parent = node.parent().expect("an edit adds a node to a parent");
            let tree = self.bindings.trees[parent.index()];
            self.bindings.trees.push(tree);
        }
    }

    // Mark the bindings to be rebuilt where `result` is of an edit that changed something.
    fn mark<T>(&mut self, result: Result<T, StreamError>) -> Result<T, StreamError> {
        self.stale |= result.is_ok();
        result
    }

    /// [`Document::append_child`], keeping the bindings unless `kind` is a definition or
    /// footnote definition.
    ///
    /// # Errors
    /// As [`Document::append_child`]'s, each changing nothing.
    pub fn append_child(
        &mut self,
        parent: NodeId,
        kind: EventKind<'static>,
    ) -> Result<NodeId, StreamError> {
        if defines(&kind) {
            let result = self.document.append_child(parent, kind);
            return self.mark(result);
        }
        let id = self.document.append_child(parent, kind)?;
        self.keep();
        Ok(id)
    }

    /// [`Document::set_kind`], keeping the bindings unless the node is a definition or footnote
    /// definition. A node cannot change from one kind to another, so it is one after exactly when
    /// it was one before.
    ///
    /// # Errors
    /// As [`Document::set_kind`]'s, each changing nothing.
    pub fn set_kind(&mut self, id: NodeId, kind: EventKind<'static>) -> Result<(), StreamError> {
        if defines(&kind) {
            let result = self.document.set_kind(id, kind);
            return self.mark(result);
        }
        self.document.set_kind(id, kind)
    }

    /// [`Document::set_text`], which sets text or a soft break, so keeps the bindings.
    ///
    /// # Errors
    /// As [`Document::set_text`]'s, each changing nothing.
    pub fn set_text(&mut self, id: NodeId, value: impl Into<String>) -> Result<(), StreamError> {
        self.document.set_text(id, value)
    }

    /// [`Document::set_syntax`], which changes no kind, so keeps the bindings.
    ///
    /// # Errors
    /// As [`Document::set_syntax`]'s, each changing nothing.
    pub fn set_syntax(
        &mut self,
        id: NodeId,
        syntax: Option<NodeSyntax<'static>>,
    ) -> Result<(), StreamError> {
        self.document.set_syntax(id, syntax)
    }

    /// [`Document::detach`], marking the bindings, as the subtree becomes a tree of its own.
    ///
    /// # Errors
    /// As [`Document::detach`]'s, each changing nothing.
    pub fn detach(&mut self, id: NodeId) -> Result<(), StreamError> {
        let result = self.document.detach(id);
        self.mark(result)
    }

    /// [`Document::attach`], marking the bindings, as the subtree joins another tree.
    ///
    /// # Errors
    /// As [`Document::attach`]'s, each changing nothing.
    pub fn attach(
        &mut self,
        parent: NodeId,
        id: NodeId,
        before: Option<NodeId>,
    ) -> Result<(), StreamError> {
        let result = self.document.attach(parent, id, before);
        self.mark(result)
    }

    /// [`Document::extract_children`], marking the bindings, as each child becomes a tree of its
    /// own.
    ///
    /// # Errors
    /// As [`Document::extract_children`]'s, each changing nothing.
    pub fn extract_children(&mut self, parent: NodeId) -> Result<Vec<NodeId>, StreamError> {
        let result = self.document.extract_children(parent);
        self.mark(result)
    }

    /// [`Document::insert_from`], marking the bindings, as what it copies can hold definitions.
    ///
    /// # Errors
    /// As [`Document::insert_from`]'s, each changing nothing.
    pub fn insert_from<T: AsRef<str>>(
        &mut self,
        parent: NodeId,
        after: Option<NodeId>,
        source: &Document<T>,
        nodes: impl IntoIterator<Item = NodeId>,
        options: &InsertOptions,
    ) -> Result<Inserted, StreamError> {
        let result = self
            .document
            .insert_from(parent, after, source, nodes, options);
        self.mark(result)
    }

    /// [`Document::replace_heading_section`], marking the bindings, as what it removes and copies
    /// can hold definitions.
    ///
    /// # Errors
    /// As [`Document::replace_heading_section`]'s, each changing nothing.
    pub fn replace_heading_section<T: AsRef<str>>(
        &mut self,
        parent: NodeId,
        heading_index: usize,
        replacement: &Document<T>,
        replace_heading: bool,
        remove_subsections: bool,
    ) -> Result<bool, StreamError> {
        let result = self.document.replace_heading_section(
            parent,
            heading_index,
            replacement,
            replace_heading,
            remove_subsections,
        );
        self.mark(result)
    }

    /// [`Document::set_parse_options`], marking the bindings.
    ///
    /// # Errors
    /// As [`Document::set_parse_options`]'s, each changing nothing.
    pub fn set_parse_options(&mut self, options: crate::ParseOptions) -> Result<(), StreamError> {
        let result = self.document.set_parse_options(options);
        self.mark(result)
    }

    /// [`Document::normalize`], marking the bindings, as it frees what it removes and makes
    /// each unbound reference text.
    pub fn normalize(&mut self) {
        self.document.normalize();
        self.stale = true;
    }
}

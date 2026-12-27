// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Edits in Markdown's terms, made in an editing session (`design/semantic-api.md`).
use crate::bindings::Table;
use crate::document::{
    Children, Descendants, Document, DocumentEvents, InsertOptions, Inserted, Node, NodeId,
};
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

/// An editing session over a document, which [`Document::edit`] starts: it owns the document,
/// the [`MarkdownOptions`] that its edits are for, and the bindings of a [`Resolution`], which it
/// keeps valid across its edits, so that a loop of edits that read them takes time linear in what
/// it touches, not in the document each time round.
///
/// **[`Editor::commit`] ends the session**, and gives the document back, settled: it frees every
/// tree that the session left detached, and normalizes the document's tree, so that it renders as
/// its Markdown reads back. An edit leaves whether each list is loose as the tree records it,
/// though it can take the blank line that shows it, so until the commit the tree can render a
/// list's paragraphs in `<p>` where its Markdown reads back without. Dropping the editor drops the
/// document.
///
/// ```
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let source = "- [a]: /u\n\n  *<div>* x\n";
/// let document = Document::parse(source, &ParseOptions::default()).unwrap();
/// let list = document.children(document.root()).next().unwrap();
/// let item = document.children(list).next().unwrap();
/// let paragraph = document.children(item).last().unwrap();
/// let mut editor = document.edit(MarkdownOptions::default());
/// editor.unemphasize(paragraph, 0..1).unwrap();
/// let mut html = String::new();
/// editor.view().render_html(&Default::default(), &mut html).unwrap();
/// assert!(html.contains("<p>"));
/// let document = editor.commit();
/// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "- [a]: /u\n      <div> x\n");
/// let mut html = String::new();
/// document.render_html(&Default::default(), &mut html).unwrap();
/// assert!(!html.contains("<p>"));
/// ```
///
/// It offers the tree's edits, which forward to the document's, with their checks and errors.
/// One that adds a node, or sets a kind or text, where no definition or footnote definition is
/// among what it adds or changes, or becomes one, keeps the bindings, filing a new node in the
/// tree that holds its parent; every other one marks them, to be rebuilt, in one pass over the
/// arena, by the next read of them. So a batch of edits that change bindings, then a batch that
/// read them, cost one rebuild.
#[derive(Debug)]
pub struct Editor<S = String> {
    document: Document<S>,
    options: MarkdownOptions,
    bindings: Bindings,
    // Whether `bindings` are to be rebuilt before they are read, as they are before the first.
    stale: bool,
    // The tree in `bindings` with no definitions, if one has been added, in which an operation
    // files what it detaches.
    empty: Option<u32>,
    // The arena's length when the session opened: the nodes from there on are the session's.
    opened: usize,
    // Whether an edit has changed the document, so that the commit settles it.
    changed: bool,
}

impl<S: AsRef<str>> Document<S> {
    /// Start an editing session over the document, whose edits are for `options`, the options
    /// it will be written with. The session owns the document, which moves into it without being
    /// copied, so nothing edits, renders or writes it past the session: it lends a read view of
    /// it, and a resolution through that view, and [`Editor::commit`] gives it back. Opening a
    /// session builds nothing; its bindings are built when first read, in one pass over the
    /// arena.
    ///
    /// ```
    /// use base_markdown::stream::{EventKind, Tag, Text};
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("[a]\n\n[a]: /u\n", &ParseOptions::default()).unwrap();
    /// let root = document.root();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// let paragraph = editor.append_child(root, EventKind::Start(Tag::Paragraph)).unwrap();
    /// editor.append_child(paragraph, EventKind::Text(Text::Literal("b"))).unwrap();
    /// assert_eq!(editor.resolution().definition("a"), Some(editor.view().children(root).nth(2).unwrap()));
    /// let document = editor.commit();
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "[a]\n\n[a]: /u\n\nb\n");
    /// ```
    ///
    /// The document moves into the session, so it cannot be used past it:
    ///
    /// ```compile_fail,E0382
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let block = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// editor.emphasize(block, 0..1).unwrap();
    /// let mut html = String::new();
    /// document.render_html(&Default::default(), &mut html).unwrap();
    /// ```
    ///
    /// ```compile_fail,E0382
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
    /// Its view gives no `Document` to clone:
    ///
    /// ```compile_fail,E0308
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let editor = document.edit(MarkdownOptions::default());
    /// let copy: Document<&str> = editor.view().clone();
    /// ```
    ///
    /// nor one to write as Markdown, and neither does its resolution:
    ///
    /// ```compile_fail,E0308
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let editor = document.edit(MarkdownOptions::default());
    /// base_markdown::to_markdown(&editor.view()).unwrap();
    /// ```
    ///
    /// ```compile_fail,E0599
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// let resolution = editor.resolution();
    /// base_markdown::to_markdown(resolution.document()).unwrap();
    /// ```
    ///
    /// ```compile_fail,E0308
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// let root = editor.view().root();
    /// let resolution = editor.resolution();
    /// base_markdown::to_markdown_node(&resolution, root, &MarkdownOptions::default()).unwrap();
    /// ```
    pub fn edit(mut self, options: MarkdownOptions) -> Editor<S> {
        let opened = self.open_session();
        Editor {
            document: self,
            options,
            bindings: Bindings::default(),
            stale: true,
            empty: None,
            opened,
            changed: false,
        }
    }
}

/// A read of the document that an [`Editor`] owns, which [`Editor::view`] lends: the tree, its
/// spellings and source, its events and HTML. It gives no [`Document`], so the session's tree,
/// which only its commit settles, is neither cloned out of the session nor written as Markdown,
/// which only a settled document is (`design/spelling.md`, *Reading during a session*). Each read
/// is the document's of the same name. Its events are the tree's, which an [`AstBuilder`] can
/// build into a document of their own, as it builds any stream's, until
/// [`AstBuilder::finish`] gives an [`Editor`] (`design/spelling.md`, *Order*).
///
/// [`AstBuilder`]: crate::AstBuilder
/// [`AstBuilder::finish`]: crate::AstBuilder::finish
pub struct View<'a, S = String> {
    document: &'a Document<S>,
}

impl<S> Clone for View<'_, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for View<'_, S> {}

impl<S> core::fmt::Debug for View<'_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_struct("View").finish_non_exhaustive()
    }
}

impl<'a, S: AsRef<str>> View<'a, S> {
    /// [`Document::root`].
    pub fn root(&self) -> NodeId {
        self.document.root()
    }

    /// [`Document::node`].
    pub fn node(&self, id: NodeId) -> Option<&'a Node> {
        self.document.node(id)
    }

    /// [`Document::children`].
    pub fn children(&self, id: NodeId) -> Children<'a> {
        self.document.children(id)
    }

    /// [`Document::descendants`].
    pub fn descendants(&self, id: NodeId) -> Descendants<'a> {
        self.document.descendants(id)
    }

    /// [`Document::syntax`].
    pub fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'a>> {
        self.document.syntax(id)
    }

    /// [`Document::source`].
    pub fn source(&self) -> &'a str {
        self.document.source()
    }

    /// [`Document::parse_options`].
    pub fn parse_options(&self) -> &'a crate::ParseOptions {
        self.document.parse_options()
    }

    /// [`Document::frontmatter`].
    pub fn frontmatter(&self) -> Option<&'a str> {
        self.document.frontmatter()
    }

    /// [`Document::events`].
    pub fn events(&self) -> DocumentEvents<'a, S> {
        self.document.events()
    }

    /// [`Document::render_html`]: the session's tree, which renders as its Markdown reads back
    /// only once committed.
    ///
    /// # Errors
    /// As [`Document::render_html`]'s.
    pub fn render_html(
        &self,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        self.document.render_html(options, output)
    }

    /// [`Document::heading_section_last`].
    pub fn heading_section_last(&self, heading: NodeId, subsections: bool) -> Option<NodeId> {
        self.document.heading_section_last(heading, subsections)
    }

    /// A resolution of the document as it is, which builds its own bindings, in one pass over the
    /// arena, as [`Document::resolve`] does, where [`Editor::resolution`] keeps the session's.
    pub fn resolve(&self) -> ViewResolution<'a, S> {
        ViewResolution {
            resolution: self.document.resolve(),
        }
    }

    /// [`Document::slots`], for tests and measurements.
    #[doc(hidden)]
    pub fn slots(&self) -> impl ExactSizeIterator<Item = Option<&'a Node>> + 'a {
        self.document.slots()
    }
}

/// A resolution of the document that an [`Editor`] owns, over the session's bindings, which
/// [`Editor::resolution`] lends: what [`Resolution`] gives but the document and its Markdown,
/// so that it hands out no unsettled tree, as [`View`] does not (open question 10 of
/// `design/spelling.md`). Each query is the resolution's of the same name.
#[derive(Debug)]
pub struct ViewResolution<'a, S = String> {
    resolution: Resolution<'a, S>,
}

impl<'a, S: AsRef<str>> ViewResolution<'a, S> {
    /// The view of the document that this resolves.
    pub fn view(&self) -> View<'a, S> {
        View {
            document: self.resolution.document(),
        }
    }

    /// [`Resolution::definition`].
    pub fn definition(&self, label: &str) -> Option<NodeId> {
        self.resolution.definition(label)
    }

    /// [`Resolution::footnote_definition`].
    pub fn footnote_definition(&self, identifier: &str) -> Option<NodeId> {
        self.resolution.footnote_definition(identifier)
    }

    /// [`Resolution::destination`].
    pub fn destination(&self, id: NodeId) -> Option<(&'a str, Option<&'a str>)> {
        self.resolution.destination(id)
    }

    /// [`Resolution::subtree_events`].
    pub fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, S> {
        self.resolution.subtree_events(id)
    }

    /// [`Resolution::text_content`].
    pub fn text_content(&self, id: NodeId) -> String {
        self.resolution.text_content(id)
    }

    /// [`Resolution::headings`].
    pub fn headings(&self, options: &crate::HeadingOptions) -> Vec<crate::HeadingEntry> {
        self.resolution.headings(options)
    }

    /// [`Resolution::render_html`].
    ///
    /// # Errors
    /// As [`Resolution::render_html`]'s.
    pub fn render_html(
        &self,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        self.resolution.render_html(options, output)
    }

    /// [`Resolution::render_node`].
    ///
    /// # Errors
    /// As [`Resolution::render_node`]'s.
    pub fn render_node(
        &self,
        id: NodeId,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        self.resolution.render_node(id, options, output)
    }

    /// [`Resolution::parse_children`], whose fragment is read in its parent's context and is not
    /// settled on its own (`design/spelling.md`, *Step 1.5*).
    ///
    /// # Errors
    /// As [`Resolution::parse_children`]'s.
    pub fn parse_children(
        &self,
        parent: NodeId,
        markdown: &str,
    ) -> Result<Document<String>, StreamError> {
        self.resolution.parse_children(parent, markdown)
    }
}

// Whether `kind` is a definition or footnote definition, which a tree's bindings file.
fn defines(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}

impl<S: AsRef<str>> Editor<S> {
    /// The options that the session's edits are for.
    pub fn options(&self) -> &MarkdownOptions {
        &self.options
    }

    /// The document, for reading.
    pub fn view(&self) -> View<'_, S> {
        View {
            document: &self.document,
        }
    }

    /// A resolution of the document over the session's bindings, rebuilt first if an edit has
    /// marked them, which gives what [`Document::resolve`] would.
    pub fn resolution(&mut self) -> ViewResolution<'_, S> {
        self.refresh();
        ViewResolution {
            resolution: Resolution::with(&self.document, Cow::Borrowed(&self.bindings)),
        }
    }

    /// End the session and give the document back, settled. Every tree that the session left
    /// detached, which an edit detached or made, as the old children that an operation of
    /// attention replaces, is freed, so its nodes' IDs are refused by every call that takes an ID,
    /// as those of the nodes that normalizing removes are; then the document's tree is normalized
    /// ([`Document::normalize`]), so that it renders as its Markdown reads back. A session in
    /// which no edit succeeded, each refused or, as `replace_heading_section` giving `false`,
    /// reporting that it changed nothing, gives the document back as it was; one that succeeded
    /// counts as a change, though it may leave the tree as it was. A tree that edits of the
    /// document detached before the session is not the session's, and stays, with what the
    /// session moved or made into it, though a subtree that the session unlinked from it is
    /// freed. It takes time linear in the document's tree and the session's own
    /// edits, never in the arena: a freed node keeps its slot, so the arena still grows by each
    /// session's garbage, which a long-lived editor gets back by writing the document and parsing
    /// it again, with new IDs.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n\nb\n", &ParseOptions::default()).unwrap();
    /// let first = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// editor.detach(first).unwrap();
    /// let document = editor.commit();
    /// assert!(document.node(first).is_none());
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "b\n");
    /// ```
    pub fn commit(mut self) -> Document<S> {
        self.document.commit_session(self.opened, self.changed);
        self.document
    }

    // End the session without committing it, so the random edit sweeps go on editing a tree that
    // is not normalized.
    #[cfg(test)]
    pub(crate) fn end(mut self) -> Document<S> {
        self.document.commit_session(self.opened, false);
        self.document
    }

    // Rebuild the bindings if an edit marked them.
    fn refresh(&mut self) {
        if self.stale {
            self.bindings = Bindings::new(&self.document);
            self.stale = false;
            self.empty = None;
        }
    }

    // Note that `result`, of an edit, changed the document where it is `Ok`.
    fn changed<T, E>(&mut self, result: Result<T, E>) -> Result<T, E> {
        self.changed |= result.is_ok();
        result
    }

    /// Emphasize the characters `range` of the visible text of `block`, a paragraph, heading or
    /// table cell, so that they render inside `<em>`, or refuse, changing nothing.
    ///
    /// Until [`Editor::commit`], the session's tree can render otherwise than its Markdown reads
    /// back in the spacing of a list, which an operation leaves as it is recorded.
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
    /// they record it; the block's old children, which it detaches, stay as they were until the
    /// commit frees them.
    /// The block's children are new nodes; its old ones are detached. Emphasis changes no
    /// binding, so the session's bindings stay valid.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a [b c](u) d\n", &ParseOptions::default()).unwrap();
    /// let block = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// editor.emphasize(block, 2..7).unwrap();
    /// let refusal = editor.emphasize(block, 0..0).unwrap_err();
    /// assert_eq!(refusal.message.rule_id, "empty-range");
    /// let document = editor.commit();
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a [*b c*](u) *d*\n");
    /// ```
    ///
    /// # Errors
    /// A [`Refusal`] of a kind it lists, each changing nothing.
    pub fn emphasize(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, false), &Tag::Emphasis)
    }

    /// Make the characters `range` of the visible text of `block` strong, as
    /// [`Editor::emphasize`] emphasizes them.
    ///
    /// # Errors
    /// As [`Editor::emphasize`].
    pub fn strong(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, false), &Tag::Strong)
    }

    /// Strike the characters `range` of the visible text of `block` through, as
    /// [`Editor::emphasize`] emphasizes them.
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
    /// Until [`Editor::commit`], the session's tree can render otherwise than its Markdown reads
    /// back in the spacing of a list, which an operation leaves as it is recorded.
    ///
    /// It can change how the block's first line starts, as `*<div>* a` becomes `<div> a`, which
    /// starts an HTML block where a block starts, as inline HTML of any of kinds 1 to 7 can: so
    /// the block is checked in its place, as its container writes it after what comes before it,
    /// where it has a spelling on the line after a definition, which it continues, or after a
    /// task item's checkbox. Text that would start
    /// another block, as `*1.* a` becomes `1. a`, is escaped by the writer. A block that comes to
    /// continue a definition loses the blank line between them, which can leave its list to read
    /// back tight: the tree records so once the session is committed.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("*a b c*\n", &ParseOptions::default()).unwrap();
    /// let block = document.children(document.root()).next().unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// editor.unemphasize(block, 2..3).unwrap();
    /// let document = editor.commit();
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
    /// [`Editor::unemphasize`] takes them out of emphasis.
    ///
    /// # Errors
    /// As [`Editor::unemphasize`].
    pub fn unstrong(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal> {
        self.attend(block, (range, true), &Tag::Strong)
    }

    /// Take the characters `range` of the visible text of `block` out of strikethrough, as
    /// [`Editor::unemphasize`] takes them out of emphasis.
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
        self.changed = true;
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
        self.changed(result)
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
        self.changed = true;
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
        let result = self.document.set_kind(id, kind);
        self.changed(result)
    }

    /// [`Document::set_text`], which sets text or a soft break, so keeps the bindings.
    ///
    /// # Errors
    /// As [`Document::set_text`]'s, each changing nothing.
    pub fn set_text(&mut self, id: NodeId, value: impl Into<String>) -> Result<(), StreamError> {
        let result = self.document.set_text(id, value);
        self.changed(result)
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
        let result = self.document.set_syntax(id, syntax);
        self.changed(result)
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
    /// can hold definitions, where it replaces a section: one that gives `false` changes nothing,
    /// so the commit does not count it.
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
        if matches!(result, Ok(false)) {
            return result;
        }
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
    /// each unbound reference text. It frees only what it removes: the trees that the session's
    /// edits left detached stay until the commit, which frees them.
    pub fn normalize(&mut self) {
        self.document.normalize_in_session();
        self.stale = true;
        self.changed = true;
    }
}

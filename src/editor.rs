// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Edits in Markdown's terms, made in an editing session (`design/semantic-api.md`).
use crate::document::{Document, DocumentEvents, InsertOptions, Inserted, Node, NodeId, NodeIndex};
use crate::markdown::Options as MarkdownOptions;
use crate::message::Message;
use crate::node_ref::{Brand, Committed, NodeRef, Session};
use crate::node_syntax::NodeSyntax;
use crate::resolution::{Bindings, Resolution};
use crate::stream::{EventKind, StreamError, Tag};
use alloc::{borrow::Cow, string::String, vec::Vec};
use core::{marker::PhantomData, ops::Range};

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
pub struct Refusal<'id> {
    /// Why.
    pub message: Message,
    /// The node in the way, where there is one.
    pub node: Option<NodeId<'id>>,
}

impl core::fmt::Display for Refusal<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.message.fmt(f)
    }
}

/// Why an editing session gave up: a refused edit's message, or an edit's [`StreamError`], which
/// `?` converts each into in the closure of [`Document::edit`]. It holds no ID of the session, so a
/// caller who needs the node that a [`Refusal`] names reads it before `?`.
#[derive(Debug)]
pub enum EditFailure {
    /// An edit was refused, for this reason ([`Refusal::message`]).
    Refused(Message),
    /// An edit failed.
    Stream(StreamError),
}

impl core::fmt::Display for EditFailure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Refused(message) => message.fmt(f),
            Self::Stream(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for EditFailure {}

impl From<Refusal<'_>> for EditFailure {
    fn from(refusal: Refusal<'_>) -> Self {
        Self::Refused(refusal.message)
    }
}

impl From<StreamError> for EditFailure {
    fn from(error: StreamError) -> Self {
        Self::Stream(error)
    }
}

/// An editing session over a document, which [`Document::edit`] starts: it owns the document,
/// the [`MarkdownOptions`] that its edits are for, and the bindings of a [`Resolution`], which it
/// keeps valid across its edits, so that a loop of edits that read them takes time linear in what
/// it touches, not in the document each time round.
///
/// **[`Editor::commit`] ends the session**, and gives the document back, settled: where an edit
/// succeeded since the session opened or since it last normalized it, it normalizes the document's
/// tree, so that it renders as its Markdown reads back, and numbers each of its nodes by its place
/// in document order, leaving behind every tree that the session left detached. An edit leaves
/// whether each list is loose as the tree records it, though it can take the blank line that
/// shows it, so until the commit the tree can render a list's paragraphs in `<p>` where its
/// Markdown reads back without. Dropping the editor drops the document.
///
/// ```
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let source = "- [a]: /u\n\n  *<div>* x\n";
/// let document = Document::parse(source, &ParseOptions::default()).unwrap();
/// let document = document.edit(MarkdownOptions::default(), |mut editor| {
///     let list = editor.view().root().first_child().unwrap();
///     let item = list.first_child().unwrap();
///     let paragraph = item.children().last().unwrap().id();
///     editor.unemphasize(paragraph, 0..1).unwrap();
///     let mut html = String::new();
///     editor.view().render_html(&Default::default(), &mut html).unwrap();
///     assert!(html.contains("<p>"));
///     editor.commit()
/// });
/// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "- [a]: /u\n      <div> x\n");
/// let mut html = String::new();
/// document.render_html(&Default::default(), &mut html).unwrap();
/// assert!(!html.contains("<p>"));
/// ```
///
/// It offers the tree's edits, the only ones a document has, each with its checks and errors.
/// One that adds a node, or sets a kind or text, where no definition or footnote definition is
/// among what it adds or changes, or becomes one, keeps the bindings, filing a new node in the
/// tree that holds its parent; every other one marks them, to be rebuilt by the next read of them,
/// in one walk of the document's tree and of each tree that the session left detached, never of
/// the arena. So a batch of edits that change bindings, then a batch that read them, cost one
/// rebuild.
#[derive(Debug)]
pub struct Editor<'id, S = String> {
    document: Document<S>,
    // The session's brand, which its IDs and its view's nodes carry (`Document::edit`).
    brand: Brand<'id>,
    options: MarkdownOptions,
    bindings: Bindings,
    // Whether `bindings` are to be rebuilt before they are read, as they are before the first.
    stale: bool,
    // Whether an edit has changed the document, so that the commit settles it.
    changed: bool,
    // Whether the document's tree is as `Editor::normalize` last left it, no edit having
    // succeeded since, so that the commit need not normalize it again: the interim `normalize`
    // alone, as settling, once it lands, is never skipped.
    normalized: bool,
}

impl<S: AsRef<str>> Document<S> {
    /// Run an editing session over the document, whose edits are for `options`, the options it will
    /// be written with, by giving the session's [`Editor`] to the closure `edit`, and return what
    /// the closure returns. The session owns the document, which moves into it without being
    /// copied, so nothing edits, renders or writes it past the session: it lends a read view of it,
    /// and a resolution through that view, and [`Editor::commit`] gives it back, for the closure to
    /// return. A closure that gives up returns without committing, and the document drops with the
    /// session. Opening a session builds nothing; its bindings are built when first read, in one
    /// walk of the document's tree and of each tree that the session has detached by then.
    ///
    /// ```
    /// use base_markdown::stream::{EventKind, Tag, Text};
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("[a]\n\n[a]: /u\n", &ParseOptions::default()).unwrap();
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let root = editor.view().root().id();
    ///     let paragraph = editor.append_child(root, EventKind::Start(Tag::Paragraph)).unwrap();
    ///     editor.append_child(paragraph, EventKind::Text(Text::Literal("b"))).unwrap();
    ///     let definition = editor.view().root().children().nth(2).unwrap().id();
    ///     let bound = editor.resolution().definition("a").map(|node| node.id());
    ///     assert_eq!(bound, Some(definition));
    ///     editor.commit()
    /// });
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "[a]\n\n[a]: /u\n\nb\n");
    /// ```
    ///
    /// A closure that returns `Result<_, EditFailure>` takes `?` on each edit, refused or failed:
    ///
    /// ```
    /// use base_markdown::{Document, EditFailure, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a b\n", &ParseOptions::default()).unwrap();
    /// let edited = |range| {
    ///     document.clone().edit(MarkdownOptions::default(), |mut editor| {
    ///         let paragraph = editor.view().root().first_child().unwrap().id();
    ///         editor.emphasize(paragraph, range)?;
    ///         editor.set_text(paragraph, "c")?;
    ///         Ok::<_, EditFailure>(editor.commit())
    ///     })
    /// };
    /// assert!(matches!(
    ///     edited(0..0),
    ///     Err(EditFailure::Refused(message)) if message.rule_id == "empty-range"
    /// ));
    /// assert!(matches!(edited(0..1), Err(EditFailure::Stream(_))));
    /// ```
    ///
    /// A session that spans calls, such as one that edits as messages come, runs its loop inside
    /// the closure, on a thread of its own (or a blocking task), which the calls send their edits
    /// to:
    ///
    /// ```
    /// use base_markdown::stream::{EventKind, Tag, Text};
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    /// use std::sync::mpsc;
    ///
    /// let document = Document::parse(String::from("a\n"), &ParseOptions::default()).unwrap();
    /// let (send, receive) = mpsc::channel::<String>();
    /// let session = std::thread::spawn(move || {
    ///     document.edit(MarkdownOptions::default(), |mut editor| {
    ///         // A paragraph of each message's text, until the sender is dropped.
    ///         for text in receive {
    ///             let root = editor.view().root().id();
    ///             let paragraph = editor.append_child(root, EventKind::Start(Tag::Paragraph));
    ///             let text = EventKind::Text(Text::Value(text.into()));
    ///             editor.append_child(paragraph.unwrap(), text).unwrap();
    ///         }
    ///         editor.commit()
    ///     })
    /// });
    /// for text in ["b", "c"] {
    ///     send.send(text.to_owned()).unwrap();
    /// }
    /// drop(send);
    /// let document = session.join().unwrap();
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a\n\nb\n\nc\n");
    /// ```
    ///
    /// The document moves into the session, so it cannot be used past it:
    ///
    /// ```compile_fail,E0382
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let block = editor.view().root().first_child().unwrap().id();
    ///     editor.emphasize(block, 0..1).unwrap();
    /// });
    /// let mut html = String::new();
    /// document.render_html(&Default::default(), &mut html).unwrap();
    /// ```
    ///
    /// An ID names a node of its session alone, so it cannot be held past the commit into another
    /// session, as the closure's brand, its lifetime `'id`, is each session's own (E0521):
    ///
    /// ```compile_fail,E0521
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let text = editor.view().root().first_child().unwrap().first_child().unwrap().id();
    ///     editor.set_text(text, "b").unwrap();
    ///     editor.commit().edit(MarkdownOptions::default(), |mut again| {
    ///         again.set_text(text, "c").unwrap();
    ///     });
    /// });
    /// ```
    pub fn edit<R>(
        self,
        options: MarkdownOptions,
        edit: impl for<'id> FnOnce(Editor<'id, S>) -> R,
    ) -> R {
        edit(self.session(options))
    }

    // The session that `edit` gives its closure, and `Editor::built` its own, opened apart from the
    // closure, so that its code is generic over the text type alone, not over each closure.
    fn session<'id>(mut self, options: MarkdownOptions) -> Editor<'id, S> {
        self.open_session();
        Editor {
            document: self,
            brand: PhantomData,
            options,
            bindings: Bindings::default(),
            stale: true,
            changed: false,
            normalized: false,
        }
    }
}

/// A read of the document that an [`Editor`] owns, which [`Editor::view`] lends: the tree, its
/// spellings and source, its events and HTML. It gives no [`Document`], so the session's tree,
/// which only its commit settles, is neither cloned out of the session nor written as Markdown,
/// which only a settled document is (`design/spelling.md`, *Reading during a session*). Its tree
/// is read through its nodes, each a [`NodeRef`], from [`View::root`] or, by ID, [`View::node`];
/// each other read is the document's of the same name. Its events are the tree's, which a
/// [`DocumentBuilder`] can build into a session of their own, as it builds any stream's
/// ([`DocumentBuilder::finish`]), whose commit normalizes them.
///
/// So a view is not cloned into a `Document`:
///
/// ```compile_fail,E0308
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
/// document.edit(MarkdownOptions::default(), |editor| {
///     let copy: Document<&str> = editor.view().clone();
/// });
/// ```
///
/// nor written as Markdown:
///
/// ```compile_fail,E0308
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
/// document.edit(MarkdownOptions::default(), |editor| {
///     base_markdown::to_markdown(&editor.view()).unwrap();
/// });
/// ```
///
/// [`DocumentBuilder`]: crate::DocumentBuilder
/// [`DocumentBuilder::finish`]: crate::DocumentBuilder::finish
pub struct View<'a, 'id, S = String> {
    document: &'a Document<S>,
    brand: Brand<'id>,
}

impl<S> Clone for View<'_, '_, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for View<'_, '_, S> {}

impl<S> core::fmt::Debug for View<'_, '_, S> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_struct("View").finish_non_exhaustive()
    }
}

impl<'a, S> View<'a, '_, S> {
    // The view of `document`, a session's.
    pub(crate) fn new(document: &'a Document<S>) -> Self {
        View {
            document,
            brand: PhantomData,
        }
    }
}

impl<'a, 'id, S: AsRef<str>> View<'a, 'id, S> {
    /// The root of the session's document, whose reads walk its tree ([`NodeRef`]).
    pub fn root(&self) -> NodeRef<'a, Session<'id>, S> {
        NodeRef::new(self.document, NodeIndex::ROOT)
    }

    /// The node that `id` names, or `None` for one that an edit of the session freed, such as
    /// one [`Editor::normalize`] merged, in constant time. A node that
    /// the session detached stays readable, the root of a tree of its own, until the commit.
    pub fn node(&self, id: NodeId<'id>) -> Option<NodeRef<'a, Session<'id>, S>> {
        let index = id.index();
        self.document.nodes().get(index)?;
        Some(NodeRef::new(self.document, index))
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

    /// A resolution of the document as it is, which builds its own bindings, in one walk of the
    /// document's tree and of each tree that the session detached, as [`Document::resolve`] does,
    /// where [`Editor::resolution`] keeps the session's.
    pub fn resolve(&self) -> ViewResolution<'a, 'id, S> {
        Resolution::new(self.document)
    }

    /// [`Document::slots`], for tests and measurements.
    #[doc(hidden)]
    pub fn slots(&self) -> impl ExactSizeIterator<Item = Option<&'a Node>> + 'a {
        self.document.slots()
    }
}

/// A resolution of the document that an [`Editor`] owns: over the session's bindings, which
/// [`Editor::resolution`] lends, or over bindings of its own, which [`View::resolve`] builds. It
/// is a [`Resolution`] of marker [`Session`], whose methods are listed on [`Resolution`]: each
/// that every resolution has, [`at`](Resolution::at), [`definition`](Resolution::definition),
/// [`footnote_definition`](Resolution::footnote_definition), [`headings`](Resolution::headings)
/// and [`render_html`](Resolution::render_html), gives the session's nodes; and a session's own,
/// [`view`](Resolution::view) and [`node`](Resolution::node), give its view and its nodes by ID.
/// It gives neither the document nor its Markdown, [`Resolution::document`] and
/// [`Resolution::to_markdown`] being a committed document's only, so that it hands out no
/// unsettled tree, as [`View`] does not (open question 10 of `design/spelling.md`).
pub type ViewResolution<'a, 'id, S = String> = Resolution<'a, S, Session<'id>>;

// Whether `kind` is a definition or footnote definition, which a tree's bindings file.
fn defines(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}

impl<'id, S: AsRef<str>> Editor<'id, S> {
    // A session over a document that `DocumentBuilder::finish` built, every node of which the
    // builder made, so it counts as changed, and its commit settles the whole tree, as it would one
    // whose every node an edit made.
    pub(crate) fn built(document: Document<S>, options: MarkdownOptions) -> Self {
        let mut editor = document.session(options);
        editor.changed = true;
        editor
    }

    /// The options that the session's edits are for.
    pub fn options(&self) -> &MarkdownOptions {
        &self.options
    }

    /// The document, for reading.
    pub fn view(&self) -> View<'_, 'id, S> {
        View::new(&self.document)
    }

    /// A resolution of the document over the session's bindings, rebuilt first if an edit has
    /// marked them, which gives what [`Document::resolve`] would.
    pub fn resolution(&mut self) -> ViewResolution<'_, 'id, S> {
        self.refresh();
        Resolution::with(&self.document, Cow::Borrowed(&self.bindings))
    }

    /// End the session and give the document back, settled. The document's tree is normalized
    /// ([`Editor::normalize`]), so that it renders as its Markdown reads back, unless no edit
    /// succeeded since the session last normalized it, as normalizing a normalized tree changes
    /// nothing (contract 3.2), and each of its nodes is numbered by its place in document order,
    /// leaving behind every tree that the session left detached, which an edit detached or made,
    /// as what [`Editor::detach`] or [`Editor::replace_heading_section`] took out, and every node
    /// that normalizing removed or an edit freed. No ID of the session survives the commit, and no
    /// code past it can name one, as the session's brand keeps each inside its closure
    /// ([`Document::edit`]); a later session finds its nodes through its view. A session in which
    /// nothing succeeded, no edit and no `normalize`, each edit refused or, as
    /// `replace_heading_section` giving `false`, reporting that it changed nothing, gives the
    /// document back as it was; one in which an edit succeeded counts as a change,
    /// though it may leave the tree as it was, and so does the session that
    /// [`DocumentBuilder::finish`](crate::DocumentBuilder::finish) gives, as though an edit had
    /// succeeded as it opened, as the builder made every node. So the document given back is
    /// exactly its tree, with no freed slot: the root reaches every node in it. It takes time
    /// linear in the document's tree and the session's own edits, and in what the session made,
    /// which the commit drops, so no session's garbage outlives its commit. A commit never fails:
    /// what the session left unwritable, normalizing repairs, which [`Editor::commit_into`] lists.
    /// Debug builds also render the whole document before and after each commit that normalizes,
    /// to check its repairs' classes ([`Report`](crate::Report)), which release builds skip.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a\n\nb\n", &ParseOptions::default()).unwrap();
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let first = editor.view().root().first_child().unwrap().id();
    ///     editor.detach(first).unwrap();
    ///     editor.commit()
    /// });
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "b\n");
    /// ```
    pub fn commit(mut self) -> Document<S> {
        self.document
            .commit_session(self.changed, !self.normalized, None);
        self.document
    }

    /// Commit as [`Editor::commit`] does, and fill in `report`, emptied first, with the repairs
    /// that normalizing made, each by its kind and the top-level block it was made in, numbered in
    /// the document given back ([`Report`](crate::Report)). Each kind is a transparent fix, which does not change
    /// the HTML, or a structural change, which may ([`RepairKind::class`](crate::RepairKind::class)).
    /// The commit is the same, and renders nothing for the report: only its entries cost more, a
    /// walk of the root's children and of each repair's ancestors. A commit that does not
    /// normalize leaves the report empty, as the report's documentation says.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions, RepairKind, Report};
    ///
    /// let document = Document::parse("a\n\nb\n", &ParseOptions::default()).unwrap();
    /// let mut report = Report::new();
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let paragraph = editor.view().root().first_child().unwrap();
    ///     let text = paragraph.first_child().unwrap().id();
    ///     editor.detach(text).unwrap();
    ///     editor.commit_into(&mut report)
    /// });
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "b\n");
    /// let entry = report.entries()[0];
    /// assert_eq!((entry.block(), entry.kind()), (0, RepairKind::RemoveEmptyParagraph));
    /// assert_eq!(
    ///     entry.to_string(),
    ///     "block 0: a structural change to fix a paragraph without children, as Markdown cannot write one"
    /// );
    /// assert!(!report.transparent());
    /// ```
    pub fn commit_into(mut self, report: &mut crate::Report) -> Document<S> {
        self.document
            .commit_session(self.changed, !self.normalized, Some(report));
        self.document
    }

    // End the session without committing it, for the crate's tests that need a document that
    // normalizing would change (`support::unsettled::end`), as the random edit sweeps, which go on
    // editing a tree that is not normalized. The document it gives can hold detached trees and
    // freed slots, so it is not resolved, written whole or edited again: a whole write and the
    // next commit's debug checks expect a document exactly its tree.
    #[cfg(test)]
    pub(crate) fn end(mut self) -> Document<S> {
        self.document.commit_session(false, false, None);
        self.document
    }

    // The session's document, for the crate's random edit sweeps, which edit it with the edits
    // behind the editor's, whose list records what they detach as it does for the editor's: each
    // call counts as an edit, and marks the bindings, as those edits keep none.
    #[cfg(test)]
    pub(crate) fn document_mut(&mut self) -> &mut Document<S> {
        self.stale = true;
        self.edited();
        &mut self.document
    }

    // The session's document, for the crate's random edit sweeps.
    #[cfg(test)]
    pub(crate) fn document(&self) -> &Document<S> {
        &self.document
    }

    // The bindings the session keeps, unless an edit has marked them, for the crate's random
    // edit sweeps, which check them as edits that keep them leave them.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> Option<&Bindings> {
        (!self.stale).then_some(&self.bindings)
    }

    // Rebuild the bindings if an edit marked them, and keep the session's list to the roots of the
    // trees that the rebuild found, so that the next costs those trees, not what the session
    // unlinked and attached again.
    fn refresh(&mut self) {
        if self.stale {
            let (bindings, roots) = Bindings::build(&self.document);
            self.bindings = bindings;
            self.document.settle_session(roots);
            self.stale = false;
        }
    }

    // Note that `result`, of an edit, changed the document where it is `Ok`.
    fn changed<T, E>(&mut self, result: Result<T, E>) -> Result<T, E> {
        if result.is_ok() {
            self.edited();
        }
        result
    }

    // Note that an edit changed the document, so that the commit settles it, normalizing it
    // again, and compact the session's list if it has grown long, between edits.
    fn edited(&mut self) {
        self.changed = true;
        self.normalized = false;
        self.document.compact_session();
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
    /// [`Editor::normalize`] has for phrasing, which run on the block, so emphasizing `b` of
    /// `*a*b*c*` gives `*abc*`, and whitespace at the edges of each span is left outside it. A
    /// normalized block changes only inside the range. A block that is not normalized has its
    /// phrasing normalized too, which changes its form, not which characters outside the range
    /// have attention, but for whitespace and breaks that move out of attention's edges: adjacent
    /// attention of a kind merges, so `*a*_b_ x` with `x` emphasized gives `*ab* *x*`, and
    /// attention nested in attention of its kind is unwrapped; a shortcut that nothing binds
    /// directly before a link or footnote call, anywhere in the block, becomes text, which
    /// renders the same, as [`Editor::normalize`] makes it; and what no Markdown reads back as
    /// is removed, empty nodes and breaks at the block's edges.
    /// Inline code that the range covers whole is emphasized as a unit, but for code with a
    /// language. The block that this changes is written under the session's options in its
    /// place, as its container writes it after what comes before it, and put back as it was where
    /// it has no spelling there, so it has one, but for a first line that would read as another
    /// block, an HTML block or a definition, as taking attention off `<div>` can leave: the
    /// commit gives such a block a leading space, written `&#x20;`, a structural repair
    /// ([`RepairKind::FirstLineReadsAsBlock`](crate::RepairKind::FirstLineReadsAsBlock); *No
    /// spelling* in `design/spelling.md`). Where an edit before it left the block a shape that has
    /// no spelling there but that the commit repairs, as a hard break in a table cell or a
    /// footnote call in a link, the block is checked as the commit would leave it, so the
    /// operation is refused only for what the commit cannot repair, and the commit repairs the
    /// block and reports it, as after any other edit. The attached tree of a normalized document
    /// stays normalized, but for the spacing of its lists, which an operation leaves as they
    /// record it, and that leading space.
    /// The block's children are new nodes. Its old ones, which they replace, are freed at once,
    /// with the copy it planned on and what its merge left over, rather than at the commit, so
    /// their IDs are refused by every call that takes an ID from then on, as those of the nodes
    /// that normalizing removes are. Emphasis changes no binding, so the session's bindings stay
    /// valid.
    ///
    /// ```
    /// use base_markdown::{Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a [b c](u) d\n", &ParseOptions::default()).unwrap();
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let block = editor.view().root().first_child().unwrap().id();
    ///     editor.emphasize(block, 2..7).unwrap();
    ///     let refusal = editor.emphasize(block, 0..0).unwrap_err();
    ///     assert_eq!(refusal.message.rule_id, "empty-range");
    ///     editor.commit()
    /// });
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a [*b c*](u) *d*\n");
    /// ```
    ///
    /// # Errors
    /// A [`Refusal`] of a kind it lists, each changing nothing.
    pub fn emphasize(
        &mut self,
        block: NodeId<'id>,
        range: Range<usize>,
    ) -> Result<(), Refusal<'id>> {
        self.attend(block.index(), (range, false), &Tag::Emphasis)
    }

    /// Make the characters `range` of the visible text of `block` strong, as
    /// [`Editor::emphasize`] emphasizes them.
    ///
    /// # Errors
    /// As [`Editor::emphasize`].
    pub fn strong(&mut self, block: NodeId<'id>, range: Range<usize>) -> Result<(), Refusal<'id>> {
        self.attend(block.index(), (range, false), &Tag::Strong)
    }

    /// Strike the characters `range` of the visible text of `block` through, as
    /// [`Editor::emphasize`] emphasizes them.
    ///
    /// # Errors
    /// As [`Editor::emphasize`].
    pub fn strike(&mut self, block: NodeId<'id>, range: Range<usize>) -> Result<(), Refusal<'id>> {
        self.attend(block.index(), (range, false), &Tag::Delete)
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
    /// language, which taking attention out of leaves spelled. As [`Editor::emphasize`] does, it
    /// frees the block's old children at once.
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
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let block = editor.view().root().first_child().unwrap().id();
    ///     editor.unemphasize(block, 2..3).unwrap();
    ///     editor.commit()
    /// });
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "*a* b *c*\n");
    /// ```
    ///
    /// # Errors
    /// A [`Refusal`] of a kind [`Editor::emphasize`] lists, but `nothing-visible` and
    /// `code-language`, or one of its own, each changing nothing: `in-label` where the range
    /// holds emphasis inside a shortcut or collapsed reference that nothing binds, whose label is
    /// its text. A block that has no spelling in its place is refused with the writer's message.
    pub fn unemphasize(
        &mut self,
        block: NodeId<'id>,
        range: Range<usize>,
    ) -> Result<(), Refusal<'id>> {
        self.attend(block.index(), (range, true), &Tag::Emphasis)
    }

    /// Take the characters `range` of the visible text of `block` out of strong, as
    /// [`Editor::unemphasize`] takes them out of emphasis.
    ///
    /// # Errors
    /// As [`Editor::unemphasize`].
    pub fn unstrong(
        &mut self,
        block: NodeId<'id>,
        range: Range<usize>,
    ) -> Result<(), Refusal<'id>> {
        self.attend(block.index(), (range, true), &Tag::Strong)
    }

    /// Take the characters `range` of the visible text of `block` out of strikethrough, as
    /// [`Editor::unemphasize`] takes them out of emphasis.
    ///
    /// # Errors
    /// As [`Editor::unemphasize`].
    pub fn unstrike(
        &mut self,
        block: NodeId<'id>,
        range: Range<usize>,
    ) -> Result<(), Refusal<'id>> {
        self.attend(block.index(), (range, true), &Tag::Delete)
    }

    // Wrap the range in attention of `kind`, and keep the bindings: the block's subtree in the tree
    // that holds it. What the operation left detached, the block's old children, the copy it
    // planned on and what merging left over, each a tree whose root the session's list gained in
    // the operation, is freed at once, in time linear in it, as no tree a caller chose to keep
    // detached, though a caller may hold IDs under the old children, which are refused from then
    // on, so that no later read of every tree pays for them (`design/spelling.md`, *Detached
    // trees*). A refused operation has taken back what it made and listed before it returns, so
    // nothing is freed for it.
    fn attend(
        &mut self,
        block: NodeIndex,
        range: (Range<usize>, bool),
        kind: &Tag<'static>,
    ) -> Result<(), Refusal<'id>> {
        self.refresh();
        let lookup = match self.document.nodes().get(block) {
            Some(_) => self.bindings.lookup(block),
            None => crate::bindings::Lookup::Owned(alloc::boxed::Box::default()),
        };
        let listed = self.document.arena().listed().len();
        self.document
            .attend(block, range, kind, lookup, &self.options)
            .map_err(|refused| {
                // The node in the way is one of the session's, live.
                let live = |node: NodeIndex| self.document.nodes().get(node).is_some();
                debug_assert!(refused.node.is_none_or(live));
                Refusal {
                    message: refused.message,
                    node: refused.node.map(NodeId::new),
                }
            })?;
        let left = self.document.arena().listed()[listed..].to_vec();
        self.document.free_detached(left);
        // The block's new children are in its tree, which only a detached one records.
        if let Some(tree) = self.bindings.tree(block) {
            for id in self.document.nodes().descendants(block) {
                self.bindings.file(id, tree);
            }
        }
        self.bindings.covered = self.document.arena().len();
        self.edited();
        Ok(())
    }

    // Keep the bindings after an edit that changed none: file each node it added in the tree
    // that holds its parent, where that is a detached one, which an earlier slot holds, as an edit
    // adds a node after its parent, in time linear in what it added.
    fn keep(&mut self) {
        if self.stale {
            return;
        }
        let nodes = self.document.arena();
        let covered = self.bindings.covered;
        for (at, node) in nodes.slots_from(covered).enumerate() {
            let node = node.expect("an edit adds no freed node");
            let parent = node.parent.expect("an edit adds a node to a parent");
            if let Some(tree) = self.bindings.tree(parent) {
                self.bindings.file(NodeIndex::new(covered + at), tree);
            }
        }
        self.bindings.covered = nodes.len();
    }

    // Mark the bindings to be rebuilt where `result` is of an edit that changed something.
    fn mark<T>(&mut self, result: Result<T, StreamError>) -> Result<T, StreamError> {
        self.stale |= result.is_ok();
        self.changed(result)
    }

    /// Append a new semantic node. Its source provenance is empty; values may still reference the source buffer.
    ///
    /// Appending to any parent, in any order, finds the parent's last child without scanning its children, as its first child leads to it, so it takes constant time per node. An item appended to an ordered list after another is numbered one more than it ([`NodeSyntax::Item`]), which the table of explicit spellings holds by the node's index, so the first node given one can grow the table to its index once, as `set_syntax` can: over every call, appending takes time linear in the nodes. It checks the node against its parent alone, so a footnote reference below a link, or a break below a table cell or a heading of level 3 to 6, is added, and the commit repairs it (contract 1.2).
    ///
    /// The session keeps its bindings unless `kind` is a definition or footnote definition.
    ///
    /// # Errors
    /// Rejects a freed parent, and invalid source ranges, with
    /// [`StreamError::InvalidRange`], a leaf parent and end events with
    /// [`StreamError::Unbalanced`], invalid values, including a value that the document's
    /// [`Document::parse_options`] do not read, with [`StreamError::InvalidValue`], and a node
    /// that the parent cannot hold, such as a document root, a block in a paragraph, an item
    /// outside a list or phrasing in a root that holds blocks, with
    /// [`StreamError::InvalidNesting`]. A node that a container above the parent cannot spell,
    /// such as a footnote reference inside a link, or a soft or hard break inside a table cell or
    /// a heading of level 3 to 6 (see [`Tag::Heading`]), is added, and the commit repairs it
    /// (contract 1.2). A definition or footnote definition whose label or identifier another of its
    /// kind in its tree has is added: the first in document order binds (contract 2.2). Nothing
    /// is changed when an error is returned.
    pub fn append_child(
        &mut self,
        parent: NodeId<'id>,
        kind: EventKind<'static>,
    ) -> Result<NodeId<'id>, StreamError> {
        let parent = parent.index();
        if defines(&kind) {
            let result = self.document.append_child(parent, kind).map(NodeId::new);
            return self.mark(result);
        }
        let id = self.document.append_child(parent, kind)?;
        self.edited();
        self.keep();
        Ok(NodeId::new(id))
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
    /// breaks it holds, which the commit makes text (contract 1.2).
    ///
    /// The session keeps its bindings unless the node is a definition or footnote definition. A
    /// node cannot change from one kind to another, so it is one after exactly when it was one
    /// before.
    ///
    /// # Errors
    /// Rejects invalid IDs and source ranges with [`StreamError::InvalidRange`], invalid values,
    /// including a value that the document's [`Document::parse_options`] do not read, with
    /// [`StreamError::InvalidValue`], a heading level whose headings cannot hold the soft or hard
    /// break that the heading holds (see [`Tag::Heading`]), and any other change of kind, with
    /// [`StreamError::InvalidNesting`]. A definition or footnote definition may take a label or
    /// identifier that another of its kind has: the first in document order binds (contract
    /// 2.2). Nothing is changed when an error is returned.
    pub fn set_kind(
        &mut self,
        id: NodeId<'id>,
        kind: EventKind<'static>,
    ) -> Result<(), StreamError> {
        let id = id.index();
        if defines(&kind) {
            let result = self.document.set_kind(id, kind);
            return self.mark(result);
        }
        let result = self.document.set_kind(id, kind);
        self.changed(result)
    }

    /// Set the value of a text or soft break leaf to `value`, once it is checked as every path
    /// that adds a value checks one. Text holds any text but NUL, which the parser stores as
    /// U+FFFD, and a soft break holds `\n`, the line ending the parser stores for one
    /// ([`EventKind::Text`], [`EventKind::SoftBreak`]). The value of inline code, a code block,
    /// HTML or frontmatter must keep the form the parser stores, so give it a new value with
    /// [`Editor::set_kind`].
    ///
    /// It takes time linear in `value`, to check it, and changes nothing else, as text binds
    /// nothing. To edit a value, read it from the node's `kind` and set the new one.
    ///
    /// ```
    /// use base_markdown::{
    ///     stream::{EventKind, StreamError},
    ///     Document, MarkdownOptions, ParseOptions,
    /// };
    ///
    /// let document = Document::parse("a *b*\n".to_owned(), &ParseOptions::default()).unwrap();
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let text = editor
    ///         .view()
    ///         .root()
    ///         .descendants()
    ///         .find(|node| matches!(node.kind(), EventKind::Text(_)))
    ///         .unwrap()
    ///         .id();
    ///     editor.set_text(text, "a and ").unwrap();
    ///     // A value holding NUL is rejected, and the node left as it was.
    ///     assert!(matches!(
    ///         editor.set_text(text, "\0"),
    ///         Err(StreamError::InvalidValue)
    ///     ));
    ///     editor.commit()
    /// });
    /// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a and *b*\n");
    /// ```
    ///
    /// It sets text or a soft break, so the session keeps its bindings.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidRange`] for an invalid node ID or a node other than text or
    /// a soft break, and [`StreamError::InvalidValue`] for a value that text or a soft break
    /// cannot hold, each changing nothing.
    pub fn set_text(
        &mut self,
        id: NodeId<'id>,
        value: impl Into<String>,
    ) -> Result<(), StreamError> {
        let result = self.document.set_text(id.index(), value);
        self.changed(result)
    }

    /// Override authored syntax. `None` disconnects the node from inferred source syntax.
    ///
    /// An item's syntax is its number, which shows only on an item of an ordered list after its
    /// first, as the first shows its list's start: so an item takes only a number, and only there.
    /// It keeps it until an edit numbers it again: one that places it or, once it is its list's
    /// first, that places an item before it. An explicit number has no leading zeros, so a number
    /// read with them is refused as it is. Its spread is in its kind, which [`Editor::set_kind`]
    /// changes.
    ///
    /// It changes no kind, so the session keeps its bindings.
    ///
    /// # Errors
    /// Rejects invalid node IDs, source ranges, metadata for an incompatible node kind, `None`
    /// for an item, and a number for an item other than a later item of an ordered list with
    /// [`StreamError::InvalidRange`], and a number of more than nine digits, or with leading
    /// zeros, with [`StreamError::InvalidValue`].
    pub fn set_syntax(
        &mut self,
        id: NodeId<'id>,
        syntax: Option<NodeSyntax<'static>>,
    ) -> Result<(), StreamError> {
        let result = self.document.set_syntax(id.index(), syntax);
        self.changed(result)
    }

    /// Detach a subtree without moving its arena slots or invalidating IDs, as a tree of its own,
    /// which keeps the definitions, and copies of them, that it holds, and whose references they
    /// bind. This takes constant time. It stays readable through the session's view, and can be
    /// attached again, until the commit, which leaves it behind if it is still detached.
    ///
    /// It marks the session's bindings to be rebuilt, as the subtree becomes a tree of its own.
    ///
    /// # Errors
    /// Rejects invalid IDs and detaching the document root.
    pub fn detach(&mut self, id: NodeId<'id>) -> Result<(), StreamError> {
        let result = self.document.detach(id.index());
        self.mark(result)
    }

    /// Move an existing subtree into a container, optionally before one of its children. No node or text allocation is required. Ruling out a cycle walks up from the new parent and through the subtree in turns, in time linear in the smaller of the parent's depth and the subtree's size, so attaching many nodes deep in a nest does not walk the nest each time. Nothing else is walked: a moved definition binds as the first of its label in document order wherever it lands (contract 2.2), and the subtree is checked against its new parent alone (contract 1.2).
    ///
    /// An item attached to an ordered list is numbered for where it lands ([`NodeSyntax::Item`]): after another, one more than it, and first, it shows the list's start, and the item that was first keeps the start it showed. No other item is renumbered, and an item attached where it is stays as it is.
    ///
    /// It marks the session's bindings to be rebuilt, as the subtree joins another tree.
    ///
    /// # Errors
    /// Rejects freed IDs and positions that are not children of `parent`
    /// with [`StreamError::InvalidRange`], cycles, a leaf parent and root moves with
    /// [`StreamError::Unbalanced`], and a subtree that the parent cannot
    /// hold, as for [`Editor::append_child`], with [`StreamError::InvalidNesting`], before
    /// modifying the tree. Its ancestors are not checked: a footnote reference below a link, or a
    /// break in a table cell, is accepted, and the commit repairs it (contract 1.2). Moving a subtree out of its
    /// parent always leaves that parent valid, if not normalized. A root emptied of its children
    /// takes phrasing, which makes it an inline document, as [`Editor::append_child`] does,
    /// and then takes no block or separator.
    pub fn attach(
        &mut self,
        parent: NodeId<'id>,
        id: NodeId<'id>,
        before: Option<NodeId<'id>>,
    ) -> Result<(), StreamError> {
        let result = self
            .document
            .attach(parent.index(), id.index(), before.map(NodeId::index));
        self.mark(result)
    }

    /// Detach all direct children, returning their IDs in order, each a tree of its own, as
    /// [`Editor::detach`] leaves it, which the commit leaves behind unless it is attached again, in
    /// time linear in the children.
    ///
    /// It marks the session's bindings to be rebuilt, as each child becomes a tree of its own.
    ///
    /// # Errors
    /// Rejects invalid node IDs.
    pub fn extract_children(
        &mut self,
        parent: NodeId<'id>,
    ) -> Result<Vec<NodeId<'id>>, StreamError> {
        let result = self
            .document
            .extract_children(parent.index())
            .map(|ids| ids.into_iter().map(NodeId::new).collect());
        self.mark(result)
    }

    /// Copy nodes of another document into the session's, as children of `parent` after `after`,
    /// or first when it is `None`, materializing their source-backed values into the session's
    /// document.
    ///
    /// The place is given by the child to insert after, not before, unlike
    /// [`Editor::attach`]'s `before`: a node links only to its next sibling, so the place
    /// after a child is found without walking the children, and the end of a heading's section,
    /// the common place to insert, is the node that [`NodeRef::heading_section_last`] gives.
    ///
    /// `nodes` are nodes of one committed document, the source, whose tree is exactly what a
    /// document outside a session holds; they are often its root's children, and are copied in
    /// order with what they hold, as pasting their text would put them there, for names
    /// (contract 6.3):
    ///
    /// - A reference or footnote call keeps its name, which binds here as this document's
    ///   definitions bind it, in the tree that holds `parent`, the first of a label in document
    ///   order (contract 2.2); one that nothing binds here is valid, and renders as its text.
    /// - A definition or footnote definition among the nodes is copied as it is, and binds its
    ///   label here where it is the first of it in document order. The definitions that the
    ///   nodes' references bind in `source` are copied only when selected.
    /// - Into a container of phrasing, an inline document's root too, no separator goes, as
    ///   phrasing holds none, and a separator among the nodes is rejected, as for a paragraph
    ///   (#336).
    /// - Into a container of blocks, the separators between the copies, and between them and
    ///   the children beside them, are those the parser writes there: one after each block that
    ///   something follows, but for one after a definition or footnote definition, after a
    ///   paragraph of an item of a tight list before a block other than a paragraph, and after
    ///   the last block of a container other than the root. So two paragraphs of an item of a
    ///   tight list render as the parser renders them there, `<li>a\nb</li>`; but Markdown
    ///   writes two paragraphs only with a blank line between them, which makes the list loose, as
    ///   [`Editor::normalize`] records, and the paragraphs of all its items then render in
    ///   `<p>`, as section 3.4 of [the contract](crate::contract) states.
    /// - [`InsertOptions::heading_shift`] is added to each copied heading's level.
    /// - A copy placed in an ordered list is numbered for where it lands, as
    ///   [`Editor::attach`] numbers an item, and an item copied with its list keeps its number,
    ///   without leading zeros ([`NodeSyntax::Item`](crate::NodeSyntax::Item)).
    ///
    /// Frontmatter is never copied. This takes time linear in the copied content.
    ///
    /// To insert another document's content under a heading, after the heading's section:
    ///
    /// ```
    /// use base_markdown::{
    ///     to_markdown, Document, HeadingOptions, InsertOptions, MarkdownOptions, ParseOptions,
    /// };
    ///
    /// let options = ParseOptions::gfm();
    /// let document = Document::parse(
    ///     "# Guide\n\n## Install\n\nRun it.\n\n## Use\n\nCall it.\n".to_owned(),
    ///     &options,
    /// )
    /// .unwrap();
    /// let other = Document::parse(
    ///     "# Upgrade\n\nRun it [again].\n\n[again]: /releases\n".to_owned(),
    ///     &options,
    /// )
    /// .unwrap();
    ///
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///
    ///     // Find the heading, and the last node of its section and subsections.
    ///     let install = editor
    ///         .resolution()
    ///         .headings(&HeadingOptions::default())
    ///         .into_iter()
    ///         .find(|heading| heading.text == "Install")
    ///         .unwrap()
    ///         .node;
    ///     let last = install.heading_section_last(true).unwrap().id();
    ///     let root = editor.view().root().id();
    ///
    ///     // Insert the other document there, one level deeper than its own headings were.
    ///     let options = InsertOptions { heading_shift: 2 };
    ///     editor
    ///         .insert_from(root, Some(last), other.root().children(), &options)
    ///         .unwrap();
    ///     editor.commit()
    /// });
    /// assert_eq!(
    ///     to_markdown(&document).unwrap(),
    ///     "# Guide\n\n## Install\n\nRun it.\n\n### Upgrade\n\nRun it [again].\n\n\
    ///      [again]: /releases\n\n## Use\n\nCall it.\n"
    /// );
    /// ```
    ///
    /// It marks the session's bindings to be rebuilt, as what it copies can hold definitions.
    ///
    /// # Errors
    /// Rejects an invalid parent, `after` that is not a child of `parent`, and nodes of more than
    /// one document with [`StreamError::InvalidRange`], and a leaf parent with
    /// [`StreamError::Unbalanced`]. Rejects with [`StreamError::InvalidNesting`] a copy that the
    /// parent cannot hold, as for [`Editor::append_child`], such as a document root, a block in a
    /// paragraph or phrasing in a root that holds blocks. Rejects with
    /// [`StreamError::InvalidValue`] a shifted heading level outside 1 to 6, and, from a source
    /// parsed under other options, a copy that the options of the session's document do not read.
    /// Nothing is changed when an error is returned.
    pub fn insert_from<'s, T: AsRef<str> + 's>(
        &mut self,
        parent: NodeId<'id>,
        after: Option<NodeId<'id>>,
        nodes: impl IntoIterator<Item = NodeRef<'s, Committed, T>>,
        options: &InsertOptions,
    ) -> Result<Inserted<'id>, StreamError> {
        let result =
            self.document
                .insert_from(parent.index(), after.map(NodeId::index), nodes, options);
        let result = result.map(|nodes| Inserted {
            nodes: nodes.into_iter().map(NodeId::new).collect(),
        });
        self.mark(result)
    }

    /// Replace a heading section with another document's root children, materializing their source-backed values into the session's document.
    ///
    /// `heading_index` counts direct children, including separator nodes. With `remove_subsections`, the section extends through headings deeper than the selected heading. The section's original nodes are detached, keeping their IDs: they can be read through the session's view, or attached again, until the commit leaves them behind.
    ///
    /// The replacement's root children are copied as [`Editor::insert_from`] copies them, items
    /// keeping their numbers in their lists, with the default [`InsertOptions`], as pasting its
    /// text would put them there: its references keep their names and its definitions are copied,
    /// which bind here as the first of their labels in document order (contract 2.2). The section's
    /// own definitions no longer bind once it is replaced. Frontmatter is not copied.
    ///
    /// Where it replaces a section, it marks the session's bindings to be rebuilt, as what it
    /// removes and copies can hold definitions; one that gives `false` changes nothing, so the
    /// commit does not count it.
    ///
    /// # Errors
    /// Rejects invalid parent IDs with [`StreamError::InvalidRange`], and an inline replacement
    /// document, whose root holds phrasing, with [`StreamError::InvalidNesting`]. Returns `false`
    /// when the selected child is not a heading. Nothing is changed when an error is returned.
    pub fn replace_heading_section<T: AsRef<str>>(
        &mut self,
        parent: NodeId<'id>,
        heading_index: usize,
        replacement: &Document<T>,
        replace_heading: bool,
        remove_subsections: bool,
    ) -> Result<bool, StreamError> {
        let result = self.document.replace_heading_section(
            parent.index(),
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

    /// Record other options for the document to be valid under, when every node, attached or
    /// detached, is valid under them: a node of a construct that they turn off, such as a table
    /// without [`ParseOptions::table`](crate::ParseOptions::table), or a value that they do not
    /// read, such as a namespaced tag without
    /// [`ParseOptions::html_tag_namespaces`](crate::ParseOptions::html_tag_namespaces), makes them
    /// invalid. Nothing is converted, so to move content to options that do not read it, change the
    /// nodes first. A tree the session left detached counts until the commit leaves it behind, so
    /// to drop content that the options do not read, detach it and commit before setting them, in
    /// another session. This takes time linear in the document's tree and the trees that the
    /// session left detached, never in the arena.
    ///
    /// ```
    /// use base_markdown::{stream::StreamError, Document, MarkdownOptions, ParseOptions};
    ///
    /// let document = Document::parse("a ~~b~~\n".to_owned(), &ParseOptions::gfm()).unwrap();
    /// document.edit(MarkdownOptions::default(), |mut editor| {
    ///     // CommonMark reads no strikethrough.
    ///     assert!(matches!(
    ///         editor.set_parse_options(ParseOptions::commonmark()),
    ///         Err(StreamError::InvalidValue)
    ///     ));
    ///     assert_eq!(editor.view().parse_options(), &ParseOptions::gfm());
    ///     // The defaults do.
    ///     editor.set_parse_options(ParseOptions::default()).unwrap();
    ///     assert_eq!(editor.commit().parse_options(), &ParseOptions::default());
    /// });
    /// ```
    ///
    /// It marks the session's bindings to be rebuilt.
    ///
    /// # Errors
    /// Returns [`StreamError::InvalidValue`] for a node that the options do not read, such as,
    /// where they read footnotes and unbound references, as the defaults do, a full reference or a
    /// shortcut or collapsed link whose label is a footnote call's, `[x][^a]`, `[^a]` or `[^a][]`,
    /// or a shortcut or collapsed image whose label starts with `^`, which content from options
    /// without footnotes can hold ([`Reference`](crate::stream::Reference)). Nothing is changed
    /// when an error is returned.
    pub fn set_parse_options(&mut self, options: crate::ParseOptions) -> Result<(), StreamError> {
        let result = self.document.set_parse_options(options);
        self.mark(result)
    }

    /// Normalize every child list of the document's tree, the nodes its root reaches, in place, so that the tree is one the Markdown serializer can write correctly and stably, in time linear in the tree. A detached tree, what the session's edits left without a parent, is left as it is and costs no time but compacting the session's list of the roots of such trees, amortized over the nodes normalizing frees, and the commit leaves it behind.
    ///
    /// What this guarantees, idempotence, the round trip and which HTML changes, is stated in [the contract](crate::contract), sections 3 and 4; this says how each rule works.
    ///
    /// Empty text is removed, and so is emphasis, strong or strikethrough that has no children once its own children are normalized, such as emphasis of empty text or strong that holds only empty emphasis. Strikethrough inside other strikethrough, at any depth, is unwrapped: its children take its place, since strikethrough cannot be written inside strikethrough and renders the same once. Emphasis inside emphasis, and strong inside strong, at any depth, through strikethrough, links and images, are unwrapped the same way, as they render as the emphasis or strong around them, and the writer has no spelling for many such shapes, as `<em>a <em>b</em> c</em>` becomes `<em>a b c</em>`; emphasis inside strong, and strong inside emphasis, stay, as they render differently. A link inside another link's text, at any depth, is unwrapped the same way, first of all, so its text stays and is normalized with what is around it, and one without children is removed, as the parser reads no link in a link's text other than an autolink: only a link stored as an autolink, `<…>`, without a title, whose children are text that reads back as an autolink to its destination, and in a table cell holds no `|` after an odd number of backslashes, stays: there each `|` is written escaped, which the parser reads back as `|`, as cmark-gfm does (#477), and one after an odd number of backslashes has no spelling. The serializer's `resource_link` option, which writes every link as a resource, is not known here, so such a link stays even when that option would write it as a resource that does not read back. A table is given the shape the parser gives one, so that it is written as it is: its rows, in order through its heads and bodies, become a head of the first row and a body of the others, if any; a row of no cells gets one empty cell, which renders as it did, as the renderer gives such a row the cell it is written with; the first row, which then defines the columns, keeps them, and the table gets an alignment for each, its own where it has one and none for the others, and loses those after the last column, which align nothing; and its separators are replaced with those the parser gives a table. No row changes otherwise, as each holds the cells it was written with, whatever the head's width (#342). So a table's cells render as they did but where their parts change: a first row that a body held becomes a row of header cells, rows of any head after the first become body rows, so their cells change between `<th>` and `<td>`, the heads and bodies merge into one `<thead>` and one `<tbody>`, and empty ones go; and a table whose first part holds no first row, as when it is empty, or starts with a separator, declares no columns, so its rows render as written, and normalizing makes its first row define them, which pads and cuts the others. A table without a row cannot be written, so it is removed with one separator beside it; one whose rows hold no cells is kept, each row given the one cell that it renders and is written with. Adjacent text is joined into the first text, adjacent inline code is joined into the first code when the second has no language of its own, as adjacent code spans cannot be written apart, with a space between in a table cell where the join would put a `|` after an odd number of backslashes, which a cell cannot hold, so `\` and `|` become `\ |` (#494), and a soft break after a soft or hard break is joined into it, as the parser never gives one, as a line ending after a line ending ends a paragraph (#492), and a hard break holds its own line ending ([`EventKind::HardBreak`]). Adjacent emphasis, strong or strikethrough of the same kind is merged by moving the children of the second to the end of the first.
    ///
    /// Markdown cannot write whitespace at the edges of emphasis, strong or strikethrough, so it moves out: Unicode whitespace in text and soft breaks at either edge, and hard breaks at the end, move out through any attention nested at that edge to just before or after the outermost attention whose edge they are. Attention left empty is removed, and what moved out takes its place. A hard break at the start of attention stays, but in a table cell or a heading of level 3 to 6, where it moves out too, and links and images keep whitespace at their edges. A table cell and a heading of level 3 to 6 are written on one line, so no break below one, at any depth, has a spelling: once the edges are settled, the breaks at the block's removed as below and those at attention's moved out, each left becomes text, joined with the text beside it, keeping its ID unless it is joined into text before it, a soft break of its line ending, or of a space inside an image in a table cell, as the renderer writes it in the alternative text, but of its line ending inside one in a heading, as the heading's anchor reads it, so that the space does not change the anchor, and a hard break of a line ending, so its `<br />` goes, or inside an image its space in the alternative text becomes a line ending, and the heading's text and anchor stay. Inline HTML there that holds a line ending is respelled, inside an attribute value with `&#xA;` and elsewhere with a space. The parser reads no break at the edges of a paragraph, heading or table cell, so soft breaks at either edge of its phrasing are removed, and so are hard breaks at its end, including those that moved out of attention; a hard break at the start stays, and in a cell or a heading of level 3 to 6 becomes text. An inline document, whose root holds phrasing, is written as a paragraph's content, so its phrasing is normalized as a paragraph's: the breaks at its edges are removed so, and inline code and HTML without a value in it (#347).
    ///
    /// Children that meet where a node was removed, moved, unwrapped or merged are normalized in turn, so text, code or attention on either side is joined or merged too. A separator sits between blocks, where it is skipped when looking for an adjacent child. Then each list and item records the spacing it reads back with (contract 3.1, rule 11): the writer puts a blank line where they ask for one and one can go, and where two blocks need one, so a list made loose that no blank line shows loose, as one whose only item holds one block, is made tight, and an item records spread exactly where a blank line comes between two of its blocks. Once the rules here have run, each place in a container of blocks, before, between and after its blocks, gets the separators the parser puts there, whatever an edit left: none before the first block, but for at most one that only ends the output in a document that holds only frontmatter; between two blocks, a line ending, unless the first is a link reference definition, a footnote definition, an item or a paragraph in an item of a tight list, and then none, as the parser parts a list from a link reference definition after it too (#260); and none after the last block, but for at most one, where whether the parser puts one depends on the source: a line ending after a table that ends any other container, such as a block quote, an item or a footnote definition, which a blank line after it in the container gives, and at the end of the attached document, a line ending or one that only ends the output after a block whose last leaf, through block quotes, lists and items, is a paragraph, heading, table, rule, code block or HTML block, and one that only ends the output after any other, such as a link reference definition. The first separators already in a place stay, each taking the value and kind the parser gives there if it has another, as the renderer renders both, the others are removed, and a missing one between two blocks is added as a new line ending, so a root emptied of its children holds none and takes phrasing, so two separators that detaching a block between them leaves become one (#283), one appended at the end of an item or left at the start of the document goes (#216, #231), and blocks appended one after the other get the line ending the parser puts between them (#149), each changing the line endings that the HTML has between blocks as the written output reads back. A parsed document has these already. A paragraph with no children left, such as one of breaks alone, cannot be written, so it is removed with one separator beside it, the one after it if there is one, as the blocks around it render the same without it. Inline HTML without a value writes nothing, and inline code without one could be written only as a run of backticks, which is not code, so each is removed, before anything above, and what was on either side meets: text joins, attention merges, and attention or a paragraph it leaves empty is removed, so a link reference after it starts its paragraph and is escaped as such, `[r]\: /u` rather than `[r]: /u`, which reads back as a definition. An HTML block is never empty or blank, as its value is one block construct ([`EventKind::Html`]). A list without items, not counting separators, is written as nothing, or as a lone `-` where it is the only block of an item, so it is removed with one separator beside it, like an empty paragraph, and also before anything above, so the rules below see the items they leave empty: an item of `p` and a list whose only item holds a list without items is written `- p`, where `- p\n  -` read back as a heading. The parser produces none of these. An empty item cannot interrupt a paragraph, and a `-` alone under one is a setext underline, so in an item of a tight list, where no blank line can come between them, a list directly after a paragraph or a link reference definition, which is read from the front of a paragraph, not counting separators, cannot start with an empty item, one with no blocks once its empty paragraphs are removed: such a list's leading empty items are removed, as each next one becomes the first, so items of `p` and a list of an empty item and `a` are written `- p\n  - a`, where `- p\n  -` read back as a heading. Later empty items stay. A list left with no item is removed with one separator beside it, the one after it if there is one, and a list after it then follows the paragraph in turn. Only an ordered list that starts at 1 can interrupt a paragraph, so in an item of a tight list, an ordered list directly after a paragraph or link reference definition, not counting separators, that starts at another number, including one whose leading empty items were removed, is made to start at 1: `- p\n  3. a` reads back as text, so it is written `- p\n  1. a`. Its items and text stay; only its numbering changes. Where something else in the outer list needs a blank line, as below, that list is made loose, so a blank line can come before the ordered list too, which keeps its number. Some blocks in a row in an item of a tight list can be written apart only with a blank line between them, which makes the list loose, and the serializer decides which with the same rule: two paragraphs, two block quotes or two tables, which would otherwise read back as one; a link reference definition, a heading that only a setext heading can write, as it holds a soft or hard break, or an HTML block of kind 7, after a paragraph, which none of them can interrupt, and an HTML block of kind 7 after a link reference definition, for the same reason, and a paragraph, link reference definition or such a heading after a table, whose rows it would be read as, unless the parser ends the table after its last row, as it does once its rows lack more than 16,384 cells of its columns, which is how the parser gives one there; any block after an HTML block of kind 6 or 7, which ends only at a blank line, as it would take the block as more of its lines, so `- <div>\n  a` reads back as one HTML block; and a paragraph, table, link reference definition, such a heading or an HTML block of kind 7 after a list or footnote definition that ends in a paragraph or link reference definition, through the last blocks of any containers in it, which would otherwise continue it lazily, as the parser reads an HTML block of kind 7 there as more of the paragraph (#420). Such a list is made loose, with the paragraphs of all its items, and those blocks stay as they are, as what someone wrote does not change for a list's spacing: items of `a` and `b`, and `c`, are written `- a\n\n  b\n\n- c`, and an empty task and a paragraph `a` after it `- [ ]\n\n  a`. Any other heading there is written as an ATX heading, which interrupts a paragraph and ends the containers around it, with a line ending in its text written as `&#xA;`, so it leaves the list tight, as a parsed heading there always does; the serializer's options are not known here, so a heading with a soft break makes the list loose even when unwrapping would write it as a space. A block after a list that does not end in a paragraph or definition, such as one whose last item is empty or a heading, is written on the next line, a table after a paragraph or link reference definition is written on the next line, its head row escaped where it would read as a delimiter row, and a block after a block quote that ends in a paragraph or link reference definition, through the last blocks of any containers in it, is written after a line of `>`, which is a blank line in a list or footnote definition that ends the quote but makes no list outside the quote loose, as in cmark (#421), so these stay in a tight list. A task item's checkbox is written before its first block other than separators, which the parser reads only as a paragraph, as the GFM spec does, with the spaces and tabs after it, which are the marker's syntax, not text of the paragraph: the parser keeps none of them, and the serializer writes one space, so a built text that starts with a space or tab after it is written encoded. A checkbox with nothing after it is an empty task, which the parser reads where the marker ends its paragraph, so when that paragraph is only breaks, the breaks are removed as above and the paragraph is kept, the only empty paragraph that is: an item of a checkbox alone, or of a checkbox and a hard break, is written `- [ ]`. Attention holding only whitespace and breaks has none left by then, as they move out of it. Anything else after the checkbox keeps it, whitespace text too, which the serializer encodes, so a checkbox and text ` ` is written `- [ ] &#x20;`, and only trailing breaks are removed. Once the rules above have run, a task item whose first block other than separators is not a paragraph, such as one that starts with a definition, stops being a task item. No value is rewritten but as follows, as each already has the form the parser stores, so no character of one changes ([`EventKind`]). The parser stores the last line of a closed fence with its line ending, so a code block value that is not empty and has no final line ending gets LF added: `a` becomes `a\n`. A fence the parser left unclosed runs to the end of its container, so where an edit puts a block or separator after one, as after `` ```\na ``, it is closed, as the writer writes it: the renderer ends an unclosed fence with a line ending in place of the separator a closed one has (#478). An empty value stays, as `` ```\n``` `` reads back as one. An HTML block of kinds 1–5 whose last line does not hold its end condition takes every line after it in its container, blank or not, until one does, so one that a block follows in its container, not counting separators, which only an edit gives, gets a line of its end condition added, before the rules for tight items run, a copy counting as such a block like any other (#467), so that it ends where it did: `<pre>` becomes `<pre>\n</pre>`, with the name of the tag that opens it, and a comment, processing instruction, declaration or CDATA section gets `-->`, `?>`, `>` or `]]>` (#191). So does an HTML block of kind 6 or 7 that ends in a block of kinds 1–5 that continues it under [`ParseOptions::html_block_blank_lines`](crate::ParseOptions::html_block_blank_lines) and that its last line does not close, with the end condition of that block. The last node of the document, attached, keeps a value without a final line ending, as the parser stores one for an unclosed fence or indented code that ends the source without a line ending, such as `` ```\na ``, so normalizing a parsed document leaves it as it is. A label of a link, image, definition or footnote call is written as it is, so it is given the shape that reads back wherever it is written with the default parse options: a line of it after the first that would start a block there, such as `# b`, `> b`, a fence, a list item or an HTML block, which an edit can put in the label, or whose leading tabs would start one at some columns and not at others, or that could be a table's delimiter row under whatever line is written before it, has its leading whitespace written as four spaces, which starts none. An ATX heading or table cell cannot hold a line ending, so in a label there each run of whitespace that holds one becomes one space. A link or image whose label is longer than a full reference's can be, 1,000 bytes as the parser counts them, cannot be written as a reference, so it becomes a resource, with the destination and title of the definition it is bound to, which renders the same: only a shortcut or collapsed reference's can be, as a label is no longer on one line. So does a bound one in a table cell whose label no spelling there binds, as `a\|b`, from which the parser would take the backslash, and, under [`ParseOptions::footnote`](crate::ParseOptions::footnote), a bound shortcut or collapsed image whose label starts with `^`, as `![^` starts no image. Under that option, a link reference definition whose label starts with `^`, with no definition before it in its container, not counting separators, reads back as a footnote definition, so each reference bound to it becomes a resource so, and then it is removed alone, as a definition renders nothing; one that continues a definition before it stays. In a table cell, which the parser splits at each `|` before it reads code or HTML, taking the backslash out of `\|`, inline code with a `|` after an odd number of backslashes gets a space before that `|`, and inline HTML with such a `|` is respelled, inside an attribute value with `&#x7C;` for it and elsewhere with a space before it; and a cell after its row's first loses the line tabulations its text starts with, which the parser reads as whitespace after the pipe. Under [`ParseOptions::html_block_blank_lines`](crate::ParseOptions::html_block_blank_lines), an HTML block of kind 6 or 7 directly after another, which the parser reads as one with it over the blank line between them, is joined to it with a line ending, keeping the first's ID, and the separators between them go, which changes the line endings between them in the HTML but where one line feed separated them. Last, a paragraph, a heading of level 1 or 2, which may be written setext, or an inline document, whose first line would read as another block, an HTML block or a link reference definition, under any of the serializer's options that change that line, as it does not know those it will be written with, starts with new text of a space, with an empty span, which the serializer writes `&#x20;`: as a paragraph that starts with `<div>` once the definition before it is detached. A parsed document's first lines read as the blocks they start, so it gets none. Other lines are left as they are, so a parsed label changes only where one of these holds, such as a line `|-|` under a head of another number of cells, which a head of the right number, written before the label, would make a table. Nothing else changes: text keeps its value, as whitespace that moves out of attention is split off whole and keeps its characters, and the serializer encodes whitespace at the edges of a block, which the parser would otherwise trim.
    ///
    /// A reference is a name, and leads where the first definition of its label in document order does, so being normalized is a property of the whole document, not of each node: removing or relabelling a definition anywhere can leave references elsewhere unbound. A reference that no link reference definition in the document binds reads back as text, so before anything above it becomes that text: the reference keeps its ID, as text of its opening bracket, `[`, or `![` for an image, followed by its children and then new text of `]`, `][]` or `][` with its label and `]` after, for a shortcut, collapsed or full reference, with the label's character escapes and references decoded and each run of whitespace in it that holds a line ending written as one space, as the text around it is then normalized with it. A footnote call that no footnote definition in the document binds becomes text of `[^`, its label, or its identifier without one, decoded the same way, and `]`, with its ID. So `[b][x]` without a definition of `x` becomes text `[b][x]`, which the serializer writes `\[b]\[x]`. Under [`ParseOptions::unbound_references`](crate::ParseOptions::unbound_references), which the default options turn on, a reference or call that reads back as itself unbound stays, and is written as a bound one is: a reference whose label, once normalized, fits a full reference's, but a shortcut directly before a link or footnote call, which is written collapsed, and one directly after a footnote call, which would read back as a full reference's text, and a footnote call whose identifier holds no whitespace. A footnote call inside a link that renders as a link becomes its text the same way, bound or not, as the parser reads no call in a link's text, which the renderer renders already; one that a footnote definition binds, where every link around it is a reference that nothing binds, renders as a call, and stays (contract 3.3). A tree may hold copies of a binding, later definitions or footnote definitions of a label or identifier, which a parsed or built document may have and no edit adds; they bind nothing and render nothing, and stay where they are, with what they hold: a copy's lines can be the only spelling of what is around it, as the continuation of a definition before it or the blank line that shows a list loose, so the tree stays written as its source writes it. A footnote definition binds its identifier when it is the first to end, so of one nested in another of its identifier, the nested one binds and the other is the copy. The renderer counts no footnote call in a copy, so a copy that holds calls changes no footnote number (#225).
    ///
    /// A normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, though it never panics. The commit of a session in which an edit succeeded normalizes the document's tree ([`Editor::commit`]), so an edited document is written normalized. [`Document::parse`] does not normalize, because joining text across a backslash escape or character reference would copy it out of the source: parsed text is split there, adjacent attention of the same kind, such as `*a*_b_`, stays separate, and strikethrough inside strikethrough, such as `~a~~b~~c~`, stays nested. Serializing a parsed document without normalizing it usually gives the same output, but is best effort too: to normalize one, call this in a session and commit it, or use [`crate::normalize_markdown`], which normalizes before serializing.
    ///
    /// In debug builds, a dependent crate's too, `normalize` checks that what it leaves is a valid tree, one that edits could build ([the contract](crate::contract), section 1.2): each value, the content model of each parent, what the containers above each node allow and the document's record of them, which later edits check against, and panics if it is not, which would be a bug in one of its rules. Release builds do not check.
    ///
    /// The IDs of removed text, HTML, code, breaks, attention, links, paragraphs, items, lists, tables, table heads and bodies, link reference definitions and separators, joined text, code and HTML blocks, merged attention and unwrapped strikethrough, emphasis, strong and links no longer refer to nodes in the tree: each is freed, so the session's [`View::node`] gives `None` for it and every call that takes an ID refuses it, and no node takes its slot again. Whitespace split off the edge of a text node is a new node with an empty span, and the text node keeps its ID and span with the rest of its value. So is the leading space a block whose first line would read as another block gets. So are the cells, heads, bodies and separators added to a table, and the space added before a task item's text. A table's rows and cells keep their IDs. An unbound reference keeps its ID and span as the text of its opening bracket, and an unbound footnote call as its text, unless joined into text before them, and the text after a reference's children is a new node with an empty span. Whitespace and breaks that move whole keep their IDs, a code block given a final line ending keeps its ID and span, and so does an HTML block given its end condition. Other IDs stay valid.
    ///
    /// It marks the session's bindings to be rebuilt, as it frees what it removes and makes each
    /// unbound reference text. It frees only what it removes: the trees that the session's edits
    /// left detached stay until the commit, which leaves them behind. A commit right after it, with
    /// no edit between, does not normalize again ([`Editor::commit`]).
    pub fn normalize(&mut self) {
        self.document.normalize_in_session();
        self.stale = true;
        self.changed = true;
        self.normalized = true;
    }
}

#[cfg(test)]
mod tests {
    use crate::stream::{EventKind, Text};
    use crate::{Document, MarkdownOptions, ParseOptions};

    // The commit normalizes again only where an edit succeeded since the session last normalized:
    // a refused edit, or `replace_heading_section` giving `false`, changes nothing, and every
    // other edit that succeeds, an operation of attention too, counts.
    #[test]
    fn the_commit_normalizes_again_only_after_an_edit() {
        let document = Document::parse("# a\n\nb *c*\n", &ParseOptions::default()).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let view = editor.view();
            let root = view.root().id();
            let paragraph = view.root().children().nth(2).unwrap();
            let text = paragraph.first_child().unwrap().id();
            let paragraph = paragraph.id();
            assert!(!editor.normalized);
            editor.normalize();
            assert!(editor.normalized && editor.changed);
            assert!(editor.set_text(paragraph, "x").is_err());
            let other = Document::parse("b\n", &ParseOptions::default()).unwrap();
            assert!(matches!(
                editor.replace_heading_section(root, 1, &other, true, false),
                Ok(false)
            ));
            assert!(editor.normalized);
            editor.set_text(text, "d ").unwrap();
            assert!(!editor.normalized);
            editor.normalize();
            editor.emphasize(paragraph, 0..1).unwrap();
            assert!(!editor.normalized);
            editor.normalize();
            let id = editor
                .append_child(paragraph, EventKind::Text(Text::Literal("e")))
                .unwrap();
            assert!(!editor.normalized);
            editor.normalize();
            editor.detach(id).unwrap();
            assert!(!editor.normalized);
            editor.normalize();
            let kind = editor.view().node(root).unwrap().kind().clone();
            editor.set_kind(root, kind).unwrap();
            assert!(!editor.normalized);
            // The commit right after a normalize leaves behind what the session left detached, and
            // does not normalize again.
            editor.normalize();
            let document = editor.commit();
            assert_eq!(
                document.slots().len(),
                document.root().descendants().count()
            );
            assert_eq!(crate::to_markdown(&document).unwrap(), "# a\n\n*d* *c*\n");
        });
    }

    // The commit trusts the flag: where the session's last normalize is the last change, it does
    // not normalize again. Parsed text is split at a backslash escape, which normalizing joins, so
    // a commit that normalized would leave one text where this one leaves those parsed.
    #[test]
    fn the_commit_skips_its_normalize_after_the_sessions_normalize() {
        for skip in [false, true] {
            let document = Document::parse("a\\*b\n", &ParseOptions::default()).unwrap();
            document.edit(MarkdownOptions::default(), |mut editor| {
                let paragraph = editor.view().root().first_child().unwrap();
                let text = paragraph.first_child().unwrap().id();
                let parsed = paragraph.children().count();
                let paragraph = paragraph.id();
                assert!(parsed > 1);
                editor.set_text(text, "a").unwrap();
                // As `normalize` leaves it, without normalizing.
                editor.normalized = skip;
                let document = editor.commit();
                let texts = document.nodes().children(paragraph.index()).count();
                assert_eq!(texts, if skip { parsed } else { 1 });
            });
        }
    }

    // The session's list holds the root of each tree it detached, so that reading the bindings
    // costs those trees: the session compacts it between edits once it has doubled, keeping each
    // root once and dropping a node that has a parent again, so a run of moves leaves it short,
    // and a rebuild of the bindings trims it to the roots, in the order listed. The commit leaves
    // exactly them behind.
    #[test]
    fn the_sessions_list_is_kept_to_its_detached_roots() {
        let document = Document::parse("a\n\nb\n\nc\n", &ParseOptions::default()).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root();
            let blocks: alloc::vec::Vec<_> = root
                .children()
                .filter(|node| matches!(node.kind(), EventKind::Start(_)))
                .map(crate::NodeRef::id)
                .collect();
            let root = root.id();
            editor.detach(blocks[2]).unwrap();
            for _ in 0..200 {
                for &block in &blocks[..2] {
                    editor.detach(block).unwrap();
                    editor.attach(root, block, None).unwrap();
                    assert!(editor.document().arena().listed().len() <= 65);
                }
            }
            editor.detach(blocks[1]).unwrap();
            assert!(editor.resolution().definition("a").is_none());
            assert_eq!(
                editor.document().arena().listed(),
                [blocks[2].index(), blocks[1].index()]
            );
            // The commit leaves both behind: the arena is the tree, which holds the first block.
            let document = editor.commit();
            assert_eq!(
                document.slots().len(),
                document.root().descendants().count()
            );
            assert_eq!(document.root().children().count(), 1);
        });
    }

    // A refused operation of attention, which plans on a copy and takes it back, leaves the
    // session's list as it was, so a loop of refusals and reads of the view's bindings stays
    // linear.
    #[test]
    fn a_refused_attention_leaves_the_sessions_list_as_it_was() {
        let document = Document::parse("[*a*]\n\n[*a*]: /u\n", &ParseOptions::default()).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root();
            let block = root.first_child().unwrap().id();
            let definition = root
                .descendants()
                .find(|node| matches!(node.kind(), EventKind::Definition { .. }))
                .unwrap()
                .id();
            editor.detach(definition).unwrap();
            assert!(editor.resolution().definition("a").is_none());
            let listed = editor.document().arena().listed().len();
            for _ in 0..100 {
                let refusal = editor.unemphasize(block, 0..3).unwrap_err();
                assert_eq!(refusal.message.rule_id, "in-label");
            }
            assert_eq!(editor.document().arena().listed().len(), listed);
        });
    }

    // `Editor::normalize` neither puts off the compacting of the session's list, which keeps its
    // limit, nor leaves it holding what normalizing freed: once normalizing has freed a quarter
    // as many nodes as the list holds since it was last compacted, it is compacted.
    #[test]
    fn normalizing_keeps_the_sessions_list_short() {
        let document =
            Document::parse("a\n\nb\n\nc\n\n[a]: /u\n", &ParseOptions::default()).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root();
            let blocks: alloc::vec::Vec<_> = root
                .children()
                .filter(|node| matches!(node.kind(), EventKind::Start(_)))
                .map(crate::NodeRef::id)
                .collect();
            let root = root.id();
            editor.detach(blocks[2]).unwrap();
            // A move and a normalize each time round, which frees nothing: the list is compacted
            // once it passes its limit, as without the normalize.
            for _ in 0..200 {
                editor.detach(blocks[1]).unwrap();
                editor.attach(root, blocks[1], None).unwrap();
                editor.normalize();
                assert!(editor.document().arena().listed().len() <= 65);
            }
            // Texts detached, each a tree, and attached again, then joined by normalizing, which
            // frees all but one: the list, which listed each, is compacted.
            let texts: alloc::vec::Vec<_> = (0..200)
                .map(|_| {
                    editor
                        .append_child(blocks[0], EventKind::Text(Text::Literal("x")))
                        .unwrap()
                })
                .collect();
            for &text in &texts {
                editor.detach(text).unwrap();
            }
            for &text in &texts {
                editor.attach(blocks[0], text, None).unwrap();
            }
            assert!(editor.document().arena().listed().len() >= 100);
            editor.normalize();
            assert_eq!(editor.document().arena().listed(), [blocks[2].index()]);
            // The commit leaves the detached block behind: the arena is the tree, whose first block
            // holds the one joined text.
            let document = editor.commit();
            assert_eq!(
                document.slots().len(),
                document.root().descendants().count()
            );
            let first = document
                .root()
                .children()
                .find(|node| matches!(node.kind(), EventKind::Start(_)));
            assert_eq!(first.unwrap().children().count(), 1);
        });
    }

    // A commit compacts the arena only where the session or normalizing unlinked or made a node:
    // a session in which nothing succeeded, one whose edits only set kinds, and one whose
    // operation of attention was refused once it had made its copy, which it takes back, give the
    // document back with its arena where it was; one that detached a node, or whose normalize
    // removed one, compacts it.
    #[test]
    fn a_commit_compacts_only_where_a_node_was_unlinked_or_made() {
        let document = Document::parse("a\n\n# h\n", &ParseOptions::default()).unwrap();
        let first = |document: &Document<&str>| {
            let slot = document.arena().slots_from(0).next().flatten();
            slot.map(core::ptr::from_ref)
        };
        let before = first(&document);
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root().id();
            assert!(editor.detach(root).is_err());
            editor.commit()
        });
        assert_eq!(first(&document), before);
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root().id();
            let kind = editor.view().root().kind().clone();
            editor.set_kind(root, kind).unwrap();
            let text = editor
                .view()
                .root()
                .first_child()
                .unwrap()
                .first_child()
                .unwrap()
                .id();
            editor
                .set_kind(text, EventKind::Text(Text::Literal("b")))
                .unwrap();
            editor.commit()
        });
        assert_eq!(first(&document), before);
        assert_eq!(crate::to_markdown(&document).unwrap(), "b\n\n# h\n");
        let compacted = document
            .clone()
            .edit(MarkdownOptions::default(), |mut editor| {
                let heading = editor
                    .view()
                    .root()
                    .first_child()
                    .unwrap()
                    .next_sibling()
                    .unwrap()
                    .id();
                editor.detach(heading).unwrap();
                editor.commit()
            });
        assert_ne!(first(&compacted), before);
        assert_eq!(
            compacted.arena().len(),
            compacted.root().descendants().count()
        );
        let compacted = document.edit(MarkdownOptions::default(), |mut editor| {
            let text = editor
                .view()
                .root()
                .first_child()
                .unwrap()
                .first_child()
                .unwrap()
                .id();
            editor
                .set_kind(text, EventKind::Text(Text::Literal("")))
                .unwrap();
            editor.commit()
        });
        assert_ne!(first(&compacted), before);
        assert_eq!(crate::to_markdown(&compacted).unwrap(), "# h\n");
        assert_eq!(
            compacted.arena().len(),
            compacted.root().descendants().count()
        );
        // The refused operation's copy can grow the arena, which moves its slots, so where they
        // are is read once it is taken back.
        let document = Document::parse("x [*a*] y\n", &ParseOptions::default()).unwrap();
        let (document, before) = document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root().id();
            let paragraph = editor.view().root().first_child().unwrap().id();
            let refusal = editor.unemphasize(paragraph, 0..5).unwrap_err();
            assert_eq!(refusal.message.rule_id, "in-label");
            let before = first(&editor.document);
            let kind = editor.view().root().kind().clone();
            editor.set_kind(root, kind).unwrap();
            (editor.commit(), before)
        });
        assert_eq!(first(&document), before);
        assert_eq!(crate::to_markdown(&document).unwrap(), "x [*a*] y\n");
    }
}

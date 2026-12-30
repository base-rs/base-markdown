// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Which definition binds each name of a document, as a context borrowed while it is read.
use crate::bindings::{Lookup, Scratch, Table};
use crate::document::{Document, DocumentEvents, NodeIndex, NodeTable};
use crate::stream::StreamError;
use crate::{Committed, NodeId, NodeRef, Session, View};
use alloc::{borrow::Cow, string::String, vec::Vec};
use core::{convert::TryFrom, marker::PhantomData};

/// The bindings of a document's references and footnote calls, in each of its trees: the document's
/// own, which is all of it outside an editing session, and, in a session's
/// ([`Editor::resolution`](crate::Editor::resolution)), every tree detached in the session too:
/// which definition each label names, the first in document order whose label matches a
/// reference's, as the parser matches labels, and the first footnote definition with a call's
/// identifier to end, which is one nested in another of its identifier before the other (contract
/// 2.2).
///
/// [`Document::resolve`] builds one in one walk of each tree, the document's, and, in a session,
/// each that it detached, whose roots the session lists, never of the arena. It files the
/// definitions of each tree by a hash of their keys, with an overflow ordered by key for keys whose
/// hashes collide, so that each lookup takes constant time usually and at most time logarithmic in
/// the number of keys, whatever they are. The document stores no binding, so a resolution built
/// after an edit sees it. A resolution borrows the document, so the document cannot move into an
/// editing session while it lives: build one, make every query that needs bindings with it, and
/// build another after editing, or use the session's own
/// ([`Editor::resolution`](crate::Editor::resolution)). The queries that read the document as it
/// binds take time linear in what they read, given one, but for the heading anchors of
/// [`headings`](Self::headings) and of `render_node` with `heading_ids`. A detached tree, which
/// only a session holds, is a tree of its own, whose references its own definitions bind.
///
/// Rendering the whole document, writing it, [`Document::events`] and normalizing build what
/// they need themselves.
///
/// Its marker says whose document it resolves, as a [`NodeRef`]'s does, and its queries give nodes
/// of that marker. It comes after the text type, unlike a `NodeRef`'s, as the text type's default
/// came first. A committed document's, of marker [`Committed`], gives the document and writes
/// it as Markdown. An editing session's, a [`ViewResolution`](crate::ViewResolution), of marker
/// [`Session`], gives its [`View`](Resolution::view) and its nodes by ID ([`Resolution::node`]),
/// but not the document, nor Markdown, of it or of any of its nodes, which only the commit
/// settles:
///
/// ```compile_fail,E0599
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
/// document.edit(MarkdownOptions::default(), |mut editor| {
///     let resolution = editor.resolution();
///     base_markdown::to_markdown(resolution.document()).unwrap();
/// });
/// ```
///
/// ```compile_fail,E0599
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
/// document.edit(MarkdownOptions::default(), |mut editor| {
///     let resolution = editor.resolution();
///     let root = resolution.at(resolution.view().root()).unwrap();
///     root.to_markdown_node(&MarkdownOptions::default()).unwrap();
/// });
/// ```
#[derive(Clone, Debug)]
pub struct Resolution<'d, S = String, B = Committed> {
    document: &'d Document<S>,
    // Its own, or those of an editing session, which keeps them valid (`crate::editor`).
    bindings: Cow<'d, Bindings>,
    marker: PhantomData<fn() -> B>,
}

// What a resolution reads of a document, which owns nothing of it: the table of each tree's
// definitions, and the tree of each node of a detached tree, which only a session holds, so that
// they cost the document's tree and those detached trees, never the arena.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bindings {
    // The table of each tree's definitions: the document's tree first, then each detached one.
    tables: Vec<Table>,
    // The nodes of the detached trees, each with its place in `trees`. A node not here is in the
    // document's tree.
    detached: NodeTable,
    // The tree of each node of `detached`, by its place there, an index into `tables`.
    trees: Vec<u32>,
    // The tree whose table is empty, which every detached tree that holds no definition shares,
    // as a tree of phrasing does, if one has been added, so that each such tree costs no table of
    // its own (`Bindings::empty_tree`).
    empty: Option<u32>,
    // The arena's length that the bindings cover: an edit that keeps them files the nodes it made
    // from there on (`Editor::keep`).
    pub(crate) covered: usize,
}

impl Bindings {
    // The bindings of `document`, in one walk of each of its trees: the document's, then each
    // that its editing session detached, whose roots its list holds (`Arena::listed`), so in time
    // linear in those trees and the list, and the roots of those trees, each once, in the order
    // the list gave them.
    pub(crate) fn build<S: AsRef<str>>(document: &Document<S>) -> (Self, Vec<NodeIndex>) {
        let nodes = document.arena();
        let source = document.source();
        let mut bindings = Self {
            tables: alloc::vec![Table::new(source, nodes.view(), NodeIndex::ROOT)],
            covered: nodes.len(),
            ..Self::default()
        };
        let mut roots = Vec::new();
        for &root in nodes.listed() {
            if !nodes.detached_root(root) || bindings.detached.get(root).is_some() {
                continue;
            }
            let tree = match Table::of_tree(source, nodes.view(), root) {
                Some(table) => bindings.add(table),
                None => bindings.empty_tree(),
            };
            for id in document.nodes().descendants(root) {
                bindings.file(id, tree);
            }
            roots.push(root);
        }
        // The list holds the root of every detached tree, so the trees hold every live node.
        debug_assert_eq!(
            document.nodes().descendants(NodeIndex::ROOT).count() + bindings.detached.len(),
            nodes.live_len(),
            "a session lists the root of every tree it detached"
        );
        (bindings, roots)
    }

    // The bindings of `document`, as `Bindings::build` gives them.
    pub(crate) fn new<S: AsRef<str>>(document: &Document<S>) -> Self {
        Self::build(document).0
    }

    // Add the tree whose definitions `table` holds, giving its number.
    pub(crate) fn add(&mut self, table: Table) -> u32 {
        let tree =
            u32::try_from(self.tables.len()).expect("an arena holds fewer trees than u32::MAX");
        self.tables.push(table);
        tree
    }

    // The tree whose table is empty, which the detached trees that hold no definition share,
    // added the first time it is asked for.
    pub(crate) fn empty_tree(&mut self) -> u32 {
        if let Some(tree) = self.empty {
            return tree;
        }
        let tree = self.add(Table::default());
        self.empty = Some(tree);
        tree
    }

    // The detached tree that holds `id`, or `None` for one in the document's tree.
    #[inline]
    pub(crate) fn tree(&self, id: NodeIndex) -> Option<u32> {
        self.detached.get(id).map(|at| self.trees[at])
    }

    // File `id`, a node of a detached tree, in the tree `tree`.
    pub(crate) fn file(&mut self, id: NodeIndex, tree: u32) {
        let at = self.detached.insert(id);
        if at == self.trees.len() {
            self.trees.push(tree);
        } else {
            self.trees[at] = tree;
        }
    }

    // The lookup of the tree that holds `id`, a node of the document.
    #[inline]
    pub(crate) fn lookup(&self, id: NodeIndex) -> Lookup<'_> {
        let tree = self.tree(id).map_or(0, |tree| tree as usize);
        Lookup::Borrowed(&self.tables[tree])
    }
}

impl<'d, S: AsRef<str>, B> Resolution<'d, S, B> {
    // The resolution of `document`, with bindings of its own.
    pub(crate) fn new(document: &'d Document<S>) -> Self {
        Self::with(document, Cow::Owned(Bindings::new(document)))
    }

    // The resolution of `document` with `bindings`, which must be its own.
    pub(crate) fn with(document: &'d Document<S>, bindings: Cow<'d, Bindings>) -> Self {
        Self {
            document,
            bindings,
            marker: PhantomData,
        }
    }

    // The lookup of the tree that holds `id`, a node of the document.
    pub(crate) fn lookup(&self, id: NodeIndex) -> Lookup<'_> {
        self.bindings.lookup(id)
    }

    /// The node `node` of this resolution's document, resolved, whose queries read it as the
    /// document binds it, or `None` for another document's node, which is found by comparing
    /// their documents' addresses, in constant time. A session's resolution is given only the
    /// session's nodes, which its brand admits, so for it this is never `None`.
    pub fn at<'a>(&'a self, node: NodeRef<'d, B, S>) -> Option<ResolvedRef<'a, 'd, B, S>> {
        let resolution = self;
        let index = node.index();
        core::ptr::eq(node.document(), self.document).then_some(ResolvedRef { index, resolution })
    }

    /// The link reference definition that a reference labelled `label` leads to in the attached
    /// document: the first in document order whose label matches, as the parser matches labels.
    pub fn definition(&self, label: &str) -> Option<NodeRef<'d, B, S>> {
        let root = NodeIndex::ROOT;
        self.lookup(root)
            .definition(self.document.context(), label, &mut Scratch::default())
            .map(|index| NodeRef::new(self.document, index))
    }

    /// The footnote definition that a footnote call with the normalized identifier `identifier`
    /// calls in the attached document: the first with that identifier to end, which is the
    /// first in document order unless one is nested in another of its identifier, as that one
    /// is the one rendered.
    pub fn footnote_definition(&self, identifier: &str) -> Option<NodeRef<'d, B, S>> {
        let root = NodeIndex::ROOT;
        self.lookup(root)
            .footnote_definition(self.document.context(), identifier, &mut Scratch::default())
            .map(|index| NodeRef::new(self.document, index))
    }

    /// The headings of the attached document, with their text and anchors, by the HTML writer's
    /// rules. Filtered headings still reserve their anchors. The anchors are kept in a map ordered
    /// by slug, so headings that share a long prefix may take time logarithmic in the number of
    /// headings for each byte of their text (`design/linear-time.md`).
    pub fn headings(&self, options: &crate::HeadingOptions) -> Vec<crate::HeadingEntry<'d, B, S>> {
        let root = NodeIndex::ROOT;
        self.document.headings_with(*options, self.lookup(root))
    }

    /// Render the whole document through the shared event HTML writer, as
    /// [`Document::render_html`] does, with this resolution's bindings.
    ///
    /// # Errors
    /// Propagates output writer errors.
    pub fn render_html(
        &self,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        let root = NodeIndex::ROOT;
        self.document
            .render_node_with(root, options, output, self.lookup(root))
    }
}

impl<'d, S: AsRef<str>> Resolution<'d, S> {
    /// The document that this resolves.
    pub fn document(&self) -> &'d Document<S> {
        self.document
    }

    /// Serialize the whole document, as [`crate::to_markdown_with_options`] does, with this
    /// resolution's bindings.
    ///
    /// # Errors
    /// As [`crate::to_markdown_with_options`].
    pub fn to_markdown(
        &self,
        options: &crate::MarkdownOptions,
    ) -> Result<String, crate::message::Message> {
        let root = NodeIndex::ROOT;
        crate::markdown::write_node(self.document, root, options, false, Some(self.lookup(root)))
            .map(|(output, _)| output)
    }
}

impl<'d, 'id, S: AsRef<str>> Resolution<'d, S, Session<'id>> {
    /// The view of the session's document that this resolves.
    pub fn view(&self) -> View<'d, 'id, S> {
        View::new(self.document)
    }

    /// The node that `id` names, resolved, as [`View::node`] gives it, or `None` for an ID that
    /// names no live node: [`Resolution::at`] of [`Resolution::view`]'s node, in one call. A node
    /// of [`Editor::view`](crate::Editor::view) cannot be passed to `at` instead, as
    /// [`Editor::resolution`](crate::Editor::resolution) holds the editor mutably while its
    /// resolution lives (E0502).
    pub fn node(&self, id: NodeId<'id>) -> Option<ResolvedRef<'_, 'd, Session<'id>, S>> {
        self.at(self.view().node(id)?)
    }
}

/// A node of a resolved document, read with its resolution's bindings, which [`Resolution::at`]
/// gives, a committed document's node or a session's, or, for a session's, [`Resolution::node`]
/// by its ID: the queries that read the
/// node as its document binds it. It does not navigate: [`ResolvedRef::node`] gives the node
/// back, whose reads walk its tree. It borrows the resolution for `'a` and the document for `'d`:
/// what it reads of the document alone, its node and destination, lives as long as the document,
/// and what reads the bindings, its events, as long as the resolution.
pub struct ResolvedRef<'a, 'd, B = Committed, S = String> {
    // The node's index in the resolution's document, which, with its marker, says whose node it
    // is.
    index: NodeIndex,
    resolution: &'a Resolution<'d, S, B>,
}

impl<B, S> Clone for ResolvedRef<'_, '_, B, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B, S> Copy for ResolvedRef<'_, '_, B, S> {}

impl<B, S> core::fmt::Debug for ResolvedRef<'_, '_, B, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ResolvedRef").field(&self.node()).finish()
    }
}

impl<'d, B, S> ResolvedRef<'_, 'd, B, S> {
    /// The node, whose reads walk its tree, for the document's lifetime.
    pub fn node(self) -> NodeRef<'d, B, S> {
        NodeRef::new(self.resolution.document, self.index)
    }
}

impl<'a, 'd, B, S: AsRef<str>> ResolvedRef<'a, 'd, B, S> {
    /// The destination and title that the node, a link or image, leads to: its own for a
    /// resource, and for a reference those of the definition it is bound to, in the tree that
    /// holds it, which is the document when it is attached and the detached subtree otherwise, as
    /// it renders. `None` for an unbound reference or a node that is not a link or image. It
    /// borrows for the document's lifetime.
    pub fn destination(self) -> Option<(&'d str, Option<&'d str>)> {
        let (document, id) = (self.resolution.document, self.index);
        let kind = self.node().kind();
        let cx = document.context();
        let lookup = self.resolution.lookup(id);
        crate::bindings::destination(document.source(), document.arena(), kind, |label| {
            lookup.definition(cx, label, &mut Scratch::default())
        })
    }

    /// The events of the node's subtree, without surrounding document events unless it is the
    /// root, with each reference bound in the tree that holds it, as [`Document::events`] gives
    /// the attached document's.
    pub fn subtree_events(self) -> DocumentEvents<'a, S> {
        let id = self.index;
        self.resolution
            .document
            .events_with(id, self.resolution.lookup(id))
    }

    /// Plain semantic text of the node's subtree, including image alternative text, code and raw
    /// HTML, with each reference or footnote call that nothing binds as the text it renders as, as
    /// [`ResolvedRef::subtree_events`] gives it.
    pub fn text_content(self) -> String {
        let id = self.index;
        self.resolution
            .document
            .collect_text::<false>(id, &mut Some(self.resolution.lookup(id)))
    }

    /// Render one subtree through the shared event HTML writer.
    ///
    /// A row, or a table's head or body, is rendered by its table's columns, which its head row,
    /// the first row of its first part, defines, and which finding takes constant time and
    /// counting time linear in them: padded with an empty cell for each column it lacks, aligned
    /// as its column, and without its cells after the last column, or as written where the table
    /// declares no columns. The bound on the cells the renderer adds to a table's rows counts from the
    /// subtree's first row, so a row past it is padded alone where rendering its table gives it
    /// one cell (see [`Tag::Table`](crate::stream::Tag::Table)). A cell alone has no column, as finding its place in its row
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
    /// in the tree's table for each call and footnote definition passed.
    ///
    /// # Errors
    /// Propagates output writer errors.
    pub fn render_node(
        self,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        let id = self.index;
        self.resolution
            .document
            .render_node_with(id, options, output, self.resolution.lookup(id))
    }

    /// Read `markdown` as the children of the node, the parent, would be read written there, into
    /// a fragment: a document of its own, whose root holds them, which
    /// [`Editor::insert_from`](crate::Editor::insert_from) copies into the parent. It is read
    /// against the document as it is, so replacing a node's children is pasting over them: extract
    /// them first, so that the definitions they hold are gone before `markdown` is read, then
    /// resolve and read it. To replace a node's children with what `markdown` reads as there:
    ///
    /// ```
    /// use base_markdown::{
    ///     stream::{EventKind, StreamError, Tag, Target}, to_markdown, Document, InsertOptions,
    ///     MarkdownOptions, ParseOptions,
    /// };
    ///
    /// # fn main() -> Result<(), StreamError> {
    /// let options = ParseOptions::gfm();
    /// let document = Document::parse("Old text.\n".to_owned(), &options)?;
    /// let markdown = "Visit www.google.com for more details.";
    /// let document = document.edit(MarkdownOptions::default(), |mut editor| {
    ///     let paragraph = editor.view().root().first_child().unwrap().id();
    ///
    ///     // Reading first refuses what reading after extracting would, as below, so a refused
    ///     // fragment changes nothing.
    ///     let resolution = editor.resolution();
    ///     resolution.node(paragraph).unwrap().parse_children(markdown)?;
    ///     editor.extract_children(paragraph)?;
    ///     let resolution = editor.resolution();
    ///     let fragment = resolution.node(paragraph).unwrap().parse_children(markdown);
    ///     let fragment = fragment.expect("a fragment read once is read again without the old children");
    ///     let children = fragment.root().children();
    ///     editor.insert_from(paragraph, None, children, &InsertOptions::default())?;
    ///
    ///     // The literal autolink is parsed into a link.
    ///     let view = editor.view();
    ///     let link = view.node(paragraph).unwrap().children().nth(1).unwrap();
    ///     assert!(matches!(
    ///         link.kind(),
    ///         EventKind::Start(Tag::Link(Target::Resource { destination, .. }))
    ///             if destination.resolve(view.source()).ok() == Some("https://www.google.com")
    ///     ));
    ///     Ok::<_, StreamError>(editor.commit())
    /// })?;
    /// assert_eq!(
    ///     to_markdown(&document).unwrap(),
    ///     "Visit www.google.com for more details.\n"
    /// );
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// `markdown` is read with the document's [`Document::parse_options`], so the fragment is
    /// what a parse of the document could produce, but for frontmatter, as below.
    ///
    /// The parent decides how `markdown` is read, by its kind alone. A paragraph, heading, table
    /// cell, emphasis, strong, strikethrough, link or image holds phrasing, so `markdown` is read
    /// as the content of one paragraph, and the fragment's root holds that content, as an inline
    /// document does: it must parse into one paragraph, or into nothing, such as an empty or blank
    /// fragment, which gives a root that holds nothing. In a table cell it is read as the content
    /// of a cell, which is one line and ends at a `|` that is not escaped, and in a link as the
    /// text of a link, where literal autolinks do not form and whitespace at the edges stays, so
    /// `a\|b` in a cell is `a|b`, and `www.a.com` and `# h` in a link are text, as they read back.
    /// It must then parse into the content of one cell or link: a fragment such as `a | b` or
    /// `a\nb` in a cell, or one that holds a link, such as `[b](/u)` or a reference, or whose
    /// brackets would take the link's own, such as `[a` or `a\`, in a link, which the parser would
    /// read as ending the cell or the link, or as a link in place of the one around it, is
    /// rejected. Deeper in a cell or link it is read as a paragraph's phrasing, and what it holds
    /// that a container above the parent cannot spell, such as a break in a heading of level 3 to 6
    /// (see [`Tag::Heading`](crate::stream::Tag::Heading)), is read, and the writer refuses it
    /// (contract 1.2). The document root, a block quote, an item or a footnote definition holds
    /// blocks, so `markdown` is read as a document's blocks, and the fragment is that document;
    /// [`Editor::insert_from`](crate::Editor::insert_from) gives the copies the separators the
    /// parser writes where they go.
    ///
    /// A reference or footnote call in `markdown` is a name, as in a parsed document, which the
    /// parser reads as one where a definition binds its label: one of the fragment's own, or one
    /// of the tree that holds `parent`, the attached document or a detached subtree, as this
    /// resolution binds it, so as of when it is read, without the children extracted before it.
    /// One that nothing binds stays text. Under
    /// [`ParseOptions::unbound_references`](crate::ParseOptions::unbound_references), every
    /// reference and call is one whatever the definitions, so it reads none outside the fragment,
    /// and one that nothing binds is unbound. Inside a
    /// link, which cannot hold a footnote reference, a footnote call stays text. A block
    /// fragment's own definitions are in it, and copying it copies them.
    ///
    /// `markdown` is read as though it were not at the start of a document, so frontmatter is
    /// never read: `---` fences read as thematic breaks or setext underlines, as they would
    /// anywhere else. The fragment's values are ranges of its own source, the text `markdown` is
    /// read in, and copying it owns them, so the fragment can be dropped afterwards.
    ///
    /// `markdown` is parsed once, in time linear in its size, plus, for each label of a reference
    /// or footnote call in it that the fragment does not define, one lookup in this resolution,
    /// but with unbound references none.
    ///
    /// # Errors
    /// Rejects a leaf parent with [`StreamError::Unbalanced`]. Rejects with [`StreamError::InvalidNesting`] a list, table,
    /// table head, table body or table row parent, which holds no Markdown that parses on its own,
    /// and, for a parent that holds phrasing, a fragment that parses into anything other than one
    /// paragraph, such as `# h`, `a\n\nb`, `- x`, a setext heading or a definition, as its
    /// blocks cannot be in the parent, or, in a table cell or link, into anything other than the
    /// content of one cell or link, as above. So reading the fragment before extracting the
    /// children refuses what reading it after would, and a replacement that reads it first
    /// changes nothing when it is refused: a parent that holds blocks is refused only for its
    /// kind, and one that holds phrasing, which is refused for the fragment's shape too, holds no
    /// definition, so extracting its children changes nothing that the fragment reads against.
    pub fn parse_children(self, markdown: &str) -> Result<Document<String>, StreamError> {
        let (document, parent) = (self.resolution.document, self.index);
        if document.parse_options().unbound_references {
            let table = crate::bindings::Table::default();
            return document.parse_fragment_into(parent, markdown, &table);
        }
        let lookup = self.resolution.lookup(parent);
        document.parse_fragment_into(parent, markdown, lookup.table())
    }
}

impl<S: AsRef<str>> ResolvedRef<'_, '_, Committed, S> {
    /// Serialize the node's subtree with formatting options, its references bound as the resolution
    /// binds them.
    ///
    /// The output always uses LF line endings. Non-empty block subtrees end with a line ending; inline (phrasing) subtrees, such as text, emphasis, or a link, are returned without an added line ending.
    ///
    /// A phrasing subtree is written as [`to_markdown`](crate::to_markdown) writes the inline document that holds only it, without the line ending that [`to_markdown`](crate::to_markdown) ends the output with, so it is escaped as a paragraph's content and reads back on its own as that node in a paragraph: text `a ` is written `a&#x20;`, as a paragraph would drop its space. A reference or footnote call reads back so only beside its definition, a soft break, which no paragraph starts or ends with, reads back as text that holds its line ending, and inline HTML that a line holds alone, which starts an HTML block, does not read back, as [the contract](crate::contract), section 3.3, states. A hard break, which no paragraph ends with, and inline code without a value have no spelling on their own, and return `unwritable-node`. So does a definition whose label starts with `^` and would read as a footnote definition's, which is written only as a continuation line of the definition before it. A table cell is written as its content is in a table.
    ///
    /// A normalized tree serializes correctly and stably, or is refused (`unwritable-node`), and writing any other tree is best effort, whose output may read back as a different tree, as [the contract](crate::contract), section 5, states. A document that an editing session gave back after an edit is normalized ([`Editor::commit`](crate::Editor::commit)), as is one built from events, which [`DocumentBuilder::finish`](crate::DocumentBuilder::finish) gives in a session; a parsed one is not, so normalize it first, in a session ([`Editor::normalize`](crate::Editor::normalize)), or through [`normalize_markdown`](crate::normalize_markdown).
    ///
    /// # Errors
    /// Returns invalid formatting options, unsupported syntax metadata, content nested more than 128 levels below the node, or a node without a spelling under the document's options (`unwritable-node`), as for [`to_markdown`](crate::to_markdown). An item serialized on its own is written with its number ([`crate::NodeSyntax::Item`]), as in its list, which it looks up in constant time.
    pub fn to_markdown_node(
        self,
        options: &crate::MarkdownOptions,
    ) -> Result<String, crate::message::Message> {
        let (document, node) = (self.resolution.document, self.index);
        let lookup = self.resolution.lookup(node);
        crate::markdown::write_node(document, node, options, false, Some(lookup))
            .map(|(output, _)| output)
    }
}

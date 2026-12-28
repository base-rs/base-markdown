// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Which definition binds each name of a document, as a context borrowed while it is read.
use crate::bindings::{Lookup, Scratch, Table};
use crate::document::{Document, DocumentEvents, NodeId, NodeIndex, NodeTable};
use crate::stream::StreamError;
use alloc::{borrow::Cow, boxed::Box, string::String, vec::Vec};
use core::convert::TryFrom;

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
/// binds take time linear in what they read, given one. A detached tree, which only a session
/// holds, is a tree of its own, whose references its own definitions bind.
///
/// Rendering the whole document, writing it, [`Document::events`] and normalizing build what
/// they need themselves.
#[derive(Clone, Debug)]
pub struct Resolution<'d, S = String> {
    document: &'d Document<S>,
    // Its own, or those of an editing session, which keeps them valid (`crate::editor`).
    bindings: Cow<'d, Bindings>,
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

impl<'d, S: AsRef<str>> Resolution<'d, S> {
    // The resolution of `document`, with bindings of its own.
    pub(crate) fn new(document: &'d Document<S>) -> Self {
        Self::with(document, Cow::Owned(Bindings::new(document)))
    }

    // The resolution of `document` with `bindings`, which must be its own.
    pub(crate) fn with(document: &'d Document<S>, bindings: Cow<'d, Bindings>) -> Self {
        Self { document, bindings }
    }

    /// The document that this resolves.
    pub fn document(&self) -> &'d Document<S> {
        self.document
    }

    // The lookup of the tree that holds `id`, a node of the document.
    pub(crate) fn lookup(&self, id: NodeIndex) -> Lookup<'_> {
        self.bindings.lookup(id)
    }

    /// The link reference definition that a reference labelled `label` leads to in the attached
    /// document: the first in document order whose label matches, as the parser matches labels.
    pub fn definition(&self, label: &str) -> Option<NodeId> {
        let root = NodeIndex::ROOT;
        self.lookup(root)
            .definition(self.document.context(), label, &mut Scratch::default())
            .map(NodeId::new)
    }

    /// The footnote definition that a footnote call with the normalized identifier `identifier`
    /// calls in the attached document: the first with that identifier to end, which is the
    /// first in document order unless one is nested in another of its identifier, as that one
    /// is the one rendered.
    pub fn footnote_definition(&self, identifier: &str) -> Option<NodeId> {
        let root = NodeIndex::ROOT;
        self.lookup(root)
            .footnote_definition(self.document.context(), identifier, &mut Scratch::default())
            .map(NodeId::new)
    }

    /// The destination and title that link or image `id` leads to: its own for a resource, and
    /// for a reference those of the definition it is bound to, in the tree that holds it, which
    /// is the document when it is attached and the detached subtree otherwise, as it renders.
    /// `None` for an unbound reference or a node that is not a link or image.
    pub fn destination(&self, id: NodeId) -> Option<(&'d str, Option<&'d str>)> {
        let (document, id) = (self.document, id.index());
        let kind = &document.nodes().get(id)?.kind;
        let cx = document.context();
        let lookup = self.lookup(id);
        crate::bindings::destination(document.source(), document.arena(), kind, |label| {
            lookup.definition(cx, label, &mut Scratch::default())
        })
    }

    /// The events of the subtree under `id`, without surrounding document events unless `id` is
    /// the root, with each reference bound in the tree that holds it, as
    /// [`Document::events`] gives the attached document's. An invalid ID yields no events.
    pub fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, S> {
        let id = id.index();
        match self.document.nodes().get(id) {
            Some(_) => self.document.events_with(id, self.lookup(id)),
            None => self.document.events_with(id, Lookup::Owned(Box::default())),
        }
    }

    /// Plain semantic text of the subtree under `id`, including image alternative text, code and
    /// raw HTML, with each reference or footnote call that nothing binds as the text it renders
    /// as, as [`Resolution::subtree_events`] gives it. An invalid ID gives no text.
    pub fn text_content(&self, id: NodeId) -> String {
        let id = id.index();
        if self.document.nodes().get(id).is_none() {
            return String::new();
        }
        self.document
            .collect_text::<false>(id, &mut Some(self.lookup(id)))
    }

    /// The headings of the attached document, with their text and anchors, by the HTML writer's
    /// rules. Filtered headings still reserve their anchors.
    pub fn headings(&self, options: &crate::HeadingOptions) -> Vec<crate::HeadingEntry> {
        let root = NodeIndex::ROOT;
        let headings = self.document.headings_with(*options, self.lookup(root));
        let entry = |(node, level, text, anchor)| crate::HeadingEntry {
            node: NodeId::new(node),
            level,
            text,
            anchor,
        };
        headings.into_iter().map(entry).collect()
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
    /// Rejects invalid node IDs, before writing anything, and propagates output writer errors.
    pub fn render_node(
        &self,
        id: NodeId,
        options: &crate::CompileOptions,
        output: &mut impl core::fmt::Write,
    ) -> Result<(), StreamError> {
        let id = id.index();
        if self.document.nodes().get(id).is_none() {
            return Err(StreamError::InvalidRange);
        }
        self.document
            .render_node_with(id, options, output, self.lookup(id))
    }

    /// Read `markdown` as the children of `parent` would be read written there, into a fragment: a
    /// document of its own, whose root holds them, which
    /// [`Editor::insert_from`](crate::Editor::insert_from) copies into `parent`. It is read against
    /// the document as it is, so replacing a node's children is pasting over them: extract them
    /// first, so that the definitions they hold are gone before `markdown` is read, then resolve
    /// and read it. To replace a node's children with what `markdown` reads as there:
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
    /// let paragraph = document.children(document.root()).next().unwrap();
    /// let markdown = "Visit www.google.com for more details.";
    /// let mut editor = document.edit(MarkdownOptions::default());
    ///
    /// // Reading first refuses what reading after extracting would, as below, so a refused
    /// // fragment changes nothing.
    /// editor.resolution().parse_children(paragraph, markdown)?;
    /// editor.extract_children(paragraph)?;
    /// let fragment = editor
    ///     .resolution()
    ///     .parse_children(paragraph, markdown)
    ///     .expect("a fragment read once is read again without the old children");
    /// let children = fragment.children(fragment.root());
    /// editor.insert_from(paragraph, None, &fragment, children, &InsertOptions::default())?;
    ///
    /// // The literal autolink is parsed into a link.
    /// let view = editor.view();
    /// let link = view.children(paragraph).nth(1).unwrap();
    /// assert!(matches!(
    ///     &view.node(link).unwrap().kind,
    ///     EventKind::Start(Tag::Link(Target::Resource { destination, .. }))
    ///         if destination.resolve(view.source()).ok() == Some("https://www.google.com")
    /// ));
    /// let document = editor.commit();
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
    /// Rejects an invalid parent ID with [`StreamError::InvalidRange`] and a leaf parent with
    /// [`StreamError::Unbalanced`]. Rejects with [`StreamError::InvalidNesting`] a list, table,
    /// table head, table body or table row parent, which holds no Markdown that parses on its own,
    /// and, for a parent that holds phrasing, a fragment that parses into anything other than one
    /// paragraph, such as `# h`, `a\n\nb`, `- x`, a setext heading or a definition, as its
    /// blocks cannot be in the parent, or, in a table cell or link, into anything other than the
    /// content of one cell or link, as above. So reading the fragment before extracting the
    /// children refuses what reading it after would, and a replacement that reads it first
    /// changes nothing when it is refused: a parent that holds blocks is refused only for its
    /// kind, and one that holds phrasing, which is refused for the fragment's shape too, holds no
    /// definition, so extracting its children changes nothing that the fragment reads against.
    pub fn parse_children(
        &self,
        parent: NodeId,
        markdown: &str,
    ) -> Result<Document<String>, StreamError> {
        let parent = parent.index();
        if self.document.nodes().get(parent).is_none() {
            return Err(StreamError::InvalidRange);
        }
        if self.document.parse_options().unbound_references {
            let table = crate::bindings::Table::default();
            return self.document.parse_fragment_into(parent, markdown, &table);
        }
        let lookup = self.lookup(parent);
        self.document
            .parse_fragment_into(parent, markdown, lookup.table())
    }
}

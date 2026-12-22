// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Edits in Markdown's terms, made in an editing session (`design/semantic-api.md`).
use crate::document::{Document, InsertOptions, Inserted, NodeId};
use crate::markdown::Options as MarkdownOptions;
use crate::node_syntax::NodeSyntax;
use crate::resolution::{Bindings, Resolution};
use crate::stream::{EventKind, StreamError, Tag};
use alloc::{borrow::Cow, string::String, vec::Vec};

/// An editing session over a document, which [`Document::edit`] starts: it holds the document's
/// only mutable borrow, the [`MarkdownOptions`] that its edits are for, and the bindings of a
/// [`Resolution`], which it keeps valid across its edits, so that a loop of edits that read them
/// takes time linear in what it touches, not in the document each time round.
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
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// document.append_child(root, EventKind::Start(Tag::Paragraph)).unwrap();
    /// editor.resolution();
    /// ```
    ///
    /// nor rendered:
    ///
    /// ```compile_fail
    /// use base_markdown::{CompileOptions, Document, MarkdownOptions, ParseOptions};
    ///
    /// let mut document = Document::parse("a\n", &ParseOptions::default()).unwrap();
    /// let mut editor = document.edit(MarkdownOptions::default());
    /// let mut html = String::new();
    /// document.render_html(&CompileOptions::default(), &mut html).unwrap();
    /// editor.resolution();
    /// ```
    pub fn edit(&mut self, options: MarkdownOptions) -> Editor<'_, S> {
        Editor {
            document: self,
            options,
            bindings: Bindings::default(),
            stale: true,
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
        if self.stale {
            self.bindings = Bindings::new(self.document);
            self.stale = false;
        }
        Resolution::with(self.document, Cow::Borrowed(&self.bindings))
    }

    // Keep the bindings after an edit that changed none: file each node it added in the tree
    // that holds its parent, which an earlier slot holds, as an edit adds a node after its parent.
    fn keep(&mut self) {
        if self.stale {
            return;
        }
        let nodes = self.document.nodes();
        for node in &nodes[self.bindings.trees.len()..] {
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

    /// [`Document::normalize`], marking the bindings, as it detaches what it removes and makes
    /// each unbound reference text.
    pub fn normalize(&mut self) {
        self.document.normalize();
        self.stale = true;
    }
}

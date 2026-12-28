// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A node of a document, read through a borrow of it: [`NodeRef`], and the iterators of its
//! children and its subtree.
//!
//! A `NodeRef` borrows the document that holds its node, so it cannot outlive the document, nor
//! be held across an edit, which takes the [`Editor`](crate::Editor) mutably: it always names a
//! live node of the document as it is. Its marker says whose node it is. A [`Session`]'s node,
//! which an editor's [`View`](crate::View) lends, gives its [`NodeId`] ([`NodeRef::id`]), which
//! the session's edits take (`design/spelling.md`, *Reading during a session*). This module is
//! the iterators' home: the crate root's [`Children`](crate::Children) and
//! [`Descendants`](crate::Descendants), which give a committed document's IDs, go once a
//! committed document is read through `NodeRef`s too.
//!
//! A node cannot be held across an edit of its session:
//!
//! ```compile_fail,E0502
//! use base_markdown::stream::{EventKind, Tag};
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let mut editor = document.edit(MarkdownOptions::default());
//! let root = editor.view().root();
//! editor.append_child(root.id(), EventKind::Start(Tag::Paragraph)).unwrap();
//! root.kind();
//! ```

use crate::document::{Preorder, Siblings};
use crate::{Document, NodeId, NodeIndex, NodeSyntax};
use alloc::string::String;
use core::marker::PhantomData;
use core::ops::Range;

use crate::stream::EventKind;

/// The marker of a node that an editing session's [`View`](crate::View) lends, whose
/// [`NodeRef::id`] gives the [`NodeId`] that the session's edits take. It is a type-level
/// marker, of which there is no value.
pub enum Session {}

/// A node of a document, which borrows the document: its kind, span and syntax, and the nodes
/// its links lead to, each read in constant time, and its children, subtree and, for a heading,
/// section. It is `Copy`, and two are equal, and hash alike, where they name the same node of the
/// same document, by the document's address and the node's index.
///
/// ```
/// use base_markdown::stream::{EventKind, Tag};
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let document = Document::parse("# Title\n\nSome text.\n", &ParseOptions::default()).unwrap();
/// let mut editor = document.edit(MarkdownOptions::default());
/// let paragraph = editor
///     .view()
///     .root()
///     .children()
///     .find(|node| matches!(node.kind(), EventKind::Start(Tag::Paragraph)))
///     .unwrap();
/// // The view borrows the editor, so an edit takes the node's ID, which borrows nothing.
/// let id = paragraph.id();
/// editor.emphasize(id, 0..4).unwrap();
/// let document = editor.commit();
/// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "# Title\n\n*Some* text.\n");
/// ```
pub struct NodeRef<'a, B, S = String> {
    document: &'a Document<S>,
    index: NodeIndex,
    marker: PhantomData<fn() -> B>,
}

impl<'a, B, S> NodeRef<'a, B, S> {
    // The node at `index` of `document`, which the caller has found live: the root, a node a
    // link leads to, or one a check found.
    pub(crate) fn new(document: &'a Document<S>, index: NodeIndex) -> Self {
        Self {
            document,
            index,
            marker: PhantomData,
        }
    }

    fn at(self, index: NodeIndex) -> Self {
        Self::new(self.document, index)
    }
}

impl<B, S> Clone for NodeRef<'_, B, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B, S> Copy for NodeRef<'_, B, S> {}

impl<B, S> PartialEq for NodeRef<'_, B, S> {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self.document, other.document) && self.index == other.index
    }
}

impl<B, S> Eq for NodeRef<'_, B, S> {}

impl<B, S> core::hash::Hash for NodeRef<'_, B, S> {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::ptr::hash(self.document, state);
        self.index.hash(state);
    }
}

// As its node's ID formats, `NodeId(n)` (`NodeIndex`), without its document.
impl<B, S> core::fmt::Debug for NodeRef<'_, B, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("NodeRef").field(&self.index).finish()
    }
}

impl<'a, B, S: AsRef<str>> NodeRef<'a, B, S> {
    /// The node's meaning. A container node stores its start tag.
    pub fn kind(self) -> &'a EventKind<'static> {
        &self.document.linked(self.index).kind
    }

    /// The node's source provenance, which an edit of its value leaves unchanged.
    pub fn span(self) -> Range<usize> {
        self.document.linked(self.index).span.clone()
    }

    /// The node's parent, if it has one.
    pub fn parent(self) -> Option<Self> {
        let parent = self.document.linked(self.index).parent?;
        Some(self.at(parent))
    }

    /// The node's first child, if it has one.
    pub fn first_child(self) -> Option<Self> {
        let child = self.document.linked(self.index).first_child?;
        Some(self.at(child))
    }

    /// The node's next sibling, if it has one.
    pub fn next_sibling(self) -> Option<Self> {
        let next = self.document.linked(self.index).next_sibling?;
        Some(self.at(next))
    }

    /// The node's children, in sibling order, without a stack.
    pub fn children(self) -> Children<'a, B, S> {
        Children {
            document: self.document,
            inner: self.document.nodes().children(self.index),
            marker: PhantomData,
        }
    }

    /// The node's subtree in preorder, the node first, without a stack.
    pub fn descendants(self) -> Descendants<'a, B, S> {
        Descendants {
            document: self.document,
            inner: self.document.nodes().descendants(self.index),
            marker: PhantomData,
        }
    }

    /// The node's authored syntax, as [`Document::syntax`] gives it, in constant time.
    pub fn syntax(self) -> Option<NodeSyntax<'a>> {
        self.document.syntax_at(self.index)
    }

    /// The last node of the section of this heading, as [`Document::heading_section_last`]
    /// gives it: the last of its following siblings before the next heading, or, with
    /// `subsections`, before the next heading no deeper than it, or the heading itself when the
    /// section is empty. `None` when the node is not a heading. This takes time linear in the
    /// siblings in the section.
    pub fn heading_section_last(self, subsections: bool) -> Option<Self> {
        let last = self.document.section_last(self.index, subsections)?;
        Some(self.at(last))
    }
}

impl<S> NodeRef<'_, Session, S> {
    /// The node's ID, which the session's edits take. [`View::node`](crate::View::node) gives the
    /// node back for it until an edit frees it.
    pub fn id(self) -> NodeId {
        NodeId::new(self.index)
    }
}

/// The children of a node, in sibling order, which [`NodeRef::children`] gives.
pub struct Children<'a, B, S = String> {
    document: &'a Document<S>,
    inner: Siblings<'a>,
    marker: PhantomData<fn() -> B>,
}

impl<B, S> Clone for Children<'_, B, S> {
    fn clone(&self) -> Self {
        Self {
            document: self.document,
            inner: self.inner.clone(),
            marker: PhantomData,
        }
    }
}

impl<B, S> core::fmt::Debug for Children<'_, B, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Children").finish_non_exhaustive()
    }
}

impl<'a, B, S> Iterator for Children<'a, B, S> {
    type Item = NodeRef<'a, B, S>;
    fn next(&mut self) -> Option<Self::Item> {
        let index = self.inner.next()?;
        Some(NodeRef::new(self.document, index))
    }
}

/// A node's subtree in preorder, the node first, which [`NodeRef::descendants`] gives.
pub struct Descendants<'a, B, S = String> {
    document: &'a Document<S>,
    inner: Preorder<'a>,
    marker: PhantomData<fn() -> B>,
}

impl<B, S> Clone for Descendants<'_, B, S> {
    fn clone(&self) -> Self {
        Self {
            document: self.document,
            inner: self.inner.clone(),
            marker: PhantomData,
        }
    }
}

impl<B, S> core::fmt::Debug for Descendants<'_, B, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Descendants").finish_non_exhaustive()
    }
}

impl<'a, B, S> Iterator for Descendants<'a, B, S> {
    type Item = NodeRef<'a, B, S>;
    fn next(&mut self) -> Option<Self::Item> {
        let index = self.inner.next()?;
        Some(NodeRef::new(self.document, index))
    }
}

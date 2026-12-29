// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A node of a document, read through a borrow of it: [`NodeRef`], and the iterators of its
//! children and its subtree.
//!
//! A `NodeRef` borrows the document that holds its node, so it cannot outlive the document, nor
//! be held across an edit, which takes the [`Editor`](crate::Editor) mutably: it always names a
//! live node of the document as it is. Its marker says whose node it is. A committed document's
//! node, of marker [`Committed`], which [`Document::root`] leads to, gives no ID, so that no ID
//! is carried across a commit, which is to number its document afresh (`design/spelling.md`,
//! *Stale IDs*). A session's node, of marker [`Session`], which an editor's
//! [`View`](crate::View) lends, gives its [`NodeId`] ([`NodeRef::id`]), which the session's edits
//! take (*Reading during a session*).
//!
//! A node cannot be held across an edit of its session:
//!
//! ```compile_fail,E0502
//! use base_markdown::stream::{EventKind, Tag};
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! document.edit(MarkdownOptions::default(), |mut editor| {
//!     let root = editor.view().root();
//!     editor.append_child(root.id(), EventKind::Start(Tag::Paragraph)).unwrap();
//!     root.kind();
//! });
//! ```
//!
//! nor does a committed document's node give an ID:
//!
//! ```compile_fail,E0599
//! use base_markdown::{Document, ParseOptions};
//!
//! let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! document.root().id();
//! ```

use crate::document::{Preorder, Siblings};
use crate::{Document, NodeId, NodeIndex, NodeSyntax};
use alloc::string::String;
use core::marker::PhantomData;
use core::ops::Range;

use crate::stream::{EventKind, Tag};

/// The marker of a node of a committed [`Document`], which gives no ID: a document outside an
/// editing session is read through its nodes, from [`Document::root`]. It is a type-level
/// marker, of which there is no value, and [`NodeRef`]'s default. It implements the traits that a
/// type generic over its marker derives, as [`HeadingEntry`](crate::HeadingEntry) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Committed {}

/// The marker of a node that an editing session's [`View`](crate::View) lends, whose
/// [`NodeRef::id`] gives the [`NodeId`] that the session's edits take. Its lifetime `'id` is the
/// session's brand, which no other session shares (`Document::edit`). It is a type-level marker, of
/// which there is no value. It implements the traits that a type generic over its marker derives,
/// as [`HeadingEntry`](crate::HeadingEntry) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Session<'id>(Brand<'id>, core::convert::Infallible);

// The brand of an editing session, which its `Editor`, its IDs and its nodes carry: a lifetime that
// the closure of `Document::edit` is given fresh, and is invariant in, so that two sessions' brands
// never unify and nothing that carries one leaves the closure.
pub(crate) type Brand<'id> = PhantomData<fn(&'id ()) -> &'id ()>;

/// A node of a document, which borrows the document: its kind, span and syntax, and the nodes
/// its links lead to, each read in constant time, and its children, subtree and, for a heading,
/// section. It is `Copy`, and two are equal, and hash alike, where they name the same node of the
/// same document, by the document's address and the node's index. `NodeRef<'a>` is a committed
/// document's node ([`Committed`]).
///
/// ```
/// use base_markdown::stream::{EventKind, Tag};
/// use base_markdown::{Document, MarkdownOptions, ParseOptions};
///
/// let document = Document::parse("# Title\n\nSome text.\n", &ParseOptions::default()).unwrap();
/// let document = document.edit(MarkdownOptions::default(), |mut editor| {
///     let paragraph = editor
///         .view()
///         .root()
///         .children()
///         .find(|node| matches!(node.kind(), EventKind::Start(Tag::Paragraph)))
///         .unwrap();
///     // The view borrows the editor, so an edit takes the node's ID, which borrows nothing.
///     let id = paragraph.id();
///     editor.emphasize(id, 0..4).unwrap();
///     editor.commit()
/// });
/// assert_eq!(base_markdown::to_markdown(&document).unwrap(), "# Title\n\n*Some* text.\n");
/// ```
pub struct NodeRef<'a, B = Committed, S = String> {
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

    // The document that holds the node, and the node's index, as the crate's code reads it.
    pub(crate) fn document(self) -> &'a Document<S> {
        self.document
    }
    pub(crate) fn index(self) -> NodeIndex {
        self.index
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

    /// The node's authored syntax, inferred lazily from the original source unless explicitly
    /// overridden, in constant time.
    ///
    /// An item of an ordered list has its number, [`NodeSyntax::Item`]: the first item's is its
    /// list's start, with the leading zeros its source writes it with where it is its list's first
    /// item in the source and spells that number, as an edit that makes another item first, or
    /// gives the list another start, spells it from the start; and a later item's is the one an
    /// edit gave it, or else the one its source spells, or else its list's start. An item of a list
    /// that is not ordered, or with no list, has none. Its spread is in its kind
    /// ([`Tag::Item`]), which the parser records and edits leave alone,
    /// and [`Editor::set_kind`](crate::Editor::set_kind) is the one way to change it.
    pub fn syntax(self) -> Option<NodeSyntax<'a>> {
        self.document.syntax_at(self.index)
    }

    /// The last node of the section of this heading: the last of its following siblings before
    /// the next heading, or, with `subsections`, before the next heading no deeper than it, or the
    /// heading itself when the section is empty. Inserting after it with
    /// [`Editor::insert_from`](crate::Editor::insert_from) inserts at the end of the section.
    /// `None` when the node is not a heading. This takes time linear in the siblings in the
    /// section.
    pub fn heading_section_last(self, subsections: bool) -> Option<Self> {
        let EventKind::Start(Tag::Heading(level)) = *self.kind() else {
            return None;
        };
        let mut last = self;
        while let Some(next) = last.next_sibling() {
            match next.kind() {
                EventKind::Start(Tag::Heading(deeper)) if !subsections || *deeper <= level => break,
                _ => last = next,
            }
        }
        Some(last)
    }
}

impl<'id, S> NodeRef<'_, Session<'id>, S> {
    /// The node's ID, which the session's edits take. [`View::node`](crate::View::node) gives the
    /// node back for it until an edit frees it.
    pub fn id(self) -> NodeId<'id> {
        NodeId::new(self.index)
    }
}

/// The children of a node, in sibling order, which [`NodeRef::children`] gives.
#[derive(Clone)]
pub struct Children<'a, B = Committed, S = String> {
    document: &'a Document<S>,
    inner: Siblings<'a>,
    marker: PhantomData<fn() -> B>,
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
#[derive(Clone)]
pub struct Descendants<'a, B = Committed, S = String> {
    document: &'a Document<S>,
    inner: Preorder<'a>,
    marker: PhantomData<fn() -> B>,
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

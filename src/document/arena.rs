// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A document's arena: a slot for each node ever made, by its index, each a node or a tombstone.

use alloc::vec::Vec;
use core::ops::{Index, IndexMut};

use super::{Node, NodeId};

/// The nodes of a document, a slot for each node ever made, by its arena index, which is its
/// ID's. A slot holds its node, or, once the node is freed, a *tombstone*, [`Node::TOMBSTONE`],
/// which no node takes again, so a stale ID never names another node (`design/spelling.md`, *The
/// commit frees discarded nodes*). A tombstone is a node of an end tag, which no live node is,
/// so it costs no memory, and no read that follows a link checks for it but in debug builds.
///
/// Indexing reads a slot that must hold a live node, and checks that only in debug builds:
/// where a tombstone could be, as at an ID a caller gives, [`Arena::get`] reads it instead. So
/// code that follows links indexes, as a link never leads to a tombstone, and an entry point that
/// takes an ID refuses a tombstone in constant time.
#[derive(Default)]
pub(crate) struct Arena {
    slots: Vec<Node>,
    // While an editing session owns the document, and while `Document::normalize` runs, each node
    // that lost its parent, as every write that takes one notes (`Arena::unlinked`), so that what
    // the session or normalizing leaves detached is found without a walk of the tree
    // (`Document::free_detached`); `None` otherwise. Normalizing lists its own, apart from the
    // session's, which `Editor::normalize` takes out before and gives back after, rather than
    // `normalize` keeping it through its pass. It records no fact of the document, so a clone,
    // `Debug` and serialization leave it out. Were `normalize` to panic, a bug, and the panic be
    // caught, the session's list would be lost, and its commit would free only what normalizing
    // listed and what the session did and made after; outside a session, which only the crate's own
    // code edits, edits would add to normalizing's list until the next `normalize` or session,
    // which starts its own afresh, so it never frees what they detach.
    unlinked: Option<Vec<NodeId>>,
    // How many slots hold a tombstone, so that what a whole-document read costs is told from the
    // live nodes in constant time (`Arena::live_len`). A clone keeps it, and deserialization
    // counts it again.
    freed: usize,
}

impl Clone for Arena {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            unlinked: None,
            freed: self.freed,
        }
    }
}

impl Arena {
    /// A read of the slots, to pass to code that follows links.
    #[inline]
    pub(crate) fn view(&self) -> Nodes<'_> {
        Nodes { slots: &self.slots }
    }

    /// The number of slots, tombstones included.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// The number of live nodes, in the document's tree or detached, the slots but the
    /// tombstones, in constant time.
    #[inline]
    pub(crate) fn live_len(&self) -> usize {
        self.slots.len() - self.freed
    }

    /// An empty arena with room for `capacity` slots.
    #[inline]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            unlinked: None,
            freed: 0,
        }
    }

    /// Whether there are no slots, as in an `AstBuilder` before its first event.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Add `node`, a live one, in a new slot, at the end.
    #[inline]
    pub(crate) fn push(&mut self, node: Node) {
        debug_assert!(!node.is_tombstone(), "a node of an end tag is added");
        self.slots.push(node);
    }

    /// Forget the slots from `len` on, nodes an edit made and takes back, none of them freed.
    #[inline]
    pub(crate) fn truncate(&mut self, len: usize) {
        debug_assert!(
            self.slots[len.min(self.slots.len())..]
                .iter()
                .all(|node| !node.is_tombstone()),
            "an edit takes back a freed node"
        );
        self.slots.truncate(len);
    }

    /// The node at `index`, or `None` for a tombstone or an index past the last slot.
    #[inline]
    pub(crate) fn get(&self, index: usize) -> Option<&Node> {
        self.slots.get(index).filter(|node| !node.is_tombstone())
    }

    /// Start listing each node unlinked from its parent, until [`Arena::take_unlinked`].
    #[inline]
    pub(crate) fn list_unlinked(&mut self) {
        self.unlinked = Some(Vec::new());
    }

    /// Go on listing each node unlinked from its parent, after `unlinked`, the list that
    /// [`Arena::take_unlinked`] gave, as an editing session does once its `normalize` returns.
    #[inline]
    pub(crate) fn resume_unlinked(&mut self, unlinked: Vec<NodeId>) {
        self.unlinked = Some(unlinked);
    }

    /// Note that `id` was unlinked from its parent, if the arena lists them.
    #[inline]
    pub(crate) fn unlinked(&mut self, id: NodeId) {
        if let Some(unlinked) = &mut self.unlinked {
            unlinked.push(id);
        }
    }

    /// The nodes unlinked since [`Arena::list_unlinked`], which stops listing them.
    #[inline]
    pub(crate) fn take_unlinked(&mut self) -> Vec<NodeId> {
        self.unlinked.take().unwrap_or_default()
    }

    /// Free the node at `index`, which is detached, without a parent or under one freed already,
    /// so no live node links to it, leaving a tombstone, and dropping any text the node owned.
    #[inline]
    pub(crate) fn free(&mut self, index: usize) {
        debug_assert!(!self.slots[index].is_tombstone(), "a node is freed twice");
        debug_assert!(
            self.slots[index]
                .parent
                .is_none_or(|parent| self.slots[parent.index()].is_tombstone()),
            "a node is freed under a live parent"
        );
        self.slots[index] = Node::TOMBSTONE;
        self.freed += 1;
    }

    /// Every slot, in arena order: its node, or `None` for a tombstone.
    #[inline]
    pub(crate) fn slots(&self) -> impl ExactSizeIterator<Item = Option<&Node>> + '_ {
        self.slots.iter().map(live)
    }

    /// Every live node, in arena order, with its index.
    #[inline]
    pub(crate) fn live(&self) -> impl Iterator<Item = (usize, &Node)> + '_ {
        self.view().live()
    }

    /// The slots from `start` on, in arena order, in time linear in them alone.
    #[inline]
    pub(crate) fn slots_from(&self, start: usize) -> impl Iterator<Item = Option<&Node>> + '_ {
        self.slots[start..].iter().map(live)
    }

    /// Every live node, in arena order, to change, as deserialization links each node to the one
    /// before it.
    #[cfg(feature = "serde")]
    pub(crate) fn live_mut(&mut self) -> impl Iterator<Item = (usize, &mut Node)> + '_ {
        self.slots
            .iter_mut()
            .enumerate()
            .filter(|(_, node)| !node.is_tombstone())
    }

    /// The arena that `slots` holds, as deserialized, before it is validated, each `None` a
    /// tombstone. A stored node of an end tag is refused, so that it is not read as one.
    #[cfg(feature = "serde")]
    pub(crate) fn from_slots(slots: Vec<Option<Node>>) -> Result<Self, crate::stream::StreamError> {
        let slots = slots
            .into_iter()
            .map(|slot| match slot {
                Some(node) if node.is_tombstone() => Err(crate::stream::StreamError::Unbalanced),
                Some(node) => Ok(node),
                None => Ok(Node::TOMBSTONE),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let freed = slots.iter().filter(|node| node.is_tombstone()).count();
        Ok(Self {
            slots,
            unlinked: None,
            freed,
        })
    }
}

/// A read of an arena's slots, for code that follows links without changing them: indexing
/// reads a live node, checked only in debug builds, as [`Arena`]'s does. It is a slice, passed in
/// two words, so a helper that takes it reads a node with one load, not through the arena first.
#[derive(Clone, Copy)]
pub(crate) struct Nodes<'a> {
    slots: &'a [Node],
}

impl<'a> Nodes<'a> {
    /// The node at `index`, which must not be a tombstone, for as long as the arena is lent.
    #[inline]
    pub(crate) fn at(self, index: usize) -> &'a Node {
        let node = &self.slots[index];
        debug_assert!(!node.is_tombstone(), "a link leads to a freed node");
        node
    }

    /// Every live node, in arena order, with its index.
    #[inline]
    pub(crate) fn live(self) -> impl Iterator<Item = (usize, &'a Node)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, node)| !node.is_tombstone())
    }
}

impl Index<usize> for Nodes<'_> {
    type Output = Node;

    #[inline]
    fn index(&self, index: usize) -> &Node {
        self.at(index)
    }
}

/// A slot as a reader outside the arena sees it: its node, or `None` for a tombstone.
#[inline]
fn live(node: &Node) -> Option<&Node> {
    (!node.is_tombstone()).then_some(node)
}

impl Index<usize> for Arena {
    type Output = Node;

    /// The node at `index`, which must not be a tombstone, as a link never leads to one; only
    /// debug builds check.
    #[inline]
    fn index(&self, index: usize) -> &Node {
        let node = &self.slots[index];
        debug_assert!(!node.is_tombstone(), "a link leads to a freed node");
        node
    }
}

impl IndexMut<usize> for Arena {
    #[inline]
    fn index_mut(&mut self, index: usize) -> &mut Node {
        let node = &mut self.slots[index];
        debug_assert!(!node.is_tombstone(), "a link leads to a freed node");
        node
    }
}

impl core::fmt::Debug for Arena {
    /// The slots, as a list, `None` for a tombstone.
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_list().entries(self.slots()).finish()
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Arena {
    /// The slots, as a sequence, `null` for a tombstone.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.slots())
    }
}

#[cfg(test)]
mod tests {
    use super::Node;

    // A tombstone is a node, so a slot takes the bytes of a node and no more.
    #[test]
    fn a_slot_takes_the_bytes_of_a_node() {
        assert_eq!(core::mem::size_of::<Node>(), 128);
    }
}

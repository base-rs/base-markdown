// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A document's arena: a slot for each node, by its index, each a node or a tombstone.

use alloc::vec::Vec;
use core::ops::{Index, IndexMut};

use super::{Node, NodeIndex};

/// The nodes of a document, a slot for each node, by its arena index, which is its ID's: outside a
/// session, each node of its tree, numbered in document order, as a parse leaves them and a commit
/// keeps them, compacting them where they no longer are ([`Arena::compact`]), and in a session,
/// each node it made too. A slot holds its node, or, once the node is freed in a session, a
/// *tombstone*, [`Node::TOMBSTONE`], which no node of the session takes again, so an ID of the
/// session never names another node, and which the commit's compaction leaves behind
/// (`design/spelling.md`, *The commit's compaction*). A tombstone is a node of an end
/// tag, which no live node is, so it costs no memory, and no read that follows a link checks for
/// it but in debug builds.
///
/// Indexing reads a slot that must hold a live node, and checks that only in debug builds:
/// where a tombstone could be, as at an ID a caller gives, [`Arena::get`] reads it instead. So
/// code that follows links indexes, as a link never leads to a tombstone, and an entry point that
/// takes an ID refuses a tombstone in constant time.
#[derive(Default)]
pub(crate) struct Arena {
    slots: Vec<Node>,
    // While an editing session owns the document, and while `Editor::normalize` normalizes, each
    // node that lost its parent, as every write that takes one notes (`Arena::unlinked`), and each
    // made without one (`Arena::push`), so that every tree that the session or normalizing leaves
    // detached has its root here, and is found without a walk of the tree or the arena: the
    // session's bindings walk the trees it lists (`Bindings::build`), and `Editor::normalize`
    // frees what normalizing lists (`Document::free_detached`); `None` otherwise, as while the
    // commit normalizes, whose compaction walks the tree alone (`Arena::compact`), so that what
    // normalizing removes there is left behind, never listed. A session's list is kept within a
    // constant of the trees it lists, compacted between edits and after a normalize that freed
    // much of it (`Arena::compact_unlinked`), and a refused edit takes back what it listed
    // (`Arena::truncate`), so that what reads it costs those trees, not every unlink of the
    // session; normalizing's, which its caller frees, is not compacted. Normalizing lists its
    // own, apart from the session's, which `Editor::normalize` takes out before and gives back
    // after, rather than `normalize` keeping it through its pass. It records no fact of the
    // document, so a clone and `Debug` leave it out. Were `normalize` to panic, a bug, and the
    // panic be caught, the session's list would be lost: its bindings would take a tree it no
    // longer lists for the document's, which a debug assertion catches; a refused operation of
    // attention, which takes back what it listed, and `Editor::set_parse_options`, which compacts
    // the list, would then panic, as each expects the list; outside a session, which only the
    // crate's own code edits, edits would add to normalizing's list until the next `normalize` or
    // session, which starts its own afresh, so it never frees what they detach.
    unlinked: Option<Vec<NodeIndex>>,
    // The length past which a session's list is compacted, between edits, as an editing session
    // asks (`Arena::compact_unlinked_when_long`): twice what the last compacting kept, so that
    // compacting takes constant time for each node listed, amortized; `usize::MAX` for
    // normalizing's.
    limit: usize,
    // How many slots held a tombstone when the session's list was last compacted or settled, so
    // that once `Editor::normalize` has freed a quarter as many nodes as the list holds since,
    // which can be listed, the list is compacted, at a cost that normalizing paid
    // (`Arena::give_back_unlinked`).
    marked: usize,
    // How many slots hold a tombstone, so that the live nodes are counted in constant time
    // (`Arena::live_len`), for the commit's compaction to allocate their room and a session's list
    // to be compacted. A clone keeps it.
    freed: usize,
    // How many slots the arena held when the session opened, and whether a node it held then has
    // lost its parent since (`Arena::unlinked`), for `Arena::reshaped`. They record no fact of
    // the document, so a clone and `Debug` leave them out.
    opened: usize,
    unlinked_since_open: bool,
    // While a commit normalizes, in debug builds or for a report, what its rules repair, as each
    // records where it changes the tree (`Arena::repaired`), so that every rule records through
    // the arena it writes, whatever it is given of the document; `None` otherwise, as in a release
    // commit with no report, while `Editor::normalize` normalizes or an operation of attention
    // normalizes its copy, which nothing reports. It records no fact of the document, so a clone
    // and `Debug` leave it out.
    repairs: Option<super::repairs::Recorder>,
}

// The fewest nodes that a session's list holds before it is compacted.
const MIN_LIMIT: usize = 64;

// The length past which a session's list of `len` nodes, all of them kept, is compacted.
fn limit(len: usize) -> usize {
    len.saturating_mul(2).max(MIN_LIMIT)
}

/// A session's list of unlinked nodes, taken out of the arena with its bookkeeping while
/// `Editor::normalize` runs ([`Arena::take_session_unlinked`]).
pub(crate) struct SessionList {
    list: Vec<NodeIndex>,
    limit: usize,
    marked: usize,
}

impl Clone for Arena {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            freed: self.freed,
            ..Self::default()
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
            ..Self::default()
        }
    }

    /// Whether there are no slots, as in a `DocumentBuilder` before its first event.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Add `node`, a live one, in a new slot, at the end, listing it if it has no parent, as a
    /// tree's root, if the arena lists the nodes unlinked.
    #[inline]
    pub(crate) fn push(&mut self, node: Node) {
        debug_assert!(!node.is_tombstone(), "a node of an end tag is added");
        let root = node.parent.is_none();
        self.slots.push(node);
        // A node made in the session is counted by the arena's length (`Arena::reshaped`).
        if root {
            self.list(NodeIndex::new(self.slots.len() - 1));
        }
    }

    /// Forget the slots from `len` on, nodes that an edit in a session made and takes back, none
    /// of them freed.
    #[inline]
    pub(crate) fn truncate(&mut self, len: usize) {
        debug_assert!(
            self.slots[len.min(self.slots.len())..]
                .iter()
                .all(|node| !node.is_tombstone()),
            "an edit takes back a freed node"
        );
        self.slots.truncate(len);
        // What the edit listed of the nodes it takes back goes too, so that a refused edit leaves
        // the list as it was: those are at the list's end, as the edit listed them last.
        let list = self
            .unlinked
            .as_mut()
            .expect("only a session, which lists, takes back an edit");
        while list.last().is_some_and(|id| id.index() >= len) {
            list.pop();
        }
    }

    /// The node that `id` names, or `None` for a tombstone or an index past the last slot.
    #[inline]
    pub(crate) fn get(&self, id: NodeIndex) -> Option<&Node> {
        self.view().get(id)
    }

    /// Start listing each node unlinked from its parent, or made without one, until
    /// [`Arena::take_unlinked`]: for an editing session, which compacts its list between edits,
    /// where `session`, and otherwise for normalizing, which does not.
    #[inline]
    pub(crate) fn list_unlinked(&mut self, session: bool) {
        self.unlinked = Some(Vec::new());
        self.limit = if session { MIN_LIMIT } else { usize::MAX };
        self.marked = self.freed;
        if session {
            self.opened = self.slots.len();
            self.unlinked_since_open = false;
        }
    }

    /// Whether, since the session opened, a node it held then has lost its parent, or a node has
    /// been made and kept, so that the commit tells in constant time whether the arena may no
    /// longer be exactly its tree in document order, as it was then: those are the only writes
    /// that can make it so, as every other keeps each node where it was in document order, as
    /// moving an edge of attention out of it, or a reference's children after it, does. A node is
    /// freed only once unlinked; a node made in the session, however it is linked, is counted by
    /// the arena's length; and a refused edit takes back every node it made (`Arena::truncate`),
    /// which no node held at the opening was linked under.
    #[inline]
    pub(crate) fn reshaped(&self) -> bool {
        self.unlinked_since_open || self.slots.len() != self.opened
    }

    /// Go on listing each node unlinked from its parent after `unlinked`, a session's list that
    /// was just compacted or settled, so all of it kept.
    #[inline]
    fn resume_unlinked(&mut self, unlinked: Vec<NodeIndex>) {
        self.limit = limit(unlinked.len());
        self.marked = self.freed;
        self.unlinked = Some(unlinked);
    }

    /// Take the session's list out, with what compacting it reads, as `Editor::normalize` does
    /// before normalizing, which lists its own, and gives it back after
    /// ([`Arena::give_back_unlinked`]).
    #[inline]
    pub(crate) fn take_session_unlinked(&mut self) -> SessionList {
        SessionList {
            list: self.take_unlinked(),
            limit: self.limit,
            marked: self.marked,
        }
    }

    /// Give the session's list back, as [`Arena::take_session_unlinked`] took it, once
    /// normalizing has freed what it removed: with the limit it had, so that normalizing does not
    /// put off its compacting, and compacted where the nodes freed since it was last compacted
    /// or settled, which entries of it can name, are a quarter as many as it holds, so that it
    /// stays within a constant of the trees it lists, at a cost for each freed node that the
    /// normalizing that freed it paid.
    #[inline]
    pub(crate) fn give_back_unlinked(&mut self, session: SessionList) {
        let len = session.list.len();
        self.unlinked = Some(session.list);
        self.limit = session.limit;
        self.marked = session.marked;
        if self.freed.saturating_sub(self.marked).saturating_mul(4) >= len.max(1) {
            self.compact_unlinked();
        }
    }

    /// The nodes listed since [`Arena::list_unlinked`], in the order they were listed, among them
    /// the root of every tree detached since, and nodes that have a parent again, or were freed,
    /// or listed before; none where the arena lists nothing.
    #[inline]
    pub(crate) fn listed(&self) -> &[NodeIndex] {
        self.unlinked.as_deref().unwrap_or_default()
    }

    /// Whether `id`, one listed, is the root of a detached tree: live, without a parent, and not
    /// the document's root, which is the first slot's (`Document::root`).
    #[inline]
    pub(crate) fn detached_root(&self, id: NodeIndex) -> bool {
        id != NodeIndex::ROOT && self.get(id).is_some_and(|node| node.parent.is_none())
    }

    /// List `roots` in place of what the session's list holds, the roots of its detached trees
    /// that a walk of them found, each once, as the session's bindings do once they are built.
    #[inline]
    pub(crate) fn settle_unlinked(&mut self, roots: Vec<NodeIndex>) {
        debug_assert!(self.unlinked.is_some(), "only a session settles its list");
        self.resume_unlinked(roots);
    }

    /// Keep, of the session's list, each root of a detached tree once, in time linear in the
    /// list, as [`Arena::compact_unlinked_when_long`] does when the list is long.
    pub(crate) fn compact_unlinked(&mut self) {
        // The list stays in the arena throughout, so that, however the pass ends, it holds every
        // root it held: those kept, then those not yet read.
        let list = self
            .unlinked
            .as_mut()
            .expect("only a session compacts its list");
        let mut kept = Kept {
            slots: &mut self.slots,
            list,
            len: 0,
        };
        for at in 0..kept.list.len() {
            let id = kept.list[at];
            let index = id.index();
            // A root kept already is marked, so it no longer reads as without a parent.
            if index != 0
                && kept
                    .slots
                    .get(index)
                    .is_some_and(|node| !node.is_tombstone() && node.parent.is_none())
            {
                // Kept before it is marked, so that every mark is among those kept.
                let len = kept.len;
                kept.list[len] = id;
                kept.len += 1;
                kept.slots[index].parent = Some(id);
            }
        }
        let len = kept.len;
        drop(kept);
        let mut list = self.take_unlinked();
        list.truncate(len);
        self.resume_unlinked(list);
    }

    /// Compact the session's list where it has grown to twice what the last compacting kept, so
    /// that what was listed since is at most as much as what was kept then, at a constant cost for
    /// each node listed, amortized. A session asks between edits, so that an edit reads what it
    /// listed.
    #[inline]
    pub(crate) fn compact_unlinked_when_long(&mut self) {
        if self.listed().len() > self.limit {
            self.compact_unlinked();
        }
    }

    /// Note that `id` was unlinked from its parent, and list it, if the arena lists them.
    #[inline]
    pub(crate) fn unlinked(&mut self, id: NodeIndex) {
        self.unlinked_since_open |= id.index() < self.opened;
        self.list(id);
    }

    /// List `id`, if the arena lists the nodes unlinked or made without a parent.
    #[inline]
    fn list(&mut self, id: NodeIndex) {
        if let Some(unlinked) = &mut self.unlinked {
            unlinked.push(id);
        }
    }

    /// The nodes unlinked since [`Arena::list_unlinked`], which stops listing them.
    #[inline]
    pub(crate) fn take_unlinked(&mut self) -> Vec<NodeIndex> {
        self.unlinked.take().unwrap_or_default()
    }

    /// Record what normalizing repairs, until [`Arena::take_repairs`], listing each repair with
    /// where it is made where `report`.
    pub(crate) fn record_repairs(&mut self, report: bool) {
        self.repairs = Some(super::repairs::Recorder::new(report));
    }

    /// Stop recording, and give what was recorded.
    pub(crate) fn take_repairs(&mut self) -> super::repairs::Recorder {
        self.repairs.take().unwrap_or_default()
    }

    /// Record a repair of `kind` made at `at`, a node of the document's tree, or for a place among
    /// the root's children, a block beside it (`Repair::block`), if the arena records repairs. Each
    /// rule calls this where it changes the tree, before it unlinks `at`.
    #[inline]
    pub(crate) fn repaired(&mut self, kind: super::repairs::RepairKind, at: NodeIndex) {
        if let Some(repairs) = &mut self.repairs {
            repairs.record(Nodes { slots: &self.slots }, kind, at);
        }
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

    /// Keep only the tree under the root, each node moved to the slot of its place in a preorder
    /// walk of it, its links renumbered, so that the arena holds no tombstone and no detached
    /// tree, in one walk of the tree; `moved` is told each node's index, then its new one. It
    /// takes time linear in the tree, and in the arena to drop the old slots, which the session
    /// whose commit compacts paid for (`Document::compact`).
    ///
    /// The walk carries each node's new parent and the new index of the sibling before it, so
    /// that the new links come from the old `first_child`, `next_sibling` and `parent` links
    /// alone. A node's old slot keeps its new index, in its `previous` link, which the walk does
    /// not read otherwise, for its next sibling to link to once the walk climbs back to it. Its
    /// kind is moved out, leaving a rule's.
    pub(crate) fn compact(&mut self, mut moved: impl FnMut(NodeIndex, NodeIndex)) {
        let mut slots: Vec<Node> = Vec::with_capacity(self.live_len());
        let mut old = core::mem::take(&mut self.slots);
        // The next node to move, with its new parent and the new index of the sibling before it.
        let mut next = Some((NodeIndex::ROOT, None, None));
        while let Some((at, parent, previous)) = next {
            let new = NodeIndex::new(slots.len());
            let node = &mut old[at.index()];
            let (first_child, last) = (node.first_child, node.next_sibling.is_none());
            slots.push(Node {
                kind: core::mem::replace(&mut node.kind, crate::stream::EventKind::Rule),
                span: node.span.clone(),
                parent,
                first_child: None,
                next_sibling: None,
                previous,
            });
            node.previous = Some(new);
            if let Some(parent) = parent {
                match previous {
                    Some(previous) => slots[previous.index()].next_sibling = Some(new),
                    None => slots[parent.index()].first_child = Some(new),
                }
                // The first child's `previous` link leads to the last.
                if last {
                    let first = slots[parent.index()]
                        .first_child
                        .expect("a parent's first child");
                    slots[first.index()].previous = Some(new);
                }
            }
            moved(at, new);
            next = if let Some(child) = first_child {
                Some((child, Some(new), None))
            } else {
                // Climb to the nearest node with a sibling after it, which follows.
                let mut up = at;
                loop {
                    if up == NodeIndex::ROOT {
                        break None;
                    }
                    let node = &old[up.index()];
                    let copied = node.previous.expect("a moved node's new index");
                    if let Some(sibling) = node.next_sibling {
                        break Some((sibling, slots[copied.index()].parent, Some(copied)));
                    }
                    up = node.parent.expect("a descendant has a parent");
                }
            };
        }
        if slots.capacity() > 2 * slots.len() {
            slots.shrink_to_fit();
        }
        self.slots = slots;
        self.freed = 0;
    }
}

/// A read of an arena's slots, for code that follows links without changing them: indexing
/// reads a live node, checked only in debug builds, as [`Arena`]'s does, and [`Nodes::get`] reads
/// a node at an ID a caller gives, as [`Arena::get`] does. It is a slice, passed in two words, so
/// a helper that takes it reads a node with one load, not through the arena first.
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

    /// The number of slots, tombstones included.
    #[inline]
    pub(crate) fn len(self) -> usize {
        self.slots.len()
    }

    /// The node that `id` names, or `None` for a tombstone or an index past the last slot.
    #[inline]
    pub(crate) fn get(self, id: NodeIndex) -> Option<&'a Node> {
        self.slots.get(id.index()).and_then(live)
    }

    /// The children of `id` in sibling order, or none where `get` reads no node.
    #[inline]
    pub(crate) fn children(self, id: NodeIndex) -> Siblings<'a> {
        Siblings {
            nodes: self,
            current: self.get(id).and_then(|node| node.first_child),
        }
    }

    /// The subtree under `id` in preorder, `id` first, or nothing where `get` reads no node.
    #[inline]
    pub(crate) fn descendants(self, id: NodeIndex) -> Preorder<'a> {
        Preorder {
            nodes: self,
            root: id,
            current: self.get(id).map(|_| id),
        }
    }
}

/// The children of a node, following the sibling links without a stack.
#[derive(Clone)]
pub(crate) struct Siblings<'a> {
    nodes: Nodes<'a>,
    current: Option<NodeIndex>,
}

impl Iterator for Siblings<'_> {
    type Item = NodeIndex;
    fn next(&mut self) -> Option<NodeIndex> {
        let id = self.current?;
        self.current = self.nodes[id.index()].next_sibling;
        Some(id)
    }
}

/// A subtree in preorder, its root first, following the links without a stack.
#[derive(Clone)]
pub(crate) struct Preorder<'a> {
    nodes: Nodes<'a>,
    root: NodeIndex,
    current: Option<NodeIndex>,
}

impl Iterator for Preorder<'_> {
    type Item = NodeIndex;
    fn next(&mut self) -> Option<NodeIndex> {
        let id = self.current?;
        self.current = super::next_descendant(self.nodes, self.root, id);
        Some(id)
    }
}

impl Index<usize> for Nodes<'_> {
    type Output = Node;

    #[inline]
    fn index(&self, index: usize) -> &Node {
        self.at(index)
    }
}

/// The roots of detached trees that `Arena::compact_unlinked` has kept so far, the first `len`
/// of `list`, each marked by a parent link to itself, which no live node has otherwise, so that
/// a later listing of it no longer reads as a root without a parent and is dropped: each root is
/// kept once with no table of those seen. Dropping it clears every mark, however the compacting
/// ends, a panic too, so that no node is left its own parent.
struct Kept<'a> {
    slots: &'a mut [Node],
    list: &'a mut Vec<NodeIndex>,
    len: usize,
}

impl Drop for Kept<'_> {
    fn drop(&mut self) {
        for &id in &self.list[..self.len] {
            self.slots[id.index()].parent = None;
        }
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

#[cfg(test)]
mod tests {
    use super::{Arena, Kept, Node};
    use crate::stream::{EventKind, Tag};
    use crate::NodeIndex;
    use alloc::vec;

    fn node(parent: Option<usize>) -> Node {
        Node {
            kind: EventKind::Start(Tag::Paragraph),
            span: 0..0,
            parent: parent.map(NodeIndex::new),
            first_child: None,
            next_sibling: None,
            previous: None,
        }
    }

    // Compacting keeps each listed root of a detached tree once, in the order first listed,
    // dropping the document's root, nodes with a parent and freed ones, and leaves every node's
    // parent as it was, though it marks each root it keeps by a parent link to itself meanwhile.
    #[test]
    fn compacting_keeps_each_root_once_and_clears_its_marks() {
        let mut arena = Arena::with_capacity(6);
        for parent in [None, Some(0), None, Some(2), None, None] {
            arena.push(node(parent));
        }
        arena.free(5);
        arena.list_unlinked(true);
        for index in [2, 1, 4, 2, 0, 3, 5, 4, 2] {
            arena.unlinked(NodeIndex::new(index));
        }
        arena.compact_unlinked();
        assert_eq!(arena.listed(), [NodeIndex::new(2), NodeIndex::new(4)]);
        let parents: vec::Vec<_> = (0..5).map(|index| arena.slots[index].parent).collect();
        assert_eq!(
            parents,
            [
                None,
                Some(NodeIndex::new(0)),
                None,
                Some(NodeIndex::new(2)),
                None
            ]
        );
    }

    // However compacting ends, a panic too, dropping its marks clears those of the roots it
    // kept, which are all it marked.
    #[test]
    fn dropping_the_marks_clears_them() {
        let mut slots = vec![node(None), node(None), node(None)];
        let mut list = vec![NodeIndex::new(1), NodeIndex::new(2)];
        slots[1].parent = Some(NodeIndex::new(1));
        slots[2].parent = Some(NodeIndex::new(2));
        drop(Kept {
            slots: &mut slots,
            list: &mut list,
            len: 2,
        });
        assert!(slots.iter().all(|node| node.parent.is_none()));
    }

    // A tombstone is a node, so a slot takes the bytes of a node and no more.
    #[test]
    fn a_slot_takes_the_bytes_of_a_node() {
        assert_eq!(core::mem::size_of::<Node>(), 128);
    }
}

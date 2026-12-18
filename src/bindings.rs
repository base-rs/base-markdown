// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The bindings of a document's references: which definition each label names.
use crate::definitions::scratch_reference_key;
use crate::document::{next_descendant, Node, NodeId};
use crate::stream::{Content, EventKind, Tag, Target, Text};
use crate::ReferenceKind;
use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::String,
    vec,
    vec::Vec,
};

/// The definition each label of the attached document names, built in one pass in document
/// order.
///
/// A reference is a name and a definition a binding of it: the first link reference definition
/// in document order whose label matches a reference's, as the parser matches labels, is the one
/// it leads to, and the first footnote definition with a footnote call's identifier to end, which
/// is one nested in another of its identifier before the other, is the one it calls. A document stores no binding, so the next table built sees every edit to its
/// definitions. A `Bindings` borrows the document, so it cannot outlive an edit.
///
/// [`Document::bindings`][crate::Document::bindings] builds the table of the attached document,
/// in one pass over it, filing each definition by a hash of its key, with an overflow ordered
/// by key for keys whose hashes collide, so that filing one and each lookup in it take constant
/// time usually and at most time logarithmic in the number of keys, whatever they are. It
/// covers the attached document only: a detached subtree is a tree of its own, whose references its own
/// definitions bind, so [`Bindings::destination`] gives `None` for a node in one, and
/// [`Document::destination`][crate::Document::destination] looks it up in its own tree.
#[derive(Clone, Debug)]
pub struct Bindings<'d> {
    source: &'d str,
    nodes: &'d [Node],
    table: Table,
    // Whether each node is in the attached document.
    attached: Vec<bool>,
}

fn text<'d>(value: &'d Text<'_>, source: &'d str) -> &'d str {
    value.resolve(source).expect("document text is validated")
}

// Room for the key looked up, when it is not the label itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scratch {
    key: String,
}

// The nodes of one key: the first inserted, which is its binding, and the copies of it inserted
// after, in the order inserted.
#[derive(Clone, Debug)]
struct Entry {
    first: NodeId,
    more: VecDeque<NodeId>,
}

impl Entry {
    fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        core::iter::once(self.first).chain(self.more.iter().copied())
    }
}

// The entries of one kind of key, filed by a hash of the key in groups of a few slots, so that a
// lookup usually compares one key. A key whose group is full goes to an overflow ordered by key,
// so that no set of keys, such as one whose hashes collide, makes a lookup or an insertion take
// more than time logarithmic in the keys: the hash has no seed, which this crate has no source
// of, so the bound rests on the overflow alone. The keys are kept in one string, so filing one
// allocates nothing, but now and then to grow. Each key has a value, an entry of definitions or a
// count of calls.
#[derive(Clone, Debug)]
struct KeyMap<V = Entry> {
    // `GROUP` slots a group, a power of two of groups, or none, each slot the index of an entry
    // in `entries` or `EMPTY`, with the low bits of its key's hash, so that a lookup reads only
    // the entries whose bits match.
    slots: Vec<(u32, u32)>,
    // Whether each group has had a key go to the overflow since the slots were last made, so
    // that a lookup in any other reads the overflow only when the group is full.
    overflowed: Vec<bool>,
    entries: Vec<Filed<V>>,
    // The entries of keys whose group was full when they were filed, by key.
    overflow: BTreeMap<String, u32>,
    // The keys of `entries`, one after another, with those of removed entries until compacted.
    names: String,
    // How many bytes of `names` are keys of `entries`.
    live: usize,
}

impl<V> Default for KeyMap<V> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            overflowed: Vec::new(),
            entries: Vec::new(),
            overflow: BTreeMap::new(),
            names: String::new(),
            live: 0,
        }
    }
}

// An entry with its key's hash and where its key is in the names.
#[derive(Clone, Debug)]
struct Filed<V> {
    hash: u64,
    name: core::ops::Range<usize>,
    entry: V,
}

// How many slots a group has.
const GROUP: usize = 8;
const EMPTY: u32 = u32::MAX;

// A hash of `key`, a word at a time, whose high bits pick its group.
fn hash_key(key: &str) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mix = |hash: u64, word: u64| (hash.rotate_left(5) ^ word).wrapping_mul(K);
    let bytes = key.as_bytes();
    let (chunks, rest) = bytes.as_chunks::<8>();
    let mut hash = (bytes.len() as u64).wrapping_mul(K);
    for chunk in chunks {
        hash = mix(hash, u64::from_le_bytes(*chunk));
    }
    if !rest.is_empty() {
        let mut word = [0; 8];
        word[..rest.len()].copy_from_slice(rest);
        hash = mix(hash, u64::from_le_bytes(word));
    }
    hash
}

// The low bits of `hash`, which a slot keeps.
fn low_bits(hash: u64) -> u32 {
    // Truncating keeps the low bits.
    #[allow(clippy::cast_possible_truncation)]
    let low = hash as u32;
    low
}

// Where a key is filed: its slot in a group, or the overflow.
#[derive(Clone, Copy)]
enum Place {
    Slot(usize),
    Overflow,
}

impl<V> KeyMap<V> {
    // The index of the group of `hash`, picked by its high bits, which every bit of the key
    // reaches.
    fn group_index(&self, hash: u64) -> usize {
        let bits = self.overflowed.len().trailing_zeros();
        if bits == 0 {
            return 0;
        }
        // At most as many bits as a group index has are kept.
        #[allow(clippy::cast_possible_truncation)]
        let group = (hash >> (64 - bits)) as usize;
        group
    }

    // The slots of the group of `hash`. Those that are filled come first.
    fn group(&self, hash: u64) -> core::ops::Range<usize> {
        let group = self.group_index(hash);
        group * GROUP..(group + 1) * GROUP
    }

    fn name(&self, filed: &Filed<V>) -> &str {
        &self.names[filed.name.clone()]
    }

    // Where `key`, of hash `hash`, is filed, and its entry's index.
    fn find(&self, hash: u64, key: &str) -> Option<(Place, usize)> {
        if self.slots.is_empty() {
            return None;
        }
        for slot in self.group(hash) {
            let (at, low) = self.slots[slot];
            if at == EMPTY {
                break;
            }
            if low == low_bits(hash) {
                let filed = &self.entries[at as usize];
                if filed.hash == hash && self.name(filed) == key {
                    return Some((Place::Slot(slot), at as usize));
                }
            }
        }
        if !self.overflowed[self.group_index(hash)] {
            return None;
        }
        self.overflow
            .get(key)
            .map(|&at| (Place::Overflow, at as usize))
    }

    fn get(&self, key: &str) -> Option<&V> {
        let (_, at) = self.find(hash_key(key), key)?;
        Some(&self.entries[at].entry)
    }

    // The entry of `key`, which is filed.
    fn entry_mut(&mut self, key: &str) -> &mut V {
        let (_, at) = self
            .find(hash_key(key), key)
            .expect("an indexed node is in the entry of its key");
        &mut self.entries[at].entry
    }

    // The entry of `key`, or `None` once `entry` is filed under it.
    fn get_or_file(&mut self, key: &str, entry: V) -> Option<&mut V> {
        self.get_or_file_hashed(hash_key(key), key, entry)
    }

    // [`KeyMap::get_or_file`] of a key whose hash is `hash`.
    fn get_or_file_hashed(&mut self, hash: u64, key: &str, entry: V) -> Option<&mut V> {
        if let Some((_, at)) = self.find(hash, key) {
            return Some(&mut self.entries[at].entry);
        }
        if (self.entries.len() + 1) * 2 > self.slots.len() {
            self.reserve(self.entries.len() + 1);
        }
        let start = self.names.len();
        self.names.push_str(key);
        self.live += key.len();
        let at = self.entries.len();
        self.entries.push(Filed {
            hash,
            name: start..self.names.len(),
            entry,
        });
        self.place(at);
        None
    }

    // Put entry `at` in an empty slot of its group, or in the overflow when there is none.
    fn place(&mut self, at: usize) {
        let index: u32 = core::convert::TryFrom::try_from(at).expect("fewer keys than u32::MAX");
        let hash = self.entries[at].hash;
        if let Some(slot) = self.group(hash).find(|&slot| self.slots[slot].0 == EMPTY) {
            self.slots[slot] = (index, low_bits(hash));
        } else {
            let key = String::from(self.name(&self.entries[at]));
            self.overflow.insert(key, index);
            let group = self.group_index(hash);
            self.overflowed[group] = true;
        }
    }

    // Room for `count` keys, each group at most half full on average, with every key placed
    // again. Only ever called for more groups than there are.
    fn reserve(&mut self, count: usize) {
        let mut groups = (self.slots.len() / GROUP).max(1);
        while groups * GROUP < count * 2 {
            groups *= 2;
        }
        self.slots = vec![(EMPTY, 0); groups * GROUP];
        self.overflowed = vec![false; groups];
        self.overflow.clear();
        self.compact();
        for at in 0..self.entries.len() {
            self.place(at);
        }
    }

    // Whether the map, empty, is small enough to keep for reuse.
    fn small(&self) -> bool {
        self.slots.len() <= 4 * GROUP
    }

    // Keep only the names of the entries.
    fn compact(&mut self) {
        let mut names = String::with_capacity(self.live);
        for filed in &mut self.entries {
            let start = names.len();
            names.push_str(&self.names[filed.name.clone()]);
            filed.name = start..names.len();
        }
        self.names = names;
    }

    fn remove(&mut self, key: &str) {
        self.remove_hashed(hash_key(key), key);
    }

    // [`KeyMap::remove`] of a key whose hash is `hash`.
    fn remove_hashed(&mut self, hash: u64, key: &str) {
        let (place, at) = self.find(hash, key).expect("only a filed key is removed");
        self.remove_found(hash, key, place, at);
    }

    // [`KeyMap::remove`] of a key whose hash is `hash`, found filed at `place`, its entry at `at`.
    fn remove_found(&mut self, hash: u64, key: &str, place: Place, at: usize) {
        match place {
            Place::Slot(slot) => {
                // The last filled slot of the group takes the place of the removed one, so the
                // filled slots stay first.
                let group = self.group(hash);
                let last = group
                    .clone()
                    .rev()
                    .find(|&other| self.slots[other].0 != EMPTY)
                    .expect("the removed slot is filled");
                self.slots[slot] = self.slots[last];
                self.slots[last].0 = EMPTY;
            }
            Place::Overflow => {
                self.overflow.remove(key);
            }
        }
        self.live -= key.len();
        let last = self.entries.len() - 1;
        if at != last {
            // The last entry takes the place of the removed one.
            let moved = &self.entries[last];
            let index: u32 =
                core::convert::TryFrom::try_from(at).expect("fewer keys than u32::MAX");
            match self.find(moved.hash, self.name(moved)) {
                Some((Place::Slot(slot), _)) => self.slots[slot].0 = index,
                Some((Place::Overflow, _)) => {
                    let name = &self.names[moved.name.clone()];
                    *self
                        .overflow
                        .get_mut(name)
                        .expect("an overflowing key is in the overflow") = index;
                }
                None => unreachable!("a filed key is found"),
            }
        }
        self.entries.swap_remove(at);
        if self.names.len() > 2 * self.live + 64 {
            self.compact();
        }
    }

    fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|filed| &filed.entry)
    }

    fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.entries.iter_mut().map(|filed| &mut filed.entry)
    }
}

// The key of definition or footnote definition `id`, and whether it is a footnote definition.
fn indexed_key<'v>(
    source: &'v str,
    nodes: &'v [Node],
    id: NodeId,
    scratch: &'v mut String,
) -> (bool, &'v str) {
    defined_key(&nodes[id.index()].kind, source, scratch)
}

// The key that `kind`, a definition or footnote definition, defines, and whether it is a
// footnote definition.
fn defined_key<'v>(
    kind: &'v EventKind<'_>,
    source: &'v str,
    scratch: &'v mut String,
) -> (bool, &'v str) {
    match kind {
        EventKind::Definition { label, .. } => {
            (false, scratch_reference_key(text(label, source), scratch))
        }
        EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) => {
            (true, text(identifier, source))
        }
        _ => unreachable!("only definitions are indexed"),
    }
}

// Whether a node of `kind` can hold a definition: only containers of blocks can.
pub(crate) fn holds_blocks(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(tag)
        if matches!(tag.kind().content(), Content::Root | Content::Blocks | Content::Items))
}

// The next node after `id` in preorder under `root` that is not in a container that cannot hold
// a definition, such as a paragraph.
pub(crate) fn next_block(nodes: &[Node], root: NodeId, id: NodeId) -> Option<NodeId> {
    let node = &nodes[id.index()];
    if holds_blocks(&node.kind) {
        if let Some(child) = node.first_child() {
            return Some(child);
        }
    }
    next_after(nodes, root, id)
}

// The next node in preorder under `root` after `id` and what it holds.
pub(crate) fn next_after(nodes: &[Node], root: NodeId, id: NodeId) -> Option<NodeId> {
    let mut at = id;
    loop {
        if at == root {
            return None;
        }
        let node = &nodes[at.index()];
        if let Some(next) = node.next_sibling() {
            return Some(next);
        }
        at = node
            .parent()
            .expect("a descendant has a parent before its subtree root");
    }
}

// Each definition and footnote definition of the tree under `root`, in the order they end, which
// is document order but for a footnote definition, which comes after what it holds, other than
// the root. The first of a key in this order binds it, as the renderer shows the first footnote
// definition of an identifier to end, which is one nested in another before the other.
fn each_definition(nodes: &[Node], root: NodeId, mut visit: impl FnMut(NodeId)) {
    let footnote = |id: NodeId| {
        matches!(
            nodes[id.index()].kind,
            EventKind::Start(Tag::FootnoteDefinition { .. })
        )
    };
    // The root of a tree comes first, so that it is never a copy of what it holds.
    if footnote(root) {
        visit(root);
    }
    let mut current = Some(root);
    while let Some(id) = current {
        if matches!(nodes[id.index()].kind, EventKind::Definition { .. }) {
            visit(id);
        }
        // Each footnote definition this leaves, from the deepest, ends here.
        let next = next_block(nodes, root, id);
        let node = &nodes[id.index()];
        if !(holds_blocks(&node.kind) && node.first_child().is_some()) {
            let mut at = id;
            loop {
                if at != root && footnote(at) {
                    visit(at);
                }
                if at == root || nodes[at.index()].next_sibling().is_some() {
                    break;
                }
                at = nodes[at.index()]
                    .parent()
                    .expect("a descendant has a parent before its subtree root");
            }
        }
        current = next;
    }
}

// The definitions and footnote definitions of each key: of a tree, the first of each in
// document order, or of the attached document, all of them in no order.
#[derive(Clone, Debug, Default)]
struct Keys {
    definitions: KeyMap,
    footnotes: KeyMap,
}

impl Keys {
    // Add `id`, keeping all of a key's nodes when `all` is set; whether it is the first of its
    // key.
    fn insert(
        &mut self,
        source: &str,
        nodes: &[Node],
        id: NodeId,
        all: bool,
        scratch: &mut Scratch,
    ) -> bool {
        let (footnote, key) = indexed_key(source, nodes, id, &mut scratch.key);
        let entry = Entry {
            first: id,
            more: VecDeque::new(),
        };
        match self.map_mut(footnote).get_or_file(key, entry) {
            Some(entry) => {
                if all {
                    entry.more.push_back(id);
                }
                false
            }
            None => true,
        }
    }

    fn map(&self, footnote: bool) -> &KeyMap {
        if footnote {
            &self.footnotes
        } else {
            &self.definitions
        }
    }

    fn map_mut(&mut self, footnote: bool) -> &mut KeyMap {
        if footnote {
            &mut self.footnotes
        } else {
            &mut self.definitions
        }
    }

    // The entry of definitions, or footnote definitions, of key `key`.
    fn entry(&self, footnote: bool, key: &str) -> Option<&Entry> {
        self.map(footnote).get(key)
    }

    // Make `id`, which is in the entry of its key, its first, the others keeping their order, in
    // time linear in those before it.
    fn make_first(&mut self, footnote: bool, key: &str, id: NodeId) {
        let entry = self.map_mut(footnote).entry_mut(key);
        if entry.first == id {
            return;
        }
        let at = entry
            .more
            .iter()
            .position(|&other| other == id)
            .expect("an indexed node is in the entry of its key");
        entry.more.remove(at);
        let first = core::mem::replace(&mut entry.first, id);
        entry.more.push_front(first);
    }

    // Remove `id` from the entry of its key, making the next node of the entry its first when
    // `id` was, and removing the entry once it is empty. Whether `id` was or left a copy.
    fn remove(&mut self, footnote: bool, key: &str, id: NodeId) -> bool {
        let map = self.map_mut(footnote);
        let entry = map.entry_mut(key);
        if entry.first == id {
            if let Some(next) = entry.more.pop_front() {
                entry.first = next;
                return true;
            }
            map.remove(key);
            return false;
        }
        let at = entry
            .more
            .iter()
            .position(|&other| other == id)
            .expect("an indexed node is in the entry of its key");
        entry.more.remove(at);
        true
    }
}

// The key a reference labelled `label` looks up, or a footnote call with `identifier`.
fn lookup_key<'v>(label: &'v str, footnote: bool, scratch: &'v mut String) -> &'v str {
    if footnote {
        label
    } else {
        scratch_reference_key(label, scratch)
    }
}

// The first definition of each reference key and footnote identifier of a tree or subtree, built
// in one pass over it, which owns nothing of the document.
#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    keys: Keys,
}

impl Table {
    // The table of the tree under `root`: the attached document, for `Bindings`, or a subtree
    // whose own bindings are wanted.
    pub(crate) fn new(source: &str, nodes: &[Node], root: NodeId) -> Self {
        let mut keys = Keys::default();
        let mut scratch = Scratch::default();
        each_definition(nodes, root, |id| {
            keys.insert(source, nodes, id, false, &mut scratch);
        });
        Self { keys }
    }

    // The definition, or footnote definition, that a label or identifier names.
    fn get(&self, label: &str, footnote: bool, scratch: &mut Scratch) -> Option<NodeId> {
        let key = lookup_key(label, footnote, &mut scratch.key);
        Some(self.keys.entry(footnote, key)?.first)
    }
}

// Every definition and footnote definition of one tree of a document, by key, which a document
// keeps as it is edited. A key's first definition in document order is its binding, and any
// others are copies of it, in document order, which only a parsed, built or loaded document has,
// or a tree that a subtree holding copies was detached as: an edit adds no copy to a tree, so
// removing the binding makes the next copy the binding without comparing where they are.
#[derive(Clone, Debug, Default)]
pub(crate) struct Index {
    keys: Keys,
    // How many copies there are.
    copies: usize,
}

// The keys a tree defines: whether each is of a footnote definition, and the key.
pub(crate) type DefinedKeys = Vec<(bool, String)>;

impl Index {
    // The index of definitions and footnote definitions `ids`, each attached, in document order.
    pub(crate) fn new(source: &str, nodes: &[Node], ids: &[NodeId]) -> Self {
        let mut index = Self::default();
        let footnotes = ids
            .iter()
            .filter(|id| {
                matches!(
                    nodes[id.index()].kind,
                    EventKind::Start(Tag::FootnoteDefinition { .. })
                )
            })
            .count();
        index.keys.footnotes.reserve(footnotes);
        index.keys.definitions.reserve(ids.len() - footnotes);
        let mut scratch = Scratch::default();
        for &id in ids {
            if !index.keys.insert(source, nodes, id, true, &mut scratch) {
                index.copies += 1;
            }
        }
        index
    }

    // The index of the tree whose root is `root`.
    #[cfg(any(test, feature = "serde"))]
    pub(crate) fn of_tree(source: &str, nodes: &[Node], root: NodeId) -> Self {
        Self::new(source, nodes, &definitions(nodes, root))
    }

    // Whether the tree has no definition.
    pub(crate) fn is_empty(&self) -> bool {
        self.keys.definitions.entries.is_empty() && self.keys.footnotes.entries.is_empty()
    }

    // Each key with its definitions, binding first, and how many copies there are, for tests to
    // compare.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> (BTreeMap<(bool, String), Vec<NodeId>>, usize) {
        let mut entries = BTreeMap::new();
        for (footnote, map) in [
            (false, &self.keys.definitions),
            (true, &self.keys.footnotes),
        ] {
            for filed in &map.entries {
                let key = (footnote, String::from(map.name(filed)));
                entries.insert(key, filed.entry.nodes().collect());
            }
        }
        (entries, self.copies)
    }

    // Whether any key has a copy.
    pub(crate) fn has_copies(&self) -> bool {
        self.copies > 0
    }

    // The copies of every key, in no particular order, in time linear in the keys and copies.
    pub(crate) fn copies(&self) -> Vec<NodeId> {
        let mut copies = Vec::with_capacity(self.copies);
        for map in [&self.keys.definitions, &self.keys.footnotes] {
            for entry in map.values() {
                copies.extend(entry.more.iter().copied());
            }
        }
        copies
    }

    // Remove the copies but `kept`, which are about to be removed from the document, in time
    // linear in the keys and copies.
    pub(crate) fn drop_copies(&mut self, kept: &alloc::collections::BTreeSet<NodeId>) {
        self.copies = 0;
        for map in [&mut self.keys.definitions, &mut self.keys.footnotes] {
            for entry in map.values_mut() {
                entry.more.retain(|id| kept.contains(id));
                self.copies += entry.more.len();
            }
        }
    }

    // Add the definitions of the subtree under `root`, which has just joined the tree: one whose
    // keys `admits` accepted, or one detached as a tree of its own, which may hold copies, in
    // document order.
    pub(crate) fn insert_tree(&mut self, source: &str, nodes: &[Node], root: NodeId) {
        let mut scratch = Scratch::default();
        each_definition(nodes, root, |id| self.add(source, nodes, id, &mut scratch));
    }

    // Add definition `id`, which may be a copy of one already here, after those of its key.
    fn add(&mut self, source: &str, nodes: &[Node], id: NodeId, scratch: &mut Scratch) {
        if !self.keys.insert(source, nodes, id, true, scratch) {
            self.copies += 1;
        }
    }

    // Add definition `id`, which has just been attached or changed its key to one that `admits`
    // accepted.
    pub(crate) fn insert(&mut self, source: &str, nodes: &[Node], id: NodeId) {
        let first = self
            .keys
            .insert(source, nodes, id, true, &mut Scratch::default());
        debug_assert!(first, "an edit adds no copy");
    }

    // Make footnote definition `id`, which has just become the root of the tree, the binding of
    // its identifier, as the root of a tree comes first: the others of its identifier, all in
    // the tree it roots, ended before it while it was not the root.
    fn root_first(&mut self, source: &str, nodes: &[Node], id: NodeId) {
        let mut scratch = String::new();
        let (footnote, key) = indexed_key(source, nodes, id, &mut scratch);
        self.keys.make_first(footnote, key, id);
    }

    // Remove definition `id`, which is about to be detached or change its key.
    pub(crate) fn remove(&mut self, source: &str, nodes: &[Node], id: NodeId) {
        self.remove_key(source, nodes, id, &mut String::new());
    }

    fn remove_key(&mut self, source: &str, nodes: &[Node], id: NodeId, scratch: &mut String) {
        let (footnote, key) = indexed_key(source, nodes, id, scratch);
        let copy = self.keys.remove(footnote, key, id);
        if copy {
            self.copies -= 1;
        }
    }

    // Whether each definition and footnote definition of the subtree under `root`, which is in
    // the tree, is the only one of its key, so that moving it within the tree moves no binding:
    // at once when the tree has no copy, and otherwise in time linear in the subtree.
    pub(crate) fn movable(&self, source: &str, nodes: &[Node], root: NodeId) -> bool {
        if !self.has_copies() {
            return true;
        }
        let mut scratch = Scratch::default();
        let mut movable = true;
        each_definition(nodes, root, |id| {
            let (footnote, key) = indexed_key(source, nodes, id, &mut scratch.key);
            movable &= self
                .keys
                .entry(footnote, key)
                .is_none_or(|entry| entry.more.is_empty());
        });
        movable
    }

    // Whether the tree can take the definitions that `other`, the index of a whole tree without
    // copies, holds: whether it has none of their keys, in time linear in those keys.
    pub(crate) fn admits_index(&self, other: &Index) -> bool {
        [
            (false, &other.keys.definitions),
            (true, &other.keys.footnotes),
        ]
        .iter()
        .all(|&(footnote, map)| {
            map.entries
                .iter()
                .all(|filed| self.keys.entry(footnote, map.name(filed)).is_none())
        })
    }

    // Whether the tree can take definitions of `keys`, each of which a subtree defines once, when
    // the definitions for which `leaving` holds leave it: whether no other definition of the tree
    // has any of them, as an edit adds no copy.
    pub(crate) fn admits(&self, keys: &[(bool, String)], leaving: impl Fn(NodeId) -> bool) -> bool {
        keys.iter()
            .all(|(footnote, key)| !self.binds(*footnote, key, &leaving))
    }

    // Whether the tree has a definition, or footnote definition, of `key` other than those for
    // which `leaving` holds, in time linear in those of `key` it passes first.
    pub(crate) fn binds(
        &self,
        footnote: bool,
        key: &str,
        leaving: impl Fn(NodeId) -> bool,
    ) -> bool {
        self.keys
            .entry(footnote, key)
            .is_some_and(|entry| !entry.nodes().all(leaving))
    }

    // The binding of a label or identifier: the first of its definitions.
    fn get(&self, label: &str, footnote: bool, scratch: &mut Scratch) -> Option<NodeId> {
        let key = lookup_key(label, footnote, &mut scratch.key);
        Some(self.keys.entry(footnote, key)?.first)
    }
}

// How many calls a tree keeps by node before it files them by identifier.
const FEW: usize = 8;

// The footnote calls of one tree of a document, counted by identifier, which a document keeps as
// it is edited, beside the tree's index of definitions, so that finding whether a call names an
// identifier takes the time of a lookup there, not a walk of the tree. Each key is filed as a key
// of footnote definitions is. A tree with few calls keeps the calls themselves instead, as most
// subtrees that edits detach have few, so that moving one between trees files no key.
#[derive(Clone, Debug, Default)]
pub(crate) struct Calls {
    // The calls by identifier, once the tree has had more than `FEW` since it last had none.
    counts: KeyMap<usize>,
    // The calls of a tree that has had at most `FEW` since it last had none, when `counts` is
    // empty.
    few: Vec<NodeId>,
}

// The identifier that `kind` calls, if it is a footnote call.
#[inline]
pub(crate) fn call_key<'v>(kind: &'v EventKind<'_>, source: &'v str) -> Option<&'v str> {
    match kind {
        EventKind::FootnoteReference { identifier, .. } => Some(text(identifier, source)),
        _ => None,
    }
}

impl Calls {
    // Count node `id`, which has just joined the tree, if it is a call. Most nodes are not, so
    // this is inlined into the walks that pass every node.
    #[inline]
    pub(crate) fn insert(&mut self, nodes: &[Node], id: NodeId, source: &str) {
        if matches!(nodes[id.index()].kind, EventKind::FootnoteReference { .. }) {
            self.add(nodes, id, source);
        }
    }

    // Count node `id` no more, which is about to leave the tree or change, if it is a call.
    #[inline]
    pub(crate) fn remove(&mut self, nodes: &[Node], id: NodeId, source: &str) {
        if matches!(nodes[id.index()].kind, EventKind::FootnoteReference { .. }) {
            self.take(nodes, id, source);
        }
    }

    fn add(&mut self, nodes: &[Node], id: NodeId, source: &str) {
        if self.counts.entries.is_empty() {
            if self.few.len() < FEW {
                self.few.push(id);
                return;
            }
            for call in core::mem::take(&mut self.few) {
                let key = call_key(&nodes[call.index()].kind, source).expect("a call");
                self.add_hashed(hash_key(key), key);
            }
        }
        let key = call_key(&nodes[id.index()].kind, source).expect("a call");
        self.add_hashed(hash_key(key), key);
    }

    fn take(&mut self, nodes: &[Node], id: NodeId, source: &str) {
        if self.counts.entries.is_empty() {
            let at = self
                .few
                .iter()
                .position(|&call| call == id)
                .expect("a counted call is kept");
            self.few.swap_remove(at);
            return;
        }
        let key = call_key(&nodes[id.index()].kind, source).expect("a call");
        self.take_hashed(hash_key(key), key);
    }

    // Count a call of `key`, whose hash is `hash`.
    fn add_hashed(&mut self, hash: u64, key: &str) {
        if let Some(count) = self.counts.get_or_file_hashed(hash, key, 1) {
            *count += 1;
        }
    }

    // Count a call of `key`, whose hash is `hash`, no more, finding it once.
    fn take_hashed(&mut self, hash: u64, key: &str) {
        let (place, at) = self
            .counts
            .find(hash, key)
            .expect("a counted call is filed");
        let count = &mut self.counts.entries[at].entry;
        *count -= 1;
        if *count == 0 {
            self.counts.remove_found(hash, key, place, at);
        }
    }

    // How many calls of identifier `key` the tree has.
    pub(crate) fn count(&self, key: &str, nodes: &[Node], source: &str) -> usize {
        if self.counts.entries.is_empty() {
            return self
                .few
                .iter()
                .filter(|call| call_key(&nodes[call.index()].kind, source) == Some(key))
                .count();
        }
        self.counts.get(key).copied().unwrap_or(0)
    }

    // Whether the tree has no call.
    fn is_empty(&self) -> bool {
        self.counts.entries.is_empty() && self.few.is_empty()
    }

    // Each identifier with its count, in order, for tests to compare.
    #[cfg(test)]
    pub(crate) fn counts(&self, nodes: &[Node], source: &str) -> BTreeMap<String, usize> {
        let mut counts: BTreeMap<String, usize> = self
            .counts
            .entries
            .iter()
            .map(|filed| (String::from(self.counts.name(filed)), filed.entry))
            .collect();
        for call in &self.few {
            let key = call_key(&nodes[call.index()].kind, source).expect("a call");
            *counts.entry(String::from(key)).or_insert(0) += 1;
        }
        counts
    }
}

// What a document keeps of the names of one of its trees, as it is edited: its definitions by
// key and its footnote calls by identifier.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tree {
    pub(crate) index: Index,
    pub(crate) calls: Calls,
}

impl Tree {
    fn is_empty(&self) -> bool {
        self.index.is_empty() && self.calls.is_empty()
    }

    // Whether the names, empty, are small enough to keep for another tree: an empty map is ready
    // for keys as it is, its slots emptied as its keys left.
    fn reusable(&self) -> bool {
        self.index.keys.definitions.small()
            && self.index.keys.footnotes.small()
            && self.calls.counts.small()
    }
}

// How many emptied names a document keeps for reuse.
pub(crate) const POOLED: usize = 16;

// The number of a tree of one node without names, which has no record: its root is the node.
const ALONE: u32 = u32::MAX;

// What a document keeps of one tree, by its number: its root, how many nodes it has, and its
// names, for a detached tree that has any; the attached document's are kept apart.
#[derive(Clone, Debug)]
struct Record {
    root: u32,
    size: u32,
    names: Option<Box<Tree>>,
}

// Which tree each node of a document's arena is in, and the names of each tree, so that finding a
// node's tree and a lookup in it take constant time, in any tree, attached or detached.
//
// Each node has the number of its tree, which leads to the tree's record. The attached document
// is tree 0. A tree of one node without names, as normalizing leaves of each node it removes, has
// the number `ALONE` and no record. A move renumbers the nodes of whichever side of it is smaller,
// so that it takes time linear in the smaller: a detach the subtree or the rest of its tree, and
// an attach the subtree, or the tree it joins with the rest of the tree it leaves, found by
// walking both in turns until one ends. Only moves into or out of the attached document renumber
// the subtree whatever its size, as the attached document keeps its number. So the numbering
// costs constant time a move for detaching a nest from the outside in or wrapping a tree in one
// new container after another, and time `n log n` for taking a tree apart in any order, as each
// node is renumbered only when its side is at most half its tree.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trees {
    // The number of the tree that holds each node of the arena, by the node's index.
    numbers: Vec<u32>,
    // The record of each tree by its number, the attached document's first, and the numbers of
    // the records that no tree has.
    records: Vec<Record>,
    free: Vec<u32>,
    // The names of the attached document.
    attached: Tree,
    // Names that detached trees emptied, kept for the next detached tree that needs some, so that
    // moving a subtree with a call out of a tree and back allocates nothing. Boxed, as a record
    // takes them as they are.
    #[allow(clippy::vec_box)]
    pub(crate) pool: Vec<Box<Tree>>,
    // How many nodes moves have walked and renumbered, which tests bound.
    #[cfg(test)]
    pub(crate) work: usize,
}

// Keep `names`, emptied, in `pool` for reuse, when there is room and they are small.
#[allow(clippy::vec_box)]
fn recycle(pool: &mut Vec<Box<Tree>>, names: Option<Box<Tree>>) {
    if let Some(mut names) = names {
        if pool.len() < POOLED && names.reusable() {
            names.calls.counts.names.clear();
            names.index.keys.definitions.names.clear();
            names.index.keys.footnotes.names.clear();
            pool.push(names);
        }
    }
}

fn index_u32(index: usize) -> u32 {
    core::convert::TryFrom::try_from(index).expect("fewer nodes than u32::MAX")
}

// Whether the subtree under `id` is a tree of one node without names, which needs no record.
fn lone(nodes: &[Node], id: NodeId) -> bool {
    let node = &nodes[id.index()];
    node.first_child().is_none()
        && !matches!(
            node.kind,
            EventKind::Definition { .. }
                | EventKind::Start(Tag::FootnoteDefinition { .. })
                | EventKind::FootnoteReference { .. }
        )
}

// Whether the nodes under the roots `left` are no more than those under the roots `right`,
// walking both in turns, in time linear in the fewer, and how many steps that took.
fn no_larger(nodes: &[Node], left: &[NodeId], right: &[NodeId]) -> (bool, usize) {
    // A walk through the subtrees under `roots`, one after another.
    struct Walk<'r> {
        roots: &'r [NodeId],
        current: Option<NodeId>,
    }
    impl Walk<'_> {
        fn step(&mut self, nodes: &[Node]) -> bool {
            let Some((&root, rest)) = self.roots.split_first() else {
                return false;
            };
            self.current = match self.current {
                None => Some(root),
                Some(id) => next_descendant(nodes, root, id),
            };
            if self.current.is_none() {
                self.roots = rest;
                return self.step(nodes);
            }
            true
        }
    }
    let mut left = Walk {
        roots: left,
        current: None,
    };
    let mut right = Walk {
        roots: right,
        current: None,
    };
    let mut steps = 0;
    loop {
        steps += 1;
        if !left.step(nodes) {
            return (true, steps);
        }
        if !right.step(nodes) {
            return (false, steps);
        }
    }
}

impl Trees {
    // The trees of an arena of `len` nodes, all in the attached document, whose names are
    // `attached`.
    pub(crate) fn attached(len: usize, attached: Tree) -> Self {
        Self {
            numbers: vec![0; len],
            records: vec![Record {
                root: 0,
                size: index_u32(len),
                names: None,
            }],
            free: Vec::new(),
            attached,
            pool: Vec::new(),
            #[cfg(test)]
            work: 0,
        }
    }

    // The trees of `nodes`, found by a walk of each, with the names of each, visiting each node
    // after its parent.
    #[cfg(any(test, feature = "serde"))]
    pub(crate) fn of_arena(source: &str, nodes: &[Node], visit: impl FnMut(NodeId)) -> Self {
        let mut trees = Self::default();
        trees.number(source, nodes, visit, |_, root| Tree {
            index: Index::of_tree(source, nodes, root),
            calls: Calls::default(),
        });
        trees
    }

    // Keep the definitions of each tree, but find which tree each node is in, and the calls of
    // each tree, again with a walk of each tree, which normalizing, which moves and removes
    // calls and makes trees of what it removes, but moves no definition between trees, needs,
    // visiting each node after its parent.
    pub(crate) fn retree(&mut self, source: &str, nodes: &[Node], visit: impl FnMut(NodeId)) {
        let mut kept = BTreeMap::new();
        for record in core::mem::take(&mut self.records) {
            if let Some(names) = record.names {
                kept.insert(record.root, names);
            }
        }
        let mut attached = Some(core::mem::take(&mut self.attached));
        self.free.clear();
        self.number(source, nodes, visit, |at, _| {
            let mut tree = if at == 0 {
                attached.take().unwrap_or_default()
            } else {
                kept.remove(&index_u32(at))
                    .map(|tree| *tree)
                    .unwrap_or_default()
            };
            tree.calls = Calls::default();
            tree
        });
    }

    // Number each tree of `nodes` in arena order of its root, with the names `names` gives it
    // from the index of its root and the root, to which the calls of a walk of it are added,
    // visiting each node after its parent.
    fn number(
        &mut self,
        source: &str,
        nodes: &[Node],
        mut visit: impl FnMut(NodeId),
        mut names: impl FnMut(usize, NodeId) -> Tree,
    ) {
        self.numbers.clear();
        self.numbers.resize(nodes.len(), ALONE);
        self.records.clear();
        self.records.push(Record {
            root: 0,
            size: 0,
            names: None,
        });
        for at in 0..nodes.len() {
            if nodes[at].parent().is_some() {
                continue;
            }
            let root = NodeId::new(at);
            let mut tree = names(at, root);
            if at != 0 && lone(nodes, root) && tree.is_empty() {
                visit(root);
                continue;
            }
            let number = if at == 0 { 0 } else { self.allocate(root) };
            let mut size = 0;
            let mut current = Some(root);
            while let Some(id) = current {
                self.numbers[id.index()] = number;
                size += 1;
                tree.calls.insert(nodes, id, source);
                visit(id);
                current = next_descendant(nodes, root, id);
            }
            self.records[number as usize].size = size;
            self.put_names(number, tree);
        }
    }

    // A new record, of a tree of one node whose root is `root` and which has no names yet.
    fn allocate(&mut self, root: NodeId) -> u32 {
        let record = Record {
            root: index_u32(root.index()),
            size: 1,
            names: None,
        };
        if let Some(number) = self.free.pop() {
            self.records[number as usize] = record;
            number
        } else {
            self.records.push(record);
            index_u32(self.records.len() - 1)
        }
    }

    // Give `id`, the root of a tree of one node without a record, a record, as it is about to
    // hold names or another node.
    fn promote(&mut self, id: NodeId) -> u32 {
        let number = self.numbers[id.index()];
        if number != ALONE {
            return number;
        }
        let number = self.allocate(id);
        self.numbers[id.index()] = number;
        number
    }

    fn release(&mut self, number: u32) {
        let names = self.records[number as usize].names.take();
        recycle(&mut self.pool, names);
        self.free.push(number);
    }

    // Make `tree` the names of tree `number`, which has a record or is the attached document.
    fn put_names(&mut self, number: u32, tree: Tree) {
        if number == 0 {
            self.attached = tree;
        } else {
            self.records[number as usize].names = (!tree.is_empty()).then(|| Box::new(tree));
        }
    }

    // How many nodes have a tree.
    pub(crate) fn len(&self) -> usize {
        self.numbers.len()
    }

    // Give the next node of the arena, `id`, which an edit has just added under a parent, the
    // tree of its parent, and count its footnote call there.
    pub(crate) fn add(&mut self, source: &str, nodes: &[Node], id: NodeId) {
        debug_assert_eq!(id.index(), self.numbers.len());
        let node = &nodes[id.index()];
        let number = self.promote(node.parent().expect("an edit adds a node under a parent"));
        self.numbers.push(number);
        self.records[number as usize].size += 1;
        if matches!(node.kind, EventKind::FootnoteReference { .. }) {
            self.names_mut(number).calls.insert(nodes, id, source);
        }
    }

    // The root of the tree that holds `id`.
    #[inline]
    pub(crate) fn root(&self, id: NodeId) -> NodeId {
        match self.numbers[id.index()] {
            ALONE => id,
            number => NodeId::new(self.records[number as usize].root as usize),
        }
    }

    // Whether `id` is the root of a tree whose names are kept: as normalizing removes nodes,
    // making each a tree of its own, it finds their trees only once it is done, and a subtree
    // that is no tree is looked up on its own.
    pub(crate) fn is_root(&self, id: NodeId) -> bool {
        match self.numbers[id.index()] {
            ALONE => true,
            number => self.records[number as usize].root as usize == id.index(),
        }
    }

    // Whether `id` is in the attached document.
    #[inline]
    pub(crate) fn is_attached(&self, id: NodeId) -> bool {
        self.numbers[id.index()] == 0
    }

    // The names of the tree whose root is `root`, if it has any.
    pub(crate) fn get(&self, root: NodeId) -> Option<&Tree> {
        if !self.is_root(root) {
            return None;
        }
        match self.numbers[root.index()] {
            0 => Some(&self.attached),
            ALONE => None,
            number => self.records[number as usize].names.as_deref(),
        }
    }

    // The definitions of the tree whose root is `root`, if it has any.
    pub(crate) fn index(&self, root: NodeId) -> Option<&Index> {
        self.get(root).map(|tree| &tree.index)
    }

    // Change the names of the tree whose root is `root` with `change`.
    pub(crate) fn edit<R>(&mut self, root: NodeId, change: impl FnOnce(&mut Tree) -> R) -> R {
        debug_assert!(self.is_root(root), "only a tree has names");
        let number = self.numbers[root.index()];
        if number == 0 {
            return change(&mut self.attached);
        }
        let number = self.promote(root);
        let result = change(self.names_mut(number));
        self.prune(number);
        result
    }

    // The names of tree `number`, which has a record or is the attached document, made empty
    // when it has none, to be pruned with `prune`.
    fn names_mut(&mut self, number: u32) -> &mut Tree {
        if number == 0 {
            &mut self.attached
        } else {
            let pool = &mut self.pool;
            self.records[number as usize]
                .names
                .get_or_insert_with(|| pool.pop().unwrap_or_default())
        }
    }

    // Keep no names for tree `number` when it has none.
    fn prune(&mut self, number: u32) {
        if number != 0 && number != ALONE {
            let names = &mut self.records[number as usize].names;
            if names.as_ref().is_some_and(|names| names.is_empty()) {
                recycle(&mut self.pool, names.take());
            }
        }
    }

    // Give each node of the subtree under `root`, which is not linked to the rest of tree `from`,
    // the number `to`, and move its names there, in one walk of it and, when it holds a
    // definition, one of its containers of blocks; how many nodes it has.
    fn renumber(&mut self, source: &str, nodes: &[Node], root: NodeId, from: u32, to: u32) -> u32 {
        let mut size = 0;
        let mut defines = false;
        let mut current = Some(root);
        while let Some(id) = current {
            self.numbers[id.index()] = to;
            size += 1;
            let kind = &nodes[id.index()].kind;
            match kind {
                EventKind::FootnoteReference { .. } => {
                    self.names_mut(from).calls.remove(nodes, id, source);
                    self.names_mut(to).calls.insert(nodes, id, source);
                }
                EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. }) => {
                    defines = true;
                }
                _ => {}
            }
            current = next_descendant(nodes, root, id);
        }
        if defines {
            // In the order the definitions end, which keeps the copies of a key in order.
            let mut scratch = Scratch::default();
            each_definition(nodes, root, |id| {
                self.names_mut(from)
                    .index
                    .remove_key(source, nodes, id, &mut scratch.key);
                self.names_mut(to)
                    .index
                    .add(source, nodes, id, &mut scratch);
            });
        }
        self.prune(from);
        self.prune(to);
        self.count(size as usize);
        size
    }

    // Whether the subtree under `left` is no larger than the subtrees under `right`, counting the
    // steps for tests.
    fn no_larger(&mut self, nodes: &[Node], left: NodeId, right: &[NodeId]) -> bool {
        let (smaller, steps) = no_larger(nodes, &[left], right);
        self.count(steps);
        smaller
    }

    // Count `steps` nodes walked or renumbered, for tests to bound.
    #[cfg(test)]
    fn count(&mut self, steps: usize) {
        self.work += steps;
    }

    #[cfg(not(test))]
    #[allow(clippy::unused_self)]
    fn count(&mut self, _: usize) {}

    // Make the subtree under `root`, which has just left tree `from`, a tree of its own.
    fn split_off(&mut self, source: &str, nodes: &[Node], root: NodeId, from: u32) {
        let to = if lone(nodes, root) {
            ALONE
        } else {
            self.allocate(root)
        };
        let size = self.renumber(source, nodes, root, from, to);
        if to != ALONE {
            self.records[to as usize].size = size;
        }
        self.records[from as usize].size -= size;
    }

    // Make the subtree under `id`, which has just been detached, a tree of its own, renumbering
    // it or the rest of the tree it was in, whichever is smaller, unless it was attached.
    pub(crate) fn detached(&mut self, source: &str, nodes: &[Node], id: NodeId) {
        let from = self.numbers[id.index()];
        if from != 0 {
            let rest = NodeId::new(self.records[from as usize].root as usize);
            if !self.no_larger(nodes, id, &[rest]) {
                self.split_off(source, nodes, rest, from);
                self.records[from as usize].root = index_u32(id.index());
                // The subtree keeps its index, in which a footnote definition at its root, now
                // the root of the tree, binds its identifier.
                if matches!(
                    nodes[id.index()].kind,
                    EventKind::Start(Tag::FootnoteDefinition { .. })
                ) {
                    self.names_mut(from).index.root_first(source, nodes, id);
                }
                return;
            }
        }
        self.split_off(source, nodes, id, from);
    }

    // Put the subtree under `id`, which has just been unlinked from its parent, if it had one,
    // in the tree of `parent`, under which it is about to be linked, renumbering it, or the tree
    // of `parent` with the rest of the tree it leaves, whichever is smaller, unless either is the
    // attached document.
    pub(crate) fn attaching(&mut self, source: &str, nodes: &[Node], id: NodeId, parent: NodeId) {
        let from = self.numbers[id.index()];
        if from != ALONE && from == self.numbers[parent.index()] {
            return;
        }
        let to = self.promote(parent);
        if from != 0 && to != 0 && from != ALONE {
            let root = NodeId::new(self.records[from as usize].root as usize);
            let target = NodeId::new(self.records[to as usize].root as usize);
            let rest = (root != id).then_some(root);
            // A whole tree's size is kept, and only a part of one needs walking.
            let larger = match rest {
                None => self.records[from as usize].size > self.records[to as usize].size,
                Some(rest) => !self.no_larger(nodes, id, &[target, rest]),
            };
            if larger {
                // The subtree keeps its number, which the tree it joins takes.
                if let Some(rest) = rest {
                    self.split_off(source, nodes, rest, from);
                }
                let size = self.renumber(source, nodes, target, to, from);
                let record = &mut self.records[from as usize];
                record.root = index_u32(target.index());
                record.size += size;
                self.release(to);
                return;
            }
        }
        let size = self.renumber(source, nodes, id, from, to);
        self.records[to as usize].size += size;
        if from != ALONE {
            self.records[from as usize].size -= size;
            if self.records[from as usize].size == 0 {
                self.release(from);
            }
        }
    }

    // Each node's tree, each tree's size and names, and the records no tree has, against those
    // found again, for tests.
    #[cfg(test)]
    pub(crate) fn assert_matches(&self, source: &str, nodes: &[Node], context: &str) {
        let found = Self::of_arena(source, nodes, |_| {});
        let roots = |trees: &Self| -> Vec<NodeId> {
            (0..nodes.len())
                .map(|at| trees.root(NodeId::new(at)))
                .collect()
        };
        assert_eq!(roots(self), roots(&found), "{context}: roots");
        let names = |trees: &Self| {
            let mut names = BTreeMap::new();
            for (at, node) in nodes.iter().enumerate() {
                let root = NodeId::new(at);
                if node.parent().is_none() {
                    if let Some(tree) = trees.get(root) {
                        names.insert(at, (tree.index.entries(), tree.calls.counts(nodes, source)));
                    }
                }
            }
            names
        };
        assert_eq!(names(self), names(&found), "{context}: names");
        let free: alloc::collections::BTreeSet<u32> = self.free.iter().copied().collect();
        assert_eq!(free.len(), self.free.len(), "{context}: free once");
        for (number, record) in self.records.iter().enumerate() {
            let number = index_u32(number);
            if free.contains(&number) {
                assert!(
                    record.names.is_none(),
                    "{}: a free record has no names",
                    context
                );
                continue;
            }
            let root = record.root as usize;
            assert_eq!(
                self.numbers[root], number,
                "{context}: record {number}'s root"
            );
            assert!(
                nodes[root].parent().is_none(),
                "{}: record {}'s root",
                context,
                number
            );
            let mut size = 0;
            let mut current = Some(NodeId::new(root));
            while let Some(id) = current {
                size += 1;
                current = next_descendant(nodes, NodeId::new(root), id);
            }
            assert_eq!(
                record.size as usize, size,
                "{context}: record {number}'s size"
            );
        }
        for (at, &number) in self.numbers.iter().enumerate() {
            if number == ALONE {
                assert!(
                    lone(nodes, NodeId::new(at)),
                    "{}: node {} alone",
                    context,
                    at
                );
                assert!(
                    nodes[at].parent().is_none(),
                    "{}: node {} alone",
                    context,
                    at
                );
            }
        }
    }
}

// The definitions and footnote definitions of the tree under `root`, in document order.
pub(crate) fn definitions(nodes: &[Node], root: NodeId) -> Vec<NodeId> {
    let mut ids = Vec::new();
    each_definition(nodes, root, |id| ids.push(id));
    ids
}

// The keys of the definitions and footnote definitions of the tree under `root`, or `None` when
// two of them share one.
pub(crate) fn tree_keys(source: &str, nodes: &[Node], root: NodeId) -> Option<DefinedKeys> {
    let mut keys = Keys::default();
    let mut scratch = Scratch::default();
    let mut defined = Vec::new();
    let mut single = true;
    each_definition(nodes, root, |id| {
        if keys.insert(source, nodes, id, false, &mut scratch) {
            let (footnote, key) = indexed_key(source, nodes, id, &mut scratch.key);
            defined.push((footnote, String::from(key)));
        } else {
            single = false;
        }
    });
    single.then_some(defined)
}

// The key that `kind` defines, if it is a definition or footnote definition.
pub(crate) fn kind_key(kind: &EventKind<'_>, source: &str) -> (bool, String) {
    let mut scratch = String::new();
    let (footnote, key) = defined_key(kind, source, &mut scratch);
    (footnote, String::from(key))
}

// The document a lookup reads: its source, nodes, the names of each of its trees and its root.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context<'d> {
    pub(crate) source: &'d str,
    pub(crate) nodes: &'d [Node],
    pub(crate) trees: &'d Trees,
    pub(crate) root: NodeId,
}

// Where the references of one tree, or of a subtree on its own, look their bindings up, which
// owns nothing of the document.
#[derive(Clone, Debug)]
pub(crate) enum Lookup {
    // A tree, attached or detached, by its root, through the index the document keeps of it.
    Tree(NodeId),
    // A subtree whose own bindings are wanted, through a table of it.
    Subtree(Box<Table>),
}

impl Lookup {
    // The lookup of the tree whose root is `root`, at once, or of the subtree under `root` when
    // it is not the root of a tree, in time linear in the subtree.
    pub(crate) fn new(cx: Context<'_>, root: NodeId) -> Self {
        if cx.trees.is_root(root) {
            Self::Tree(root)
        } else {
            Self::Subtree(Box::new(Table::new(cx.source, cx.nodes, root)))
        }
    }

    fn get(
        &mut self,
        cx: Context<'_>,
        label: &str,
        footnote: bool,
        scratch: &mut Scratch,
    ) -> Option<NodeId> {
        match self {
            Self::Tree(root) => cx.trees.index(*root)?.get(label, footnote, scratch),
            Self::Subtree(table) => table.get(label, footnote, scratch),
        }
    }

    // The definition a reference labelled `label` leads to.
    pub(crate) fn definition(
        &mut self,
        cx: Context<'_>,
        label: &str,
        scratch: &mut Scratch,
    ) -> Option<NodeId> {
        self.get(cx, label, false, scratch)
    }

    // The footnote definition a call with identifier `identifier` calls.
    pub(crate) fn footnote_definition(
        &mut self,
        cx: Context<'_>,
        identifier: &str,
        scratch: &mut Scratch,
    ) -> Option<NodeId> {
        self.get(cx, identifier, true, scratch)
    }

    // The definition the reference `kind`, a link or image, leads to.
    pub(crate) fn definition_of(
        &mut self,
        cx: Context<'_>,
        kind: &EventKind<'_>,
        scratch: &mut Scratch,
    ) -> Option<NodeId> {
        let EventKind::Start(Tag::Link(target) | Tag::Image(target)) = kind else {
            unreachable!("only a reference is bound")
        };
        let reference = target.reference().expect("only a reference is bound");
        self.definition(cx, text(&reference.label, cx.source), scratch)
    }

    // Whether `kind` names nothing: an unbound reference or footnote call.
    pub(crate) fn unbound(
        &mut self,
        cx: Context<'_>,
        kind: &EventKind<'_>,
        scratch: &mut Scratch,
    ) -> bool {
        match kind {
            EventKind::Start(
                Tag::Link(Target::Reference(reference)) | Tag::Image(Target::Reference(reference)),
            ) => self
                .definition(cx, text(&reference.label, cx.source), scratch)
                .is_none(),
            EventKind::FootnoteReference { identifier, .. } => self
                .footnote_definition(cx, text(identifier, cx.source), scratch)
                .is_none(),
            _ => unreachable!("only a reference or footnote call names a definition"),
        }
    }
}

// The destination and title of definition `id`, which a lookup found.
pub(crate) fn definition_target(
    nodes: &[Node],
    id: NodeId,
) -> (&Text<'static>, Option<&Text<'static>>) {
    let EventKind::Definition {
        destination, title, ..
    } = &nodes[id.index()].kind
    else {
        unreachable!("a binding is a definition")
    };
    (destination, title.as_ref())
}

// The destination and title that the link or image `kind` leads to: its own for a resource,
// and for a reference those of its definition, as `definition` finds it.
pub(crate) fn destination<'d>(
    source: &'d str,
    nodes: &'d [Node],
    kind: &'d EventKind<'static>,
    definition: impl FnOnce(&str) -> Option<NodeId>,
) -> Option<(&'d str, Option<&'d str>)> {
    let EventKind::Start(Tag::Link(target) | Tag::Image(target)) = kind else {
        return None;
    };
    let (destination, title) = match target {
        Target::Reference(reference) => {
            definition_target(nodes, definition(text(&reference.label, source))?)
        }
        target => target
            .destination()
            .expect("a document stores a reference by name or a resource"),
    };
    Some((
        text(destination, source),
        title.map(|title| text(title, source)),
    ))
}

impl<'d> Bindings<'d> {
    // The bindings of the attached document, whose root is `root`.
    // SECURITY: This builds a table of the whole attached document on each call, so a caller that
    // builds one for each node takes quadratic time. That is no weakness: `Document::bindings` is
    // documented as a whole-document operation, linear in the document, and per-node lookups use
    // the index that `Document::destination` and `Document::definition` keep.
    pub(crate) fn new(source: &'d str, nodes: &'d [Node], root: NodeId) -> Self {
        let mut attached = vec![false; nodes.len()];
        let mut current = Some(root);
        while let Some(id) = current {
            attached[id.index()] = true;
            current = next_descendant(nodes, root, id);
        }
        Self {
            source,
            nodes,
            table: Table::new(source, nodes, root),
            attached,
        }
    }

    /// The link reference definition that a reference labelled `label` leads to, if any.
    pub fn definition(&self, label: &str) -> Option<NodeId> {
        self.table.get(label, false, &mut Scratch::default())
    }

    /// The footnote definition that a footnote call with identifier `identifier` calls, if any.
    /// The identifier is the normalized one the call stores.
    pub fn footnote_definition(&self, identifier: &str) -> Option<NodeId> {
        self.table.get(identifier, true, &mut Scratch::default())
    }

    /// The destination and title that the link or image `id` leads to: its own for a resource,
    /// and its definition's for a bound reference. `None` for an unbound reference, a node that
    /// is not a link or image, or one that is not in the attached document.
    pub fn destination(&self, id: NodeId) -> Option<(&'d str, Option<&'d str>)> {
        if !self.attached.get(id.index()).copied()? {
            return None;
        }
        destination(
            self.source,
            self.nodes,
            &self.nodes[id.index()].kind,
            |label| self.definition(label),
        )
    }
}

// What an unbound reference reads back as around its text, as text: its opening bracket, and
// what follows its text, with its label for a full reference.
pub(crate) fn unbound_text(
    kind: ReferenceKind,
    label: &str,
    image: bool,
) -> (&'static str, String) {
    let open = if image { "![" } else { "[" };
    let close = match kind {
        ReferenceKind::Shortcut => String::from("]"),
        ReferenceKind::Collapsed => String::from("][]"),
        ReferenceKind::Full => {
            let mut close = String::from("][");
            push_label(&mut close, label);
            close.push(']');
            close
        }
    };
    (open, close)
}

// What an unbound footnote call reads back as, as text.
pub(crate) fn unbound_footnote_text(label: &str) -> String {
    let mut text = String::from("[^");
    push_label(&mut text, label);
    text.push(']');
    text
}

// Push a label as the text it reads back as: with its character escapes and
// references decoded, where they are on, and each run of whitespace that holds a line ending as one space, which renders the same and
// can be written in any text.
fn push_label(output: &mut String, label: &str) {
    let decoded = crate::value_builder::decode_string(label, 0..label.len());
    let decoded = text(&decoded, label);
    let mut pending = String::new();
    let mut broken = false;
    for character in decoded.chars() {
        if matches!(character, ' ' | '\t' | '\r' | '\n') {
            broken |= matches!(character, '\r' | '\n');
            pending.push(character);
            continue;
        }
        output.push_str(if broken { " " } else { &pending });
        pending.clear();
        broken = false;
        output.push(character);
    }
    output.push_str(if broken { " " } else { &pending });
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Entry, KeyMap, NodeId, GROUP};
    use alloc::{collections::VecDeque, format, string::String, vec::Vec};

    // An entry of `id` alone.
    fn entry(id: NodeId) -> Entry {
        Entry {
            first: id,
            more: VecDeque::new(),
        }
    }

    // Filing `count` keys, each with the hash `hash` gives it, and finding each.
    fn file_and_find(count: usize, hash: impl Fn(&str) -> u64) -> KeyMap {
        let mut map = KeyMap::default();
        let keys: Vec<String> = (0..count).map(|index| format!("k{index}")).collect();
        for (index, key) in keys.iter().enumerate() {
            assert!(map
                .get_or_file_hashed(hash(key), key, entry(NodeId::new(index)))
                .is_none());
        }
        for (index, key) in keys.iter().enumerate() {
            let found = map.get_or_file_hashed(hash(key), key, entry(NodeId::new(0)));
            assert_eq!(found.map(|found| found.first), Some(NodeId::new(index)));
        }
        map
    }

    // Keys of one hash fill their group and go to the overflow, ordered by key, where each is
    // found, and removing keys in any order keeps the others found.
    #[test]
    fn keys_of_one_hash_are_found_in_the_overflow() {
        let mut map = file_and_find(200, |_| 7);
        assert_eq!(map.overflow.len(), 200 - GROUP);
        for index in (0..200).filter(|index| index % 3 != 1) {
            let key = format!("k{index}");
            map.remove_hashed(7, &key);
            assert!(map.find(7, &key).is_none());
        }
        for index in (0..200).filter(|index| index % 3 == 1) {
            let (_, at) = map.find(7, &format!("k{index}")).unwrap();
            assert_eq!(map.entries[at].entry.first, NodeId::new(index));
        }
    }

    // Making more groups places every key again, so one that overflowed and now fits in a slot
    // leaves the overflow: removed, it is not found there once its group overflows again.
    #[test]
    fn keys_placed_again_leave_the_overflow() {
        // Every key of four groups is in the first, and of eight in the first or second, by
        // whether its number is odd.
        let hash = |key: &str| {
            let index: u64 = key[1..].parse().unwrap();
            ((index & 1) << 61) | index
        };
        let mut map = file_and_find(16, hash);
        assert_eq!(map.overflowed.len(), 4);
        assert_eq!(map.overflow.len(), 16 - GROUP);
        map.reserve(32);
        assert_eq!(map.overflowed.len(), 8);
        assert!(map.overflow.is_empty());
        map.remove_hashed(hash("k8"), "k8");
        for index in [16, 18] {
            let key = format!("k{index}");
            assert!(map
                .get_or_file_hashed(hash(&key), &key, entry(NodeId::new(index)))
                .is_none());
        }
        assert!(map.overflowed[0]);
        assert!(map.find(hash("k8"), "k8").is_none());
        assert!(map.find(hash("k18"), "k18").is_some());
    }

    // The names of removed keys are dropped once they are most of the names, so filing and
    // removing keys again and again keeps the names as long as a few times the keys left.
    #[test]
    fn removed_names_are_compacted() {
        let mut map = KeyMap::default();
        assert!(map.get_or_file("kept", entry(NodeId::new(0))).is_none());
        for index in 0..10_000 {
            let key = format!("k{index}");
            assert!(map.get_or_file(&key, entry(NodeId::new(index))).is_none());
            map.remove(&key);
            assert!(map.names.len() <= 2 * map.live + 64 + key.len());
        }
        assert_eq!(
            map.get("kept").map(|entry| entry.first),
            Some(NodeId::new(0))
        );
    }

    // Keys of one hash take time logarithmic in them each to file and find, as the overflow is
    // ordered: 8 times as many grow the time at most a few times as much more than keys that
    // spread over the groups do.
    // Run by `cargo bake test:linear-time` (design/linear-time.md).
    #[cfg(linear_time)]
    #[test]
    fn keys_of_one_hash_are_filed_in_sublinear_time() {
        let time = |count: usize, hash: &dyn Fn(&str) -> u64| {
            (0..5)
                .map(|_| {
                    // Only the timing tests time code (design/linear-time.md).
                    const { assert!(cfg!(linear_time)) };
                    let start = std::time::Instant::now();
                    drop(file_and_find(count, hash));
                    start.elapsed().as_secs_f64()
                })
                .fold(f64::MAX, f64::min)
        };
        let ratio = || {
            let one = |_: &str| 7;
            let spread = |key: &str| super::hash_key(key);
            (time(1 << 12, &one) / time(1 << 9, &one))
                / (time(1 << 12, &spread) / time(1 << 9, &spread))
        };
        assert!((0..3).any(|_| ratio() < 2.5));
    }
}

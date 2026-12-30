// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The bindings of a document's references: which definition each label names, found by a
//! table of a tree's definitions, built in one pass over it, which the document does not keep.
use crate::definitions::scratch_reference_key;
use crate::document::{Arena, NodeIndex, Nodes};
use crate::stream::{Content, EventKind, Tag, Target, Text};
use crate::ReferenceKind;
use alloc::{boxed::Box, collections::BTreeMap, string::String, vec, vec::Vec};

fn text<'d>(value: &'d Text<'_>, source: &'d str) -> &'d str {
    value.resolve(source).expect("document text is validated")
}

// Room for the key looked up, when it is not the label itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scratch {
    key: String,
}

// The first definition of each key of one kind, filed by a hash of the key in groups of a few
// slots, so that a lookup usually compares one key. A key whose group is full goes to an
// overflow ordered by key, so that no set of keys, such as one whose hashes collide, makes a
// lookup or an insertion take more than time logarithmic in the keys: the hash has no seed, which
// this crate has no source of, so the bound rests on the overflow alone. The keys are kept in one
// string, so filing one allocates nothing, but now and then to grow.
#[derive(Clone, Debug, Default)]
struct KeyMap {
    // `GROUP` slots a group, a power of two of groups, or none, each slot the index of an entry
    // in `entries` or `EMPTY`, with the low bits of its key's hash, so that a lookup reads only
    // the entries whose bits match.
    slots: Vec<(u32, u32)>,
    // Whether each group has had a key go to the overflow since the slots were last made, so
    // that a lookup in any other reads the overflow only when the group is full.
    overflowed: Vec<bool>,
    entries: Vec<Filed>,
    // The entries of keys whose group was full when they were filed, by key.
    overflow: BTreeMap<String, u32>,
    // The keys of `entries`, one after another.
    names: String,
}

// A key's first definition with the key's hash and where the key is in the names.
#[derive(Clone, Debug)]
struct Filed {
    hash: u64,
    name: core::ops::Range<usize>,
    first: NodeIndex,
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

impl KeyMap {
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

    fn name(&self, filed: &Filed) -> &str {
        &self.names[filed.name.clone()]
    }

    // The index of the entry of `key`, of hash `hash`.
    fn find(&self, hash: u64, key: &str) -> Option<usize> {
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
                    return Some(at as usize);
                }
            }
        }
        if !self.overflowed[self.group_index(hash)] {
            return None;
        }
        self.overflow.get(key).map(|&at| at as usize)
    }

    fn get(&self, key: &str) -> Option<NodeIndex> {
        let at = self.find(hash_key(key), key)?;
        Some(self.entries[at].first)
    }

    // File `first` under `key` unless the key is filed; whether it was not.
    fn file(&mut self, key: &str, first: NodeIndex) -> bool {
        self.file_hashed(hash_key(key), key, first)
    }

    // [`KeyMap::file`] of a key whose hash is `hash`.
    fn file_hashed(&mut self, hash: u64, key: &str, first: NodeIndex) -> bool {
        if self.find(hash, key).is_some() {
            return false;
        }
        if (self.entries.len() + 1) * 2 > self.slots.len() {
            self.reserve(self.entries.len() + 1);
        }
        let start = self.names.len();
        self.names.push_str(key);
        let at = self.entries.len();
        self.entries.push(Filed {
            hash,
            name: start..self.names.len(),
            first,
        });
        self.place(at);
        true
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

    // Room for `count` keys and `bytes` bytes of their names before any is filed, so that filing
    // them places none again; the names grow only where a key folds longer than its label.
    fn with_capacity(count: usize, bytes: usize) -> Self {
        let mut map = Self {
            entries: Vec::with_capacity(count),
            names: String::with_capacity(bytes),
            ..Self::default()
        };
        if count > 0 {
            map.reserve(count);
        }
        map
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
        for at in 0..self.entries.len() {
            self.place(at);
        }
    }
}

// Whether a node of `kind` can hold a definition: only containers of blocks can.
pub(crate) fn holds_blocks(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(tag)
        if matches!(tag.kind().content(), Content::Root | Content::Blocks | Content::Items))
}

// The next node in preorder under `root` after `id` and what it holds.
pub(crate) fn next_after(nodes: Nodes<'_>, root: NodeIndex, id: NodeIndex) -> Option<NodeIndex> {
    let mut at = id;
    loop {
        if at == root {
            return None;
        }
        let node = &nodes[at.index()];
        if let Some(next) = node.next_sibling {
            return Some(next);
        }
        at = node
            .parent
            .expect("a descendant has a parent before its subtree root");
    }
}

// Each definition and footnote definition of the tree under `root`, in the order they end, which
// is document order but for a footnote definition, which comes after what it holds, the root's
// too. The first of a key in this order binds it, as the renderer shows the first footnote
// definition of an identifier to end, which is one nested in another before the other.
fn each_definition(nodes: Nodes<'_>, root: NodeIndex, mut visit: impl FnMut(NodeIndex)) {
    let footnote = |id: NodeIndex| {
        matches!(
            nodes[id.index()].kind,
            EventKind::Start(Tag::FootnoteDefinition { .. })
        )
    };
    let mut id = root;
    loop {
        let node = &nodes[id.index()];
        if matches!(node.kind, EventKind::Definition { .. }) {
            visit(id);
        }
        if holds_blocks(&node.kind) {
            if let Some(child) = node.first_child {
                id = child;
                continue;
            }
        }
        // Climb to the next block, each footnote definition left on the way ending here, from
        // the deepest, in the one climb that finds the next block.
        let mut at = id;
        loop {
            if footnote(at) {
                visit(at);
            }
            if at == root {
                return;
            }
            let node = &nodes[at.index()];
            if let Some(next) = node.next_sibling {
                id = next;
                break;
            }
            at = node
                .parent
                .expect("a descendant has a parent before its subtree root");
        }
    }
}

// The first definition of each reference key and footnote identifier of a tree or subtree, built
// in one pass over it, which owns nothing of the document.
#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    definitions: KeyMap,
    footnotes: KeyMap,
}

impl Table {
    // The table of the tree under `root`, or `None` where it files nothing: at once, without a
    // walk, where the root holds no blocks and is no definition, as phrasing, so nothing under it
    // is (`each_definition`).
    pub(crate) fn of_tree(source: &str, nodes: Nodes<'_>, root: NodeIndex) -> Option<Self> {
        let kind = &nodes[root.index()].kind;
        if !holds_blocks(kind) && !matches!(kind, EventKind::Definition { .. }) {
            return None;
        }
        let table = Self::new(source, nodes, root);
        let empty = table.definitions.entries.is_empty() && table.footnotes.entries.is_empty();
        (!empty).then_some(table)
    }

    // The table of the tree under `root`, or of a subtree whose own bindings are wanted.
    // The definitions are collected first, so that each map is made once with room for them, as
    // growing one places every key filed again. A label defined more than once has room for each
    // copy, so a map is sized by the definitions rather than the keys, which is linear in them.
    pub(crate) fn new(source: &str, nodes: Nodes<'_>, root: NodeIndex) -> Self {
        // Each definition with its label, and whether it is a footnote definition.
        let mut found = Vec::new();
        // How many of each kind, and their labels' length, which their keys usually have.
        let (mut counts, mut bytes) = ([0; 2], [0; 2]);
        each_definition(nodes, root, |id| {
            let (footnote, label) = match &nodes[id.index()].kind {
                EventKind::Definition { label, .. } => (false, label),
                EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) => (true, identifier),
                _ => unreachable!("only definitions are filed"),
            };
            let label = text(label, source);
            counts[usize::from(footnote)] += 1;
            bytes[usize::from(footnote)] += label.len();
            found.push((id, footnote, label));
        });
        let mut table = Self {
            definitions: KeyMap::with_capacity(counts[0], bytes[0]),
            footnotes: KeyMap::with_capacity(counts[1], bytes[1]),
        };
        let mut scratch = Scratch::default();
        for (id, footnote, label) in found {
            if footnote {
                table.footnotes.file(label, id);
            } else {
                let key = scratch_reference_key(label, &mut scratch.key);
                table.definitions.file(key, id);
            }
        }
        table
    }

    // The definition, or footnote definition, that a label or identifier names.
    fn get(&self, label: &str, footnote: bool, scratch: &mut Scratch) -> Option<NodeIndex> {
        let key = lookup_key(label, footnote, &mut scratch.key);
        if footnote {
            self.footnotes.get(key)
        } else {
            self.definitions.get(key)
        }
    }

    // Whether a definition, or footnote definition, of key `key` is in the table.
    pub(crate) fn defines(&self, footnote: bool, key: &str) -> bool {
        if footnote {
            self.footnotes.get(key).is_some()
        } else {
            self.definitions.get(key).is_some()
        }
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

// The document a lookup reads: its source, nodes and root.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context<'d> {
    pub(crate) source: &'d str,
    pub(crate) nodes: &'d Arena,
    pub(crate) root: NodeIndex,
}

// Where the references of one tree, or of a subtree on its own, look their bindings up: the
// table of a tree, which a `Resolution` holds, or one built for a tree or subtree when it was
// wanted.
#[derive(Clone, Debug)]
pub(crate) enum Lookup<'r> {
    Borrowed(&'r Table),
    Owned(Box<Table>),
}

impl Lookup<'_> {
    // The lookup of the tree or subtree under `root`, built in time linear in it.
    pub(crate) fn new(cx: Context<'_>, root: NodeIndex) -> Self {
        Self::Owned(Box::new(Table::new(cx.source, cx.nodes.view(), root)))
    }

    pub(crate) fn table(&self) -> &Table {
        match self {
            Self::Borrowed(table) => table,
            Self::Owned(table) => table,
        }
    }

    // The definition a reference labelled `label` leads to.
    pub(crate) fn definition(
        &self,
        _: Context<'_>,
        label: &str,
        scratch: &mut Scratch,
    ) -> Option<NodeIndex> {
        self.table().get(label, false, scratch)
    }

    // The footnote definition a call with identifier `identifier` calls.
    pub(crate) fn footnote_definition(
        &self,
        _: Context<'_>,
        identifier: &str,
        scratch: &mut Scratch,
    ) -> Option<NodeIndex> {
        self.table().get(identifier, true, scratch)
    }

    // The definition the reference `kind`, a link or image, leads to.
    pub(crate) fn definition_of(
        &self,
        cx: Context<'_>,
        kind: &EventKind<'_>,
        scratch: &mut Scratch,
    ) -> Option<NodeIndex> {
        let EventKind::Start(Tag::Link(target) | Tag::Image(target)) = kind else {
            unreachable!("only a reference is bound")
        };
        let reference = target.reference().expect("only a reference is bound");
        self.definition(cx, text(&reference.label, cx.source), scratch)
    }

    // Whether `kind` names nothing: an unbound reference or footnote call.
    pub(crate) fn unbound(
        &self,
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

    // Whether `kind` is a link or image reference that no definition binds, which renders as its
    // text, not as a link or image, so a footnote call in it, which renders as its text in a link,
    // renders as a call where no link around it renders as one.
    pub(crate) fn unbound_reference(
        &self,
        cx: Context<'_>,
        kind: &EventKind<'_>,
        scratch: &mut Scratch,
    ) -> bool {
        match kind {
            EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
                target.reference().is_some_and(|reference| {
                    self.definition(cx, text(&reference.label, cx.source), scratch)
                        .is_none()
                })
            }
            _ => unreachable!("only a link or image is a reference"),
        }
    }
}

// The destination and title of definition `id`, which a lookup found.
pub(crate) fn definition_target(
    nodes: Nodes<'_>,
    id: NodeIndex,
) -> (&Text<'static>, Option<&Text<'static>>) {
    let EventKind::Definition {
        destination, title, ..
    } = &nodes.at(id.index()).kind
    else {
        unreachable!("a binding is a definition")
    };
    (destination, title.as_ref())
}

// The destination and title that the link or image `kind` leads to: its own for a resource,
// and for a reference those of its definition, as `definition` finds it.
pub(crate) fn destination<'d>(
    source: &'d str,
    nodes: &'d Arena,
    kind: &'d EventKind<'static>,
    definition: impl FnOnce(&str) -> Option<NodeIndex>,
) -> Option<(&'d str, Option<&'d str>)> {
    let EventKind::Start(Tag::Link(target) | Tag::Image(target)) = kind else {
        return None;
    };
    let (destination, title) = match target {
        Target::Reference(reference) => {
            definition_target(nodes.view(), definition(text(&reference.label, source))?)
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
    use super::{KeyMap, NodeIndex, GROUP};
    use alloc::{format, string::String, vec::Vec};

    // Filing `count` keys, each with the hash `hash` gives it, and finding each.
    fn file_and_find(count: usize, hash: impl Fn(&str) -> u64) -> KeyMap {
        let mut map = KeyMap::default();
        let keys: Vec<String> = (0..count).map(|index| format!("k{index}")).collect();
        for (index, key) in keys.iter().enumerate() {
            assert!(map.file_hashed(hash(key), key, NodeIndex::new(index)));
        }
        for (index, key) in keys.iter().enumerate() {
            assert!(!map.file_hashed(hash(key), key, NodeIndex::new(0)));
            let at = map.find(hash(key), key).unwrap();
            assert_eq!(map.entries[at].first, NodeIndex::new(index));
        }
        map
    }

    // Keys of one hash fill their group and go to the overflow, ordered by key, where each is
    // found.
    #[test]
    fn keys_of_one_hash_are_found_in_the_overflow() {
        let map = file_and_find(200, |_| 7);
        assert_eq!(map.overflow.len(), 200 - GROUP);
        assert!(map.find(7, "k200").is_none());
    }

    // Making more groups places every key again, so one that overflowed and now fits in a slot
    // leaves the overflow.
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
        for index in 0..16 {
            let key = format!("k{index}");
            let at = map.find(hash(&key), &key).unwrap();
            assert_eq!(map.entries[at].first, NodeIndex::new(index));
        }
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

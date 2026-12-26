// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The explicit spellings of a document's nodes, in a table beside the arena.

use alloc::vec::Vec;

use super::{Node, NodeId};
use crate::node_syntax::NodeSyntax;
use crate::stream::{EventKind, Tag};

/// How a node is spelled.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(crate) enum Spelling {
    /// By its source: its syntax is inferred from its span.
    Source,
    /// Explicitly, as nothing.
    Nothing,
    /// Explicitly, as this.
    Explicit(NodeSyntax<'static>),
}

impl Spelling {
    /// The node's syntax, which `infer` gives from its span where its source spells it.
    pub(crate) fn or_infer(
        &self,
        infer: impl FnOnce() -> Option<NodeSyntax<'static>>,
    ) -> Option<NodeSyntax<'static>> {
        match self {
            Self::Source => infer(),
            Self::Nothing => None,
            Self::Explicit(syntax) => Some(syntax.clone()),
        }
    }
}

/// The bits of a node's arena index that each level of the table takes, from the top: one byte,
/// so that the four levels hold the slots of the first 2^32 nodes.
const FAN: usize = 1 << 8;

/// A block of the table: in a level above the last, the place in the table of the block below
/// for each value of its byte of the index, 0 for none, and in the last, the nodes' slots.
type Block = [u32; FAN];

/// The explicit spellings of a document's nodes. A node's slot, at its arena index, is 0 where
/// it has no entry, and is spelled by its source, and otherwise one more than the index of its
/// entry, which says how it is spelled. The slots end after the last node given an entry, so a
/// parsed document holds none and allocates nothing.
///
/// The slots are kept in a radix table of fixed depth, four levels each indexed by a byte of the
/// node's arena index (`design/spelling.md`, *Storage*), so that a lookup takes four reads and
/// recording an entry for any node, the last of a long document too, takes constant time, but
/// for growing the table's storage as a `Vec` grows, and its room grows with the ranges of 256
/// nodes that hold an entry, not with the arena. The first block is all zeros, which every
/// missing path through the table leads to, and the second the root, once any node has an entry.
/// A document spells explicitly only the first 2^32 nodes of its arena, which hold 512 GiB.
///
/// A node keeps its entry once it has one, and spelling it again, by its source too, writes it
/// in place, so there are never more entries than nodes ever spelled explicitly.
#[derive(Clone, Default)]
pub(crate) struct Spellings {
    blocks: Vec<Block>,
    /// One past the last slot, which no slot at or past it is anything but 0: one past the last
    /// node given an entry, unless `truncate` forgot the entries from before it on.
    len: usize,
    entries: Vec<Spelling>,
}

/// The block of the table's root, after the block of zeros.
const ROOT: u32 = 1;

impl Spellings {
    /// The slot of the node at arena index `index`, in four reads.
    fn slot(&self, index: usize) -> u32 {
        if index >= self.len {
            return 0;
        }
        // Below `len`, which `set_slot` and `from_wire` keep at most 2^32, the index fits in four
        // bytes, of which the first is its top byte.
        let mut at = ROOT;
        for shift in [24, 16, 8, 0] {
            at = self.blocks[at as usize][(index >> shift) & (FAN - 1)];
        }
        at
    }

    /// The slots, from the first node's to the last one's.
    fn slots(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.len).map(move |index| self.slot(index))
    }

    /// Give the table its block of zeros and its root, which `slot` reads below `len`, if it has
    /// none, with room for the first entry's path in the same allocation.
    fn add_root(&mut self) {
        if self.blocks.is_empty() {
            self.blocks.reserve_exact(5);
            self.blocks.extend([[0; FAN]; 2]);
        }
    }

    /// Give the node at arena index `index` the slot `slot`, adding the blocks its path lacks, in
    /// constant time but for growing the table's storage.
    fn set_slot(&mut self, index: usize, slot: u32) {
        let bytes = <u32 as core::convert::TryFrom<usize>>::try_from(index)
            .expect("a document spells explicitly only the first 2^32 nodes of its arena")
            .to_be_bytes();
        self.add_root();
        let mut at = ROOT as usize;
        for &byte in &bytes[..3] {
            let below = self.blocks[at][usize::from(byte)];
            at = if below == 0 {
                let place = self.blocks.len();
                self.blocks.push([0; FAN]);
                // At most one block for each 256 of the first 2^32 nodes, and those above them.
                self.blocks[at][usize::from(byte)] =
                    <u32 as core::convert::TryFrom<usize>>::try_from(place)
                        .expect("a table holds fewer than 2^32 blocks");
                place
            } else {
                below as usize
            };
        }
        self.blocks[at][usize::from(bytes[3])] = slot;
        self.len = self.len.max(index + 1);
    }

    /// The index in `entries` of `id`'s entry, if it has one. A slot past the last entry, which
    /// `truncate`'s invariant keeps from happening, reads as no entry rather than panicking.
    fn entry(&self, id: NodeId) -> Option<usize> {
        let entry = (self.slot(id.index()) as usize).checked_sub(1)?;
        debug_assert!(entry < self.entries.len(), "a slot is past the last entry");
        (entry < self.entries.len()).then_some(entry)
    }

    /// Whether no node has an entry, as in a parsed document.
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How `id` is spelled.
    pub(crate) fn get(&self, id: NodeId) -> &Spelling {
        self.entry(id)
            .map_or(&Spelling::Source, |entry| &self.entries[entry])
    }

    /// Spell `id` as `spelling`.
    pub(crate) fn set(&mut self, id: NodeId, spelling: Spelling) {
        let index = id.index();
        match self.entry(id) {
            Some(entry) => self.entries[entry] = spelling,
            // A node without an entry is spelled by its source already.
            None if matches!(spelling, Spelling::Source) => {}
            None => {
                self.entries.push(spelling);
                let slot = core::convert::TryFrom::try_from(self.entries.len())
                    .expect("a document holds fewer than u32::MAX explicit spellings");
                self.set_slot(index, slot);
            }
        }
    }

    /// Forget the entries of the nodes from arena index `base` on, copies that an edit planned
    /// on and takes back, in time linear in the slots from `base` on, which are theirs.
    ///
    /// This relies on an invariant: while the edit plans, it gives entries only to the nodes it
    /// makes, from `base` on, so theirs are the last entries. Only `copy_detached` makes entries
    /// then; unbinding a reference in the copy spells it by its source, which writes an entry
    /// that is there already and makes none. An entry given to an earlier node in that time
    /// would be forgotten too, and its slot would dangle. Debug builds stop here, where that
    /// happens. A release build reads the slot as spelled by its source, until a later entry
    /// takes the place it points at and the slot reads that entry's spelling.
    pub(crate) fn truncate(&mut self, base: usize) {
        // The least slot from `base` on, and how many there are.
        let (mut first, mut count) = (u32::MAX, 0);
        for index in base..self.len {
            let slot = self.slot(index);
            if slot != 0 {
                (first, count) = (first.min(slot), count + 1);
                // Its path is there, so this adds no block.
                self.set_slot(index, 0);
            }
        }
        if count != 0 {
            debug_assert_eq!(
                count,
                self.entries.len() + 1 - first as usize,
                "a node before arena index {base} was given an entry while its copies were made"
            );
            self.entries.truncate(first as usize - 1);
        }
        self.len = self.len.min(base);
    }

    /// The number that item `id` of an ordered list of `nodes` shows, and the leading zeros it
    /// is written with, in constant time ([`super::Document::syntax`]), or `None` for an item of
    /// no ordered list. A later item with no explicit number, whose source in `source` spells
    /// none, such as one of a bullet list made ordered, shows its list's start.
    pub(crate) fn item_number(
        &self,
        nodes: &[Node],
        source: &str,
        id: NodeId,
    ) -> Option<(u32, u8)> {
        let start = list_start(nodes, id)?;
        let span = nodes[id.index()].span.clone();
        let at = span.start;
        let spelled = || crate::node_syntax::item_number(source, span);
        let first = first_item(nodes, id);
        Some(match self.get(id) {
            // The first item shows its list's start, written as its source writes it where it is
            // its list's first in the source, where a parsed list's span starts, and that number
            // is the start: an edit that makes another item first, or gives the list another
            // start, spells it from the start.
            Spelling::Source if first => {
                let list = nodes[id.index()].parent.expect("an item of a list");
                // A list an edit made has an empty span, which no parsed list has.
                let list = &nodes[list.index()].span;
                let source_first = !list.is_empty() && list.start == at;
                spelled()
                    .filter(|&(number, _)| source_first && number == start)
                    .unwrap_or((start, 0))
            }
            _ if first => (start, 0),
            Spelling::Explicit(NodeSyntax::Item { number, .. }) => (*number, 0),
            _ => spelled().unwrap_or((start, 0)),
        })
    }

    /// Give item `id` the explicit number `number`, without leading zeros.
    pub(crate) fn set_number(&mut self, id: NodeId, number: u32) {
        self.set(
            id,
            Spelling::Explicit(NodeSyntax::Item {
                number,
                leading_zeros: 0,
            }),
        );
    }

    /// Give item `id` of `nodes`, which an edit has just placed in its list between `previous`
    /// and `next`, the number it shows: none for the first, whose old first, which shows the
    /// list's start until now, keeps it explicitly, and one more than the number of the item
    /// before it for any other, but never more than a list's start can be, in constant time. An
    /// item of a list that is not ordered has none.
    pub(crate) fn number_placed(
        &mut self,
        nodes: &[Node],
        source: &str,
        id: NodeId,
        previous: Option<NodeId>,
        next: Option<NodeId>,
    ) {
        let Some(start) = list_start(nodes, id) else {
            return;
        };
        match (previous, next) {
            (None, None) => {}
            (None, Some(next)) => self.set_number(next, start),
            (Some(previous), _) => {
                let (number, _) = self
                    .item_number(nodes, source, previous)
                    .expect("its list is ordered");
                let number = number.saturating_add(1);
                self.set_number(id, number.min(crate::util::constant::LIST_START_LIMIT));
            }
        }
    }

    /// Number each later item of each ordered list of `nodes` that its source does not number
    /// and no edit has, one more than the item before it, as an edit would have, in time linear
    /// in the arena, for `AstBuilder::finish`, as events carry no syntax. A parsed document has
    /// none (`Document::parse`), and deserialization numbers none, so that a document loads with
    /// the numbers it was written with.
    pub(crate) fn number_items(&mut self, nodes: &[Node], source: &str) {
        for node in nodes {
            if !matches!(
                node.kind,
                EventKind::Start(Tag::List { start: Some(_), .. })
            ) {
                continue;
            }
            let mut previous = node.first_child;
            let mut item = previous.and_then(|first| nodes[first.index()].next_sibling);
            while let Some(id) = item {
                if matches!(self.get(id), Spelling::Source)
                    && crate::node_syntax::item_number(source, nodes[id.index()].span.clone())
                        .is_none()
                {
                    self.number_placed(nodes, source, id, previous, None);
                }
                previous = Some(id);
                item = nodes[id.index()].next_sibling;
            }
        }
    }

    /// Check that each slot holds an entry that no other slot holds, that each entry is held,
    /// that each spelling can belong to its node, and that an item's is a number, as an item is
    /// spelled explicitly by nothing else, in time linear in the slots and entries. Each slot
    /// belongs to a node of `nodes`: an edit spells only nodes there, and `from_wire` refuses
    /// slots past the arena.
    #[cfg(any(test, feature = "serde"))]
    pub(crate) fn validate(
        &self,
        nodes: &[super::Node],
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        use crate::stream::StreamError;
        let mut held = alloc::vec![false; self.entries.len()];
        for (index, slot) in self.slots().enumerate() {
            if slot == 0 {
                continue;
            }
            match held.get_mut(slot as usize - 1) {
                Some(held) if !*held => *held = true,
                _ => return Err(StreamError::InvalidRange),
            }
            Self::validate_entry(&self.entries[slot as usize - 1], &nodes[index], source)?;
        }
        if held.contains(&false) {
            return Err(StreamError::InvalidRange);
        }
        Ok(())
    }

    /// Validate the entry of `id`, if it has one, as [`Spellings::validate`] does each, in
    /// constant time but for the spelling's own parameters.
    #[cfg(debug_assertions)]
    pub(crate) fn validate_node(
        &self,
        id: NodeId,
        nodes: &[super::Node],
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        match self.entry(id) {
            Some(entry) => Self::validate_entry(&self.entries[entry], &nodes[id.index()], source),
            None => Ok(()),
        }
    }

    /// Whether `spelling` can belong to `node`: an explicit one fits its kind, and an item is
    /// spelled explicitly only by a number.
    #[cfg(any(debug_assertions, test, feature = "serde"))]
    fn validate_entry(
        spelling: &Spelling,
        node: &super::Node,
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        match spelling {
            Spelling::Explicit(syntax) => syntax.validate(&node.kind, source),
            _ if matches!(node.kind, EventKind::Start(Tag::Item { .. })) => {
                Err(crate::stream::StreamError::InvalidRange)
            }
            _ => Ok(()),
        }
    }
}

impl core::fmt::Debug for Spellings {
    /// The slots, as the table holds them for each node, and the entries, without the blocks
    /// that hold the slots.
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Spellings")
            .field("slots", &self.slots().collect::<Vec<u32>>())
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

/// The serialized form of the table, a slot for each node up to `len` and the entries, which
/// keeps the form the table had before it was a radix table.
#[cfg(feature = "serde")]
#[derive(serde::Serialize)]
#[serde(rename = "Spellings")]
struct WireRef<'a> {
    slots: WireSlots<'a>,
    entries: &'a [Spelling],
}

/// The slots of a table, serialized as a sequence.
#[cfg(feature = "serde")]
struct WireSlots<'a>(&'a Spellings);

#[cfg(feature = "serde")]
impl serde::Serialize for WireSlots<'_> {
    fn serialize<Z: serde::Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
        serializer.collect_seq(self.0.slots())
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Spellings {
    fn serialize<Z: serde::Serializer>(&self, serializer: Z) -> Result<Z::Ok, Z::Error> {
        WireRef {
            slots: WireSlots(self),
            entries: &self.entries,
        }
        .serialize(serializer)
    }
}

/// A deserialized table, before it is checked against its document's arena.
#[cfg(feature = "serde")]
#[derive(Default, serde::Deserialize)]
#[serde(rename = "Spellings", default, deny_unknown_fields)]
pub(crate) struct Wire {
    slots: Vec<u32>,
    entries: Vec<Spelling>,
}

#[cfg(feature = "serde")]
impl Spellings {
    /// The table that `wire` holds for an arena of `nodes` nodes, or an error where its slots run
    /// past the arena, in time linear in its slots. What its slots hold is checked by `validate`.
    /// Slots that are all 0, which the crate writes for no document but which read as none, give
    /// the table its root all the same, as `slot` reads one below `len`.
    pub(crate) fn from_wire(wire: Wire, nodes: usize) -> Result<Self, crate::stream::StreamError> {
        // `slot` reads only the first 2^32 slots, which no arena runs past but one of 512 GiB.
        let past =
            <u32 as core::convert::TryFrom<usize>>::try_from(wire.slots.len().saturating_sub(1))
                .is_err();
        if wire.slots.len() > nodes || past {
            return Err(crate::stream::StreamError::InvalidRange);
        }
        let mut table = Self {
            entries: wire.entries,
            ..Self::default()
        };
        if !wire.slots.is_empty() {
            table.add_root();
        }
        for (index, &slot) in wire.slots.iter().enumerate() {
            if slot != 0 {
                table.set_slot(index, slot);
            }
        }
        table.len = wire.slots.len();
        Ok(table)
    }
}

/// The start of the ordered list of `nodes` that holds `id`, if one does.
fn list_start(nodes: &[Node], id: NodeId) -> Option<u32> {
    let parent = nodes[id.index()].parent?;
    match nodes[parent.index()].kind {
        EventKind::Start(Tag::List { start, .. }) => start,
        _ => None,
    }
}

/// Whether `id` is the first child of its parent in `nodes`.
fn first_item(nodes: &[Node], id: NodeId) -> bool {
    nodes[id.index()]
        .parent
        .is_some_and(|parent| nodes[parent.index()].first_child == Some(id))
}

/// Whether item `id` of `nodes` can take an explicit number, one that shows: whether it is an
/// item of an ordered list after its first, as the first shows its list's start.
pub(crate) fn takes_number(nodes: &[Node], id: NodeId) -> bool {
    list_start(nodes, id).is_some() && !first_item(nodes, id)
}

#[cfg(test)]
mod tests {
    use super::{Spelling, Spellings};
    use crate::document::NodeId;
    use alloc::collections::BTreeSet;
    use core::convert::TryFrom;

    // Whether `table` spells as nothing exactly the nodes of `model`, at each of them, the nodes
    // beside each, and nodes picked by `next` up to past its slots, and holds an entry for each.
    fn assert_matches(
        table: &Spellings,
        model: &BTreeSet<usize>,
        next: &mut impl FnMut(usize) -> usize,
    ) {
        assert_eq!(table.entries.len(), model.len());
        assert!(table.len >= model.iter().next_back().map_or(0, |&last| last + 1));
        let near = model
            .iter()
            .flat_map(|&index| [index.saturating_sub(1), index, index + 1]);
        let far: alloc::vec::Vec<usize> = (0..64).map(|_| next(table.len + 300)).collect();
        for index in near.chain(far) {
            let spelled = matches!(table.get(NodeId::new(index)), Spelling::Nothing);
            assert_eq!(spelled, model.contains(&index), "{index}");
        }
    }

    // The table holds what a slot for each node would, through entries for nodes near and far
    // apart, and forgetting those from an index on, as a merge takes back its copies: the last
    // nodes given entries, as here, where each is past the last, and the last it made, so that
    // what it forgets, from `base` to the last slot, is at most as many slots as it made nodes.
    #[test]
    fn holds_what_a_slot_for_each_node_would() {
        let mut random = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |bound: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let bound = u64::try_from(bound).expect("a bound fits in 64 bits");
            usize::try_from(random % bound).expect("below a bound that fits")
        };
        for _ in 0..100 {
            let (mut table, mut model) = (Spellings::default(), BTreeSet::new());
            let mut end = 0;
            for _ in 0..40 {
                if next(4) == 0 {
                    let base = end - next(end.min(100_000) + 1);
                    table.truncate(base);
                    model.retain(|&index| index < base);
                    end = base;
                } else {
                    let reach = [3, 300, 70_000, 20_000_000][next(4)];
                    let index = end + next(reach);
                    table.set(NodeId::new(index), Spelling::Nothing);
                    // Spelling it again writes its entry in place.
                    table.set(NodeId::new(index), Spelling::Nothing);
                    model.insert(index);
                    end = index + 1;
                }
                assert_matches(&table, &model, &mut next);
            }
        }
    }

    // An entry for a node far into the arena takes the blocks of its path, not room for the
    // nodes before it, and a second entry near it takes no more.
    #[test]
    fn an_entry_far_into_the_arena_takes_only_its_path() {
        let mut table = Spellings::default();
        assert_eq!(table.blocks.len(), 0);
        table.set(NodeId::new(50_000_000), Spelling::Nothing);
        // The block of zeros, the root and a block in each of the three levels below it.
        assert_eq!(table.blocks.len(), 5);
        table.set(NodeId::new(50_000_001), Spelling::Nothing);
        assert_eq!(table.blocks.len(), 5);
        assert!(matches!(
            table.get(NodeId::new(50_000_001)),
            Spelling::Nothing
        ));
        assert!(matches!(
            table.get(NodeId::new(49_999_999)),
            Spelling::Source
        ));
        // Spelling a node without an entry by its source takes nothing.
        let mut table = Spellings::default();
        table.set(NodeId::new(7), Spelling::Source);
        assert!(table.is_empty());
        assert_eq!(table.blocks.len(), 0);
    }

    // The table holds the slots of the first 2^32 nodes, and refuses an entry past them.
    #[cfg(target_pointer_width = "64")]
    #[test]
    #[should_panic(expected = "the first 2^32 nodes")]
    fn refuses_an_entry_past_the_first_2_32_nodes() {
        let mut table = Spellings::default();
        table.set(NodeId::new((1 << 32) - 1), Spelling::Nothing);
        assert!(matches!(
            table.get(NodeId::new((1 << 32) - 1)),
            Spelling::Nothing
        ));
        assert!(matches!(table.get(NodeId::new(1 << 32)), Spelling::Source));
        table.set(NodeId::new(1 << 32), Spelling::Nothing);
    }
}

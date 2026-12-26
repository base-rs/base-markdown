// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The explicit spellings of a document's nodes, in a table beside the arena.

use alloc::vec::Vec;

use super::NodeId;
use crate::node_syntax::NodeSyntax;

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

/// The explicit spellings of a document's nodes. A node's slot, at its arena index, is 0 where
/// it has no entry, and is spelled by its source, and otherwise one more than the index of its
/// entry, which says how it is spelled. The slots end after the last node given an entry, so a
/// parsed document holds none, and a lookup takes constant time.
///
/// A node keeps its entry once it has one, and spelling it again, by its source too, writes it
/// in place, so there are never more entries than nodes ever spelled explicitly. The first
/// entry for a node past the last slot grows the slots to it, once for each node ever made, so
/// the growth over every call takes time linear in the nodes, though one call can take time
/// linear in the arena.
#[derive(Clone, Debug, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(default, deny_unknown_fields)
)]
pub(crate) struct Spellings {
    slots: Vec<u32>,
    entries: Vec<Spelling>,
}

impl Spellings {
    /// The index in `entries` of `id`'s entry, if it has one. A slot past the last entry, which
    /// `truncate`'s invariant keeps from happening, reads as no entry rather than panicking.
    fn entry(&self, id: NodeId) -> Option<usize> {
        let slot = self.slots.get(id.index()).copied().unwrap_or(0);
        let entry = (slot as usize).checked_sub(1)?;
        debug_assert!(entry < self.entries.len(), "a slot is past the last entry");
        (entry < self.entries.len()).then_some(entry)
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
                if self.slots.len() <= index {
                    self.slots.resize(index + 1, 0);
                }
                self.entries.push(spelling);
                self.slots[index] = core::convert::TryFrom::try_from(self.entries.len())
                    .expect("a document holds fewer than u32::MAX explicit spellings");
            }
        }
    }

    /// Forget the entries of the nodes from arena index `base` on, copies that an edit planned
    /// on and takes back, in time linear in their slots.
    ///
    /// This relies on an invariant: while the edit plans, it gives entries only to the nodes it
    /// makes, from `base` on, so theirs are the last entries. Only `copy_detached` makes entries
    /// then; unbinding a reference in the copy spells it by its source, which writes an entry
    /// that is there already and makes none. An entry given to an earlier node in that time
    /// would be forgotten too, and its slot would dangle. Debug builds stop here, where that
    /// happens. A release build reads the slot as spelled by its source, until a later entry
    /// takes the place it points at and the slot reads that entry's spelling.
    pub(crate) fn truncate(&mut self, base: usize) {
        let copies = self.slots.get(base..).unwrap_or_default();
        if let Some(&first) = copies.iter().filter(|&&slot| slot != 0).min() {
            debug_assert_eq!(
                copies.iter().filter(|&&slot| slot != 0).count(),
                self.entries.len() + 1 - first as usize,
                "a node before arena index {base} was given an entry while its copies were made"
            );
            self.entries.truncate(first as usize - 1);
        }
        self.slots.truncate(base);
    }

    /// Check that each slot belongs to a node of `nodes` and holds an entry that no other slot
    /// holds, that each entry is held, that each spelling can belong to its node, and that no
    /// item has an entry, as an item has no syntax, in time linear in the slots and entries.
    #[cfg(any(debug_assertions, feature = "serde"))]
    pub(crate) fn validate(
        &self,
        nodes: &[super::Node],
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        use crate::stream::{EventKind, StreamError, Tag};
        if self.slots.len() > nodes.len() {
            return Err(StreamError::InvalidRange);
        }
        let mut held = alloc::vec![false; self.entries.len()];
        for (index, &slot) in self.slots.iter().enumerate() {
            if slot == 0 {
                continue;
            }
            match held.get_mut(slot as usize - 1) {
                Some(held) if !*held => *held = true,
                _ => return Err(StreamError::InvalidRange),
            }
            let node = &nodes[index];
            if matches!(node.kind, EventKind::Start(Tag::Item { .. })) {
                return Err(StreamError::InvalidRange);
            }
            if let Spelling::Explicit(syntax) = &self.entries[slot as usize - 1] {
                syntax.validate(&node.kind, source)?;
            }
        }
        if held.contains(&false) {
            return Err(StreamError::InvalidRange);
        }
        Ok(())
    }
}

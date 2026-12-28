// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Attention sequence selection.
//!
//! The writer keeps three invariants, under which the parser pairs every opening sequence with
//! the closing sequence of the same node:
//!
//! 1. Runs are apart, with two exceptions. Each emphasis, strong or strikethrough node has its
//!    own opening and closing run, and where one node's run would touch another's, the two use
//!    different markers, so emphasis in strong is written `*__a__*`. The exceptions are runs
//!    of emphasis and strong shared with a parent of the same marker: a first child may write
//!    its opening sequence in its parent's opening run, as in `***a* b**`, and a last child
//!    its closing sequence in its parent's closing run, as in `**a *b***`, where the parser
//!    takes the levels from the shared run in turn (`Spelling`).
//! 2. Text writes every `*`, `_` and `~` that could form a run escaped, so the only runs are
//!    the sequences of attention.
//! 3. Nodes nest, so the nearest opening run of a marker before a closing run is its node's.
//!
//! What is left is local. A run opens or closes by the kinds of the characters next to it
//! (`crate::util::attention::sides`), an opening run that can also close closes the nearest
//! enclosing run of its marker that it pairs with (#111), and a closing run pairs with an
//! opening run by the rule of 3, which for a shared run counts the whole run. Each node chooses
//! its marker, `*` or `_` for emphasis and strong, and whether it shares a run with its
//! parent, and text next to a run may have its edge character, a letter, written as a
//! character reference, which is punctuation. These choices meet through the kind of character
//! between two pieces, the markers and sizes of the open attention, and the sizes and markers
//! of the shared runs, so `plan` makes them for a whole scope, a paragraph, heading, table
//! cell or link text, by dynamic programming over the tree of pieces: for each attention node
//! and what its parent asks of it, the least cost of each way to write it, by the kind of
//! character before it and after its closing run. Where no choice keeps the invariants, the
//! writer returns `unwritable-node`; emphasis nested four deep with nothing between, or
//! emphasis and strong alternating six deep around emphasis, each the only child of the next,
//! have none, though normalizing, which unwraps emphasis in emphasis and strong in strong, leaves
//! neither.
use super::util::safe;
use crate::util::attention::{closes_enclosing, pairs, sides, Run as AttentionRun};
use crate::util::char::Kind;
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::convert::TryFrom;
use core::ops::Range;

/// Sequences for emphasis, strong and strikethrough, in order of preference.
pub(super) static EMPHASIS_ASTERISK: &[&str] = &["*", "_"];
pub(super) static EMPHASIS_UNDERSCORE: &[&str] = &["_", "*"];
pub(super) static STRONG_ASTERISK: &[&str] = &["**", "__"];
pub(super) static STRONG_UNDERSCORE: &[&str] = &["__", "**"];
pub(super) static STRIKETHROUGH: &[&str] = &["~~"];

/// A phrasing node of the scope being planned, as far as the attention in it needs.
pub(super) enum Piece {
    /// Text, by the kinds of the first and last characters of its value, which is not empty,
    /// and whether that value is one character, which both edges then share.
    Text {
        first: Kind,
        last: Kind,
        single: bool,
    },
    /// Anything else, by the kinds of the characters it is written to start and end with,
    /// whether it starts with the language of code, which `_` before it would join (#185), and
    /// whether it is a link written bare as an email that holds a `_` the parser reads as a
    /// delimiter (`underscore`), which no `_` run may touch or be open around (`UNDERSCORE`).
    Other {
        first: Kind,
        last: Kind,
        language: bool,
        underscore: bool,
    },
    /// Attention, by its sequences in order of preference and the pieces of its children.
    Attention {
        sequences: &'static [&'static str],
        children: Range<usize>,
    },
    /// Attention that writes no character, which a normalized tree does not have. It is not
    /// written, so it reads back as normalizing would leave it (`EMPTY`).
    Empty,
}

/// How a piece is written. For text, whether its first character (`ENCODE_FIRST`) and last
/// character (`ENCODE_LAST`) are written as character references; for attention, its
/// `Spelling`.
pub(super) type Choice = u32;
pub(super) const ENCODE_FIRST: Choice = 1;
pub(super) const ENCODE_LAST: Choice = 2;
/// The choice for attention that is not written (`Piece::Empty`).
pub(super) const EMPTY: Choice = Choice::MAX;
const JOINED: Choice = 1 << 1;
const CLOSED: Choice = 1 << 2;

/// How attention is written: with which of its sequences, and whether its runs are written in
/// one with its parent's. A node that is `joined`, its parent's first child, writes no opening
/// run, as its parent's opening run holds its sequence after the parent's own, as in `***a**b*`;
/// one that is `closed`, its parent's last child, writes no closing run, as its parent's
/// closing run holds its sequence before the parent's own, as in `*a**b***`. Both can hold, as
/// in `***a***`, and chains of them make longer runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Spelling {
    pub(super) sequence: usize,
    pub(super) joined: bool,
    pub(super) closed: bool,
}

impl Spelling {
    pub(super) fn of(choice: Choice) -> Self {
        Spelling {
            sequence: usize::from(choice & 1 != 0),
            joined: choice & JOINED != 0,
            closed: choice & CLOSED != 0,
        }
    }

    fn choice(self) -> Choice {
        Choice::from(self.sequence != 0)
            | if self.joined { JOINED } else { 0 }
            | if self.closed { CLOSED } else { 0 }
    }
}

/// Choose how each piece of a scope is written, in `scratch`'s choices, where the scope's pieces
/// from `root`, `scratch`'s, are written between characters of kinds `before` and `after`. False
/// where no choice keeps every invariant.
///
/// Fewer encoded characters come first, then fewer runs written in one, then fewer sequences
/// other than the preferred one; among choices that cost as little, each piece in turn takes
/// its most preferred option, so the choice depends on the tree alone.
pub(super) fn plan(scratch: &mut Scratch, root: Range<usize>, before: Kind, after: Kind) -> bool {
    let Scratch {
        pieces,
        choices,
        tokens,
        open,
        ..
    } = scratch;
    initial(pieces, choices);
    if simple(pieces, root.clone(), before, after, choices, tokens, open) {
        // The stages choose it too.
        debug_assert!(
            {
                let mut staged = Vec::new();
                initial(pieces, &mut staged);
                plan_stages(pieces, root, before, after, &mut staged) && staged == *choices
            },
            "the simple plan is the planned one"
        );
        return true;
    }
    // Where `simple` finds no plan, it changes no choice.
    plan_stages(pieces, root, before, after, choices)
}

/// What planning a scope's attention works in: the scope's pieces and their nodes
/// (`State::pieces`), the plan's choices, and the tokens and open runs of `simple`. The writer
/// keeps one from scope to scope of a write, emptied, so that it allocates them once, as large as
/// its largest scope needs.
#[derive(Default)]
pub(super) struct Scratch {
    pub pieces: Vec<Piece>,
    pub ids: Vec<crate::document::NodeIndex>,
    pub choices: Vec<Choice>,
    tokens: Vec<Token>,
    open: Vec<(usize, bool, u16)>,
}

/// Set `choices` to `EMPTY` for each empty piece of `pieces`, empty attention, and to 0, which a
/// plan assigns, for the others.
fn initial(pieces: &[Piece], choices: &mut Vec<Choice>) {
    choices.clear();
    choices.extend(pieces.iter().map(|piece| {
        if matches!(piece, Piece::Empty) {
            EMPTY
        } else {
            0
        }
    }));
}

/// `plan`, by the stages, from `choices` that hold `EMPTY` for empty attention.
fn plan_stages(
    pieces: &[Piece],
    root: Range<usize>,
    before: Kind,
    after: Kind,
    choices: &mut [Choice],
) -> bool {
    let start = state(edge(before), NONE);
    let after = 1 + edge(after);
    let mut ends = [INFEASIBLE; STATES];
    for (end, cost) in ends.iter_mut().enumerate() {
        let required = split(end).1;
        if required == NONE || required == after {
            *cost = 0;
        }
    }
    let scope = List {
        open: 0,
        first: None,
        last: None,
    };
    let mut planner = Planner {
        pieces,
        stage: Stage::Sequences,
        tested: tested(pieces),
        costs: Memo::default(),
        written: Vec::new(),
        tables: Memo::default(),
        computed: Vec::new(),
    };
    for stage in [Stage::Sequences, Stage::Shared, Stage::Full] {
        // What one stage works out holds for its choices alone.
        planner.stage = stage;
        planner.costs.clear(pieces.len());
        planner.written.clear();
        planner.tables.clear(pieces.len());
        planner.computed.clear();
        if planner
            .assign(root.clone(), &scope, start, &ends, choices)
            .is_some()
        {
            return true;
        }
    }
    false
}

/// Choose the plan for `pieces` from `root`, between characters of kinds `before` and `after`,
/// in `choices`, where it costs least of all, writing each attention piece in runs of its own and
/// encoding no character, with its preferred sequence or, in a scope of a few, all but one: most
/// writing has such a plan, which is checked in one pass over the runs in the order they are
/// written for each. Of those that cost as little, the one that changes the sequence of the
/// latest attention in that order is the one the stages would choose, as each piece in turn takes
/// its most preferred option. The pass checks what the stages do: that no two runs of a marker
/// touch and no `_` run touches the language of code, that each opening run opens and, where it
/// can also close, closes no enclosing run (`closes_open`), and that each closing run closes and
/// pairs with its opening run.
fn simple(
    pieces: &[Piece],
    root: Range<usize>,
    before: Kind,
    after: Kind,
    choices: &mut [Choice],
    written: &mut Vec<Token>,
    open: &mut Vec<(usize, bool, u16)>,
) -> bool {
    fn tokens(pieces: &[Piece], list: Range<usize>, out: &mut Vec<Token>) {
        for index in list {
            match &pieces[index] {
                Piece::Text { first, last, .. } => out.push(Token {
                    first: *first,
                    last: *last,
                    language: false,
                    underscore: false,
                    run: None,
                }),
                Piece::Other {
                    first,
                    last,
                    language,
                    underscore,
                } => out.push(Token {
                    first: *first,
                    last: *last,
                    language: *language,
                    underscore: *underscore,
                    run: None,
                }),
                Piece::Empty => {}
                Piece::Attention { children, .. } => {
                    let run = |opens| Token {
                        first: Kind::Punctuation,
                        last: Kind::Punctuation,
                        language: false,
                        underscore: false,
                        run: Some((index, opens)),
                    };
                    out.push(run(true));
                    tokens(pieces, children.clone(), out);
                    out.push(run(false));
                }
            }
        }
    }
    // Each piece is one token, and attention two.
    written.clear();
    tokens(pieces, root, written);
    let sequence = |index: usize, changed: Option<usize>| {
        let Piece::Attention { sequences, .. } = &pieces[index] else {
            unreachable!("runs are of attention");
        };
        sequences[usize::from(changed == Some(index))]
    };
    let mut keeps = |changed: Option<usize>| {
        // The open runs, by size, whether they can close and the open set around them.
        open.clear();
        let mut bits = 0;
        let byte = |token: &Token| {
            token
                .run
                .map(|(index, _)| sequence(index, changed).as_bytes()[0])
        };
        for (index, token) in written.iter().enumerate() {
            let Some((piece, opening)) = token.run else {
                if token.underscore && bits & UNDERSCORE != 0 {
                    return false;
                }
                continue;
            };
            let sequence = sequence(piece, changed);
            let (marker, byte_of) = marker(sequence);
            let size = sequence.len();
            let previous = index.checked_sub(1).map(|at| &written[at]);
            let next = written.get(index + 1);
            if previous.is_some_and(|previous| byte(previous) == Some(byte_of))
                || byte_of == b'_' && next.is_some_and(|next| next.language || next.underscore)
            {
                return false;
            }
            let (opens, closes) = sides(
                byte_of,
                previous.map_or(before, |previous| previous.last),
                next.map_or(after, |next| next.first),
            );
            if opening {
                if !opens || closes && closes_open(bits, marker, size) {
                    return false;
                }
                open.push((size, closes, bits));
                bits |= bit(marker, size);
            } else {
                let (size, can_close, around) = open.pop().expect("runs nest");
                bits = around;
                if !closes
                    || !pairs(
                        byte_of,
                        AttentionRun::whole(size, true, can_close),
                        AttentionRun::whole(size, opens, true),
                    )
                {
                    return false;
                }
            }
        }
        true
    };
    if keeps(None) {
        return true;
    }
    let attention = written.iter().filter_map(|token| match token.run {
        Some((index, true)) => Some(index),
        _ => None,
    });
    if attention.clone().count() > FEW {
        return false;
    }
    for index in attention.rev() {
        let Piece::Attention { sequences, .. } = &pieces[index] else {
            unreachable!("runs are of attention");
        };
        if sequences.len() > 1 && keeps(Some(index)) {
            choices[index] = Spelling {
                sequence: 1,
                joined: false,
                closed: false,
            }
            .choice();
            return true;
        }
    }
    false
}

/// A piece as `simple` reads it written: the kinds of its first and last characters, whether
/// it starts with a language, and for a run, its attention piece and whether it opens.
struct Token {
    first: Kind,
    last: Kind,
    language: bool,
    underscore: bool,
    run: Option<(usize, bool)>,
}

/// The most attention in a scope for which `simple` tries the plans that change one sequence.
const FEW: usize = 8;

/// Which choices a plan considers, after the few that write every node in runs of its own and
/// encode nothing that `simple` checks: any sequences, then also runs
/// written in one, then also encoded characters. Each costs less than any choice only a later
/// stage considers, so the first stage with a choice finds the best.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Sequences,
    Shared,
    Full,
}

/// A cost: encoded characters in the high half, then runs written in one, then sequences other
/// than the preferred.
type Cost = u64;
const INFEASIBLE: Cost = Cost::MAX;
const ENCODING: Cost = 1 << 42;
const MERGE: Cost = 1 << 21;

/// What the output ends with after a piece: the kind of its last character, whitespace (0),
/// punctuation (1) or other (2), or a run of `*` (3), `_` (4) or `~` (5). Together with what
/// the kind of the next piece's first character must be, none (0) or a kind plus 1, as the
/// run just written was chosen to flank next to it.
const STATES: usize = 24;
const NONE: u8 = 0;
const WHITESPACE: u8 = 0;
const PUNCTUATION: u8 = 1;
const OTHER: u8 = 2;
const RUN: u8 = 3;
const KINDS: [u8; 3] = [WHITESPACE, PUNCTUATION, OTHER];
type Table = [Cost; STATES];

fn state(last: u8, next: u8) -> usize {
    usize::from(last) * 4 + usize::from(next)
}

fn split(state: usize) -> (u8, u8) {
    (
        u8::try_from(state / 4).expect("a state is small"),
        u8::try_from(state % 4).expect("a state is small"),
    )
}

fn edge(kind: Kind) -> u8 {
    match kind {
        Kind::Whitespace => WHITESPACE,
        Kind::Punctuation => PUNCTUATION,
        Kind::Other => OTHER,
    }
}

/// The kind of what the output ends with: a run of markers is punctuation.
fn kind(last: u8) -> Kind {
    match last {
        WHITESPACE => Kind::Whitespace,
        OTHER => Kind::Other,
        _ => Kind::Punctuation,
    }
}

/// The marker of a sequence, by its index after `RUN`, and as a byte.
fn marker(sequence: &str) -> (u8, u8) {
    let byte = sequence.as_bytes()[0];
    (
        match byte {
            b'*' => 0,
            b'_' => 1,
            _ => 2,
        },
        byte,
    )
}

/// The bits of a set of open attention that an open run of `marker` and `size` sets: one for each
/// size modulo 3 of an opening run of that marker, which can also close, that would close it.
/// Runs of `~` are of size 1 or 2. A set holds what its runs do to a run opening inside them
/// rather than what they are, so attention inside runs that act the same is planned once.
fn bit(marker: u8, size: usize) -> u16 {
    let byte = *b"*_~".get(usize::from(marker)).expect("three markers");
    (1..=3)
        .filter(|&opening| closes_enclosing(byte, size, opening))
        .fold(0, |bits, opening| {
            bits | 1 << (usize::from(marker) * 3 + opening % 3)
        })
}

/// The bits of a set of open attention (`bit`) of `_` runs, one of which every open `_` run sets.
/// An email written bare holds its `_` as text, which the parser reads as delimiters before it
/// finds emails, so an open `_` run around one could close at its `_`: such a link is planned only
/// outside them (`Piece::Other`), and tests them (`tested`).
const UNDERSCORE: u16 = 0b111 << 3;

/// Whether an opening run of `marker` and `size`, which can also close, would close attention in
/// `open` (`bit`).
fn closes_open(open: u16, marker: u8, size: usize) -> bool {
    open & 1 << (usize::from(marker) * 3 + size % 3) != 0
}

/// An opening run that attention is joined into, as its parent chose it: its marker, its size
/// modulo 3, whether it can close, and the sizes of the levels in it so far, the parent's and
/// those around it, modulo 3. The level that joins no child into it ends it, and checks that
/// the sizes add up. The kind of the character after the run is in the state it leaves.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Join {
    marker: u8,
    size: u8,
    closes: bool,
    sizes: u8,
}

/// A closing run that attention is closed in, as its parent chose it, by its marker. The
/// level that closes no child in it writes it, after its children; going out, each level adds
/// its size and checks that its opening run pairs with the closing run (`Tag`), and the
/// outermost checks the whole.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Close {
    marker: u8,
}

/// What attention closed in its parent's closing run tells the parent of that run: the sizes
/// of the levels in it so far modulo 3, in the low bits, whether it can open (`OPENS`), and
/// which sizes of the whole run modulo 3 every level so far pairs with, as bits from `PAIRS`.
/// Zero for attention that is not closed in its parent's run.
type Tag = u8;
const OPENS: Tag = 1 << 2;
const PAIRS: u32 = 3;

/// The sizes modulo 3, as bits from `PAIRS`, of a closing run that can open if `opens` that
/// attention written with `way` pairs its opening run with.
fn pairing(way: &Way, opens: bool) -> Tag {
    (0..3usize)
        .filter(|&size| {
            pairs(
                way.byte,
                AttentionRun::whole(way.opening, true, way.closes),
                AttentionRun::whole(size, opens, true),
            )
        })
        .fold(0, |bits, size| bits | 1 << (PAIRS as usize + size))
}

/// What attention is planned inside: the open attention around it (`bit`), and the runs of its
/// parent it is written in, if any.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Context {
    open: u16,
    join: Option<Join>,
    close: Option<Close>,
}

/// The pieces of a list, as the attention around them chose: inside the attention in `open`,
/// with the first piece that writes anything joined into a run, and the last closed in one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct List {
    open: u16,
    first: Option<(usize, Join)>,
    last: Option<(usize, Close)>,
}

/// The code of a run attention is written in, as a number below `1 << 8`, zero for none.
fn code(join: Option<Join>, close: Option<Close>) -> u64 {
    let join = join.map_or(0, |join| {
        1 + ((usize::from(join.marker) * 3 + usize::from(join.size)) * 2 + usize::from(join.closes))
            * 3
            + usize::from(join.sizes)
    });
    let close = close.map_or(0, |close| 1 + usize::from(close.marker));
    u64::try_from(join << 2 | close).expect("a code is small")
}

impl Context {
    /// A key for attention piece `index` in this context, which tells them apart: the piece,
    /// and the context within it (`Memo`).
    fn key(&self, index: usize) -> (usize, u64) {
        (
            index,
            code(self.join, self.close) << 16 | u64::from(self.open),
        )
    }
}

impl List {
    /// A key for `pieces` of this list from state `start`, which tells them apart: the pieces
    /// of a list start with the first child of their attention, which says where its first
    /// and last pieces are, so the first piece, and the rest within it (`Memo`).
    fn key(&self, pieces: Range<usize>, start: usize) -> (usize, u64) {
        let at = |index: usize| u64::try_from(index).expect("an index fits");
        let runs = code(
            self.first.map(|first| first.1),
            self.last.map(|last| last.1),
        );
        // A list is all its attention's children, or those before the last that writes
        // anything (`outcomes`), so its first piece and its length tell it apart.
        let length = u32::try_from(pieces.len()).expect("a scope has fewer than 2³² pieces");
        (
            pieces.start,
            u64::from(length) << 32 | at(start) << 24 | runs << 16 | u64::from(self.open),
        )
    }

    fn context(&self, index: usize) -> Context {
        Context {
            open: self.open,
            join: self
                .first
                .filter(|&(at, _)| at == index)
                .map(|(_, join)| join),
            close: self
                .last
                .filter(|&(at, _)| at == index)
                .map(|(_, close)| close),
        }
    }
}

/// The ways to write attention at least cost, as the kind of the character before it, or for
/// attention joined into its parent's run the kind of the character after that run; its
/// marker; the kind of the character its closing run was chosen to flank before; its `Tag`;
/// and the cost.
type Costs = Vec<(u8, u8, u8, Tag, Cost)>;

/// One way to write attention: its sequence, whether its first child is joined into its opening
/// run and its last child closed in its closing run, its opening run's size modulo 3 (or its
/// size, unshared), whether that run can close and the kind of the character after it.
#[derive(Clone, Copy)]
struct Way {
    sequence: usize,
    marker: u8,
    byte: u8,
    size: usize,
    join: bool,
    close: bool,
    opening: usize,
    closes: bool,
    first: u8,
    cost: Cost,
}

/// How attention written one way reaches a result (`Planner::outcomes`): with its closing run
/// after its children's state, or with its last child, closed in its run, written from a state
/// with a result of its own.
#[derive(Clone, Copy)]
enum Detail {
    End(usize),
    Closed(usize, (u8, u8, u8, Tag, Cost)),
}

struct Planner<'p> {
    pieces: &'p [Piece],
    /// Which choices are considered.
    stage: Stage,
    /// For each attention piece, the bits of the open attention around it that a run in it can
    /// close (`tested`): the others do nothing to how it is written, so contexts and lists keep
    /// only these, and attention inside runs that differ only in the others is planned once.
    tested: Vec<u16>,
    /// For each attention piece and context (`Context::key`), where `written` holds the least
    /// cost of writing it.
    costs: Memo,
    written: Vec<Costs>,
    /// For each range of pieces, list and state before them (`List::key`), where `computed`
    /// holds the least cost of writing them by the state they end in.
    tables: Memo,
    computed: Vec<Table>,
}

/// For each piece of `pieces`, the bits of a set of open attention (`bit`) that an opening run of
/// it or of attention inside it, which can also close, may test (`closes_open`): for each of its
/// markers, the size of its own sequence, or where it may hold its first child's sequence in its
/// run, any size. Zero for other pieces.
fn tested(pieces: &[Piece]) -> Vec<u16> {
    let mut tested = alloc::vec![0; pieces.len()];
    // Children come after their parent, so each is done before it.
    for index in (0..pieces.len()).rev() {
        let Piece::Attention {
            sequences,
            children,
        } = &pieces[index]
        else {
            if let Piece::Other {
                underscore: true, ..
            } = pieces[index]
            {
                tested[index] = UNDERSCORE;
            }
            continue;
        };
        let joins = shares(&pieces[index])
            && pieces[children.clone()]
                .iter()
                .find(|piece| !matches!(piece, Piece::Empty))
                .is_some_and(shares);
        let mut bits = tested[children.clone()]
            .iter()
            .fold(0, |bits, &tested| bits | tested);
        for sequence in sequences.iter() {
            let (marker, _) = marker(sequence);
            for size in 0..3 {
                if joins || size == sequence.len() % 3 {
                    bits |= 1 << (usize::from(marker) * 3 + size);
                }
            }
        }
        tested[index] = bits;
    }
    tested
}

/// A map from keys to indexes of what the planner works out once, by the piece a key is of, with no
/// hashing for the input to aim at. A key's piece is a dense index into the scope (`pieces`), which
/// each piece has a head of: the input chooses which pieces are attention, but cannot make two
/// pieces share one. A piece is planned in a number of contexts and lists that the format of its
/// keys bounds, whatever the input: its bits of open attention (`tested`), nine at most, the code
/// of the runs it is written in (`code`), below `1 << 8`, and for a list the state before it, below
/// `STATES`, and which of its two ends it has (`List::key`), though nested attention can reach
/// hundreds of them. So the keys of a piece are a chain of up to `SHORT`, which most pieces never
/// outgrow, and past that an ordered map of their own, so that each lookup and insertion takes time
/// bounded by a constant: at most `SHORT` steps or a search of a map of that bounded size, whatever
/// pieces the input makes attention.
#[derive(Default)]
struct Memo {
    /// For each piece, its keys.
    heads: Vec<Head>,
    /// Each key of a chain, without its piece, with its index and the entry before it in the
    /// chain plus one, zero for none.
    entries: Vec<(u64, usize, usize)>,
    /// The keys of each piece that outgrew its chain.
    maps: Vec<BTreeMap<u64, usize>>,
}

/// The keys of a piece (`Memo`): a chain, by its latest entry plus one, zero for none, and its
/// length, or a map.
#[derive(Clone, Copy)]
enum Head {
    Chain(usize, usize),
    Map(usize),
}

impl Default for Head {
    fn default() -> Self {
        Head::Chain(0, 0)
    }
}

/// The most keys a piece keeps in a chain (`Memo`), which most pieces never reach: on random
/// nestings, 32 cost about as few instructions as 64, and halved the longest walk.
const SHORT: usize = 32;

#[cfg(test)]
extern crate std;

/// The thread that a test counts on, while it counts, and the stored keys that the memo has
/// compared with those it was given on that thread, which other tests running at the same time
/// do not change, as one test counts at a time; and how many tests count, so that while none
/// does, none waits on the lock.
#[cfg(test)]
static COMPARED: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)> =
    std::sync::Mutex::new((None, 0));
#[cfg(test)]
static COUNTING: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Count `keys` stored keys compared, for a test that counts them (`COMPARED`); a search of a
/// map, logarithmic in a map that the key's format bounds, counts once.
fn compared(keys: usize) {
    #[cfg(test)]
    if COUNTING.load(core::sync::atomic::Ordering::Relaxed) > 0 {
        let mut counting = COMPARED.lock().unwrap();
        if counting.0 == Some(std::thread::current().id()) {
            counting.1 += keys;
        }
    }
    let _ = keys;
}

impl Memo {
    fn get(&self, (piece, key): (usize, u64)) -> Option<usize> {
        match *self.heads.get(piece)? {
            Head::Chain(mut at, length) => {
                let mut walked = 0;
                while let Some(entry) = at.checked_sub(1) {
                    let (found, value, next) = self.entries[entry];
                    walked += 1;
                    if found == key {
                        compared(walked);
                        return Some(value);
                    }
                    at = next;
                }
                compared(length);
                None
            }
            Head::Map(map) => {
                compared(1);
                self.maps[map].get(&key).copied()
            }
        }
    }

    /// Give `key` its value, after `clear` for a scope that holds its piece.
    fn insert(&mut self, (piece, key): (usize, u64), value: usize) {
        // SECURITY: A paragraph chooses which of its pieces are attention, so its keys are filed
        // by piece, which no two pieces share, never by a hash the input could aim at.
        match self.heads[piece] {
            Head::Chain(last, length) if length < SHORT => {
                self.entries.push((key, value, last));
                self.heads[piece] = Head::Chain(self.entries.len(), length + 1);
            }
            Head::Chain(mut at, _) => {
                // The latest entry of a key stands, as in a chain, where it is found first.
                let mut map = BTreeMap::new();
                map.insert(key, value);
                while let Some(entry) = at.checked_sub(1) {
                    let (found, value, next) = self.entries[entry];
                    map.entry(found).or_insert(value);
                    at = next;
                }
                compared(SHORT + 1);
                self.heads[piece] = Head::Map(self.maps.len());
                self.maps.push(map);
            }
            Head::Map(map) => {
                compared(1);
                self.maps[map].insert(key, value);
            }
        }
    }

    /// Forget every key, for a scope of `pieces` pieces.
    fn clear(&mut self, pieces: usize) {
        self.heads.clear();
        self.heads.resize(pieces, Head::default());
        self.entries.clear();
        self.maps.clear();
    }
}

/// Whether attention piece `piece` is emphasis or strong, which runs can hold together.
fn shares(piece: &Piece) -> bool {
    matches!(piece, Piece::Attention { sequences, .. } if !sequences[0].starts_with('~'))
}

/// The children of attention piece `piece`.
fn children(piece: &Piece) -> Range<usize> {
    let Piece::Attention { children, .. } = piece else {
        unreachable!("only attention has children");
    };
    children.clone()
}

impl Planner<'_> {
    /// The first or last piece of `list` that writes anything.
    fn end(&self, mut list: Range<usize>, last: bool) -> usize {
        let writes = |index: &usize| !matches!(self.pieces[*index], Piece::Empty);
        if last {
            list.rfind(writes)
        } else {
            list.find(writes)
        }
        .expect("attention holds a piece that writes something")
    }

    /// The kinds, as bits, that the first character written of `list` can be of, where
    /// attention it starts with writes its opening run, or where `joined` may also not, as it
    /// is joined into the one before.
    fn firsts(&self, list: Range<usize>, joined: bool) -> u8 {
        let index = self.end(list, false);
        match &self.pieces[index] {
            Piece::Text { first, .. } => {
                let first = edge(*first);
                let encoded = self.stage == Stage::Full && first == OTHER;
                1 << first | u8::from(encoded) << PUNCTUATION
            }
            Piece::Other { first, .. } => 1 << edge(*first),
            piece => {
                1 << PUNCTUATION
                    | if joined && shares(piece) {
                        self.firsts(children(piece), true)
                    } else {
                        0
                    }
            }
        }
    }

    /// The ways to write attention piece `index` in `context`, in order of preference.
    fn ways(&self, index: usize, context: Context) -> Vec<Way> {
        let piece = &self.pieces[index];
        let Piece::Attention { sequences, .. } = piece else {
            unreachable!("only attention has ways");
        };
        let list = children(piece);
        let sharing = self.stage >= Stage::Shared && shares(piece);
        let joins = sharing && shares(&self.pieces[self.end(list.clone(), false)]);
        let closes = sharing && shares(&self.pieces[self.end(list.clone(), true)]);
        let mut ways = Vec::new();
        for (sequence, value) in sequences.iter().enumerate() {
            let (marker, byte) = marker(value);
            let size = value.len();
            if context.join.is_some_and(|join| join.marker != marker)
                || context.close.is_some_and(|close| close.marker != marker)
                // The parser takes two markers from a run that has them, so emphasis can share
                // only one of its runs with its parent's.
                || size == 1 && context.join.is_some() && context.close.is_some()
            {
                continue;
            }
            let sum = |sizes: u8| (usize::from(sizes) + size) % 3;
            for join in [false, true] {
                if join && !joins {
                    continue;
                }
                for close in [false, true] {
                    if close && !closes {
                        continue;
                    }
                    // The opening run: the parent's, or this node's, of a size that the levels
                    // joined into it make up, and before a character of a kind they start with.
                    let firsts = if join {
                        self.firsts(children(&self.pieces[self.end(list.clone(), false)]), true)
                    } else {
                        self.firsts(list.clone(), false)
                    };
                    let firsts = KINDS.iter().copied().filter(|&f| firsts & 1 << f != 0);
                    let (sizes, can_close) = match context.join {
                        Some(run) => {
                            if !join && sum(run.sizes) != usize::from(run.size) {
                                continue;
                            }
                            let size = usize::from(run.size);
                            (size..size + 1, Some(run.closes))
                        }
                        None if join => (0..3, None),
                        None => (size..size + 1, None),
                    };
                    let cost =
                        Cost::from(sequence != 0) + MERGE * (Cost::from(join) + Cost::from(close));
                    let openings = sizes.flat_map(|opening| {
                        firsts.clone().flat_map(move |first| {
                            [false, true]
                                .iter()
                                .copied()
                                .filter(move |&closes| match can_close {
                                    Some(can) => closes == can,
                                    None => !(closes && closes_open(context.open, marker, opening)),
                                })
                                .map(move |closes| (opening, closes, first))
                        })
                    });
                    for (opening, closes, first) in openings {
                        ways.push(Way {
                            sequence,
                            marker,
                            byte,
                            size,
                            join,
                            close,
                            opening,
                            closes,
                            first,
                            cost,
                        });
                    }
                }
            }
        }
        ways
    }

    /// How the children of attention piece `index`, in `context`, are written with `way`.
    fn inside(&self, index: usize, context: Context, way: &Way) -> List {
        let list = children(&self.pieces[index]);
        let size = u8::try_from(way.size).expect("a sequence is short");
        let open = if context.join.is_some() {
            context.open
        } else {
            context.open | bit(way.marker, way.opening)
        };
        let open = open
            & self.tested[list.clone()]
                .iter()
                .fold(0, |bits, &tested| bits | tested);
        let small = |value: usize| u8::try_from(value).expect("a size is small");
        List {
            open,
            first: way.join.then(|| {
                let sizes = context.join.map_or(0, |run| run.sizes);
                let join = Join {
                    marker: way.marker,
                    size: small(way.opening),
                    closes: way.closes,
                    sizes: (sizes + size) % 3,
                };
                (self.end(list.clone(), false), join)
            }),
            last: way
                .close
                .then(|| (self.end(list.clone(), true), Close { marker: way.marker })),
        }
    }

    /// The least cost of writing `pieces` of `list` from state `start`, by the state they end
    /// in, working it out the first time.
    fn table(&mut self, pieces: Range<usize>, list: &List, start: usize) -> Table {
        let key = list.key(pieces.clone(), start);
        if let Some(at) = self.tables.get(key) {
            return self.computed[at];
        }

        let mut current = [INFEASIBLE; STATES];
        current[start] = 0;
        let table = self.sequence(pieces, list, current);
        self.tables.insert(key, self.computed.len());
        self.computed.push(table);
        table
    }

    /// Each result of writing attention piece `index` in `context` with `way`: the kind of the
    /// character before it (`Costs`), the kind its closing run was chosen to flank before, its
    /// `Tag` and its cost, with how it is reached.
    fn outcomes(
        &mut self,
        index: usize,
        context: Context,
        way: &Way,
        visit: &mut dyn FnMut(u8, u8, Tag, Cost, Detail),
    ) {
        let list = children(&self.pieces[index]);
        let inside = self.inside(index, context, way);
        let start = state(RUN + way.marker, 1 + way.first);
        let size = u8::try_from(way.size % 3).expect("a remainder is small");
        let pairings = [pairing(way, false), pairing(way, true)];
        // A level closed in its parent's run passes the run on; the outermost checks it.
        let mut result = |tag: Tag, cost: Cost, detail: Detail, after: u8| {
            let tag = if context.close.is_some() {
                tag
            } else if tag & 1 << (PAIRS + u32::from(tag & 3)) != 0 {
                0
            } else {
                return;
            };
            for before in Self::befores(context, way) {
                visit(before, after, tag, cost + way.cost, detail);
            }
        };
        if way.close {
            let last = self.end(list.clone(), true);
            let table = self.table(list.start..last, &inside, start);
            let child = inside.context(last);
            let slot = self.costs(last, child);
            for (from, &cost) in table.iter().enumerate() {
                if cost == INFEASIBLE {
                    continue;
                }
                let Some(before) = Self::entry(child, from, way.marker) else {
                    continue;
                };
                for &entry in &self.written[slot] {
                    let (kind, marker, after, tag, added) = entry;
                    if kind != before || marker != way.marker {
                        continue;
                    }
                    let opens = tag & OPENS != 0;
                    let sizes = ((tag & 3) + size) % 3;
                    let tag = sizes | tag & OPENS | tag & pairings[usize::from(opens)];
                    result(tag, cost + added, Detail::Closed(from, entry), after);
                }
            }
            return;
        }
        let table = self.table(list, &inside, start);
        for (end, &cost) in table.iter().enumerate() {
            let (last, required) = split(end);
            if cost == INFEASIBLE
                || !(required == NONE || required == 1 + PUNCTUATION)
                || last == RUN + way.marker
            {
                continue;
            }
            for after in KINDS {
                let (opens, closes) = sides(way.byte, kind(last), kind(after));
                if closes {
                    let tag = size | if opens { OPENS } else { 0 } | pairings[usize::from(opens)];
                    result(tag, cost, Detail::End(end), after);
                }
            }
        }
    }

    /// The kind of character before attention in `context` with `marker` after state `from`
    /// (`Costs`), where it can be written there: attention joined into its parent's run follows
    /// it directly, and other attention starts with its own run, which joins no other.
    fn entry(context: Context, from: usize, marker: u8) -> Option<u8> {
        let (last, required) = split(from);
        match context.join {
            Some(run) => (last == RUN + run.marker && required != NONE).then(|| required - 1),
            None => ((required == NONE || required == 1 + PUNCTUATION) && last != RUN + marker)
                .then(|| edge(kind(last))),
        }
    }

    /// The kinds of character before attention written with `way` in `context` that let its
    /// opening run open, and close as `way` says, or where it is joined into its parent's run,
    /// the kind of the character after that run (`Costs`).
    fn befores(context: Context, way: &Way) -> impl Iterator<Item = u8> + '_ {
        let joined = context.join.is_some();
        KINDS.iter().copied().filter(move |&before| {
            if joined {
                before == way.first
            } else {
                sides(way.byte, kind(before), kind(way.first)) == (true, way.closes)
            }
        })
    }

    /// The least cost of writing attention piece `index` in `context`, working it out the first
    /// time.
    fn costs(&mut self, index: usize, mut context: Context) -> usize {
        context.open &= self.tested[index];
        let key = context.key(index);
        if let Some(slot) = self.costs.get(key) {
            return slot;
        }

        let mut costs: Costs = Vec::new();
        for way in self.ways(index, context) {
            let marker = way.marker;
            self.outcomes(index, context, &way, &mut |before, after, tag, cost, _| {
                costs.push((before, marker, after, tag, cost));
            });
        }
        // The least cost of each result.
        costs.sort_unstable();
        costs.dedup_by(|right, left| {
            (right.0, right.1, right.2, right.3) == (left.0, left.1, left.2, left.3)
        });
        self.written.push(costs);
        self.costs.insert(key, self.written.len() - 1);
        self.written.len() - 1
    }

    /// Each way to write piece `index` of `list` after state `from`, in order of preference: the
    /// state it leaves, its cost and its choice, for attention its marker and the kind its
    /// closing run was chosen to flank before.
    fn step(
        &mut self,
        index: usize,
        list: &List,
        from: usize,
        visit: &mut dyn FnMut(usize, Cost, Choice),
    ) {
        let slot = self.slot(index, list);
        self.step_with(index, list, slot, from, visit);
    }

    /// Where `written` holds the costs of piece `index` of `list` if it is attention.
    fn slot(&mut self, index: usize, list: &List) -> usize {
        if matches!(self.pieces[index], Piece::Attention { .. }) {
            self.costs(index, list.context(index))
        } else {
            usize::MAX
        }
    }

    /// `step`, with the `slot` of the piece.
    fn step_with(
        &self,
        index: usize,
        list: &List,
        slot: usize,
        from: usize,
        visit: &mut dyn FnMut(usize, Cost, Choice),
    ) {
        let (last, required) = split(from);
        match &self.pieces[index] {
            Piece::Text {
                first,
                last: end,
                single,
            } => {
                let first = edge(*first);
                let end = edge(*end);
                let encodes = |kind: u8| self.stage == Stage::Full && kind == OTHER;
                for encode_first in [false, true] {
                    if encode_first && !encodes(first) {
                        continue;
                    }
                    let kind = if encode_first { PUNCTUATION } else { first };
                    if required != NONE && required != 1 + kind {
                        continue;
                    }
                    if *single {
                        let choice = if encode_first {
                            ENCODE_FIRST | ENCODE_LAST
                        } else {
                            0
                        };
                        visit(
                            state(kind, NONE),
                            ENCODING * Cost::from(encode_first),
                            choice,
                        );
                        continue;
                    }
                    for encode_last in [false, true] {
                        if encode_last && !encodes(end) {
                            continue;
                        }
                        visit(
                            state(if encode_last { PUNCTUATION } else { end }, NONE),
                            ENCODING * (Cost::from(encode_first) + Cost::from(encode_last)),
                            (Choice::from(encode_first) * ENCODE_FIRST)
                                | (Choice::from(encode_last) * ENCODE_LAST),
                        );
                    }
                }
            }
            Piece::Other {
                first,
                last: end,
                language,
                underscore,
            } => {
                if !((*language || *underscore) && last == RUN + 1
                    || *underscore && list.open & UNDERSCORE != 0
                    || required != NONE && required != 1 + edge(*first))
                {
                    visit(state(edge(*end), NONE), 0, 0);
                }
            }
            Piece::Empty => visit(from, 0, EMPTY),
            Piece::Attention { sequences, .. } => {
                let context = list.context(index);
                for sequence in sequences.iter() {
                    let (marker, _) = marker(sequence);
                    let Some(before) = Self::entry(context, from, marker) else {
                        continue;
                    };
                    for &(kind, found, after, _, cost) in &self.written[slot] {
                        if kind == before && found == marker {
                            visit(
                                state(RUN + marker, 1 + after),
                                cost,
                                Choice::from(marker) << 2 | Choice::from(after),
                            );
                        }
                    }
                }
            }
        }
    }

    /// The least cost of writing the pieces of `list`, from each state at the cost in
    /// `current`, by the state they end in.
    fn sequence(&mut self, pieces: Range<usize>, list: &List, mut current: Table) -> Table {
        // A piece that writes nothing steps from each state to itself at no cost (`step_with`).
        for index in pieces {
            let slot = self.slot(index, list);
            let mut next = [INFEASIBLE; STATES];
            let mut visit = |from: usize, cost: Cost| {
                if cost != INFEASIBLE {
                    self.step_with(index, list, slot, from, &mut |to, added, _| {
                        next[to] = next[to].min(cost + added);
                    });
                }
            };
            // Text is written the same way after any states that require the same of it.
            if matches!(self.pieces[index], Piece::Text { .. }) {
                for required in 0..4 {
                    let cost = (0..6).map(|last| current[state(last, required)]).min();
                    visit(state(0, required), cost.unwrap_or(INFEASIBLE));
                }
            } else {
                for (from, &cost) in current.iter().enumerate() {
                    visit(from, cost);
                }
            }
            current = next;
        }
        current
    }

    /// The least cost of writing the rest of `pieces`, to a state that `ends` costs other than
    /// `INFEASIBLE`, from each state before each piece, and last `ends` itself.
    fn rest(&mut self, pieces: Range<usize>, list: &List, ends: &Table) -> Vec<Table> {
        let mut rest = alloc::vec![*ends; pieces.len() + 1];
        for (offset, index) in pieces.enumerate().rev() {
            let after = rest[offset + 1];
            let slot = self.slot(index, list);
            let mut costs = [INFEASIBLE; STATES];
            let cost_from = |from: usize| {
                let mut cost = INFEASIBLE;
                self.step_with(index, list, slot, from, &mut |to, added, _| {
                    if after[to] != INFEASIBLE {
                        cost = cost.min(added + after[to]);
                    }
                });
                cost
            };
            // As in `sequence`, text is written the same way after many states, and so is
            // attention that writes its own opening run.
            match self.pieces[index] {
                Piece::Text { .. } => {
                    for required in 0..4 {
                        let cost = cost_from(state(0, required));
                        for last in 0..6 {
                            costs[state(last, required)] = cost;
                        }
                    }
                }
                Piece::Attention { .. } if list.context(index).join.is_none() => {
                    for last in 0..6 {
                        let cost = cost_from(state(last, NONE));
                        costs[state(last, NONE)] = cost;
                        costs[state(last, 1 + PUNCTUATION)] = cost;
                    }
                }
                _ => {
                    for (from, cost) in costs.iter_mut().enumerate() {
                        *cost = cost_from(from);
                    }
                }
            }
            rest[offset] = costs;
        }
        rest
    }

    /// Record the choices that write `pieces` of `list` from `start` to a state that `ends`
    /// costs other than `INFEASIBLE`, at least cost, and return that state, or `None` where
    /// there are none. Where several cost the least, each piece in turn takes its most
    /// preferred option that still can.
    fn assign(
        &mut self,
        pieces: Range<usize>,
        list: &List,
        start: usize,
        ends: &Table,
        choices: &mut [Choice],
    ) -> Option<usize> {
        let rest = self.rest(pieces.clone(), list, ends);
        if rest[0][start] == INFEASIBLE {
            return None;
        }
        let mut at = start;
        for (offset, index) in pieces.enumerate() {
            let goal = rest[offset][at];
            let after = rest[offset + 1];
            let mut taken = None;
            self.step(index, list, at, &mut |to, added, choice| {
                if taken.is_none() && after[to] != INFEASIBLE && added + after[to] == goal {
                    taken = Some((to, added, choice));
                }
            });
            let (to, cost, choice) = taken.expect("a least cost is reached");
            let from = at;
            at = to;
            if matches!(self.pieces[index], Piece::Attention { .. }) {
                let context = list.context(index);
                let marker = u8::try_from(choice >> 2).expect("a marker is small");
                let before = Self::entry(context, from, marker).expect("the attention was costed");
                let after = u8::try_from(choice & 3).expect("a kind is small");
                let result = (before, marker, after, 0, cost);
                self.assign_attention(index, context, result, choices);
            } else {
                choices[index] = choice;
            }
        }
        Some(at)
    }

    /// Record the choices for attention piece `index` in `context` that reach `result`
    /// (`Costs`), and for its children: the first way in order of preference that does.
    fn assign_attention(
        &mut self,
        index: usize,
        context: Context,
        result: (u8, u8, u8, Tag, Cost),
        choices: &mut [Choice],
    ) {
        let (before, marker, after, tag, cost) = result;
        let list = children(&self.pieces[index]);
        for way in self.ways(index, context) {
            if way.marker != marker || way.cost > cost {
                continue;
            }
            // Each state the children reach the result from, so that they choose as each
            // piece in turn prefers.
            let mut ends = [INFEASIBLE; STATES];
            let mut closed = Vec::new();
            self.outcomes(
                index,
                context,
                &way,
                &mut |kind, end, written, total, detail| {
                    if (kind, end, written, total) == (before, after, tag, cost) {
                        match detail {
                            Detail::End(end) => ends[end] = 0,
                            Detail::Closed(from, entry) => {
                                ends[from] = 0;
                                closed.push((from, entry));
                            }
                        }
                    }
                },
            );
            if ends == [INFEASIBLE; STATES] {
                continue;
            }
            choices[index] = Spelling {
                sequence: way.sequence,
                joined: context.join.is_some(),
                closed: context.close.is_some(),
            }
            .choice();
            let inside = self.inside(index, context, &way);
            let start = state(RUN + way.marker, 1 + way.first);
            if way.close {
                let last = self.end(list.clone(), true);
                let from = self.assign(list.start..last, &inside, start, &ends, choices);
                let from = from.expect("the way was costed");
                let &(_, entry) = closed
                    .iter()
                    .find(|&&(at, _)| at == from)
                    .expect("the way was costed");
                self.assign_attention(last, inside.context(last), entry, choices);
            } else {
                let assigned = self.assign(list, &inside, start, &ends, choices);
                debug_assert!(assigned.is_some(), "the way was costed");
            }
            return;
        }
        unreachable!("the attention was costed");
    }
}

/// Whether `text` ends with a domain that a literal `www.`, `http://` or `https://` would turn into a link.
fn literal_domain(text: &str) -> bool {
    let domain = text
        .bytes()
        .rev()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
        .count();
    let (prefix, domain) = text.split_at(text.len() - domain);
    domain
        .get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("www."))
        || prefix.ends_with("http://")
        || prefix.ends_with("https://")
}

/// Write a run of escaped punctuation.
fn write_run(output: &mut String, character: char, run: usize) {
    for _ in 0..run {
        safe::write_literal(output, character, true);
    }
}

/// Escape each character of `output[range]` with a backslash, in one replacement, so that a run
/// takes time linear in its length.
pub(super) fn escape_each(output: &mut String, range: Range<usize>) {
    if range.is_empty() {
        return;
    }
    let escaped: String = output[range.clone()]
        .chars()
        .flat_map(|character| ['\\', character])
        .collect();
    output.replace_range(range, &escaped);
}

/// Edits for the start of the text written after an attention sequence.
#[derive(Default)]
pub(super) struct Edge {
    /// The character to encode, if the text starts with it.
    pub encode: Option<char>,
    /// Whether to escape tildes the text starts with.
    pub tilde: bool,
}

/// Apply `edge` to text written at `output[start..]`, and give how many bytes at `start` it
/// replaced with how many, if any.
///
/// Underscores between letters are written unescaped, but next to a reference they can form attention, so they are escaped here.
pub(super) fn edit_start(output: &mut String, start: usize, edge: &Edge) -> Option<(usize, usize)> {
    let text = &output[start..];
    let mut result = String::new();
    let removed = if edge.tilde && text.starts_with('~') {
        let run = text.bytes().take_while(|&byte| byte == b'~').count();
        write_run(&mut result, '~', run);
        run
    } else {
        let character = edge
            .encode
            .filter(|&character| text.starts_with(character))?;
        safe::write_literal(&mut result, character, false);
        let rest = &text[character.len_utf8()..];
        let run = rest.bytes().take_while(|&byte| byte == b'_').count();
        write_run(&mut result, '_', run);
        character.len_utf8() + run
    };
    let added = result.len();
    output.replace_range(start..start + removed, &result);
    Some((removed, added))
}

/// Escape tildes at the end of text written at `output[start..]`, as a sequence follows it, and
/// give where it replaced how many bytes with how many, if it did.
///
/// The whole run is escaped, as part of a run would still pair.
pub(super) fn escape_tilde_end(output: &mut String, start: usize) -> Option<(usize, usize, usize)> {
    let text = &output[start..];
    let run = text.bytes().rev().take_while(|&byte| byte == b'~').count();
    let before = &text[..text.len() - run];
    // An odd number of backslashes escapes the first tilde, which ends the run.
    let run = if safe::escapes_next(before) {
        run.saturating_sub(1)
    } else {
        run
    };
    if run == 0 {
        return None;
    }
    let at = output.len() - run;
    output.truncate(at);
    write_run(output, '~', run);
    Some((at, run, output.len() - at))
}

/// Encode the last character of text written at `output[start..]` if it is `character`, as a
/// sequence follows it, and give where it replaced how many bytes with how many, if it did.
///
/// It is not if it was encoded already, as the first character of the same text.
pub(super) fn encode_end(
    output: &mut String,
    start: usize,
    character: char,
) -> Option<(usize, usize, usize)> {
    let text = &output[start..];
    let rest = text.strip_suffix(character)?;
    let run = rest.bytes().rev().take_while(|&byte| byte == b'_').count();
    let before = &rest[..rest.len() - run];
    // Escaped underscores alternate with backslashes, so an escaped one ends any run.
    // An underscore can also be what keeps a literal `www.` or `http://` domain from linking.
    let run = if safe::escapes_next(before) || literal_domain(before) {
        0
    } else {
        run
    };
    // An odd number of backslashes would escape the `&`.
    let backslash = run == 0 && safe::escapes_next(rest);
    let at = output.len() - character.len_utf8() - run;
    output.truncate(at);
    if backslash {
        output.push('\\');
    }
    write_run(output, '_', run);
    safe::write_literal(output, character, false);
    Some((at, character.len_utf8() + run, output.len() - at))
}

#[cfg(test)]
mod memo_tests {
    extern crate std;
    use super::{Memo, COMPARED, COUNTING, SHORT};
    use alloc::string::String;
    use core::sync::atomic::Ordering;

    /// Whether the memo as v0.3.0 to v0.8.0 released it, an unseeded hash with linear probing
    /// over `slots`, a power of two at most half full, started the search for the costs of a
    /// paragraph's emphasis at piece `index` in the first quarter of them.
    fn clustered(index: usize, slots: usize) -> bool {
        let key = (index as u128) << 32;
        let low = (key as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let high = ((key >> 64) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        let mixed = (low ^ high.rotate_left(29)).wrapping_mul(0x1656_67B1_9E37_79F9);
        ((mixed >> 32) as usize & (slots - 1)) < slots / 4
    }

    /// A paragraph whose children the planner numbers in order, each a piece, whose first
    /// emphasis and strong touch, so that the planner keeps the costs of each emphasis by its
    /// piece in the memo. Each unit after the six pieces of the start, two pairs of emphasis and
    /// strong, is two pieces, emphasis or a code span then a space, and emphasis is only at the
    /// pieces that `clustered` holds for twice `keys` slots: with the start's, the memo holds
    /// `keys`, one for each emphasis or strong, in so many slots, and they fill a quarter of the
    /// slots twice over, which made one cluster of them.
    fn clustering(keys: usize) -> String {
        let mut source = String::from("*a*__b__ *c*__d__\n");
        let mut placed = 4;
        let mut unit = 0;
        while placed < keys {
            if clustered(6 + 2 * unit, 2 * keys) {
                source.push_str("*a* ");
                placed += 1;
            } else {
                source.push_str("`c` ");
            }
            unit += 1;
        }
        source
    }

    /// The stored keys that the memo compares while `run` runs, on this thread.
    fn compared(run: impl FnOnce()) -> usize {
        // Stops counting however `run` ends, a panic too.
        struct Counting;
        impl Drop for Counting {
            fn drop(&mut self) {
                COUNTING.fetch_sub(1, Ordering::Relaxed);
            }
        }
        *COMPARED.lock().unwrap() = (Some(std::thread::current().id()), 0);
        COUNTING.fetch_add(1, Ordering::Relaxed);
        let counting = Counting;
        run();
        drop(counting);
        let (_, compared) = core::mem::take(&mut *COMPARED.lock().unwrap());
        compared
    }

    // Planning a paragraph of emphasis, to write it or to normalize it, compares a number of
    // keys linear in it wherever the emphasis is among its children: 8 times as many emphasis
    // compare about 8 times as many keys, where the memo's old hash, clustered by
    // `clustering`, compared about 64 times as many, each search passing every emphasis before
    // it. The count needs no clock, so this runs with every test.
    #[test]
    fn planning_emphasis_wherever_it_is_compares_keys_linearly() {
        fn written(source: &str) {
            let options = crate::ParseOptions::default();
            let document = crate::Document::parse(String::from(source), &options).unwrap();
            crate::to_markdown(&document).unwrap();
        }
        fn normalized(source: &str) {
            crate::normalize_markdown(source).unwrap();
        }
        let plans = [("written", written as fn(&str)), ("normalized", normalized)];
        for (label, plan) in plans {
            let [small, large] = [1 << 9, 1 << 12].map(|keys| {
                let source = clustering(keys);
                compared(|| plan(&source))
            });
            assert!(small > 0, "{}", label);
            assert!(
                large < 16 * small,
                "{}: 8 times the emphasis compared {} keys against {}",
                label,
                large,
                small
            );
        }
    }

    // A piece's keys stay apart from every other piece's, in its chain and, once they outgrow
    // it, in its map, where each keeps its value and the latest given for a key stands.
    #[test]
    fn a_memo_keeps_each_pieces_keys_apart() {
        let mut memo = Memo::default();
        memo.clear(3);
        let keys = 2 * SHORT as u64;
        for key in 0..keys {
            memo.insert((0, key), key as usize);
            memo.insert((2, key), 1000 + key as usize);
            if key == SHORT as u64 / 2 {
                memo.insert((0, 1), 7);
            }
        }
        for key in 0..keys {
            let expected = if key == 1 { 7 } else { key as usize };
            assert_eq!(memo.get((0, key)), Some(expected));
            assert_eq!(memo.get((2, key)), Some(1000 + key as usize));
            assert_eq!(memo.get((1, key)), None);
        }
        assert_eq!(memo.get((0, keys)), None);
        assert_eq!(memo.get((3, 0)), None);
        assert_eq!(memo.maps.len(), 2);
        memo.clear(1);
        assert_eq!(memo.get((0, 0)), None);
    }
}

// Run by `cargo bake test:linear-time` (design/linear-time.md).
#[cfg(all(test, linear_time))]
mod tests {
    extern crate std;
    use super::escape_each;
    use alloc::{string::String, vec::Vec};

    // The writer escapes a run of markers next to a letter it encodes with `escape_each`, which
    // takes time linear in the run: a run 8 times as long grows the time as much as 8 times as
    // many short runs do. A backslash inserted before each marker in turn, which moves the rest
    // of the run each time, grows it 8 times more once that dominates, which it does at these
    // sizes in a debug build too, as the work of the writer around it does not count here.
    #[test]
    fn escaping_a_run_takes_linear_time() {
        let time = |runs: usize, length: usize| {
            (0..5)
                .map(|_| {
                    let mut outputs: Vec<String> = (0..runs).map(|_| "_".repeat(length)).collect();
                    // Only the timing tests time code (design/linear-time.md).
                    const { assert!(cfg!(linear_time)) };
                    let start = std::time::Instant::now();
                    for output in &mut outputs {
                        escape_each(output, 0..length);
                    }
                    let elapsed = start.elapsed().as_secs_f64();
                    assert!(outputs.iter().all(|output| output.len() == 2 * length));
                    elapsed
                })
                .fold(f64::MAX, f64::min)
        };
        let ratio =
            || (time(1, 1 << 18) / time(1, 1 << 15)) / (time(1 << 12, 64) / time(1 << 9, 64));
        assert!((0..3).any(|_| ratio() < 2.5));
    }
}

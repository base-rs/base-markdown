// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Fixed Markdown escaping rules. Scopes and neighbor predicates are static;
//! matching allocates nothing and finds a rule's matches as a regular expression whose `after`
//! is a lookahead would: matches do not overlap, but what a match looks at after its byte, which
//! its escape leaves as it is, is still there for the next.
use super::{construct_name::ConstructName, util::safe::EscapeInfos};
use alloc::vec::Vec;
use core::ops::Range;

const fn bit(name: ConstructName) -> u32 {
    1 << name as u32
}
use ConstructName::*;
const PHRASING: u32 = bit(Phrasing);
const FULL_SPANS: u32 = bit(Autolink)
    | bit(DestinationLiteral)
    | bit(DestinationRaw)
    | bit(Reference)
    | bit(TitleApostrophe)
    | bit(TitleQuote);
const TITLES: u32 = bit(TitleApostrophe) | bit(TitleQuote);
/// The info string of a code fence, where the parser decodes escapes and references.
const FENCE_INFO: u32 = bit(CodeFencedInfoGraveAccent) | bit(CodeFencedInfoTilde);
/// Contexts the parser trims spaces and tabs from at both edges.
const TRIMMED: u32 = bit(TableCell) | FENCE_INFO;
const NEWLINES: u32 = FENCE_INFO | bit(DestinationLiteral) | bit(HeadingAtx);
/// Contexts that write a carriage return as a character reference, which ends no line.
const CARRIAGE_RETURNS: u32 = NEWLINES | PHRASING | TITLES;

/// How a context is read where the rules judge it.
#[derive(Clone, Copy, Debug)]
struct Mode<'a> {
    /// Whether spaces and tabs may come between a line ending and a candidate that must start a
    /// line. In phrasing, where the first space or tab after a line ending is written as a
    /// character reference, they cannot, as that reference keeps what follows it from starting
    /// the line (#237).
    indented: bool,
    /// Whether a carriage return in the context is a line ending. Where a context writes one as a
    /// character reference, it ends no line, so a marker after it starts none (#372).
    carriage_return: bool,
    /// The positions of the input, `start..end`, where a line ending is written as a character
    /// reference, which ends no line, as a CR does not, so that the digits of a list marker after
    /// one start none: those of every line ending, in a table cell or an ATX heading (#609). The
    /// context around the input is output, where a line ending is one.
    encoded: (usize, usize),
    /// The positions of the input, in order, of the other line endings written as character
    /// references, as after another line ending or before the one that closes the context, which
    /// end no line either, so that what follows one starts no line, nor is a space before one
    /// trimmed (#125, #609).
    lines: &'a [usize],
}

impl<'a> Mode<'a> {
    /// The mode of a context in `scopes` whose input is at `input`.
    fn of(scopes: u32, input: Range<usize>) -> Self {
        let encoded = RULES_OF[usize::from(b'\n')];
        let encoded = RULES[usize::from(encoded.0)..usize::from(encoded.1)]
            .iter()
            .any(|rule| {
                matches!((rule.before, rule.after), (Before::Any, After::Any))
                    && rule.active(scopes)
            });
        Self {
            indented: scopes & PHRASING == 0,
            carriage_return: scopes & CARRIAGE_RETURNS == 0,
            encoded: if encoded {
                (input.start, input.end)
            } else {
                (0, 0)
            },
            lines: &[],
        }
    }
    /// This mode, with the line endings at `lines` written as character references.
    fn with_lines(self, lines: &'a [usize]) -> Self {
        Self { lines, ..self }
    }
    /// Whether a line ending at `position` is written as a character reference.
    fn encoded_at(self, position: usize) -> bool {
        (self.encoded.0..self.encoded.1).contains(&position)
            || !self.lines.is_empty() && self.lines.binary_search(&position).is_ok()
    }
    /// Whether `byte` ends a line in the context.
    fn line_ending(self, byte: u8) -> bool {
        byte == b'\n' || byte == b'\r' && self.carriage_return
    }
    /// Whether the byte at `position` of `value` ends a line in the context.
    fn ends_line(self, value: Context<'_>, position: usize) -> bool {
        value
            .get(position)
            .is_some_and(|byte| self.line_ending(byte))
            && !self.encoded_at(position)
    }
}

#[cfg(test)]
impl Mode<'static> {
    const ALL: [Self; 4] = [
        Self {
            indented: false,
            carriage_return: false,
            encoded: (0, 0),
            lines: &[],
        },
        Self {
            indented: false,
            carriage_return: true,
            encoded: (0, 0),
            lines: &[],
        },
        Self {
            indented: true,
            carriage_return: false,
            encoded: (0, 0),
            lines: &[],
        },
        Self {
            indented: true,
            carriage_return: true,
            encoded: (0, 0),
            lines: &[],
        },
    ];
}

#[derive(Clone, Copy)]
enum Before {
    Any,
    Previous(u8),
    /// Nothing, at the start of the context, such as a table cell.
    Start,
    Line,
    Digits,
}
#[derive(Clone, Copy)]
enum After {
    Any,
    Set(&'static [u8]),
    LineEnd,
    SpaceOrEnd,
    Entity,
    Html,
    /// A byte that can start an email local part but not HTML, so `<` needs an escape only before a complete email autolink.
    Email,
    /// A line ending that ends the context, such as the one written after a paragraph.
    Closing,
    /// The rest of a character reference that the parser decodes, after `&`.
    Reference,
    /// Nothing, at the end of the context, such as a table cell.
    End,
}
struct Rule {
    byte: u8,
    before: Before,
    after: After,
    include: u32,
    exclude: u32,
}
// These are static records, not runtime constructors.
macro_rules! rule {
    ($byte:expr, $before:expr, $after:expr, $include:expr, $exclude:expr $(,)?) => {
        Rule {
            byte: $byte,
            before: $before,
            after: $after,
            include: $include,
            exclude: $exclude,
        }
    };
}

use After::{Any as A, Set};
use Before::{Any as B, Digits, Line, Previous};
static RULES: &[Rule] = RULE_LIST;

/// The rules of each byte, which `RULE_LIST` keeps together: their range in it.
static RULES_OF: [(u8, u8); 256] = rules_of(RULE_LIST);

/// Whether a rule escapes `byte` in some context.
pub(super) fn has_rules(byte: u8) -> bool {
    let (from, to) = RULES_OF[usize::from(byte)];
    from < to
}

/// The bytes that `write_safe` asks a text whether it has (`Bytes`) to skip its scans for them,
/// rather than for rules: `*`, `_`, `~` and `\`, and the `:`, `.` and `@` of literal autolinks.
/// `slots` adds those of rules itself.
const ASKED: &[u8] = b"*_~\\:.@";

/// The bit of each byte that a text is asked whether it has, in the order of the bytes, and none
/// for the others: those of rules, those that rules need next to their own, the line endings
/// before a line start and the digits of a list marker where a rule needs them, and `ASKED`.
static SLOTS: [u64; 256] = slots(RULE_LIST);

/// The byte of each bit of `SLOTS`.
static SLOT_BYTES: [u8; 64] = slot_bytes(&slots(RULE_LIST));

/// The bits of the bytes that rules escape.
static RULE_BITS: u64 = rule_bits(RULE_LIST, &slots(RULE_LIST));

const fn slots(rules: &[Rule]) -> [u64; 256] {
    let mut asked = [false; 256];
    let mut index = 0;
    while index < rules.len() {
        let rule = &rules[index];
        asked[rule.byte as usize] = true;
        match rule.before {
            Before::Previous(byte) => asked[byte as usize] = true,
            // A line start is bounded by the line endings in the input, and a list marker's digits
            // end just before it (`Rule::may_match`).
            Before::Line | Before::Digits => {
                asked[b'\n' as usize] = true;
                asked[b'\r' as usize] = true;
                if let Before::Digits = rule.before {
                    let mut digit = b'0';
                    while digit <= b'9' {
                        asked[digit as usize] = true;
                        digit += 1;
                    }
                }
            }
            Before::Any | Before::Start => {}
        }
        if let After::Set(set) = rule.after {
            let mut at = 0;
            while at < set.len() {
                asked[set[at] as usize] = true;
                at += 1;
            }
        }
        index += 1;
    }
    let mut at = 0;
    while at < ASKED.len() {
        asked[ASKED[at] as usize] = true;
        at += 1;
    }
    let mut slots = [0u64; 256];
    let (mut byte, mut slot) = (0, 0);
    while byte < 256 {
        if asked[byte] {
            assert!(slot < 64, "a text is asked about at most 64 bytes");
            slots[byte] = 1 << slot;
            slot += 1;
        }
        byte += 1;
    }
    slots
}

const fn slot_bytes(slots: &[u64; 256]) -> [u8; 64] {
    let mut bytes = [0u8; 64];
    let mut byte = 0;
    while byte < 256 {
        if slots[byte] != 0 {
            bytes[slots[byte].trailing_zeros() as usize] = byte as u8;
        }
        byte += 1;
    }
    bytes
}

const fn rule_bits(rules: &[Rule], slots: &[u64; 256]) -> u64 {
    let mut bits = 0;
    let mut index = 0;
    while index < rules.len() {
        bits |= slots[rules[index].byte as usize];
        index += 1;
    }
    bits
}

/// The range of each byte's rules in `rules`, where they are next to each other, as
/// `rules_of_each_byte_are_found` checks.
const fn rules_of(rules: &[Rule]) -> [(u8, u8); 256] {
    let mut table = [(0u8, 0u8); 256];
    let mut index = 0;
    while index < rules.len() {
        let byte = rules[index].byte as usize;
        let start = index;
        while index < rules.len() && rules[index].byte as usize == byte {
            index += 1;
        }
        table[byte] = (start as u8, index as u8);
    }
    table
}

const RULE_LIST: &[Rule] = &[
    // A space or tab next to a line ending is trimmed. In a table cell every line ending is a
    // reference, which reads back as one, so none of these applies there.
    rule!(b'\t', B, Set(b"\n"), PHRASING, bit(TableCell)),
    rule!(b'\t', Previous(b'\n'), A, PHRASING | TITLES, bit(TableCell)),
    // The parser trims spaces and tabs at the edges of a table cell and of a code info string,
    // and at the start of the content of an ATX heading, which is written from the start of
    // its context.
    rule!(b'\t', Before::Start, A, TRIMMED | bit(HeadingAtx), 0),
    rule!(b'\t', B, After::End, TRIMMED, 0),
    // A form feed after a cell's pipe goes with the pipe (#403). A line tabulation, which no
    // reference spells, is written with no pipe before it, first in its row.
    rule!(0x0c, Before::Start, A, bit(TableCell), 0),
    // Line endings are LF, so a CR in a value is a character reference, and is written as one
    // wherever references are decoded.
    rule!(b'\r', B, A, CARRIAGE_RETURNS, 0),
    rule!(b'\n', B, A, NEWLINES, 0),
    // A line ending after another one is a blank line, which ends the paragraph, and one before
    // the line ending that ends a block is trimmed or makes a blank line.
    rule!(b'\n', Previous(b'\n'), A, PHRASING | TITLES, 0),
    rule!(b'\n', B, After::Closing, PHRASING, 0),
    // A table row is one line. Elsewhere in phrasing, a line ending in text is written as it is,
    // which reads back as the text it continues, and a destination's, title's or label's too, as a
    // label matches its definition as written.
    rule!(b'\n', B, A, bit(TableCell), 0),
    rule!(b' ', B, Set(b"\n"), PHRASING, bit(TableCell)),
    rule!(b' ', Previous(b'\n'), A, PHRASING | TITLES, bit(TableCell)),
    rule!(b' ', Before::Start, A, TRIMMED | bit(HeadingAtx), 0),
    rule!(b' ', B, After::End, TRIMMED, 0),
    rule!(b'!', B, Set(b"["), PHRASING, FULL_SPANS),
    rule!(b'"', B, A, bit(TitleQuote), 0),
    // Rules that judge the start of a line apply nowhere in a table cell, where a line ending in
    // a value is a reference, so `~` after one is written as it is.
    rule!(b'#', Line, A, 0, bit(TableCell)),
    rule!(b'#', B, After::LineEnd, bit(HeadingAtx), 0),
    rule!(b'&', B, After::Entity, PHRASING | FENCE_INFO, 0),
    // References are decoded in destinations and titles as in text, where a definition writes
    // them outside phrasing, and a URL often holds `&` before a letter that starts none (#368).
    rule!(
        b'&',
        B,
        After::Reference,
        TITLES | bit(DestinationLiteral) | bit(DestinationRaw),
        0
    ),
    rule!(b'\'', B, A, bit(TitleApostrophe), 0),
    rule!(b'(', B, A, bit(DestinationRaw), 0),
    rule!(b'(', Previous(b']'), A, PHRASING, FULL_SPANS),
    rule!(b')', Digits, A, 0, bit(TableCell)),
    rule!(b')', B, A, bit(DestinationRaw), 0),
    rule!(b'*', Line, Set(b" \t\r\n*"), 0, bit(TableCell)),
    rule!(b'*', B, A, PHRASING, FULL_SPANS),
    rule!(b'+', Line, Set(b" \t\r\n"), 0, bit(TableCell)),
    rule!(b'-', Line, Set(b" \t\r\n-"), 0, bit(TableCell)),
    rule!(b'.', Digits, After::SpaceOrEnd, 0, bit(TableCell)),
    rule!(b'<', Line, After::Html, 0, bit(TableCell)),
    rule!(b'<', B, After::Html, PHRASING, FULL_SPANS),
    rule!(b'<', B, After::Email, PHRASING, FULL_SPANS),
    rule!(b'<', B, A, bit(DestinationLiteral), 0),
    rule!(b'=', Line, A, 0, bit(TableCell)),
    rule!(b'>', Line, A, 0, bit(TableCell)),
    rule!(b'>', B, A, bit(DestinationLiteral), 0),
    rule!(b'[', Line, A, 0, bit(TableCell)),
    rule!(b'[', B, A, PHRASING, FULL_SPANS),
    rule!(b'[', B, A, bit(Label) | bit(Reference), 0),
    rule!(b'\\', B, Set(b"\n"), PHRASING, 0),
    rule!(b']', B, A, bit(ImageLabel) | bit(Label) | bit(Reference), 0),
    rule!(b'|', B, A, bit(TableCell), 0),
    rule!(b'_', Line, A, 0, bit(TableCell)),
    rule!(b'_', B, A, PHRASING, FULL_SPANS),
    // A tilde fence's info string holds backticks, and starts no line.
    rule!(b'`', Line, A, 0, bit(TableCell) | bit(CodeFencedInfoTilde)),
    rule!(b'`', B, A, bit(CodeFencedInfoGraveAccent), 0),
    rule!(b'`', B, A, PHRASING, FULL_SPANS),
    rule!(b'~', Line, A, 0, bit(TableCell)),
    // A `~` at the start of the info string of a tilde fence would lengthen the fence.
    rule!(b'~', Before::Start, A, bit(CodeFencedInfoTilde), 0),
];

// A first character outside every escape rule stays literal in any formatting scope.
// CR/LF and ASCII spaces/tabs also stay on the full-render path for unwrap/task trimming.
pub(super) fn literal_prefix(value: &str) -> Option<char> {
    let first = value.chars().next()?;
    (!RULES.iter().any(|rule| char::from(rule.byte) == first)).then_some(first)
}

// Borrow neighboring text instead of assembling a copy of the growing output prefix.
#[derive(Clone, Copy)]
struct Context<'a>([&'a [u8]; 4]);

impl Context<'_> {
    fn get(self, mut position: usize) -> Option<u8> {
        for part in self.0 {
            if position < part.len() {
                return Some(part[position]);
            }
            position -= part.len();
        }
        None
    }

    fn find(self, byte: u8, start: usize) -> Option<usize> {
        let mut offset = 0;
        for part in self.0 {
            let from = start.saturating_sub(offset);
            if from < part.len() {
                if let Some(index) = memchr::memchr(byte, &part[from..]) {
                    return Some(offset + from + index);
                }
            }
            offset += part.len();
        }
        None
    }

    /// The last `byte` in `low..high`.
    fn rfind(self, byte: u8, low: usize, high: usize) -> Option<usize> {
        let mut offset = self.0.iter().map(|part| part.len()).sum::<usize>();
        for part in self.0.iter().rev() {
            offset -= part.len();
            let from = low.saturating_sub(offset).min(part.len());
            let to = high.saturating_sub(offset).min(part.len());
            if from < to {
                if let Some(index) = memchr::memrchr(byte, &part[from..to]) {
                    return Some(offset + from + index);
                }
            }
        }
        None
    }
}

/// Whether the `&` at `position` starts a character reference that the parser decodes: a decimal
/// or hexadecimal number, or a name the parser knows, ended by `;`, as `util::character_reference`
/// reads one.
fn reference(value: Context<'_>, position: usize) -> bool {
    use crate::util::character_reference::{value_length_limit, value_test};
    use crate::util::constant::CHARACTER_REFERENCES;
    let mut at = position + 1;
    let mut marker = b'&';
    if value.get(at) == Some(b'#') {
        marker = b'#';
        at += 1;
        if matches!(value.get(at), Some(b'x' | b'X')) {
            marker = b'x';
            at += 1;
        }
    }
    let mut name = [0u8; crate::util::constant::CHARACTER_REFERENCE_NAMED_LENGTH_LIMIT];
    let mut size = 0;
    while size < value_length_limit(marker) {
        match value.get(at + size) {
            Some(byte) if value_test(marker)(&byte) => {
                name[size] = byte;
                size += 1;
            }
            _ => break,
        }
    }
    size > 0
        && value.get(at + size) == Some(b';')
        && (marker != b'&'
            || core::str::from_utf8(&name[..size]).is_ok_and(|name| {
                CHARACTER_REFERENCES
                    .binary_search_by_key(&name, |entry| entry.0)
                    .is_ok()
            }))
}

/// The constructs of `stack`, as a mask that the functions here take, which a caller that asks
/// several of them about one text folds once.
pub(super) fn scopes(stack: &[ConstructName]) -> u32 {
    stack.iter().fold(0, |mask, name| mask | bit(*name))
}

/// A set of bytes, such as those of a text, which tells a scan for one of them that it would find
/// nothing.
/// Only the bytes that it is asked about are kept (`SLOTS`).
#[derive(Clone, Copy, Default)]
pub(super) struct Bytes(u64);

impl Bytes {
    /// The bytes of `text`.
    #[inline(never)]
    fn of(text: &str) -> Self {
        Self(
            text.bytes()
                .fold(0, |set, byte| set | SLOTS[usize::from(byte)]),
        )
    }
    fn add(&mut self, byte: u8) {
        self.0 |= SLOTS[usize::from(byte)];
    }
    pub(super) fn contains(self, byte: u8) -> bool {
        debug_assert!(SLOTS[usize::from(byte)] != 0, "{} is not asked about", byte);
        self.0 & SLOTS[usize::from(byte)] != 0
    }
}

/// The bytes around the candidates of `collect`, the bytes of rules from the one before the
/// input to its end, which a rule that needs a certain byte next to its own judges (#304).
struct Near {
    /// The bytes of the input.
    input: Bytes,
    /// The bytes of the input, the two before it and the one after it.
    window: Bytes,
    /// The two bytes before the input, the last second, where the one before it is a candidate.
    before: [Option<u8>; 2],
    /// The input's first byte.
    first: Option<u8>,
    /// The byte after the input.
    after: Option<u8>,
}

impl Near {
    /// Whether `byte` can come just before a candidate `rule`: in the input, or before the input
    /// or the byte before it where that is the candidate.
    fn before(&self, byte: u8, rule: u8) -> bool {
        self.input.contains(byte)
            || self.before[1] == Some(byte) && self.first == Some(rule)
            || self.before == [Some(byte), Some(rule)]
    }
    /// Whether `byte` can come just after a candidate: in the input or after it.
    fn after(&self, byte: u8) -> bool {
        self.input.contains(byte) || self.after == Some(byte)
    }
}

impl Rule {
    fn active(&self, scopes: u32) -> bool {
        (self.include == 0 || self.include & scopes != 0) && self.exclude & scopes == 0
    }
    /// The first candidate of the rule from `from`: its byte, which must be next to a certain
    /// byte where the rule needs one before or after it, so that the scan is for that byte,
    /// which is rarer than its own, as a line ending is than a space, and which must be at the
    /// start or near the end of the context where the rule needs it there, so that it is looked
    /// for only there (#304). The candidates are those of a scan for its byte that can match, in
    /// the same order.
    fn find(&self, value: Context<'_>, from: usize) -> Option<usize> {
        let length = value.0.iter().map(|part| part.len()).sum::<usize>();
        let at = |position: Option<usize>| {
            position.filter(|&position| position >= from && value.get(position) == Some(self.byte))
        };
        match (self.before, self.after) {
            (Before::Start, _) => at(Some(0)),
            (_, After::End) => at(length.checked_sub(1)),
            // A line ending, or CR LF, closes the context after the candidate.
            (_, After::Closing) => at(length.checked_sub(3)).or_else(|| at(length.checked_sub(2))),
            (Before::Previous(previous), _) => self.after_byte(value, previous, from),
            (_, After::Set(&[next])) => {
                let mut at = from + 1;
                loop {
                    let found = value.find(next, at)?;
                    if value.get(found - 1) == Some(self.byte) {
                        return Some(found - 1);
                    }
                    at = found + 1;
                }
            }
            _ => value.find(self.byte, from),
        }
    }
    /// The first of the rule's bytes from `from` that comes after `previous`.
    fn after_byte(&self, value: Context<'_>, previous: u8, from: usize) -> Option<usize> {
        let mut at = from.saturating_sub(1);
        loop {
            let found = value.find(previous, at)?;
            if found + 1 >= from && value.get(found + 1) == Some(self.byte) {
                return Some(found + 1);
            }
            at = found + 1;
        }
    }
    /// Whether the rule can match where the bytes around its candidates are those `near` holds: a
    /// rule that needs a certain byte next to its own cannot match without it (#304). A line start
    /// that `mode` lets spaces and tabs come before can be further away, so it is not judged, and
    /// a carriage return ends a line only where `mode` says it does (#372).
    fn may_match(&self, mode: Mode<'_>, near: &Near) -> bool {
        let has = |byte: u8| near.window.contains(byte);
        let before = match self.before {
            Before::Previous(byte) => near.before(byte, self.byte),
            Before::Line if !mode.indented => has(b'\n') || mode.carriage_return && has(b'\r'),
            // A list marker's digits end just before it.
            Before::Digits => (b'0'..=b'9').any(has),
            _ => true,
        };
        before
            && match self.after {
                After::Set(set) => set.iter().any(|&byte| near.after(byte)),
                _ => true,
            }
    }
    /// The match of the candidate at `position`, in a context read as `mode` says.
    ///
    /// The match ends after the candidate. What follows it is only looked at: the escape changes
    /// the candidate alone, so a line ending after it still starts the next line, where a rule
    /// that starts a line can match again, as `-` does in `-\n- a` (#348). What comes before it
    /// is part of the match, which a later match cannot start in: a line ending escaped after
    /// another no longer makes a blank line with the next.
    fn at(&self, value: Context<'_>, position: usize, mode: Mode<'_>) -> Option<Range<usize>> {
        let start = match self.before {
            Before::Any => position,
            Before::Previous(byte) => {
                if position == 0
                    || value.get(position - 1) != Some(byte)
                    || byte == b'\n' && mode.encoded_at(position - 1)
                {
                    return None;
                }
                position - 1
            }
            // A rule at the start has only that candidate (`find`), and the walk back from a match
            // there finds none (`restart`). Were another given, it would only escape a space or
            // tab that the context does not trim, which reads back the same.
            Before::Start => {
                debug_assert_eq!(position, 0, "a rule at the start is judged only there");
                position
            }
            Before::Line | Before::Digits => {
                let mut at = position;
                if matches!(self.before, Before::Digits) {
                    // Markdown ordered-list markers use ASCII digits.
                    while at > 0 && value.get(at - 1).is_some_and(|byte| byte.is_ascii_digit()) {
                        at -= 1;
                    }
                    if at == position {
                        return None;
                    }
                }
                while mode.indented && at > 0 && matches!(value.get(at - 1), Some(b' ' | b'\t')) {
                    at -= 1;
                }
                if at > 0 && mode.ends_line(value, at - 1) {
                    at - 1
                } else {
                    return None;
                }
            }
        };
        let next = value.get(position + 1);
        let follows = match self.after {
            After::Any => true,
            After::Set(set) => next.is_some_and(|byte| {
                set.contains(&byte)
                    && (byte != b'\r' || mode.carriage_return)
                    && (byte != b'\n' || !mode.encoded_at(position + 1))
            }),
            After::LineEnd => next.is_none() || mode.ends_line(value, position + 1),
            After::SpaceOrEnd => {
                next.is_none_or(|byte| matches!(byte, b' ' | b'\t'))
                    || mode.ends_line(value, position + 1)
            }
            After::Entity => next.is_some_and(|byte| byte == b'#' || byte.is_ascii_alphabetic()),
            After::Html => next.is_some_and(|byte| {
                matches!(byte, b'!' | b'/' | b'?') || byte.is_ascii_alphabetic()
            }),
            After::Email => next.is_some_and(|byte| {
                crate::util::autolink::atext(byte)
                    && !matches!(byte, b'/' | b'?')
                    && !byte.is_ascii_alphabetic()
            }),
            After::Closing => matches!(
                (next, value.get(position + 2), value.get(position + 3)),
                (Some(b'\n' | b'\r'), None, _) | (Some(b'\r'), Some(b'\n'), None)
            ),
            After::End => next.is_none(),
            After::Reference => reference(value, position),
        };
        follows.then_some(start..position + 1)
    }
    #[cfg(test)]
    fn matches<'a>(
        &'a self,
        value: Context<'a>,
        mode: Mode<'a>,
    ) -> impl Iterator<Item = (Range<usize>, usize)> + 'a {
        self.matches_from(value, 0, mode)
    }
    /// Matches as a scan from the start finds them, from `from` on, where `from` is a point that no
    /// candidate before it overlaps.
    #[cfg(test)]
    fn matches_from<'a>(
        &'a self,
        value: Context<'a>,
        from: usize,
        mode: Mode<'a>,
    ) -> impl Iterator<Item = (Range<usize>, usize)> + 'a {
        self.matches_between(value, from..usize::MAX, mode)
    }
    /// The matches of the rule whose candidates are in `range`, walking from its start, where a
    /// match can start, as at the start of the context or after a match.
    fn matches_between<'a>(
        &'a self,
        value: Context<'a>,
        Range { start: from, end }: Range<usize>,
        mode: Mode<'a>,
    ) -> impl Iterator<Item = (Range<usize>, usize)> + 'a {
        let mut search = from;
        let mut minimum = from;
        core::iter::from_fn(move || {
            while let Some(position) = self.find(value, search).filter(|&position| position < end) {
                if let Some(range) = self
                    .at(value, position, mode)
                    .filter(|range| range.start >= minimum)
                {
                    search = range.end;
                    minimum = range.end;
                    return Some((range, position));
                }
                search = position + 1;
            }
            None
        })
    }
    /// Where a scan can start and still accept the same matches as a scan from the start, given
    /// the first candidate's `range` at `position`. Matches only consume their neighbours through
    /// overlapping candidates, so this walks back over the overlapping cluster that reaches it.
    /// A match ends right after its candidate, so the walk stays within the cluster.
    fn restart(
        &self,
        value: Context<'_>,
        range: Range<usize>,
        position: usize,
        mode: Mode<'_>,
    ) -> usize {
        let mut restart = range.start;
        let mut below = position;
        while let Some(candidate) = value.rfind(self.byte, restart.saturating_sub(1), below) {
            below = candidate;
            if let Some(range) = self
                .at(value, candidate, mode)
                .filter(|range| range.end > restart)
            {
                restart = restart.min(range.start);
            }
        }
        restart
    }
}

/// Collect the escapes `input` needs between `before`, the text before it, and `after`. Positions
/// count from the start of `before`, which is the text a construct written before the output
/// starts with, such as the line ending before a paragraph, and then the output before `input`.
/// `encoded_lines` holds, in order, the positions of line endings in the input that the caller
/// writes as character references, to which those that the rules write so are added first, so
/// that the other rules judge the line endings as written. Returns the bytes of `input`.
pub(super) fn collect(
    [lead, before_text]: [&str; 2],
    input: &str,
    after: &str,
    scopes: u32,
    output: &mut Vec<(usize, EscapeInfos)>,
    encoded_lines: &mut Vec<usize>,
) -> Bytes {
    let value = Context([
        lead.as_bytes(),
        before_text.as_bytes(),
        input.as_bytes(),
        after.as_bytes(),
    ]);
    let before = lead.len() + before_text.len();
    let start = before.saturating_sub(1);
    let end = before + input.len();
    let mode = Mode::of(scopes, before..end);
    // A rule's first match is at one of its bytes in `start..end`, so a rule whose byte is not
    // there matches nothing, which the set of the bytes there tells without a scan. A match at
    // the byte before the input is not applied, but can take in an input byte that another
    // match would start at, so where no input byte has a rule, nothing is (#304).
    let bytes = Bytes::of(input);
    if bytes.0 & RULE_BITS == 0 {
        return bytes;
    }
    // A match at the byte before the input is not applied, and ends there, so it changes only
    // which later matches of its rule, at that byte in the input, are taken, which the input's
    // bytes bring in. Whether it is escaped is judged only before a `_` that starts the input
    // (`intraword_underscores`), so only then are its rules looked at for its own sake (#304).
    // The two bytes before the input, the last second.
    let previous = before.checked_sub(1).and_then(|at| value.get(at));
    let ahead = [before.checked_sub(2).and_then(|at| value.get(at)), previous];
    let after_first = after.as_bytes().first().copied();
    let mut window = bytes;
    for &byte in [ahead[0], previous, after_first].iter().flatten() {
        window.add(byte);
    }
    let near = Near {
        input: bytes,
        window,
        before: ahead,
        first: input.as_bytes().first().copied(),
        after: after_first,
    };
    let mut present = bytes;
    if let Some(byte) = previous.filter(|_| input.starts_with('_')) {
        present.add(byte);
    }
    // Where no line ending in the input ends a line, as in phrasing, which writes each as a
    // reference (`Mode::encoded`), a rule that judges the start of a line matches only in the
    // digits, spaces and tabs that start the input or at the byte after them (`Rule::at`).
    let lines = if mode.encoded == (before, end)
        || !bytes.contains(b'\n') && !(mode.carriage_return && bytes.contains(b'\r'))
    {
        let run = input
            .bytes()
            .take_while(|byte| byte.is_ascii_digit() || matches!(byte, b' ' | b'\t'));
        before + run.count() + 1
    } else {
        end
    };
    // A macro rather than a closure, so that both uses below are inlined, as a closure taking the
    // mode was not once the mode held its encoded lines.
    macro_rules! apply {
        ($byte:expr, $mode:expr) => {{
            let (byte, mode): (u8, Mode<'_>) = ($byte, $mode);
            let (from, to) = RULES_OF[usize::from(byte)];
            for rule in &RULES[usize::from(from)..usize::from(to)] {
                if !rule.active(scopes) || !rule.may_match(mode, &near) {
                    continue;
                }
                // A rule that needs a byte after its own that the input does not have matches
                // only at the input's last byte, before what follows the input.
                let range = match (rule.before, rule.after) {
                    (Before::Line | Before::Digits, _) => start..lines.min(end),
                    (Before::Any, After::Set(&[next])) if !bytes.contains(next) => {
                        end.saturating_sub(1).max(start)..end
                    }
                    _ => start..end,
                };
                // A candidate is the rule's byte, which a short range is cheaper to look through
                // than the context is to scan (`Rule::find`).
                if range != (start..end)
                    && !range
                        .clone()
                        .any(|position| value.get(position) == Some(rule.byte))
                {
                    continue;
                }
                rule.collect(value, range, mode, output);
            }
        }};
    }
    let mut bits = present.0 & RULE_BITS;
    // The line endings first, so that the other rules judge those written as references so, as
    // they judge those that the caller writes so.
    let newline = SLOTS[usize::from(b'\n')];
    if bits & newline != 0 {
        bits &= !newline;
        let from = output.len();
        apply!(b'\n', mode.with_lines(encoded_lines));
        if mode.encoded != (before, end) {
            encoded_lines.extend(
                output[from..]
                    .iter()
                    .map(|&(position, _)| position)
                    .filter(|&position| position >= before),
            );
            encoded_lines.sort_unstable();
            encoded_lines.dedup();
        }
    }
    let mode = mode.with_lines(encoded_lines);
    while bits != 0 {
        let byte = SLOT_BYTES[bits.trailing_zeros() as usize];
        bits &= bits - 1;
        apply!(byte, mode);
    }
    bytes
}

impl Rule {
    /// Add the escapes of this rule's matches whose candidates are in `range` to `output`.
    fn collect(
        &self,
        value: Context<'_>,
        Range { start, end }: Range<usize>,
        mode: Mode<'_>,
        output: &mut Vec<(usize, EscapeInfos)>,
    ) {
        let rule = self;
        // Only input escapes and the immediately preceding escape can affect output.
        // Find the first match from there, then walk on from a point where the matches
        // before it no longer change which neighbours later matches consume.
        let flags = || EscapeInfos {
            before: !matches!(rule.before, Before::Any),
            // What closes the context is never escaped, so an escape before it always applies.
            after: !matches!(
                rule.after,
                After::Any | After::Closing | After::End | After::Reference
            ),
            email: matches!(rule.after, After::Email),
            attention: matches!(rule.byte, b'*' | b'_')
                && matches!(rule.before, Before::Any)
                && matches!(rule.after, After::Any),
        };
        let mut at = start;
        let mut first = None;
        while let Some(position) = rule.find(value, at).filter(|position| *position < end) {
            if let Some(range) = rule.at(value, position, mode) {
                // An email match consumes `<` and one atext byte, never another `<`, so its
                // matches cannot overlap and need no restart.
                if !matches!(rule.after, After::Email) {
                    first = Some((range, position));
                    break;
                }
                output.push((position, flags()));
            }
            at = position + 1;
        }
        let Some((range, position)) = first else {
            return;
        };
        let restart = rule.restart(value, range.clone(), position, mode);
        // Where no candidate before the first match overlaps it, the walk from the restart
        // accepts it first, so it is taken as it is (#304).
        let from = if restart == position {
            output.push((position, flags()));
            range.end
        } else {
            restart
        };
        // Matches are found in order, and those from `end` on are not applied.
        for (_, position) in rule.matches_between(value, from..end, mode) {
            if position >= start {
                output.push((position, flags()));
            }
        }
    }
}

/// Whether text in `scopes` is parsed for strikethrough, which is phrasing outside the spans that
/// are read literally, such as destinations and titles.
pub(super) fn strikethrough(scopes: u32) -> bool {
    scopes & PHRASING != 0 && scopes & FULL_SPANS == 0
}

/// Whether every line ending in text in `stack` is written as a character reference, as in a table
/// cell, whose row is one line, or an ATX heading. Elsewhere in phrasing, one is written as it is
/// but where it would read back otherwise, as after another, which would make a blank line.
pub(super) fn line_endings_encoded(stack: &[ConstructName]) -> bool {
    Mode::of(scopes(stack), 0..1).encoded != (0, 0)
}

/// Whether text in `scopes` can form GFM literal autolinks: parsed phrasing outside link and
/// image text. No literal starts while a link or image opener is pending, at any depth.
pub(super) fn autolink_literals(scopes: u32) -> bool {
    strikethrough(scopes) && scopes & (bit(Label) | bit(ImageLabel)) == 0
}

/// Add to `applied` the text `~` that could pair as strikethrough, so that none does.
///
/// `input` is written at output position `start`, between `before` and `after`, and `applied`
/// holds the sorted positions that already receive an escape or a character reference. Each
/// complete run of `~` is judged as written, by CommonMark's flanking rules, where an escaped or
/// encoded neighbour is punctuation. Strikethrough pairs runs of one or two tildes of equal length,
/// so a run escapes whole when it can close, or when it has two tildes and can open, as the
/// sequences of strikethrough are two tildes and can also close. A single tilde that can only open
/// is written as it is, since every run that could close it is escaped. A longer run never pairs,
/// unless an escape such as the one at the start of a line splits it, so then it escapes whole,
/// as does a run that starts `input` where `split_before`: the output before ends with tildes of
/// the same run, one escaped, as where a tree as parsed splits a run into sibling texts, so that
/// it is written as the run whole would be.
/// A single tilde between letters or digits, as in `a~b`, pairs only where one tilde forms
/// strikethrough (`single`, [`crate::Strikethrough::SingleOrDouble`]), so it is written as it is
/// elsewhere (#293).
pub(super) fn tildes(
    input: &str,
    start: usize,
    [before, after]: [Option<char>; 2],
    (single, split_before): (bool, bool),
    applied: &mut Vec<usize>,
) {
    use crate::util::char::{classify, Kind};
    let existing = applied.len();
    // Queries rise, so membership needs one pass over the existing positions.
    let contains = |applied: &[usize], cursor: &mut usize, position: usize| {
        while *cursor < existing && applied[*cursor] < position {
            *cursor += 1;
        }
        *cursor < existing && applied[*cursor] == position
    };
    let mut cursor = 0;
    for run in super::util::scan::marker_runs(input.as_bytes(), b'~') {
        let previous = match input[..run.start].chars().next_back() {
            Some(character)
                if contains(
                    applied,
                    &mut cursor,
                    start + run.start - character.len_utf8(),
                ) =>
            {
                Kind::Punctuation
            }
            Some(character) => classify(character),
            None => before.map_or(Kind::Whitespace, classify),
        };
        let first = cursor;
        let split = run.start == 0 && split_before
            || run
                .clone()
                .any(|at| contains(applied, &mut cursor, start + at));
        let next = match input[run.end..].chars().next() {
            Some(_) if contains(applied, &mut cursor, start + run.end) => Kind::Punctuation,
            Some(character) => classify(character),
            None => after.map_or(Kind::Whitespace, classify),
        };
        let left =
            next != Kind::Whitespace && !(next == Kind::Punctuation && previous == Kind::Other);
        let right =
            previous != Kind::Whitespace && !(previous == Kind::Punctuation && next == Kind::Other);
        let length = run.len();
        let inert = length == 1 && !single && previous == Kind::Other && next == Kind::Other;
        if split || !inert && (length <= 2 && (right || (length == 2 && left))) {
            let mut cursor = first;
            for at in run {
                if !contains(applied, &mut cursor, start + at) {
                    applied.push(start + at);
                }
            }
        }
    }
    if applied.len() > existing {
        applied.sort_unstable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::ToString};

    #[test]
    fn rules_may_match_wherever_they_match() {
        // `may_match` judges only the bytes there are, so it holds wherever a rule matches, in a
        // context read in any mode, with a carriage return a line ending or not (#372).
        for value in [
            "\r- a",
            "\n- a",
            "a\r\n> b",
            "1.\r2. x",
            "&#xA;* a",
            "x]( y",
            "a \n",
            "\r\n\r# a",
            "a\\\n",
            "!",
            "![",
            "~~~",
            "  \t1) a",
        ] {
            let context = Context([b"", b"", value.as_bytes(), b""]);
            // The whole value is the input, with nothing around it.
            let bytes = Bytes::of(value);
            let near = Near {
                input: bytes,
                window: bytes,
                before: [None, None],
                first: value.bytes().next(),
                after: None,
            };
            for rule in RULES {
                for mode in Mode::ALL {
                    if rule.matches(context, mode).next().is_some() {
                        assert!(
                            rule.may_match(mode, &near),
                            "{:?} {:?} {:?}",
                            value,
                            char::from(rule.byte),
                            mode
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rules_of_each_byte_are_found() {
        // The table is built at compile time, so build it again here to check it.
        assert_eq!(rules_of(RULE_LIST), RULES_OF);
        assert_eq!(slots(RULE_LIST), SLOTS);
        assert_eq!(slot_bytes(&SLOTS), SLOT_BYTES);
        assert_eq!(rule_bits(RULE_LIST, &SLOTS), RULE_BITS);
        for byte in 0..=u8::MAX {
            let (from, to) = RULES_OF[usize::from(byte)];
            let expected: Vec<_> = (0..RULE_LIST.len())
                .filter(|&index| RULE_LIST[index].byte == byte)
                .collect();
            assert_eq!(
                (usize::from(from)..usize::from(to)).collect::<Vec<_>>(),
                expected,
                "{}",
                byte
            );
            assert_eq!(has_rules(byte), !expected.is_empty(), "{}", byte);
            let slot = SLOTS[usize::from(byte)];
            assert_eq!(slot & RULE_BITS != 0, !expected.is_empty(), "{}", byte);
            if slot != 0 {
                assert_eq!(SLOT_BYTES[slot.trailing_zeros() as usize], byte);
            }
        }
    }

    #[test]
    fn every_byte_a_text_is_asked_about_has_a_slot() {
        // The bytes that each kind of rule asks whether the input has, as `Rule::may_match`, `Near`
        // and the line-start bound in `collect` read them. A new kind has to say what it asks.
        fn asked(rule: &Rule) -> Vec<u8> {
            let mut bytes = Vec::from([rule.byte]);
            match rule.before {
                Before::Previous(byte) => bytes.push(byte),
                Before::Line => bytes.extend(b"\n\r"),
                Before::Digits => bytes.extend(b"\n\r0123456789"),
                Before::Any | Before::Start => {}
            }
            match rule.after {
                After::Set(set) => bytes.extend(set),
                After::Any
                | After::LineEnd
                | After::SpaceOrEnd
                | After::Entity
                | After::Html
                | After::Email
                | After::Closing
                | After::Reference
                | After::End => {}
            }
            bytes
        }
        // Those that `write_safe` asks about to skip its scans.
        let mut bytes: Vec<u8> = b"*_~\\:.@".to_vec();
        for rule in RULE_LIST {
            bytes.extend(asked(rule));
        }
        for &byte in &bytes {
            assert_ne!(SLOTS[usize::from(byte)], 0, "{}", byte);
        }
        // And no slot is for a byte that nothing asks about.
        for byte in 0..=u8::MAX {
            assert_eq!(
                SLOTS[usize::from(byte)] != 0,
                bytes.contains(&byte),
                "{}",
                byte
            );
        }
    }

    #[test]
    fn borrowed_context_preserves_matches_across_every_split() {
        let splits = [
            "",
            "ordinary é α 世界",
            "\r\n \t12. next",
            "\n*\n*\n*\n* ",
            "\r\n-\r\n-\r\n-\r\n",
            "](![x] &amp; <$a> $$ ",
            "\\\r\n\t é\n  # heading\r\n",
            "\n123456) x\r\n",
            "`**__~~$",
            "\n1)\n22)\n -\n-\n-",
            "a&#xA; \t&#xA;\t\n \t#xA; ",
            "&#xA;  # x&#xA;12. y&#xA;\t1) z",
            "&#xA;-\n- &#xA;*&#xA;-- &#xA; 3.",
            // Line endings in a row, whose matches overlap, before and among line starts.
            "\n\n\n\n-\n-\n\n1.\n2.",
            // References that the parser decodes, and `&` that starts none.
            "&amp;&#10;&#x1F600;&a=b&copy&AElig;&#;&amp",
        ]
        .iter()
        .flat_map(|&value| {
            let boundaries: Vec<_> = (0..=value.len())
                .filter(|&at| value.is_char_boundary(at))
                .collect();
            let splits: Vec<_> = boundaries
                .iter()
                .flat_map(|&start| {
                    boundaries
                        .iter()
                        .filter(move |&&end| end >= start)
                        .map(move |&end| (value, start, end))
                })
                .collect();
            splits
        })
        .collect::<Vec<_>>();
        // Each split is checked on its own, on a few threads.
        crate::test_parallel::each(&splits, |&(value, start, end)| {
            let context = Context([
                b"",
                &value.as_bytes()[..start],
                &value.as_bytes()[start..end],
                &value.as_bytes()[end..],
            ]);
            for rule in RULES {
                for mode in Mode::ALL {
                    let expected: Vec<_> = rule
                        .matches(Context([b"", b"", value.as_bytes(), b""]), mode)
                        .collect();
                    let actual: Vec<_> = rule.matches(context, mode).collect();
                    assert_eq!(actual, expected, "{value:?}, {start}..{end}");
                }
            }
            for scope in [
                Phrasing,
                Label,
                DestinationRaw,
                HeadingAtx,
                CodeFencedInfoGraveAccent,
            ] {
                let mut actual = Vec::new();
                collect(
                    ["", &value[..start]],
                    &value[start..end],
                    &value[end..],
                    bit(scope),
                    &mut actual,
                    &mut Vec::new(),
                );
                let mut expected = Vec::new();
                let plain = Mode::of(bit(scope), start..end);
                // The line endings that the rules write as references, which the other rules
                // judge so.
                let lines: Vec<_> = RULES
                    .iter()
                    .filter(|rule| rule.byte == b'\n' && rule.active(bit(scope)))
                    .flat_map(|rule| rule.matches(context, plain).map(|(_, position)| position))
                    .filter(|&position| position >= start && position < end)
                    .filter(|_| plain.encoded != (start, end))
                    .collect::<alloc::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect();
                for rule in RULES.iter().filter(|rule| rule.active(bit(scope))) {
                    let mode = if rule.byte == b'\n' {
                        plain
                    } else {
                        plain.with_lines(&lines)
                    };
                    for (_, position) in rule.matches(context, mode) {
                        if position >= start.saturating_sub(1) && position < end {
                            expected.push((
                                position,
                                !matches!(rule.before, Before::Any),
                                !matches!(
                                    rule.after,
                                    After::Any | After::Closing | After::End | After::Reference
                                ),
                            ));
                        }
                    }
                }
                // Where no input byte has a rule, the match before the input that
                // would be judged is not applied, so none is collected.
                if !value[start..end]
                    .bytes()
                    .any(|byte| RULES.iter().any(|rule| rule.byte == byte))
                {
                    expected.clear();
                }
                // A match at the byte before the input is collected where the input
                // holds that byte, whose matches it can change, or starts with `_`,
                // which is judged against it.
                if let Some(previous) = start.checked_sub(1) {
                    let byte = value.as_bytes()[previous];
                    if !value[start..end].bytes().any(|other| other == byte)
                        && !value[start..end].starts_with('_')
                    {
                        expected.retain(|&(position, ..)| position != previous);
                    }
                }
                let mut actual: Vec<_> = actual
                    .into_iter()
                    .map(|(at, flags)| (at, flags.before, flags.after))
                    .collect();
                // Rules are visited by byte, which matches in no particular order.
                actual.sort_unstable();
                expected.sort_unstable();
                assert_eq!(actual, expected, "{value:?}, {start}..{end}");
            }
        });
    }

    #[test]
    fn fixed_matchers_find_the_matches_of_regex_rules_with_lookahead() {
        let contexts = [
            "", "\n", "\r\n  ", "\n\t123", "x]", "\n12", "\n123 ", "é", "\n\n", "\r", "\r\n",
            "&#xA;", "#xA;", "x&#xA;", "&#xA; \t", "&#xA;12", "\n&#xA;",
        ];
        // A regular expression consumes what follows, so `After::Closing` is checked at each byte.
        let closing = regex::Regex::new("\\A(?:\n|\r\n?)\\z").unwrap();
        // Each rule and mode is checked on its own, on a few threads.
        let cases: Vec<_> = RULES
            .iter()
            .flat_map(|rule| Mode::ALL.map(|mode| (rule, mode)))
            .collect();
        crate::test_parallel::each(&cases, |&(rule, mode)| {
            let before = match rule.before {
                Before::Any => "",
                Before::Previous(b'\n') => "(\\n)",
                Before::Previous(_) => "(\\])",
                Before::Line => "([\\r\\n][\\t ]*)",
                Before::Digits => "([\\r\\n][\\t ]*[0-9]+)",
                Before::Start => "\\A",
            };
            let before = if mode.indented {
                before.to_string()
            } else {
                before.replace("[\\t ]*", "")
            };
            // A carriage return that is no line ending is no more than any other byte.
            let line_ending = |class: &str| {
                if mode.carriage_return {
                    class.to_string()
                } else {
                    class.replace("\\r", "")
                }
            };
            let before = line_ending(&before);
            let after = match rule.after {
                After::Any => "".to_string(),
                After::Set(set) => {
                    let set: Vec<u8> = set
                        .iter()
                        .copied()
                        .filter(|&byte| byte != b'\r' || mode.carriage_return)
                        .collect();
                    format!("[{}]", regex::escape(core::str::from_utf8(&set).unwrap()))
                }
                After::LineEnd => line_ending("(?:[\\r\\n]|$)"),
                After::SpaceOrEnd => line_ending("(?:[ \\t\\r\\n]|$)"),
                After::Entity => "[#A-Za-z]".into(),
                After::Html => "[!/?A-Za-z]".into(),
                After::Email => "[#-'*+\\-.0-9=^-`{-~]".into(),
                After::Closing | After::Reference => "".into(),
                After::End => "\\z".into(),
            };
            let expression = regex::Regex::new(&format!(
                "{before}{}",
                regex::escape(&char::from(rule.byte).to_string())
            ))
            .unwrap();
            // `after` is a lookahead, which `regex` lacks, so it is checked after the match.
            let follows = regex::Regex::new(&format!("\\A(?:{after})")).unwrap();
            // A context holding the rule's byte, or the byte itself, chains candidates whose
            // matches can reach one another, so every combination with one is checked.
            // Otherwise only the byte between the two candidates connects what is before the
            // first and what is after the byte, so each of those is checked against every
            // byte with the other empty, along with a diagonal sample of the rest. This
            // assumes the last candidate's `Before` never reaches back to the first candidate
            // (no non-empty context is all spaces, tabs or digits, so the `Line` and `Digits`
            // walks stop inside the right context), and that
            // no `After` that can match here reads past `position + 1` (`Closing` reads
            // further but matches only at the end). A rule, `Before` or `After` variant, or
            // context that breaks either needs the full product again; the diagonal sample is
            // only a backstop.
            let chained = |context: &str| context.as_bytes().contains(&rule.byte);
            for (left_index, left) in contexts.iter().copied().enumerate() {
                for (right_index, right) in contexts.iter().copied().enumerate() {
                    let full =
                        left.is_empty() || right.is_empty() || chained(left) || chained(right);
                    for byte in (0..=127u8).filter(|&byte| {
                        full || byte == rule.byte
                            || usize::from(byte) % 16 == (left_index * 5 + right_index) % 16
                    }) {
                        let value = format!(
                            "{left}{}{}{right}{}",
                            char::from(rule.byte),
                            char::from(byte),
                            char::from(rule.byte)
                        );
                        let actual: Vec<_> = rule
                            .matches(Context([b"", b"", value.as_bytes(), b""]), mode)
                            .collect();
                        let expected: Vec<_> = if matches!(rule.after, After::Reference) {
                            // A reference reads past the next byte, so it is checked against the
                            // parser's own scan at each `&`.
                            value
                                .bytes()
                                .enumerate()
                                .filter(|&(at, byte)| {
                                    byte == rule.byte
                                        && crate::util::character_reference::scan(
                                            &value,
                                            at,
                                            value.len(),
                                        )
                                        .is_some()
                                })
                                .map(|(at, _)| (at..at + 1, at))
                                .collect()
                        } else if matches!(rule.after, After::Closing) {
                            value
                                .bytes()
                                .enumerate()
                                .filter(|&(at, byte)| {
                                    byte == rule.byte && closing.is_match(&value[at + 1..])
                                })
                                .map(|(at, _)| (at..at + 1, at))
                                .collect()
                        } else {
                            // The leftmost match from where the last one ended, as a regular
                            // expression with a lookahead finds them.
                            let mut expected = Vec::new();
                            let mut at = 0;
                            while let Some(capture) = expression.captures_at(&value, at) {
                                let found = capture.get(0).unwrap();
                                let position =
                                    found.start() + capture.get(1).map_or(0, |group| group.len());
                                if follows.is_match(&value[position + 1..]) {
                                    expected.push((found.start()..position + 1, position));
                                    at = position + 1;
                                } else {
                                    at = found.start() + 1;
                                }
                            }
                            expected
                        };
                        assert_eq!(actual, expected, "{value:?}");
                    }
                }
            }
        });
    }
}

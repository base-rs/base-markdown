// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Compact inline candidates, resolved in reusable storage for the active block.
use crate::definitions::Definitions;
use crate::stream::{Event, EventKind, Tag, TagKind, Target, Text};
use crate::util::attention::{pairs, Run};
use crate::util::char::classify_opt;
use crate::util::character_reference::{scan as scan_character_reference, Reference};
use crate::util::html_text::Unclosed;
use crate::util::normalize_identifier::{
    normalize_identifier_into, normalize_reference_identifier_into,
};
use crate::value_builder::{decode_string, decode_unpadded};
use crate::{ReferenceKind, Strikethrough};
use alloc::{
    borrow::Cow,
    string::{String, ToString},
    vec::Vec,
};
use core::{convert::TryFrom, ops::Range};

mod autolink;
pub(crate) use autolink::{
    email_may_follow, literal_autolink_prefix, literal_markers, www_previous,
};

// Inline destinations only need scalar handling at escapes, parentheses, whitespace, or controls.
// NUL remains ordinary destination data; value decoding replaces it later.
static DESTINATION_MARKERS: crate::byte_scan::AsciiSet = crate::byte_scan::AsciiSet::new(
    b"\x01\x02\x03\x04\x05\x06\x07\x08\t\n\x0b\x0c\r\x0e\x0f\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f ()\\\x7f",
);

static MARKERS: crate::byte_scan::AsciiSet = crate::byte_scan::AsciiSet::new(b"\0<\\\r\n&`*_[]!");
static EXTENSION_MARKERS: crate::byte_scan::AsciiSet =
    crate::byte_scan::AsciiSet::new(b"\0<\\\r\n&`*_[]!~@.:");

// Keep fixed prefixes compact: a fat string pointer would enlarge every inline record.
#[derive(Clone, Copy)]
enum AutolinkPrefix {
    None,
    Https,
    Mailto,
}
impl AutolinkPrefix {
    fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Https => "https://",
            Self::Mailto => "mailto:",
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Text,
    EscapedText,
    // The text of an email literal that holds escapes, whose backslashes it leaves out.
    EmailText,
    // The text of an autolink, `<…>` or literal, in a table cell, that holds `\|`, whose backslash
    // it leaves out (#477).
    Unpiped,
    NamedEntity(usize),
    NumericEntity(char),
    Code(usize),
    CodeInfo(usize),
    Footnote(usize),
    Html,
    AngleLink(bool),
    // A soft line ending that the text around it does not continue, as one in a container
    // paragraph, whose lines are not one source slice, or a CR or CRLF, which is stored as LF.
    LineEnding,
    HardBreak,
    Task,
    Autolink(AutolinkPrefix),
    Start(TagKind, usize),
    Reference(TagKind, usize),
    // Under `ParseOptions::unbound_references`, a reference that no definition binds: given by
    // name to a document, which stores it so, and otherwise as its text, as a document renders it
    // (contract 2.5), so that the HTML of both is the same. For text, the opening bracket is this
    // node and `UnboundEnd` the rest, after the reference's own text, with the node of this one.
    Unbound(TagKind),
    UnboundEnd(usize),
    // A footnote call that no definition binds, under `ParseOptions::unbound_references`.
    UnboundFootnote,
    End(TagKind),
}
// Under `ParseOptions::unbound_references`, a reference closed while a link opener before it is
// pending, which is text if a link forms around it, or an image formed around such references;
// see `InlineParser::shape`.
struct Deferred {
    // The opening bracket's node.
    opener: usize,
    // For a reference, its end node, and where its closing bracket starts and the reference ends.
    reference: Option<(usize, Range<usize>)>,
    // The delimiters in its text, which are paired once it is settled.
    delimiters: Range<usize>,
}
#[derive(Clone, Copy)]
struct Node {
    start: usize,
    end: usize,
    next: usize,
    previous: usize,
    kind: Kind,
}
struct Delimiter {
    node: usize,
    marker: u8,
    run_modulo: u8,
    open: bool,
    close: bool,
    // Where the delimiters that the text starting here isolated end (`InlineParser::isolate`), or
    // 0: they neither open nor close, so pairing steps over them at once.
    isolated: u32,
}
struct Bracket {
    node: usize,
    delimiters: usize,
    image: bool,
    label: bool,
}
struct Tick {
    start: usize,
    end: usize,
    next: usize,
}
struct CodeInfo {
    count: usize,
    language: Range<usize>,
}
struct Segment {
    logical: Range<usize>,
    source: Range<usize>,
    // The columns of a tab that a container prefix only partly consumed before this line.
    spaces: usize,
}
struct Link {
    destination: Range<usize>,
    title: Option<Range<usize>>,
}
// What the events of references and footnote calls carry: by default their labels and, for a
// reference, the destination and title it resolves to.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Targets {
    #[default]
    Resolved,
    // No labels, and a reference as a resource, for a consumer that never reads labels, such as
    // direct HTML rendering, which then neither records nor builds them.
    Destinations,
    // A reference as its name alone, for a document, which stores it so.
    Names,
}

/// The inline parser of one source.
#[derive(Default)]
pub(crate) struct InlineParser {
    nodes: Vec<Node>,
    delimiters: Vec<Delimiter>,
    brackets: Vec<Bracket>,
    attention_stack: Vec<usize>,
    links: Vec<Link>,
    tick_heads: Vec<usize>,
    ticks: Vec<Tick>,
    reference_key: String,
    logical: String,
    segments: Vec<Segment>,
    // The label ranges of the references and footnote calls resolved in a scan, and the form of
    // each reference, by node, sorted before events are pulled. A footnote call is a shortcut.
    labels: Vec<(usize, Range<usize>, ReferenceKind)>,
    // Where in `labels` the next label read is expected: events are pulled in document order, in
    // which the nodes of references and footnote calls are made, so each is usually the next.
    next_label: usize,
    // What the events of references and footnote calls carry.
    pub(crate) targets: Targets,
    code_info: Vec<CodeInfo>,
    normalized: bool,
    table: bool,
    last: usize,
    cursor: usize,
    link_bottom: usize,
    // How many link openers, not image ones, are pending and can still form a link: those in
    // `brackets` from `link_bottom` on, counted so that a reference finds whether one is in O(1).
    link_openers: usize,
    // `ParseOptions::unbound_references`, for the scan.
    unbound_references: bool,
    // The references and images whose text waits to be settled, in the order they closed, which
    // puts those inside another before it.
    deferred: Vec<Deferred>,
    // The opener and end nodes of the unbound references read as text, so that those whose text
    // is the source's become text once emails are found (`InlineParser::plain_unbound`).
    unbound_text: Vec<(usize, usize)>,
}
impl InlineParser {
    fn append(&mut self, start: usize, end: usize, kind: Kind) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            start,
            end,
            kind,
            previous: self.last,
            next: 0,
        });
        self.nodes[self.last].next = index;
        self.last = index;
        index
    }
    /// Insert after `previous` the text of `range`, which starts at no escaped byte or inside no
    /// character reference, as pieces of text, of escaped text, which starts after the backslash,
    /// and character references, as the scan reads them, and return the last node.
    fn insert_text(&mut self, source: &str, mut previous: usize, range: Range<usize>) -> usize {
        let bytes = source.as_bytes();
        let mut start = range.start;
        let mut kind = Kind::Text;
        let mut at = range.start;
        while let Some(offset) = memchr::memchr2(b'\\', b'&', &bytes[at..range.end]) {
            let marker = at + offset;
            at = marker + 1;
            if bytes[marker] == b'&' {
                if let Some((end, value)) = scan_character_reference(source, marker, range.end) {
                    if marker > start {
                        previous = self.insert_after(previous, start, marker, kind);
                    }
                    let entity = match value {
                        Reference::Named(index) => Kind::NamedEntity(index),
                        Reference::Numeric(character) => Kind::NumericEntity(character),
                    };
                    previous = self.insert_after(previous, marker, end, entity);
                    start = end;
                    kind = Kind::Text;
                    at = end;
                }
            } else if at < range.end && bytes[at].is_ascii_punctuation() {
                if marker > start {
                    previous = self.insert_after(previous, start, marker, kind);
                }
                start = at;
                kind = Kind::EscapedText;
                at += 1;
            }
        }
        if range.end > start {
            previous = self.insert_after(previous, start, range.end, kind);
        }
        previous
    }

    fn insert_after(&mut self, previous: usize, start: usize, end: usize, kind: Kind) -> usize {
        let next = self.nodes[previous].next;
        let index = self.nodes.len();
        self.nodes.push(Node {
            start,
            end,
            next,
            previous,
            kind,
        });
        self.nodes[previous].next = index;
        if next == 0 {
            self.last = index;
        } else {
            self.nodes[next].previous = index;
        }
        index
    }
    fn attention<const EXTENSIONS: bool>(&mut self, bottom: usize) {
        if bottom == self.delimiters.len() {
            return;
        }
        self.pair::<EXTENSIONS>(bottom..self.delimiters.len());
        self.delimiters.truncate(bottom);
    }
    /// Pair the delimiters of `range`, the text of a reference or image that waited to be settled
    /// (`Deferred`), alone, and take them out of what later pairing reads, as `attention` does by
    /// truncating, without moving the delimiters after them. The texts that wait nest, so the
    /// range holds those that were isolated before it whole, which it steps over, and marks
    /// itself so that pairing steps over it, so each delimiter is paired and turned off once.
    fn isolate<const EXTENSIONS: bool>(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        self.pair::<EXTENSIONS>(range.clone());
        let mut at = range.start;
        while at < range.end {
            let delimiter = &mut self.delimiters[at];
            let isolated = delimiter.isolated as usize;
            delimiter.open = false;
            delimiter.close = false;
            at = if isolated > at { isolated } else { at + 1 };
        }
        // A range that ends past `u32::MAX` delimiters is marked as none, and only walked again.
        self.delimiters[range.start].isolated = u32::try_from(range.end).unwrap_or(0);
    }
    /// Form the link, image or reference `kind` of `bracket`, closed by the `]` that `span` starts
    /// with and ending where `span` does, with `ParseOptions::unbound_references`: a
    /// reference inside another link's text is text, so only an inline link deactivates the link
    /// openers before it. Whether a reference closed while a link opener before it is pending is
    /// inside a link is known only once that opener closes, so it waits (`Deferred`): a link that
    /// forms around it makes it text, and once no link opener that could is left, it is a
    /// reference. Its delimiters wait unpaired, as a `]` that forms nothing leaves them, so that
    /// as text they pair with those around them, as they would have, and as a reference they pair
    /// alone; an image formed around one waits with it. A full or collapsed reference that becomes
    /// text keeps its label after its text plain, with escapes and character references decoded,
    /// as nothing forms in it then (`design/unbound-references.md`).
    fn shape<const EXTENSIONS: bool>(
        &mut self,
        source: &str,
        bracket: &Bracket,
        kind: Kind,
        span: Range<usize>,
    ) {
        let opener = bracket.node;
        if !bracket.image {
            self.revert_inside::<EXTENSIONS>(source, opener);
        }
        let reference = !matches!(kind, Kind::Start(..));
        self.nodes[opener].kind = kind;
        let tag = if bracket.image {
            TagKind::Image
        } else {
            TagKind::Link
        };
        let end = if matches!(kind, Kind::Unbound(_)) && self.targets != Targets::Names {
            // As its text: the opening bracket, its text, and the rest from the `]`.
            self.nodes[opener].end = self.nodes[opener].start + 1 + usize::from(bracket.image);
            let end = self.append(span.start, span.end, Kind::UnboundEnd(opener));
            self.unbound_text.push((opener, end));
            end
        } else {
            self.nodes[opener].end = span.end;
            self.append(span.end, span.end, Kind::End(tag))
        };
        let delimiters = bracket.delimiters..self.delimiters.len();
        if reference && !bracket.image && self.link_openers > 0 {
            self.deferred.push(Deferred {
                opener,
                reference: Some((end, span)),
                delimiters,
            });
        } else if bracket.image
            && self
                .deferred
                .last()
                .is_some_and(|last| last.opener > opener)
        {
            self.deferred.push(Deferred {
                opener,
                reference: None,
                delimiters,
            });
        } else {
            self.attention::<EXTENSIONS>(bracket.delimiters);
            if !reference && !bracket.image {
                self.deactivate::<EXTENSIONS>();
            }
        }
    }
    /// Whether the label at `label` of `source` is a footnote call's, with
    /// `ParseOptions::unbound_references`: `^` and an identifier that holds something and no
    /// whitespace (`identifies`). After a `]`, it is the call, not a full reference's label, so
    /// `[^1][^2]` is two calls and `[t][^n]` text before one, as without the option, which no
    /// definition of `^n` binds there, so that what follows a call reads the same whatever the
    /// definitions.
    fn call_label(&mut self, source: &str, label: Range<usize>) -> bool {
        source[label].strip_prefix('^').is_some_and(|call| {
            normalize_identifier_into(&cell_label(self.table, call), &mut self.reference_key);
            identifies(&self.reference_key)
        })
    }
    /// Make plain text of each unbound reference or footnote call read as text whose text is the
    /// source's: a shortcut, a collapsed reference written `][]`, or a call without escapes or
    /// character references, so that it is one text event with the text around it, as when no
    /// reference is read there. Their nodes mark link text only for emails,
    /// which are found.
    fn plain_unbound(&mut self, bytes: &[u8]) {
        for &(opener, end) in &self.unbound_text {
            let node = &self.nodes[end];
            let plain = match node.kind {
                Kind::UnboundEnd(_) => matches!(&bytes[node.start..node.end], b"]" | b"][]"),
                // A call's text decodes nothing but escapes and character references.
                Kind::UnboundFootnote => !bytes[node.start..node.end]
                    .iter()
                    .any(|byte| matches!(byte, b'\\' | b'&')),
                _ => false,
            };
            if plain {
                self.nodes[opener].kind = Kind::Text;
                self.nodes[end].kind = Kind::Text;
            }
        }
    }
    /// Make text of the references that wait inside the link that `opener` opens, which formed,
    /// and pair the text of the images that wait there, the last of `deferred`, in order, so that
    /// an image's text is paired after the references in it are text.
    fn revert_inside<const EXTENSIONS: bool>(&mut self, source: &str, opener: usize) {
        let mut first = self.deferred.len();
        while first > 0 && self.deferred[first - 1].opener > opener {
            first -= 1;
        }
        if first == self.deferred.len() {
            return;
        }
        let mut deferred = core::mem::take(&mut self.deferred);
        for waiting in deferred.drain(first..) {
            match waiting.reference {
                Some((end, span)) => {
                    let opener = waiting.opener;
                    self.nodes[opener].kind = Kind::Text;
                    self.nodes[opener].end = self.nodes[opener].start + 1;
                    // The `]` and the label after it are text as the scan reads text.
                    self.nodes[end].kind = Kind::Text;
                    self.nodes[end].start = span.start;
                    self.nodes[end].end = span.start;
                    self.insert_text(source, end, span);
                }
                None => self.isolate::<EXTENSIONS>(waiting.delimiters),
            }
        }
        self.deferred = deferred;
    }
    /// Make references of all that wait, as no link opener that could hold them is left, and pair
    /// the text of each, and of the images that wait, alone.
    fn settle<const EXTENSIONS: bool>(&mut self) {
        let deferred = core::mem::take(&mut self.deferred);
        for waiting in &deferred {
            self.isolate::<EXTENSIONS>(waiting.delimiters.clone());
        }
        self.deferred = deferred;
        self.deferred.clear();
    }
    /// The link openers pending can no longer form a link, as one formed after them, which a link
    /// cannot hold: a monotone node boundary invalidates them without walking a deeply nested
    /// bracket stack.
    fn deactivate<const EXTENSIONS: bool>(&mut self) {
        self.link_bottom = self.nodes.len();
        self.link_openers = 0;
        if !self.deferred.is_empty() {
            self.settle::<EXTENSIONS>();
        }
    }
    // Pair the delimiters of `range` as attention: the end of the range is that of the stack, or
    // of a text whose delimiters are then taken out.
    fn pair<const EXTENSIONS: bool>(&mut self, range: Range<usize>) {
        // A successful match truncates the active opener stack. Failed searches advance bounds for the marker and modulo-three class, following pulldown-cmark's InlineStack technique.
        let mut bounds = [[0; 6]; 3];
        // The CommonMark specialization never searches strikethrough openers.
        let lower = &mut bounds[..if EXTENSIONS { 3 } else { 2 }];
        self.attention_stack.clear();
        let mut close = range.start;
        while close < range.end {
            // Delimiters that a waiting text isolated neither open nor close.
            let isolated = self.delimiters[close].isolated as usize;
            if isolated > close {
                close = isolated;
                continue;
            }
            let closer = self.delimiters[close].node;
            let marker = self.delimiters[close].marker;
            let marker_index = if EXTENSIONS && marker == b'~' {
                2
            } else {
                usize::from(marker == b'_')
            };
            if self.delimiters[close].close {
                while self.nodes[closer].start < self.nodes[closer].end {
                    let size = self.nodes[closer].end - self.nodes[closer].start;
                    let closer_modulo = self.delimiters[close].run_modulo;
                    let bucket =
                        usize::from(closer_modulo) + usize::from(self.delimiters[close].open) * 3;
                    let bound = lower[marker_index][bucket].min(self.attention_stack.len());
                    let mut found = None;
                    for slot in (bound..self.attention_stack.len()).rev() {
                        let open = self.attention_stack[slot];
                        let candidate = &self.delimiters[open];
                        if candidate.marker == marker
                            && pairs(
                                marker,
                                Run {
                                    size: self.nodes[candidate.node].end
                                        - self.nodes[candidate.node].start,
                                    modulo: candidate.run_modulo,
                                    open: candidate.open,
                                    close: candidate.close,
                                },
                                Run {
                                    size,
                                    modulo: closer_modulo,
                                    open: self.delimiters[close].open,
                                    close: true,
                                },
                            )
                        {
                            found = Some((slot, open));
                            break;
                        }
                    }
                    let Some((slot, open)) = found else {
                        lower[marker_index][bucket] = self.attention_stack.len();
                        break;
                    };
                    let opener = self.delimiters[open].node;
                    let take = (self.nodes[opener].end - self.nodes[opener].start)
                        .min(size)
                        .min(2);
                    let tag = if EXTENSIONS && marker == b'~' {
                        TagKind::Delete
                    } else if take == 2 {
                        TagKind::Strong
                    } else {
                        TagKind::Emphasis
                    };
                    let start = self.nodes[opener].end - take;
                    let end = self.nodes[closer].start + take;
                    self.nodes[opener].end -= take;
                    self.nodes[closer].start += take;
                    self.insert_after(opener, start, end, Kind::Start(tag, 0));
                    self.insert_after(self.nodes[closer].previous, end, end, Kind::End(tag));
                    let remaining =
                        slot + usize::from(self.nodes[opener].start < self.nodes[opener].end);
                    self.attention_stack.truncate(remaining);
                    for bound in lower.iter_mut().flatten() {
                        *bound = (*bound).min(remaining);
                    }
                }
            }
            if self.delimiters[close].open && self.nodes[closer].start < self.nodes[closer].end {
                self.attention_stack.push(close);
            }
            close += 1;
        }
    }
    fn index_ticks(&mut self, bytes: &[u8], range: Range<usize>) {
        self.tick_heads.clear();
        self.ticks.clear();
        let mut at = range.end;
        while let Some(index) = memchr::memrchr(b'`', &bytes[range.start..at]) {
            let end = range.start + index + 1;
            at = end - 1;
            while at > range.start && bytes[at - 1] == b'`' {
                at -= 1;
            }
            let count = end - at;
            let heads = &mut self.tick_heads;
            if heads.len() <= count {
                heads.resize(count + 1, 0);
            }
            self.ticks.push(Tick {
                start: at,
                end,
                next: heads[count],
            });
            heads[count] = self.ticks.len();
        }
    }
    fn closing_tick(&mut self, opening: usize, count: usize) -> Option<usize> {
        // Every candidate run (including an escaped run's shorter suffix) is bounded by the longest indexed raw run.
        let heads = &mut self.tick_heads;
        let mut index = heads[count];
        while index != 0 {
            let tick = &self.ticks[index - 1];
            heads[count] = tick.next;
            if tick.start > opening {
                return Some(tick.end);
            }
            index = tick.next;
        }
        None
    }
    /// Where the language of the first code span at or after `at`, before `end`, that has one
    /// starts, and where the span opens, or `end` twice when none does. A run there with a language
    /// before it and no closer before `end`, when `more` fragments follow, may close in them, and
    /// the scan restarts with them joined, as it does on reaching such a run: `None`. The ticks
    /// must be indexed.
    ///
    /// A run is judged as the scan judges it on reaching it, which it does when a literal stops
    /// before its language: it opens when a run of its size follows. A run after a backslash is not
    /// where the scan reaches one, but has no language before it.
    fn next_language(
        &mut self,
        bytes: &[u8],
        at: usize,
        end: usize,
        more: bool,
    ) -> Option<(usize, usize)> {
        let mut from = at;
        while let Some(index) = memchr::memchr(b'`', &bytes[from..end]) {
            let open = from + index;
            from = open + 1;
            while from < end && bytes[from] == b'`' {
                from += 1;
            }
            if let Some((prefix, _)) = crate::util::inline_code_info::before(bytes, open) {
                if self.closes(at, open, from - open) {
                    return Some((prefix, open));
                }
                if more {
                    return None;
                }
            }
        }
        Some((end, end))
    }
    /// Whether a run of `count` ticks follows the run at `opening`, without taking it from the
    /// index, as `closing_tick` does: a literal may still take the run at `opening`. Runs before
    /// `at` are taken, as the scan, at `at`, opens no run before it, and so needs none of them.
    fn closes(&mut self, at: usize, opening: usize, count: usize) -> bool {
        let mut index = self.tick_heads[count];
        while index != 0 && self.ticks[index - 1].start < at {
            index = self.ticks[index - 1].next;
        }
        self.tick_heads[count] = index;
        while index != 0 {
            let tick = &self.ticks[index - 1];
            if tick.start > opening {
                return true;
            }
            index = tick.next;
        }
        false
    }
    /// Ordinary lines keep their original source ranges. Only a construct that
    /// crosses stripped container prefixes needs a logical view, scanned by the
    /// same parser and mapped back to source coordinates when events are pulled.
    pub(crate) fn prepare<const REFERENCES: bool, const EXTENSIONS: bool>(
        &mut self,
        source: &str,
        fragments: impl Iterator<Item = (Range<usize>, usize)> + Clone,
        definitions: &mut Definitions<'_>,
        options: &crate::ParseOptions,
        task: bool,
        table: bool,
    ) {
        self.table = table;
        self.normalized = false;
        if self.scan::<REFERENCES, EXTENSIONS>(
            source,
            fragments.clone().map(|(fragment, _)| fragment),
            definitions,
            options,
            task,
        ) {
            return;
        }
        let mut combined: Option<Range<usize>> = None;
        let mut contiguous = true;
        for (fragment, _) in fragments.clone() {
            match &mut combined {
                None => combined = Some(fragment),
                Some(range) => {
                    contiguous &= range.end == fragment.start;
                    range.end = fragment.end;
                }
            }
        }
        if contiguous {
            let fragment = combined.unwrap_or(0..0);
            self.scan::<REFERENCES, EXTENSIONS>(
                source,
                core::iter::once(fragment),
                definitions,
                options,
                task,
            );
            return;
        }
        let mut logical = core::mem::take(&mut self.logical);
        logical.clear();
        self.segments.clear();
        for (fragment, spaces) in fragments {
            let start = logical.len();
            logical.push_str(&source[fragment.clone()]);
            self.segments.push(Segment {
                logical: start..logical.len(),
                source: fragment,
                spaces,
            });
        }
        self.normalized = true;
        self.scan::<REFERENCES, EXTENSIONS>(
            &logical,
            core::iter::once(0..logical.len()),
            definitions,
            options,
            task,
        );
        self.logical = logical;
    }

    fn scan<const REFERENCES: bool, const EXTENSIONS: bool>(
        &mut self,
        source: &str,
        fragments: impl Iterator<Item = Range<usize>>,
        definitions: &mut Definitions<'_>,
        options: &crate::ParseOptions,
        task: bool,
    ) -> bool {
        self.nodes.clear();
        self.delimiters.clear();
        self.brackets.clear();
        self.links.clear();
        self.code_info.clear();
        self.labels.clear();
        self.last = 0;
        self.cursor = 0;
        self.link_bottom = 0;
        self.link_openers = 0;
        self.unbound_references = options.unbound_references;
        self.deferred.clear();
        self.unbound_text.clear();
        self.nodes.push(Node {
            start: 0,
            end: 0,
            next: 0,
            previous: 0,
            kind: Kind::Text,
        });
        let bytes = source.as_bytes();
        let markers = if EXTENSIONS {
            &EXTENSION_MARKERS
        } else {
            &MARKERS
        };
        let mut fragments = fragments.peekable();
        let mut saw_email = false;
        let mut unclosed = Unclosed::default();
        while let Some(range) = fragments.next() {
            let mut autolink_trail = autolink::Trail::in_cell(self.table);
            let mut indexed_ticks = false;
            // Where literals end for the next code span with a language, and where that span
            // opens, found for the literals before it; see `next_language`.
            let mut next_language: Option<(usize, usize)> = None;
            let mut at = range.start;
            // Paragraph padding and stripped container prefixes are not inline data.
            while at < range.end && matches!(bytes[at], b' ' | b'\t') {
                at += 1;
            }
            // Block producers already trim trailing padding from the final range.
            let inline_start = at;
            if EXTENSIONS
                && task
                && options.task_list_item
                && self.nodes.len() == 1
                && bytes.get(at) == Some(&b'[')
            {
                // The item that holds the paragraph carries the checkbox; see `task_checked`.
                if let Some((mut end, _)) =
                    task_marker(bytes, at, range.end, fragments.peek().is_none())
                {
                    // The whitespace after the marker is its syntax, not the text's, as the
                    // GFM spec reads a task's paragraph as beginning with the marker and at
                    // least one whitespace character, so all the spaces and tabs after it go,
                    // as those after an ATX heading's opening sequence do, and as cmark-gfm
                    // strips them from the start of the paragraph's line. A line tabulation or
                    // form feed, which ends the marker too, stays text, as cmark-gfm keeps it.
                    end += bytes[end..range.end]
                        .iter()
                        .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
                        .count();
                    self.append(at, end, Kind::Task);
                    at = end;
                } else if fragments.peek().is_some() && range.end.saturating_sub(at) < 5 {
                    return false;
                }
            }
            while at < range.end {
                let start = at;
                match bytes[at] {
                    0 => {
                        at += 1;
                        at += markers.find(&bytes[at..range.end]);
                        self.append(start, at, Kind::Text);
                    }
                    b'<' => {
                        let Some((end, kind)) =
                            angle(bytes, at, range.end, options, self.table, &mut unclosed)
                        else {
                            if fragments.peek().is_some() {
                                return false;
                            }
                            self.append(at, at + 1, Kind::Text);
                            at += 1;
                            continue;
                        };
                        self.append(at, end, kind);
                        if matches!(kind, Kind::AngleLink(_)) {
                            let text = if self.table && unpiped(&bytes[at + 1..end - 1]).is_some() {
                                Kind::Unpiped
                            } else {
                                Kind::Text
                            };
                            self.append(at + 1, end - 1, text);
                            self.append(end, end, Kind::End(TagKind::Link));
                        }
                        at = end;
                    }
                    // As in cmark-gfm and comrak, no URL or `www.` literal starts while a link or
                    // image opener is pending, whether or not a later `]` closes it: link text
                    // cannot hold a link, and its bytes stay open to emphasis and code spans.
                    marker
                        if EXTENSIONS
                            && options.autolink_literal
                            && matches!(marker, b':' | b'.')
                            && self.brackets.is_empty() =>
                    {
                        // As in cmark-gfm, a literal runs across code spans, but where languages
                        // are read it ends before one, which belongs to the code span after it:
                        // `www.a.b:` before code is that code's language.
                        let mut limit = range.end;
                        if options.inline_code_info {
                            if next_language.is_none_or(|(_, open)| open < at) {
                                if !indexed_ticks {
                                    self.index_ticks(bytes, range.clone());
                                    indexed_ticks = true;
                                }
                                let Some(found) = self.next_language(
                                    bytes,
                                    at,
                                    range.end,
                                    fragments.peek().is_some(),
                                ) else {
                                    return false;
                                };
                                next_language = Some(found);
                            }
                            limit = next_language.map_or(limit, |(prefix, _)| prefix);
                        }
                        if let Some(found) = (limit > at)
                            .then(|| {
                                autolink::web(source, inline_start, at, limit, &mut autolink_trail)
                            })
                            .flatten()
                        {
                            // The prefix is letters, which only a text run holds, so it is in the last
                            // run, after the escaped byte of an escaped one. A literal ends before
                            // trailing punctuation or a boundary, and this marker is followed by a
                            // domain, so no earlier literal ends inside the prefix.
                            self.nodes[self.last].end = found.start;
                            self.append(found.start, found.end, Kind::Autolink(found.prefix));
                            let text = if self.table
                                && unpiped(&bytes[found.start..found.end]).is_some()
                            {
                                Kind::Unpiped
                            } else {
                                Kind::Text
                            };
                            self.append(found.start, found.end, text);
                            self.append(found.end, found.end, Kind::End(TagKind::Link));
                            at = found.end;
                            continue;
                        }
                        at += 1;
                        at += markers.find(&bytes[at..range.end]);
                        self.append(start, at, Kind::Text);
                    }
                    b'\\' if at + 1 < range.end && bytes[at + 1].is_ascii_punctuation() => {
                        let text_start = at + 1;
                        at += 2;
                        // The escaped byte and the following ordinary run share one source slice. Stop before syntax candidates so delimiter and bracket nodes remain distinct.
                        at += markers.find(&bytes[at..range.end]);
                        self.append(text_start, at, Kind::EscapedText);
                    }
                    b'\\' if at + 1 < range.end && matches!(bytes[at + 1], b'\r' | b'\n') => {
                        self.append(at, at + 1, Kind::HardBreak);
                        at += 1;
                    }
                    b'\r' | b'\n' => {
                        at += 1 + usize::from(
                            bytes[start] == b'\r' && bytes.get(start + 1) == Some(&b'\n'),
                        );
                        // A hard break holds the line ending after it: one of a backslash, which
                        // ends where the line ending starts, takes it.
                        let last = &mut self.nodes[self.last];
                        let mut hard = matches!(last.kind, Kind::HardBreak) && last.end == start;
                        if hard {
                            last.end = at;
                        } else if matches!(last.kind, Kind::Text | Kind::EscapedText) {
                            let node = last;
                            let mut spaces = node.end;
                            while spaces > node.start && bytes[spaces - 1] == b' ' {
                                spaces -= 1;
                            }
                            // Two spaces or more before the line ending make a hard break, as
                            // CommonMark says, whatever comes before them, a tab too (#401).
                            hard = node.end - spaces >= 2;
                            while node.end > node.start
                                && matches!(bytes[node.end - 1], b' ' | b'\t')
                            {
                                node.end -= 1;
                            }
                            if hard {
                                self.append(spaces, at, Kind::HardBreak);
                            }
                        }
                        // A soft line ending is a line ending in text: one LF of the source, outside
                        // a container paragraph, is text, which the text around it continues where
                        // it touches it, and any other is text of its own.
                        if !hard {
                            let text = !self.normalized && at == start + 1 && bytes[start] == b'\n';
                            let kind = if text { Kind::Text } else { Kind::LineEnding };
                            self.append(start, at, kind);
                        }
                        // Paragraph padding belongs to the line prefix, except inside
                        // raw spans and HTML, which scan their complete range at once.
                        while at < range.end && matches!(bytes[at], b' ' | b'\t') {
                            at += 1;
                        }
                    }
                    b'&' => {
                        if let Some((end, value)) = scan_character_reference(source, at, range.end)
                        {
                            // A reference to `@` makes an email, as GitHub reads it (#360).
                            saw_email |= EXTENSIONS
                                && match value {
                                    Reference::Numeric(character) => character == '@',
                                    Reference::Named(index) => {
                                        crate::util::constant::CHARACTER_REFERENCES[index].1 == "@"
                                    }
                                };
                            let kind = match value {
                                Reference::Named(index) => Kind::NamedEntity(index),
                                Reference::Numeric(character) => Kind::NumericEntity(character),
                            };
                            self.append(at, end, kind);
                            at = end;
                        } else {
                            self.append(at, at + 1, Kind::Text);
                            at += 1;
                        }
                    }
                    b'`' => {
                        while at < range.end && bytes[at] == b'`' {
                            at += 1;
                        }
                        let count = at - start;
                        if !indexed_ticks {
                            self.index_ticks(bytes, range.clone());
                            indexed_ticks = true;
                        }
                        if let Some(end) = self.closing_tick(start, count) {
                            let mut kind = Kind::Code(count);
                            let mut event_start = start;
                            if options.inline_code_info {
                                if let Some((prefix_start, info)) =
                                    crate::util::inline_code_info::before(bytes, start)
                                {
                                    self.trim_text_suffix(prefix_start);
                                    let index = self.code_info.len();
                                    self.code_info.push(CodeInfo {
                                        count,
                                        language: prefix_start..prefix_start + info.len(),
                                    });
                                    kind = Kind::CodeInfo(index);
                                    event_start = prefix_start;
                                }
                            }
                            self.append(event_start, end, kind);
                            at = end;
                        } else {
                            if fragments.peek().is_some() {
                                return false;
                            }
                            self.append(start, at, Kind::Text);
                        }
                    }
                    marker
                        if matches!(marker, b'*' | b'_')
                            || (EXTENSIONS
                                && marker == b'~'
                                && options.strikethrough != Strikethrough::Off) =>
                    {
                        let marker = bytes[at];
                        while at < range.end && bytes[at] == marker {
                            at += 1;
                        }
                        let before_char = source[inline_start..start].chars().next_back();
                        let after_char = source[at..range.end].chars().next();
                        let before = classify_opt(before_char);
                        let after = classify_opt(after_char);
                        let (open, close) = crate::util::attention::sides(marker, before, after);
                        let node = self.append(start, at, Kind::Text);
                        if EXTENSIONS
                            && marker == b'~'
                            && (at - start > 2
                                || (at - start == 1
                                    && options.strikethrough != Strikethrough::SingleOrDouble))
                        {
                            continue;
                        }
                        self.delimiters.push(Delimiter {
                            node,
                            marker,
                            // Rule three uses the original run length, even after a partial match consumes delimiters.
                            run_modulo: u8::try_from((at - start) % 3).unwrap(),
                            open,
                            close,
                            isolated: 0,
                        });
                    }
                    b'[' | b'!' => {
                        let image = bytes[at] == b'!';
                        let footnote_start = at + usize::from(image);
                        let footnote = EXTENSIONS
                            && options.footnote
                            && bytes.get(footnote_start..footnote_start + 2) == Some(b"[^");
                        if footnote {
                            if let Ok((end, call)) = label(bytes, footnote_start + 1, range.end) {
                                normalize_identifier_into(
                                    &cell_label(self.table, &source[call.clone()]),
                                    &mut self.reference_key,
                                );
                                let found = definitions.find_footnote(&self.reference_key);
                                // With unbound references, every call that a footnote definition
                                // could bind is one, whatever the definitions: one whose
                                // identifier, which drops the whitespace at the label's ends, is
                                // not empty and holds none, as a footnote definition's label holds
                                // none (`footnote_prefix`). One with whitespace inside is a
                                // reference, which a definition can bind.
                                let calls = if self.unbound_references {
                                    identifies(&self.reference_key)
                                } else {
                                    found.is_some()
                                };
                                if calls {
                                    // As in cmark-gfm, a footnote call is read only where no link
                                    // forms after its `]`: an inline link or a full reference
                                    // that binds, its label read as the `]` reads it, in a cell
                                    // too, makes the brackets a link's text, `^n` in `[^n][ab]`
                                    // (#373). The `]` reads it again.
                                    let more = fragments.peek().is_some();
                                    let link = match bytes.get(end) {
                                        Some(b'(') => match resource(bytes, end, range.end) {
                                            Some(_) => true,
                                            None if more => return false,
                                            None => false,
                                        },
                                        Some(b'[')
                                            if REFERENCES && bytes.get(end + 1) != Some(&b']') =>
                                        {
                                            match label(bytes, end, range.end) {
                                                // With unbound references, a full reference forms
                                                // whatever its label, but for a call's
                                                // (`call_label`).
                                                Ok((_, label)) if self.unbound_references => {
                                                    !self.call_label(source, label)
                                                }
                                                Ok((_, label)) => {
                                                    normalize_reference_identifier_into(
                                                        &cell_label(self.table, &source[label]),
                                                        &mut self.reference_key,
                                                    );
                                                    definitions.find(&self.reference_key).is_some()
                                                }
                                                Err(_) if more => return false,
                                                Err(_) => false,
                                            }
                                        }
                                        _ => false,
                                    };
                                    if !link {
                                        if image {
                                            self.append(at, at + 1, Kind::Text);
                                        }
                                        let node = self.append(
                                            footnote_start,
                                            end,
                                            found.map_or(Kind::UnboundFootnote, Kind::Footnote),
                                        );
                                        if found.is_none() && self.targets != Targets::Names {
                                            self.unbound_text.push((node, node));
                                        }
                                        // An unbound call's text is built from its label.
                                        if self.targets != Targets::Destinations || found.is_none()
                                        {
                                            self.labels.push((node, call, ReferenceKind::Shortcut));
                                        }
                                        at = end;
                                        self.deactivate::<EXTENSIONS>();
                                        continue;
                                    }
                                }
                            } else if fragments.peek().is_some() {
                                return false;
                            }
                        }
                        if image && (footnote || bytes.get(at + 1) != Some(&b'[')) {
                            at += 1;
                            at += markers.find(&bytes[at..range.end]);
                            self.append(start, at, Kind::Text);
                            continue;
                        }
                        at += 1 + usize::from(image);
                        let node = self.append(start, at, Kind::Text);
                        if REFERENCES {
                            if let Some(parent) = self.brackets.last_mut() {
                                // An unescaped nested bracket cannot occur in a definition label. Mark its parent now instead of rescanning nested labels at every close.
                                parent.label = false;
                            }
                        }
                        self.brackets.push(Bracket {
                            node,
                            delimiters: self.delimiters.len(),
                            image,
                            label: true,
                        });
                        self.link_openers += usize::from(!image);
                    }
                    b']' => {
                        at += 1;
                        let Some(bracket) = self.brackets.pop() else {
                            self.append(start, at, Kind::Text);
                            continue;
                        };
                        if !bracket.image && bracket.node < self.link_bottom {
                            self.append(start, at, Kind::Text);
                            continue;
                        }
                        self.link_openers -= usize::from(!bracket.image);
                        let tag = if bracket.image {
                            TagKind::Image
                        } else {
                            TagKind::Link
                        };
                        let mut resolved = None;
                        if bytes.get(at) == Some(&b'(') {
                            if let Some((end, link)) = resource(bytes, at, range.end) {
                                let index = self.links.len();
                                self.links.push(link);
                                resolved = Some((end, Kind::Start(tag, index)));
                            } else if fragments.peek().is_some() {
                                return false;
                            }
                        }
                        if resolved.is_none()
                            && REFERENCES
                            && (self.unbound_references || !definitions.is_empty())
                        {
                            let label_start =
                                self.nodes[bracket.node].start + 1 + usize::from(bracket.image);
                            let mut reference = bracket.label.then_some((
                                at,
                                label_start..start,
                                ReferenceKind::Shortcut,
                            ));
                            if bytes.get(at) == Some(&b'[') {
                                if bytes.get(at + 1) == Some(&b']') {
                                    reference = bracket.label.then_some((
                                        at + 2,
                                        label_start..start,
                                        ReferenceKind::Collapsed,
                                    ));
                                } else {
                                    match label(bytes, at, range.end) {
                                        // With unbound references and footnotes, a label that is
                                        // a call's makes no full reference, so the brackets before
                                        // it are text, as no shortcut is followed by a label
                                        // (`call_label`).
                                        Ok((_, label))
                                            if self.unbound_references
                                                && EXTENSIONS
                                                && options.footnote
                                                && self.call_label(source, label.clone()) =>
                                        {
                                            reference = None;
                                        }
                                        Ok((end, label)) => {
                                            reference = Some((end, label, ReferenceKind::Full));
                                        }
                                        Err(_) if fragments.peek().is_some() => return false,
                                        // Brackets of only whitespace are read as `[]`, as
                                        // in cmark-gfm, which trims a label before it finds it
                                        // empty: `[r][ ]` is a collapsed reference.
                                        Err(NoLabel::Blank(end)) => {
                                            reference = bracket.label.then_some((
                                                end,
                                                label_start..start,
                                                ReferenceKind::Collapsed,
                                            ));
                                        }
                                        // A `[` that starts no label leaves the shortcut
                                        // reference before it, as in cmark-gfm (#299).
                                        Err(NoLabel::Other) => {}
                                    }
                                }
                            }
                            if let Some((end, label, form)) = reference {
                                if label.start < range.start {
                                    return false;
                                }
                                normalize_reference_identifier_into(
                                    &cell_label(self.table, &source[label.clone()]),
                                    &mut self.reference_key,
                                );
                                resolved = definitions
                                    .find(&self.reference_key)
                                    .map(|index| (end, Kind::Reference(tag, index)));
                                // With unbound references, a label as CommonMark reads one, neither
                                // blank nor too long, which a full reference's was read as, is a
                                // reference, bound or not.
                                let unbound = resolved.is_none()
                                    && self.unbound_references
                                    && (form == ReferenceKind::Full
                                        || readable(bytes, label.clone(), range.end));
                                if unbound {
                                    resolved = Some((end, Kind::Unbound(tag)));
                                }
                                // The text of an unbound full reference is built from its label.
                                if resolved.is_some()
                                    && (self.targets != Targets::Destinations
                                        || unbound && form == ReferenceKind::Full)
                                {
                                    self.labels.push((bracket.node, label, form));
                                }
                            }
                        }
                        if let Some((end, kind)) = resolved {
                            // An inline link or image formed while nothing waits, or a bound
                            // reference that no pending link opener can hold, forms as it does
                            // without the option, but that a reference deactivates nothing.
                            let inline = matches!(kind, Kind::Start(..));
                            if self.unbound_references
                                && (!self.deferred.is_empty()
                                    || !inline
                                        && (self.link_openers > 0
                                            || matches!(kind, Kind::Unbound(_))))
                            {
                                self.shape::<EXTENSIONS>(source, &bracket, kind, start..end);
                                at = end;
                                continue;
                            }
                            self.attention::<EXTENSIONS>(bracket.delimiters);
                            self.nodes[bracket.node].kind = kind;
                            self.nodes[bracket.node].end = end;
                            self.append(end, end, Kind::End(tag));
                            at = end;
                            if !bracket.image && (inline || !self.unbound_references) {
                                // Earlier link openers cannot contain a link. A monotone node boundary invalidates them without walking a deeply nested bracket stack.
                                self.deactivate::<EXTENSIONS>();
                            }
                            continue;
                        }
                        self.append(start, at, Kind::Text);
                        // The last link opener that could hold the references that wait is
                        // gone, so they are references.
                        if self.link_openers == 0 && !self.deferred.is_empty() {
                            self.settle::<EXTENSIONS>();
                        }
                    }
                    _ => {
                        if EXTENSIONS && bytes[at] == b'@' {
                            saw_email = true;
                        }
                        at += 1;
                        at += markers.find(&bytes[at..range.end]);
                        self.append(start, at, Kind::Text);
                    }
                }
            }
        }
        // The references that still wait are in no link: their link openers never closed.
        if !self.deferred.is_empty() {
            self.settle::<EXTENSIONS>();
        }
        self.attention::<EXTENSIONS>(0);
        if EXTENSIONS && options.autolink_literal && saw_email {
            self.resolve_email(source);
        }
        if !self.unbound_text.is_empty() {
            self.plain_unbound(bytes);
        }
        self.labels.sort_unstable_by_key(|&(node, ..)| node);
        self.next_label = 0;
        self.cursor = self.nodes[0].next;
        true
    }
    /// Remove a language prefix from contiguous text candidates. Literal-link
    /// marker scanning may have split the prefix without changing its bytes.
    fn trim_text_suffix(&mut self, start: usize) {
        let mut cursor = self.last;
        // A language token consists only of ordinary text and unresolved `_`,
        // `.` and `:` candidates. Syntax that would have resolved these nodes
        // cannot occur within the accepted token alphabet.
        while self.nodes[cursor].start > start {
            self.nodes[cursor].end = self.nodes[cursor].start;
            cursor = self.nodes[cursor].previous;
        }
        self.nodes[cursor].end = start;
    }

    /// Email syntax is resolved after attention so unmatched underscores remain part of an
    /// address, while links bound each run, and escapes, from their backslashes, and character
    /// references are part of it, as cmark-gfm reads them before it looks (#360). As in cmark-gfm,
    /// which looks for emails in the text of the finished tree, none forms in link text, and,
    /// unlike URL literals, a pending opener that no `]` closes does not stop one. cmark-gfm also
    /// looks in image text, which its HTML never shows as a link; none forms there either, so that
    /// image text, like link text, holds no literal and the writer need not escape it. cmark-gfm
    /// marks link text with a flag that an autolink nested in it clears, so GitHub links `d@e.fg`
    /// in `[<a@b.cd> d@e.fg](u)`; the depth counted here does not drop, so that is text.
    fn resolve_email(&mut self, source: &str) {
        let mut cursor = self.nodes[0].next;
        let mut links = 0usize;
        while cursor != 0 {
            let node = self.nodes[cursor];
            match node.kind {
                Kind::Start(TagKind::Link | TagKind::Image, _)
                | Kind::Reference(TagKind::Link | TagKind::Image, _)
                | Kind::Unbound(TagKind::Link | TagKind::Image) => links += 1,
                // An unbound reference's text is link text too, though it renders as text.
                Kind::End(TagKind::Link | TagKind::Image) | Kind::UnboundEnd(_) => links -= 1,
                // An autolink's text and end follow it.
                Kind::AngleLink(_) | Kind::Autolink(_) => {
                    cursor = self.nodes[self.nodes[node.next].next].next;
                    continue;
                }
                Kind::Text | Kind::EscapedText | Kind::NamedEntity(_) | Kind::NumericEntity(_)
                    if links == 0 && node.start < node.end =>
                {
                    let bytes = source.as_bytes();
                    // An escape is part of the run, from its backslash, and so is a character
                    // reference, as cmark-gfm looks for emails in the text after them (#360).
                    let run_start =
                        node.start - usize::from(matches!(node.kind, Kind::EscapedText));
                    let mut end = node.end;
                    let mut next = node.next;
                    while next != 0 {
                        let piece = self.nodes[next];
                        let continues = match piece.kind {
                            Kind::Text | Kind::NamedEntity(_) | Kind::NumericEntity(_) => {
                                piece.start == end
                            }
                            Kind::EscapedText => piece.start == end + 1 && bytes[end] == b'\\',
                            _ => false,
                        };
                        if !continues {
                            break;
                        }
                        end = piece.end;
                        next = piece.next;
                    }
                    // The run's pieces are replaced by its text and emails once one is found.
                    let mut tail = None;
                    let mut written = run_start;
                    let mut at = run_start;
                    // An `@` is one, or a character reference to one.
                    while let Some(offset) = memchr::memchr2(b'@', b'&', &bytes[at..end]) {
                        let marker = at + offset;
                        let Some(found) = autolink::email(source, written, marker, end) else {
                            at = marker + 1;
                            continue;
                        };
                        let previous = *tail.get_or_insert_with(|| {
                            let previous = node.previous;
                            self.nodes[previous].next = next;
                            if next == 0 {
                                self.last = previous;
                            } else {
                                self.nodes[next].previous = previous;
                            }
                            previous
                        });
                        let previous = self.insert_text(source, previous, written..found.start);
                        let open = self.insert_after(
                            previous,
                            found.start,
                            found.end,
                            Kind::Autolink(found.prefix),
                        );
                        let kind = if memchr::memchr2(b'\\', b'&', &bytes[found.start..found.end])
                            .is_some()
                        {
                            Kind::EmailText
                        } else {
                            Kind::Text
                        };
                        let text = self.insert_after(open, found.start, found.end, kind);
                        tail = Some(self.insert_after(
                            text,
                            found.end,
                            found.end,
                            Kind::End(TagKind::Link),
                        ));
                        written = found.end;
                        at = found.end;
                    }
                    if let Some(previous) = tail {
                        self.insert_text(source, previous, written..end);
                    }
                    cursor = next;
                    continue;
                }
                _ => {}
            }
            cursor = node.next;
        }
    }

    #[inline]
    fn source_range(&self, range: Range<usize>) -> Range<usize> {
        if self.normalized {
            self.mapped_source_range(range)
        } else {
            range
        }
    }

    #[inline(never)]
    fn mapped_source_range(&self, range: Range<usize>) -> Range<usize> {
        let start_segment = self
            .segments
            .partition_point(|segment| segment.logical.end <= range.start);
        let end_segment = self
            .segments
            .partition_point(|segment| segment.logical.end < range.end);
        let start = self.segments.get(start_segment).map_or_else(
            || self.segments.last().map_or(0, |segment| segment.source.end),
            |segment| {
                segment.source.start
                    + (range.start - segment.logical.start).min(segment.source.len())
            },
        );
        let end = self.segments.get(end_segment).map_or(start, |segment| {
            segment.source.start + (range.end - segment.logical.start).min(segment.source.len())
        });
        start..end.max(start)
    }

    #[inline]
    fn text(&self, source: &str, range: Range<usize>) -> Text<'static> {
        if self.normalized {
            self.mapped_text(source, range)
        } else {
            Text::Source(range)
        }
    }

    #[inline(never)]
    fn mapped_text(&self, source: &str, range: Range<usize>) -> Text<'static> {
        let mapped = self.mapped_source_range(range.clone());
        if mapped.len() == range.len() {
            return Text::Source(mapped);
        }
        let mut value = String::with_capacity(range.len());
        crate::util::line_ending::push_normalized(&mut value, &source[range]);
        Text::from(value)
    }

    fn decoded(&self, source: &str, range: Range<usize>) -> Text<'static> {
        match decode_string(source, range) {
            Text::Source(range) => self.text(source, range),
            value => value,
        }
    }

    /// The value of `range` of an autolink or inline HTML in a table cell, where it holds `\|`,
    /// with the backslash of each taken out, as cmark-gfm takes it out of a cell before it reads
    /// the cell's inline content, or `None` where it is not in a cell or holds none (#477).
    fn unpiped(&self, source: &str, range: Range<usize>) -> Option<String> {
        if !self.table {
            return None;
        }
        let bytes = unpiped(&source.as_bytes()[range])?;
        Some(String::from_utf8(bytes.collect()).expect("only ASCII backslashes are taken out"))
    }

    fn html_text(&self, source: &str, range: Range<usize>) -> Text<'static> {
        // In a cell, which holds no line ending, HTML reads `\\|` as `|`, as cmark-gfm takes the
        // backslash out of the cell before it reads HTML in it (#477).
        if let Some(value) = self.unpiped(source, range.clone()) {
            return Text::from(value);
        }
        match decode_unpadded(source, range, false) {
            Text::Source(range) => self.text(source, range),
            value => value,
        }
    }

    fn title(&self, source: &str, range: Range<usize>) -> Text<'static> {
        match decode_unpadded(source, range, true) {
            Text::Source(range) => self.text(source, range),
            value => value,
        }
    }

    #[inline]
    fn raw_text(&self, source: &str, mut range: Range<usize>) -> Text<'static> {
        let bytes = source.as_bytes();
        let needs_normalization = memchr::memchr2(b'\r', b'\n', &bytes[range.clone()]).is_some()
            || (self.table && source[range.clone()].contains("\\|"));
        if needs_normalization {
            return self.normalized_raw_text(source, range);
        }
        let value = &source[range.clone()];
        if value.starts_with(' ') && value.ends_with(' ') && value.bytes().any(|byte| byte != b' ')
        {
            range.start += 1;
            range.end -= 1;
        }
        self.text(source, range)
    }

    fn normalized_raw_text(&self, source: &str, range: Range<usize>) -> Text<'static> {
        let bytes = source.as_bytes();
        let mut value = String::with_capacity(range.len());
        let mut at = range.start;
        let mut start = at;
        while at < range.end {
            let replacement = match bytes[at] {
                b'\r' | b'\n' => Some(" "),
                b'\\' if self.table && bytes.get(at + 1) == Some(&b'|') => Some(""),
                _ => None,
            };
            if let Some(replacement) = replacement {
                value.push_str(&source[start..at]);
                value.push_str(replacement);
                let line_ending = matches!(bytes[at], b'\r' | b'\n');
                if bytes[at] == b'\r' && bytes.get(at + 1) == Some(&b'\n') {
                    at += 1;
                }
                at += 1;
                // As CommonMark strips each paragraph line's leading spaces and tabs before
                // inline parsing, the padding after a line ending is no part of the code (#402).
                while line_ending && at < range.end && matches!(bytes[at], b' ' | b'\t') {
                    at += 1;
                }
                start = at;
            } else {
                at += 1;
            }
        }
        value.push_str(&source[start..range.end]);
        if value.starts_with(' ') && value.ends_with(' ') && value.bytes().any(|byte| byte != b' ')
        {
            value.pop();
            value.remove(0);
        }
        Text::from(value)
    }

    // Paired mixed-document benchmarks justify inlining this event boundary.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    pub(crate) fn next(
        &mut self,
        source: &str,
        definitions: &Definitions<'_>,
    ) -> Option<Event<'static>> {
        // Labels are read as values of the document's source.
        let document = source;
        let source = if self.normalized {
            &self.logical
        } else {
            source
        };
        while self.cursor != 0 {
            let index = self.cursor;
            let mut node = self.nodes[index];
            self.cursor = node.next;
            let kind = match node.kind {
                Kind::Text | Kind::EscapedText if node.start == node.end => continue,
                Kind::Text | Kind::EscapedText => {
                    // Candidate bytes that stayed literal leave ordinary text in several pieces. Pieces that continue each other in the source form one event, so text is split only where its value is not one source slice: at escapes and character references.
                    while self.cursor != 0 {
                        let next = self.nodes[self.cursor];
                        if !matches!(next.kind, Kind::Text | Kind::EscapedText)
                            || (next.start != node.end && next.start != next.end)
                        {
                            break;
                        }
                        // An empty piece writes nothing, wherever it sits.
                        if next.start != next.end {
                            node.end = next.end;
                        }
                        self.cursor = next.next;
                    }
                    EventKind::Text(self.text(source, node.start..node.end))
                }
                Kind::Footnote(footnote) => EventKind::FootnoteReference {
                    identifier: Text::from(definitions.footnote_key(footnote).to_string()),
                    label: if self.targets == Targets::Destinations {
                        None
                    } else {
                        let at = label_slot(&self.labels, &mut self.next_label, index);
                        Some(self.read_label(source, at).1)
                    },
                },
                // A call that nothing binds, to a document, and otherwise as its text.
                Kind::UnboundFootnote => {
                    let at = label_slot(&self.labels, &mut self.next_label, index);
                    let label = self.read_label(source, at).1;
                    let value = label.resolve(document).expect("labels are source-valid");
                    if self.targets == Targets::Names {
                        let mut identifier = String::new();
                        normalize_identifier_into(value, &mut identifier);
                        EventKind::FootnoteReference {
                            identifier: Text::from(identifier),
                            label: Some(label),
                        }
                    } else {
                        EventKind::Text(Text::from(crate::bindings::unbound_footnote_text(value)))
                    }
                }
                Kind::Unbound(tag) if self.targets == Targets::Names => {
                    let at = label_slot(&self.labels, &mut self.next_label, index);
                    let (kind, label) = self.read_label(source, at);
                    let target =
                        Target::Reference(alloc::boxed::Box::new(crate::stream::Reference {
                            kind,
                            label,
                        }));
                    EventKind::Start(if tag == TagKind::Link {
                        Tag::Link(target)
                    } else {
                        Tag::Image(target)
                    })
                }
                Kind::Unbound(_) => EventKind::Text(self.text(source, node.start..node.end)),
                // The rest of an unbound reference after its text, as a document writes it: from
                // the label for a full reference, and `][]` for a collapsed one whose brackets
                // hold whitespace. A shortcut's `]` and any other `][]` are plain text already
                // (`plain_unbound`).
                Kind::UnboundEnd(opener) => match self
                    .labels
                    .binary_search_by_key(&opener, |&(node, ..)| node)
                {
                    Ok(at) if self.labels[at].2 == ReferenceKind::Full => {
                        let (kind, label) = self.read_label(source, at);
                        let image =
                            matches!(self.nodes[opener].kind, Kind::Unbound(TagKind::Image));
                        let value = label.resolve(document).expect("labels are source-valid");
                        EventKind::Text(Text::from(
                            crate::bindings::unbound_text(kind, value, image).1,
                        ))
                    }
                    _ => EventKind::Text(Text::Literal("][]")),
                },
                Kind::NamedEntity(index) => EventKind::Text(Text::Literal(
                    crate::util::constant::CHARACTER_REFERENCES[index].1,
                )),
                Kind::NumericEntity(character) => {
                    EventKind::Text(Text::from(String::from(character)))
                }
                // In a container paragraph, the source's LF where the line ends with one, as the
                // logical buffer maps it, and otherwise LF, as each line ending is stored.
                Kind::LineEnding => EventKind::Text(if self.normalized {
                    let mapped = self.mapped_source_range(node.start..node.end);
                    if document.as_bytes()[mapped.start..mapped.end] == *b"\n" {
                        Text::Source(mapped)
                    } else {
                        Text::Literal("\n")
                    }
                } else {
                    Text::Literal("\n")
                }),
                Kind::HardBreak => EventKind::HardBreak,
                Kind::Task => continue,
                // An email's escapes and character references are decoded (#360).
                Kind::EmailText => EventKind::Text(self.decoded(source, node.start..node.end)),
                Kind::Autolink(prefix) => {
                    let prefix = prefix.as_str();
                    EventKind::Start(Tag::Link(Target::Resource {
                        // An email that holds escapes or character references, whose text is so
                        // marked, is decoded, as a URL's or `www.` literal's never is. It is
                        // decoded in the text that the node's offsets index, which is the logical
                        // text where lines run across container prefixes: `decoded` maps a range
                        // that needs no decoding back to the source, as an event's value, which
                        // this text does not index (#506).
                        destination: if matches!(self.nodes[node.next].kind, Kind::EmailText) {
                            let decoded = decode_string(source, node.start..node.end);
                            Text::from(alloc::format!(
                                "{prefix}{}",
                                decoded.resolve(source).expect("decoded text is valid")
                            ))
                        } else if let Some(value) = self.unpiped(source, node.start..node.end) {
                            // In a cell, `\\|` is read as `|` (#477).
                            Text::from(alloc::format!("{prefix}{value}"))
                        } else if prefix.is_empty() {
                            self.text(source, node.start..node.end)
                        } else {
                            Text::from(alloc::format!("{prefix}{}", &source[node.start..node.end]))
                        },
                        title: None,
                    }))
                }
                Kind::Html => EventKind::Html {
                    value: self.html_text(source, node.start..node.end),
                    block: false,
                },
                Kind::AngleLink(email) => EventKind::Start(Tag::Link(Target::Resource {
                    destination: match self.unpiped(source, node.start + 1..node.end - 1) {
                        Some(value) if email => Text::from(alloc::format!("mailto:{value}")),
                        Some(value) => Text::from(value),
                        None if email => Text::from(alloc::format!(
                            "mailto:{}",
                            &source[node.start + 1..node.end - 1]
                        )),
                        None => self.text(source, node.start + 1..node.end - 1),
                    },
                    title: None,
                })),
                Kind::Unpiped => EventKind::Text(Text::from(
                    self.unpiped(source, node.start..node.end)
                        .expect("unpiped text holds `\\|`"),
                )),
                Kind::Code(_) | Kind::CodeInfo(_) => {
                    let (count, start, language) = match node.kind {
                        Kind::CodeInfo(index) => {
                            let info = &self.code_info[index];
                            (
                                info.count,
                                info.language.end + 1,
                                Some(self.text(source, info.language.clone())),
                            )
                        }
                        Kind::Code(count) => (count, node.start, None),
                        _ => unreachable!("raw inline candidates have raw metadata"),
                    };
                    let value = self.raw_text(source, start + count..node.end - count);
                    EventKind::Code { value, language }
                }
                Kind::Start(tag, index) => EventKind::Start(match tag {
                    TagKind::Emphasis => Tag::Emphasis,
                    TagKind::Strong => Tag::Strong,
                    TagKind::Delete => Tag::Delete,
                    TagKind::Link | TagKind::Image => {
                        let link = &self.links[index];
                        let destination = self.decoded(source, link.destination.clone());
                        let title = link.title.clone().map(|range| self.title(source, range));
                        let target = Target::Resource { destination, title };
                        if tag == TagKind::Link {
                            Tag::Link(target)
                        } else {
                            Tag::Image(target)
                        }
                    }
                    _ => unreachable!("inline candidates open only inline containers"),
                }),
                Kind::End(tag) => EventKind::End(tag),
                Kind::Reference(tag, definition) => {
                    let definition = definitions.entry(definition);
                    let destination = || definition.destination.clone();
                    let title = || definition.title.clone();
                    // A consumer that leaves out labels, the HTML renderer, takes the destination
                    // alone, and a document the name alone.
                    let target = if self.targets == Targets::Destinations {
                        Target::Resource {
                            destination: destination(),
                            title: title(),
                        }
                    } else if self.targets == Targets::Names {
                        let at = label_slot(&self.labels, &mut self.next_label, index);
                        let (kind, label) = self.read_label(source, at);
                        Target::Reference(alloc::boxed::Box::new(crate::stream::Reference {
                            kind,
                            label,
                        }))
                    } else {
                        let at = label_slot(&self.labels, &mut self.next_label, index);
                        let (kind, label) = self.read_label(source, at);
                        Target::Resolved(alloc::boxed::Box::new(crate::stream::Resolved {
                            reference: crate::stream::Reference { kind, label },
                            destination: destination(),
                            title: title(),
                        }))
                    };
                    EventKind::Start(if tag == TagKind::Link {
                        Tag::Link(target)
                    } else {
                        Tag::Image(target)
                    })
                }
            };
            let span = self.source_range(node.start..node.end);
            return Some(Event { kind, span });
        }
        None
    }

    /// The form and label at `at` in `labels` ([`label_slot`]), as the parser read it: in a
    /// container, without the prefixes of the lines it continues on, which its source holds.
    fn read_label(&self, source: &str, at: usize) -> (ReferenceKind, Text<'static>) {
        let (_, label, kind) = &self.labels[at];
        (*kind, self.label_text(source, label.clone()))
    }

    // A label keeps the spaces at the start of the lines it continues on, so the columns of a tab
    // that a container prefix only partly consumed are written into it as spaces, as the line
    // means them: `> [x][a` and `>\t  b]` hold the label `a`, a line ending and four spaces.
    fn label_text(&self, source: &str, range: Range<usize>) -> Text<'static> {
        if let Cow::Owned(value) = cell_label(self.table, &source[range.clone()]) {
            return Text::from(value);
        }
        if self.normalized {
            let first = self
                .segments
                .partition_point(|segment| segment.logical.end <= range.start);
            let lines = self.segments[first..]
                .iter()
                .take_while(|segment| segment.logical.start < range.end)
                .filter(|segment| segment.spaces > 0 && segment.logical.start > range.start);
            if lines.clone().next().is_some() {
                let mut value = String::with_capacity(range.len() + 3);
                let mut at = range.start;
                for segment in lines {
                    crate::util::line_ending::push_normalized(
                        &mut value,
                        &source[at..segment.logical.start],
                    );
                    value.push_str(&"   "[..segment.spaces]);
                    at = segment.logical.start;
                }
                crate::util::line_ending::push_normalized(&mut value, &source[at..range.end]);
                return Text::from(value);
            }
        }
        self.text(source, range)
    }
}

/// A label as the parser reads it, in a table cell when `table`: there `\|` is a pipe, as
/// cmark-gfm takes the backslash before each pipe out of a cell before it reads the cell, so
/// `[x][a\|b]` in a cell refers to the definition `[a|b]`, and its label is `a|b` (#209). A label
/// in a cell is on one line, so this needs none of `label_text`'s work for continuation lines.
fn cell_label(table: bool, label: &str) -> Cow<'_, str> {
    if table && label.contains("\\|") {
        Cow::Owned(label.replace("\\|", "|"))
    } else {
        Cow::Borrowed(label)
    }
}

/// Whether `identifier`, a footnote call's label normalized, which drops the whitespace at its
/// ends, is one that a footnote definition's label could give, as every call is with
/// `ParseOptions::unbound_references`: one that holds something and no whitespace, as a footnote
/// definition's label never holds any.
pub(crate) fn identifies(identifier: &str) -> bool {
    !identifier.is_empty() && !identifier.contains(' ')
}

/// Where in `labels`, sorted by node, the label of reference or footnote call node `index` is:
/// the one after the label read last, `next`, found at once, as events are pulled in the order
/// the nodes of references and footnote calls are made, and otherwise by a search, so that a
/// block of many labels takes time linear in them (#212). `next` then follows it. The fields are
/// passed apart from the parser, as the text an event is read from may borrow another of them.
fn label_slot(
    labels: &[(usize, Range<usize>, ReferenceKind)],
    next: &mut usize,
    index: usize,
) -> usize {
    let at = if labels.get(*next).is_some_and(|&(node, ..)| node == index) {
        *next
    } else {
        labels
            .binary_search_by_key(&index, |&(node, ..)| node)
            .expect("every reference and footnote call has its label")
    };
    *next = at + 1;
    at
}

/// Where a title in parentheses that starts at `begin` stops: at the first `(` or `)` at or after
/// it that no backslash escapes, before `end`, the end of the fragment, or at `end`. It ends there
/// at a `)`, and is no title at a `(`, as the `CommonMark` spec has it, so `[a](u (b(c)))` is
/// text, as it is on GitHub and as a definition reads it (#436). A title starts after a `(` that
/// no backslash escapes, so each title met later in the fragment starts after the point where an
/// earlier one stopped, and the scans for them do not overlap: reading them all takes time linear
/// in the fragment, where scanning on to the next `)` was quadratic in its unclosed titles (#431).
fn title_stop(bytes: &[u8], begin: usize, end: usize) -> usize {
    let mut at = begin;
    while at < end && !matches!(bytes[at], b'(' | b')') {
        if bytes[at] == b'\\' && at + 1 < end && bytes[at + 1].is_ascii_punctuation() {
            at += 1;
        }
        at += 1;
    }
    at
}

fn resource(bytes: &[u8], start: usize, end: usize) -> Option<(usize, Link)> {
    let mut at = start + 1;
    while at < end && matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n') {
        at += 1;
    }
    let destination;
    if bytes.get(at) == Some(&b'<') {
        at += 1;
        let begin = at;
        while at < end && bytes[at] != b'>' {
            if matches!(bytes[at], b'<' | b'\r' | b'\n') {
                return None;
            }
            if bytes[at] == b'\\' && at + 1 < end && bytes[at + 1].is_ascii_punctuation() {
                at += 1;
            }
            at += 1;
        }
        if at == end {
            return None;
        }
        destination = begin..at;
        at += 1;
    } else {
        let begin = at;
        let mut depth = 0;
        loop {
            at += DESTINATION_MARKERS.find(&bytes[at..end]);
            if at == end || bytes[at].is_ascii_whitespace() {
                break;
            }
            match bytes[at] {
                b'\\' if at + 1 < end && bytes[at + 1].is_ascii_punctuation() => {
                    at += 1;
                }
                b'(' => {
                    depth += 1;
                    if depth > 32 {
                        return None;
                    }
                }
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                b'\x01'..=b'\x1f' | b'\x7f' => return None,
                _ => {}
            }
            at += 1;
        }
        if depth != 0 {
            return None;
        }
        destination = begin..at;
    }
    let whitespace = at;
    while at < end && matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n') {
        at += 1;
    }
    let mut title = None;
    if at > whitespace && at < end && matches!(bytes[at], b'\'' | b'"' | b'(') {
        let marker = bytes[at];
        at += 1;
        let begin = at;
        if marker == b'(' {
            at = title_stop(bytes, begin, end);
            // An unescaped `(` makes it no title, so no link (#436).
            if at < end && bytes[at] == b'(' {
                return None;
            }
        } else {
            // A quoted title ends at the next quote of its kind, which a later title that it
            // would scan past opens, so this is linear without remembering it.
            while at < end && bytes[at] != marker {
                if bytes[at] == b'\\' && at + 1 < end && bytes[at + 1].is_ascii_punctuation() {
                    at += 1;
                }
                at += 1;
            }
        }
        if at == end {
            return None;
        }
        title = (begin < at).then_some(begin..at);
        at += 1;
        while at < end && matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n') {
            at += 1;
        }
    }
    if at < end && bytes[at] == b')' {
        Some((at + 1, Link { destination, title }))
    } else {
        None
    }
}

/// Keep angle recognition shared across the compact parser's inline configurations.
#[inline(never)]
fn angle(
    bytes: &[u8],
    start: usize,
    limit: usize,
    options: &crate::ParseOptions,
    table: bool,
    unclosed: &mut Unclosed,
) -> Option<(usize, Kind)> {
    let inside = &bytes[start + 1..limit];
    // In a table cell, an autolink is read as cmark-gfm reads it, from the cell's content with the
    // backslash of each `\|` taken out, so `<a\|b@c.d>` there is an email (#477). The bytes are
    // taken out as they are read, as the rest of the cell may be long and hold many a `<`.
    let found = if table {
        crate::util::autolink::recognize(unpiped_bytes(inside))
            .map(|(length, email)| (piped_length(inside, length), email))
    } else {
        crate::util::autolink::recognize(inside.iter().copied())
    };
    if let Some((length, email)) = found {
        return Some((start + 1 + length, Kind::AngleLink(email)));
    }
    let end = unclosed.scan(bytes, start, limit, options.html_tag_namespaces)?;
    Some((end, Kind::Html))
}

/// [`unpiped_bytes`] of `bytes`, or `None` where `bytes` hold no `\|`.
fn unpiped(bytes: &[u8]) -> Option<impl Iterator<Item = u8> + Clone + '_> {
    memchr::memmem::find(bytes, b"\\|")?;
    Some(unpiped_bytes(bytes))
}

/// The bytes of `bytes` with the backslash of each `\|` taken out, as cmark-gfm takes it out of a
/// table cell before it reads the cell's inline content, whatever is before it (#209, #477), each
/// read as it is taken.
fn unpiped_bytes(bytes: &[u8]) -> impl Iterator<Item = u8> + Clone + '_ {
    bytes
        .iter()
        .enumerate()
        .filter(move |&(at, &byte)| !(byte == b'\\' && bytes.get(at + 1) == Some(&b'|')))
        .map(|(_, &byte)| byte)
}

/// How many bytes of `bytes` the first `length` bytes of `unpiped(bytes)` come from, which end
/// at a byte that is not a backslash taken out.
fn piped_length(bytes: &[u8], length: usize) -> usize {
    let mut taken = 0;
    let mut at = 0;
    while taken < length {
        if !(bytes[at] == b'\\' && bytes.get(at + 1) == Some(&b'|')) {
            taken += 1;
        }
        at += 1;
    }
    at
}

/// Whether a paragraph whose inline fragments are `fragments`, and whose first byte is `[`,
/// starts with a task marker, which is read as `scan` reads it, from the logical bytes of the
/// fragments, and whether it is checked.
pub(crate) fn task_checked(
    source: &str,
    fragments: impl Iterator<Item = Range<usize>>,
) -> Option<bool> {
    let bytes = source.as_bytes();
    // A marker and the byte after it are four bytes.
    let mut logical = [0; 4];
    let mut length = 0;
    for range in fragments {
        let take = range.len().min(logical.len() - length);
        logical[length..length + take].copy_from_slice(&bytes[range.start..range.start + take]);
        length += take;
        if length == logical.len() {
            break;
        }
    }
    // Fewer bytes than that are the whole paragraph.
    task_marker(&logical[..length], 0, length, length < logical.len()).map(|(_, checked)| checked)
}

/// The task marker at `start`, before `end`, which is the end of the paragraph when `last`: where
/// it ends, and whether it is checked.
fn task_marker(bytes: &[u8], start: usize, end: usize, last: bool) -> Option<(usize, bool)> {
    // As in cmark-gfm, the brackets hold a space, `x` or `X`, but no other whitespace.
    let value = *bytes.get(start + 1)?;
    if !matches!(value, b' ' | b'x' | b'X') {
        return None;
    }
    let close = start + 2;
    if bytes.get(close) != Some(&b']') || close >= end {
        return None;
    }
    // Whitespace, as the GFM spec defines it, which takes in a line tabulation and form feed,
    // as cmark-gfm does (#403), follows the marker, or the end of the paragraph, which makes an
    // empty task: `- [ ]`, as `- [ ] `, which the paragraph's trimming makes the same.
    let ends = close + 1 == end && last;
    if !ends
        && !bytes[..end]
            .get(close + 1)
            .is_some_and(|after| matches!(after, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c))
    {
        return None;
    }
    Some((close + 1, matches!(value, b'x' | b'X')))
}

/// Why [`label`] read no label.
enum NoLabel {
    /// Brackets that hold only spaces, tabs and line endings, which end before this offset.
    Blank(usize),
    /// No `]` before a `[`, a blank line or the end, or too much before it.
    Other,
}

/// Whether the text `text` of a shortcut or collapsed reference, whose `]` ends it, is a label as
/// `label` reads one: not blank, nor too long, and without unescaped brackets, as a footnote call
/// in it can hold. Text no longer than the limit and without NUL is never too long, as `label`
/// counts no more than its bytes but for a NUL (`label_byte_length`), so such text without brackets
/// needs only content.
fn readable(bytes: &[u8], text: Range<usize>, end: usize) -> bool {
    let value = &bytes[text.clone()];
    if value.len() <= crate::util::constant::LINK_LABEL_LENGTH_LIMIT
        && memchr::memchr3(b'[', b']', 0, value).is_none()
    {
        return value
            .iter()
            .any(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
    }
    matches!(label(bytes, text.start - 1, end), Ok((after, _)) if after == text.end + 1)
}

/// A label is at most 1,000 bytes long, counted as cmark-gfm counts them, as it is stored
/// (`label_byte_length`): each line ending is one, and the spaces and tabs that start the line
/// after it are none, as a paragraph's lines are read without them, so a tab is one, wherever it
/// is, and a NUL is three. On a lazy continuation line, cmark-gfm counts those spaces and tabs, and
/// here they are none all the same, as the stored label, which the count agrees with, cannot tell a
/// lazy line from another
/// ([`LINK_LABEL_LENGTH_LIMIT`](crate::util::constant::LINK_LABEL_LENGTH_LIMIT)).
fn label(bytes: &[u8], start: usize, end: usize) -> Result<(usize, Range<usize>), NoLabel> {
    let begin = start + 1;
    let mut at = begin;
    let mut length = 0;
    let mut content = false;
    while at < end && length <= crate::util::constant::LINK_LABEL_LENGTH_LIMIT {
        match bytes[at] {
            b']' => {
                return content
                    .then_some((at + 1, begin..at))
                    .ok_or(NoLabel::Blank(at + 1))
            }
            b'[' => return Err(NoLabel::Other),
            b'\r' | b'\n' => {
                at += 1 + usize::from(bytes[at] == b'\r' && bytes.get(at + 1) == Some(&b'\n'));
                while at < end && matches!(bytes[at], b' ' | b'\t') {
                    at += 1;
                }
                // Block regions never contain blank lines.
                if at == end {
                    return Err(NoLabel::Other);
                }
                length += 1;
                continue;
            }
            b'\\' if at + 1 < end && matches!(bytes[at + 1], b'[' | b'\\' | b']') => {
                length += 1;
                at += 1;
                content = true;
            }
            b' ' | b'\t' => {}
            _ => content = true,
        }
        length += crate::node_syntax::label_byte_length(bytes[at]);
        at += 1;
    }
    Err(NoLabel::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The quick reading of a shortcut's text as a label reads every text as `label` does: blank
    // ones, long ones, brackets, escaped or not, and line endings, which count one, with the
    // spaces after them none.
    #[test]
    fn readable_text_is_a_label_as_label_reads_one() {
        let long = "a".repeat(crate::util::constant::LINK_LABEL_LENGTH_LIMIT);
        let lines = "a\n   ".repeat(crate::util::constant::LINK_LABEL_LENGTH_LIMIT / 2);
        for text in [
            "a",
            " ",
            " \t\n ",
            "\\[",
            "a\\]b",
            "a[^n]",
            "[^n]",
            "a]b",
            long.as_str(),
            &(long.clone() + "a"),
            &(long.clone() + " "),
            &(lines.clone() + "b"),
            &"\0".repeat(333),
            &"\0".repeat(334),
            &("a".repeat(997) + "\0"),
            &("a".repeat(998) + "\0"),
        ] {
            let source = alloc::format!("[{text}]");
            let bytes = source.as_bytes();
            let text = 1..source.len() - 1;
            assert_eq!(
                readable(bytes, text.clone(), source.len()),
                matches!(label(bytes, 0, source.len()), Ok((after, _)) if after == source.len()),
                "{:?}",
                &source[text]
            );
        }
    }

    // The parser reads a label exactly where the label it stores fits (`label_fits`), which the
    // writer and the checks of a document's values ask: they count it in one unit, its bytes as
    // stored, so a NUL, stored as U+FFFD, is three, as cmark-gfm counts it, and a line ending one.
    #[test]
    fn a_label_is_read_where_its_stored_form_fits() {
        let limit = crate::util::constant::LINK_LABEL_LENGTH_LIMIT;
        for text in [
            "\0".repeat(333),
            "\0".repeat(334),
            "a".repeat(997) + "\0",
            "a".repeat(998) + "\0",
            "\0".repeat(332) + "ab",
            "\0".repeat(332) + "abc",
            "\u{e9}".repeat(500),
            "\u{e9}".repeat(500) + "a",
            "a".repeat(limit),
            "a".repeat(limit + 1),
            "\0\n   ".repeat(250),
            "\0\n   ".repeat(251),
            "\0".repeat(300) + "\r\n" + &"a".repeat(99),
            "\0".repeat(300) + "\r\n" + &"a".repeat(100),
        ] {
            let source = alloc::format!("[{text}]");
            let read = matches!(label(source.as_bytes(), 0, source.len()), Ok((after, _)) if after == source.len());
            let stored = text.replace('\0', "\u{FFFD}").replace("\r\n", "\n");
            assert_eq!(
                read,
                crate::node_syntax::label_fits(&stored),
                "{} bytes",
                text.len()
            );
        }
    }

    // Labels are read in the order their nodes are made, so each is the one after the last; one
    // read out of that order is found by a search all the same (#212).
    #[test]
    fn labels_read_out_of_order_are_found() {
        let parser = InlineParser {
            labels: alloc::vec![
                (2, 0..1, ReferenceKind::Shortcut),
                (5, 2..3, ReferenceKind::Full),
                (9, 4..5, ReferenceKind::Collapsed),
            ],
            ..InlineParser::default()
        };
        let source = "a b c";
        let mut next = 0;
        let mut read = |parser: &InlineParser, index| {
            let at = label_slot(&parser.labels, &mut next, index);
            let (kind, label) = parser.read_label(source, at);
            (
                kind,
                alloc::string::String::from(label.resolve(source).unwrap()),
            )
        };
        assert_eq!(read(&parser, 2), (ReferenceKind::Shortcut, "a".into()));
        assert_eq!(read(&parser, 9), (ReferenceKind::Collapsed, "c".into()));
        assert_eq!(read(&parser, 5), (ReferenceKind::Full, "b".into()));
        assert_eq!(read(&parser, 9), (ReferenceKind::Collapsed, "c".into()));
    }
}

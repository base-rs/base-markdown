// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Emit semantic events for Markdown that arrives in pieces.
use crate::block_parser::Preparation;
use crate::definitions::{Definitions, Seed};
use crate::event_parser::{Cursor, Resumed};
use crate::stream::{Event, EventKind, Tag, TagKind, Text};
use crate::ParseOptions;
use alloc::string::String;
use core::panic::AssertUnwindSafe;

// The documentation compares this parser with the one-shot parser.
#[cfg(doc)]
use crate::EventParser;

/// Parse Markdown that arrives in pieces, emitting the events of each document-level block once no later text can change them.
///
/// Push text as it arrives; each call returns the events of blocks that have become stable. Call [`IncrementalParser::finish`] at the end of the input to receive the remaining events. Events are the document's body events; the document start and end events are not emitted. Text values refer to byte ranges of the accumulated [`IncrementalParser::source`], exactly as [`EventParser`] events refer to its source.
///
/// ```
/// use base_markdown::stream::{EventKind, Tag};
/// use base_markdown::{IncrementalParser, ParseOptions};
///
/// let options = ParseOptions::gfm();
/// let mut parser = IncrementalParser::new(&options);
///
/// // An ATX heading is complete at the end of its line.
/// let events: Vec<_> = parser.push("# Title\nFirst para").collect();
/// assert!(matches!(events[0].kind, EventKind::Start(Tag::Heading(1))));
/// assert_eq!(parser.stable_offset(), 8);
///
/// // A paragraph remains open until a blank line or another block follows it.
/// assert_eq!(parser.push("graph.\n").count(), 0);
/// let events: Vec<_> = parser.push("\nSecond").collect();
/// assert!(events.iter().any(|event| matches!(event.kind, EventKind::Start(Tag::Paragraph { .. }))));
/// assert_eq!(&parser.source()[..parser.stable_offset()], "# Title\nFirst paragraph.\n");
///
/// // Finishing emits the rest of the document.
/// let rest: Vec<_> = parser.finish().collect();
/// assert!(matches!(rest.last().unwrap().kind, EventKind::End(_)));
/// ```
///
/// # Stability
///
/// The events emitted across all pushes and the final [`IncrementalParser::finish`] are the events that [`EventParser`] yields for the accumulated source, without the document start and end events, whose frontmatter is [`IncrementalParser::frontmatter`] instead, provided that no link reference or footnote call is resolved by a definition in a later document-level block. Stability is defined by block structure: a block is emitted when it and every block before it are closed and no appended text can reinterpret them. Emitted events are never retracted.
///
/// Reference resolution is scoped to make the output independent of how the text is divided. Inline content in a document-level block resolves against the definitions that begin before the end of that block, including definitions inside the block itself. A reference to a definition in a later document-level block remains literal text, whereas [`EventParser`] resolves forward references across the whole document.
///
/// Container contents are not emitted separately: a list is emitted once it ends, because its tightness depends on every item. Frontmatter holds back all output until its closing fence arrives, and is then [`IncrementalParser::frontmatter`].
pub struct IncrementalParser<'a> {
    source: String,
    options: &'a ParseOptions,
    // Owned definitions authored in the prepared lines.
    seed: Seed,
    // Block preparation of the complete lines, which resumes where it stopped.
    preparation: Preparation,
    // How many document-level blocks have been emitted; the separators after the last of them are not.
    emitted: usize,
    // The last block that a push emitted, whose delivery has not yet released the blocks before
    // it: the delivery does when it is dropped, and the next call when it was leaked.
    release: Option<usize>,
    // The end of the complete lines already prepared.
    complete: usize,
    stable: usize,
    finished: bool,
    // Whether the accumulated source has a CR or NUL, tracked per push so that preparation does not rescan the source.
    raw: bool,
    // The body of the document's frontmatter, once it has closed.
    frontmatter: Option<Text<'static>>,
}

impl core::fmt::Debug for IncrementalParser<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("IncrementalParser")
            .field("source", &self.source)
            .field("options", &self.options)
            .field("emitted", &self.emitted)
            .field("stable", &self.stable)
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

impl<'a> IncrementalParser<'a> {
    /// Create a parser for an empty document.
    pub fn new(options: &'a ParseOptions) -> Self {
        Self {
            source: String::new(),
            options,
            seed: Seed::default(),
            preparation: Preparation::new(),
            emitted: 0,
            release: None,
            complete: 0,
            stable: 0,
            finished: false,
            raw: false,
            frontmatter: None,
        }
    }

    /// The accumulated source, which emitted text values refer to.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The body of the document's frontmatter, without its fences, or `None` for a document
    /// without frontmatter. The closing fence alone does not show that the frontmatter is
    /// complete, so it is `None` until the next complete line after the closing fence has been
    /// pushed, or [`IncrementalParser::finish`] is called. It is the [`Tag::Document`]
    /// `frontmatter` that [`EventParser`] yields for the accumulated source.
    pub fn frontmatter(&self) -> Option<&str> {
        self.frontmatter.as_ref().map(|value| {
            value
                .resolve(&self.source)
                .expect("frontmatter is a value of the accumulated source")
        })
    }

    /// The byte offset where the last emitted block ends. Appended text cannot change the events of the source before this offset.
    pub fn stable_offset(&self) -> usize {
        self.stable
    }

    /// Append text and return the events of blocks that have become stable.
    ///
    /// The block structure of the complete lines is prepared before this returns, and the events
    /// are produced as the iterator is consumed, so that the events of a long block are never
    /// held at once. Dropping the iterator discards the events it has not yielded, and so does
    /// leaking it, as with [`core::mem::forget`], after which the parser goes on as after a drop.
    ///
    /// Only complete lines are prepared, so text without a line ending costs no parsing. Preparation resumes where the previous one stopped, so the total work of all pushes is linear in the length of the text.
    ///
    /// # Panics
    ///
    /// Panics if called after [`IncrementalParser::finish`].
    pub fn push(&mut self, text: &str) -> impl Iterator<Item = Event<'static>> + '_ {
        Events(AssertUnwindSafe(self.deliver_push(text)))
    }

    /// The delivery of [`IncrementalParser::push`], if any block became stable.
    fn deliver_push(&mut self, text: &str) -> Option<Delivery<'_>> {
        assert!(!self.finished, "cannot push after finishing");
        // Earlier text has no line ending after `complete`, except perhaps a final carriage return.
        let from = self.source.len().saturating_sub(1).max(self.complete);
        self.source.push_str(text);
        self.raw |= crate::util::line_ending::needs_normalizing(text);
        let complete = complete_lines(&self.source, from);
        if complete > self.complete {
            self.complete = complete;
            self.prepare()
        } else {
            None
        }
    }

    /// End the input and return all remaining events, produced as the iterator is consumed.
    ///
    /// # Panics
    ///
    /// Panics if called more than once.
    pub fn finish(&mut self) -> impl Iterator<Item = Event<'static>> + '_ {
        Events(AssertUnwindSafe(Some(self.deliver_finish())))
    }

    /// The delivery of [`IncrementalParser::finish`].
    fn deliver_finish(&mut self) -> Delivery<'_> {
        assert!(!self.finished, "cannot finish twice");
        self.finished = true;
        release(&mut self.preparation, &mut self.emitted, &mut self.release);
        let definitions = self.preparation.advance(
            &self.source,
            self.options,
            Definitions::seeded(&self.seed),
            false,
        );
        self.preparation
            .delivery(self.emitted.saturating_sub(1), None);
        Delivery::new(
            &mut self.preparation,
            Cursor::new(&self.source, self.options, definitions, self.raw),
            self.emitted,
            None,
            self.source.len(),
            &mut self.frontmatter,
            &mut self.stable,
            &mut self.emitted,
            &mut self.release,
        )
    }

    fn prepare(&mut self) -> Option<Delivery<'_>> {
        release(&mut self.preparation, &mut self.emitted, &mut self.release);
        let source = &self.source[..self.complete];
        let definitions =
            self.preparation
                .advance(source, self.options, Definitions::seeded(&self.seed), true);
        self.seed.append(definitions.into_authored());
        let last = self
            .preparation
            .settled()
            .filter(|&last| last >= self.emitted)?;
        let mut definitions = Definitions::seeded(&self.seed);
        definitions.finish();
        let first = self.emitted;
        self.preparation
            .delivery(first.saturating_sub(1), Some(last));
        let end = self.preparation.outline()[last].end;
        Some(Delivery::new(
            &mut self.preparation,
            Cursor::new(source, self.options, definitions, self.raw),
            first,
            Some(last),
            end,
            &mut self.frontmatter,
            &mut self.stable,
            &mut self.emitted,
            &mut self.release,
        ))
    }
}

/// Release the document-level blocks before `release`, the last block that a push emitted, if
/// it is not yet done, renumbering `emitted`.
fn release(preparation: &mut Preparation, emitted: &mut usize, release: &mut Option<usize>) {
    if let Some(last) = release.take() {
        *emitted -= preparation.release(last);
    }
}

/// The end of the last complete line, searching for line endings from `from`, or zero if there is none. A trailing carriage return may become part of a CRLF ending, so its line is incomplete.
fn complete_lines(source: &str, from: usize) -> usize {
    let bytes = source.as_bytes();
    let end = bytes.len() - usize::from(bytes.last() == Some(&b'\r'));
    bytes[from.min(end)..end]
        .iter()
        .rposition(|&byte| matches!(byte, b'\n' | b'\r'))
        .map_or(0, |index| from + index + 1)
}

/// The events that a push or `finish` emits. A panic while it yields them, which valid input
/// does not cause, unwinds through `Delivery`'s drop, which leaves the parser as dropping the
/// iterator does, so it is unwind safe; the iterator itself is not used again.
struct Events<'p>(AssertUnwindSafe<Option<Delivery<'p>>>);

impl Iterator for Events<'_> {
    type Item = Event<'static>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.as_mut()?.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        // A push that settles no block has no delivery. A delivery does not know how many
        // events its blocks give, which may be none, for frontmatter alone.
        match &*self.0 {
            Some(_) => (0, None),
            None => (0, Some(0)),
        }
    }
}

/// The events of the document-level blocks from `first` through `until`, or to the end of the
/// document, pulled by a cursor from the prepared blocks as they are consumed, so that it holds
/// no event but the one it yields, and, as a one-shot parse does, the inline state of the leaf
/// block it is in. Dropping it releases the blocks before the last that a push emitted.
struct Delivery<'p> {
    cursor: Cursor<'p>,
    preparation: &'p mut Preparation,
    /// The block that the cursor yields next, from `depth` within it.
    block: usize,
    depth: usize,
    /// The blocks before it were delivered by an earlier call, and are pulled only for the
    /// separator after the last of them.
    skip: usize,
    /// The last block delivered, `usize::MAX` to the end of the document.
    until: usize,
    emitted: &'p mut usize,
    release: &'p mut Option<usize>,
}

impl<'p> Delivery<'p> {
    /// Deliver the blocks from `first` through `until` of `preparation`, whose ends
    /// `Preparation::delivery` has fixed, with `cursor` at the document start, recording the
    /// frontmatter in `frontmatter`, and `end`, where the last of them ends, in `stable`.
    #[allow(clippy::too_many_arguments)]
    fn new(
        preparation: &'p mut Preparation,
        mut cursor: Cursor<'p>,
        first: usize,
        until: Option<usize>,
        end: usize,
        frontmatter: &mut Option<Text<'static>>,
        stable: &mut usize,
        emitted: &'p mut usize,
        release: &'p mut Option<usize>,
    ) -> Self {
        // Delivery starts after the block before `first`, which has been delivered, for the
        // separator between them, or at the document start, which carries the frontmatter, so
        // that it is recorded even if no event is pulled.
        let (block, depth) = if let Some(previous) = first.checked_sub(1) {
            let node = preparation.outline()[previous].node;
            match cursor.resume_after(preparation.blocks(), node) {
                Resumed::End => (previous, 1),
                Resumed::Again => (previous, 0),
                Resumed::Next => (first, 0),
            }
        } else if let Some(Ok(Event {
            kind:
                EventKind::Start(Tag::Document {
                    frontmatter: Some(value),
                    ..
                }),
            ..
        })) = cursor.next(preparation.blocks())
        {
            *frontmatter = Some(value);
            (1, 0)
        } else {
            (0, 0)
        };
        // Committed last, so that a panic above leaves the parser as if nothing were emitted.
        *stable = end;
        if let Some(last) = until {
            // Only the last delivered block is needed again, for the separator after it, so the
            // blocks before it are released once the delivery ends.
            *emitted = last + 1;
            *release = Some(last);
        }
        Self {
            cursor,
            preparation,
            block,
            depth,
            skip: first,
            until: until.unwrap_or(usize::MAX),
            emitted,
            release,
        }
    }
}

impl Iterator for Delivery<'_> {
    type Item = Event<'static>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.depth == 0 {
                if self.block > self.until {
                    return None;
                }
                let end = self.preparation.outline().get(self.block);
                self.cursor
                    .set_definition_limit(Some(end.map_or(usize::MAX, |top| top.end)));
            }
            let Some(Ok(event)) = self.cursor.next(self.preparation.blocks()) else {
                return None;
            };
            // A separator between blocks is pulled only before a block that is delivered, or at
            // the end of the document, so it is delivered with what follows it, unless it comes
            // before the block that an earlier call delivered.
            let delivered = self.block >= self.skip;
            match event.kind {
                EventKind::Start(_) => self.depth += 1,
                EventKind::End(TagKind::Document) => return None,
                EventKind::End(_) => {
                    self.depth -= 1;
                    if self.depth == 0 {
                        self.block += 1;
                    }
                }
                EventKind::Separator { .. } if self.depth == 0 => {}
                _ => {
                    if self.depth == 0 {
                        self.block += 1;
                    }
                }
            }
            if delivered {
                return Some(event);
            }
        }
    }
}

impl Drop for Delivery<'_> {
    fn drop(&mut self) {
        #[cfg(test)]
        self.preparation.count(self.cursor.pulled);
        release(self.preparation, self.emitted, self.release);
    }
}

#[cfg(test)]
mod cost_tests;

#[cfg(test)]
mod tests {
    use super::{complete_lines, Cursor, Delivery, IncrementalParser};
    use crate::block_parser::Preparation;
    use crate::definitions::Definitions;
    use crate::stream::Event;
    use crate::ParseOptions;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::convert::TryFrom;

    /// A one-shot parse that scopes references to each document-level block, independent of anchors, seeds and stability.
    fn scoped(source: &str, options: &ParseOptions) -> Vec<Event<'static>> {
        let mut preparation = Preparation::new();
        let definitions = preparation.advance(source, options, Definitions::default(), false);
        let raw = crate::util::line_ending::needs_normalizing(source);
        let (mut frontmatter, mut stable, mut emitted, mut release) = (None, 0, 0, None);
        preparation.delivery(0, None);
        let events = Delivery::new(
            &mut preparation,
            Cursor::new(source, options, definitions, raw),
            0,
            None,
            source.len(),
            &mut frontmatter,
            &mut stable,
            &mut emitted,
            &mut release,
        )
        .collect();
        events
    }

    fn incremental<'a>(
        pieces: impl IntoIterator<Item = &'a str>,
        options: &ParseOptions,
    ) -> Vec<Event<'static>> {
        let mut parser = IncrementalParser::new(options);
        let mut events = Vec::new();
        for piece in pieces {
            events.extend(parser.push(piece));
        }
        events.extend(parser.finish());
        events
    }

    #[test]
    fn definitions_resolve_as_in_a_scoped_one_shot_parse() {
        const LINES: &[&str] = &[
            "",
            "[a] [b] [^n] [c][a] [A]",
            "text [b]",
            "[a]: /a",
            "[A]: /upper",
            "[b]: /b 'title",
            "continued'",
            "[c]:",
            "/c",
            "[^n]: note [a]",
            "    indented [b]",
            "- [a]: /item",
            "> [b]: /quote",
            "- item [a]",
            "> quote [b]",
            "---",
            "===",
            "# [a]",
            "|-|",
            "| [a] | [b] |",
            "```",
            "<div>",
        ];
        let options = ParseOptions {
            frontmatter: true,
            ..ParseOptions::gfm()
        };
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::from(u16::try_from(state >> 48).unwrap())
        };
        for _ in 0..3000 {
            let mut source = String::new();
            for _ in 0..(random() % 14) {
                source.push_str(LINES[random() % LINES.len()]);
                source.push_str(if random() % 4 == 0 { "\r\n" } else { "\n" });
            }
            let expected = scoped(&source, &options);
            let characters = source
                .char_indices()
                .map(|(index, character)| &source[index..index + character.len_utf8()]);
            assert_eq!(incremental(characters, &options), expected, "{source:?}");
            let mut cuts: Vec<usize> = (0..4).map(|_| random() % (source.len() + 1)).collect();
            cuts.sort_unstable();
            let mut previous = 0;
            let mut pieces = Vec::new();
            for cut in cuts.into_iter().chain([source.len()]) {
                pieces.push(&source[previous..cut]);
                previous = cut;
            }
            assert_eq!(incremental(pieces, &options), expected, "{source:?}");
        }
    }

    #[test]
    fn complete_lines_exclude_a_trailing_carriage_return() {
        assert_eq!(complete_lines("", 0), 0);
        assert_eq!(complete_lines("a", 0), 0);
        assert_eq!(complete_lines("a\n", 0), 2);
        assert_eq!(complete_lines("a\nb", 0), 2);
        assert_eq!(complete_lines("a\r", 0), 0);
        assert_eq!(complete_lines("a\r\r", 0), 2);
        assert_eq!(complete_lines("a\r\n", 0), 3);
        assert_eq!(complete_lines("a\rb", 0), 2);
        assert_eq!(complete_lines("a\nbc", 2), 0);
        assert_eq!(complete_lines("a\nb\r\n", 3), 5);
    }
}

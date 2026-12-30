// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Definition metadata scanned over source fragments, without grammar tokens.
use crate::byte_scan::AsciiSet;
use crate::stream::Text;
use crate::value_builder::{decode_string, ValueBuilder};
use core::ops::Range;

static LABEL_MARKERS: AsciiSet = AsciiSet::new(b"[]\\\r\n \t\0");
static DOUBLE_TITLE_MARKERS: AsciiSet = AsciiSet::new(b"\"\\\r\n");
static SINGLE_TITLE_MARKERS: AsciiSet = AsciiSet::new(b"'\\\r\n");
static PAREN_TITLE_MARKERS: AsciiSet = AsciiSet::new(b"()\\\r\n");

pub(super) struct Metadata {
    pub label: Text<'static>,
    /// Where the `]` that ends its label is in the source.
    pub label_end: usize,
    pub destination: Text<'static>,
    pub title: Option<Text<'static>>,
    /// Where the marker that closes its title is in the source, where it has one, empty or not.
    pub title_end: Option<usize>,
    pub end: usize,
}

/// Lookahead retains physical offsets across stripped container prefixes.
#[derive(Clone)]
struct Cursor<'a, I> {
    source: &'a str,
    remaining: I,
    range: Range<usize>,
    at: usize,
    consumed: usize,
}

/// Each fragment is one physical line, with the columns of a tab that a container prefix only
/// partly consumed before it.
impl<'a, I: Iterator<Item = (Range<usize>, usize)> + Clone> Cursor<'a, I> {
    fn new(source: &'a str, mut remaining: I) -> Self {
        let (range, _) = remaining.next().unwrap_or((0..0, 0));
        let at = range.start;
        Self {
            source,
            remaining,
            range,
            at,
            consumed: at,
        }
    }
    fn byte(&self) -> Option<u8> {
        (self.at < self.range.end).then(|| self.source.as_bytes()[self.at])
    }
    fn bump(&mut self) {
        self.advance(1);
    }
    fn advance(&mut self, count: usize) {
        self.at += count;
        self.consumed = self.at;
        while self.at == self.range.end {
            let Some((range, _)) = self.remaining.next() else {
                break;
            };
            self.at = range.start;
            self.range = range;
        }
    }
    fn spaces(&mut self) {
        while matches!(self.byte(), Some(b' ' | b'\t')) {
            self.bump();
        }
    }
    fn newline(&mut self) -> bool {
        match self.byte() {
            Some(b'\r') => {
                self.bump();
                if self.byte() == Some(b'\n') {
                    self.bump();
                }
            }
            Some(b'\n') => self.bump(),
            _ => return false,
        }
        true
    }
    fn whitespace(&mut self) {
        self.spaces();
        if self.newline() {
            self.spaces();
        }
    }
    fn line_end(&self) -> Option<usize> {
        let bytes = self.source.as_bytes();
        let mut end = self.at;
        while end < self.range.end && matches!(bytes[end], b' ' | b'\t') {
            end += 1;
        }
        // A line-ending check must not request the following fragment: most
        // definitions finish here without inspecting its container prefixes.
        match bytes.get(end).filter(|_| end < self.range.end) {
            None => Some(end),
            Some(b'\n') => Some(end + 1),
            Some(b'\r') => Some(end + 1 + usize::from(bytes.get(end + 1) == Some(&b'\n'))),
            _ => None,
        }
    }
    fn value(&self, end: usize, title: bool) -> Text<'static> {
        if end <= self.range.end {
            let range = self.at..end;
            return if title {
                decode_string(self.source, range)
            } else {
                Text::Source(range)
            };
        }
        let mut result = ValueBuilder::new(self.source);
        let mut cursor = self.clone();
        let mut continuation = false;
        let mut spaces = 0;
        while cursor.at < end && cursor.at < cursor.range.end {
            let range = cursor.at..end.min(cursor.range.end);
            if title {
                let mut start = range.start;
                // Each fragment is one physical line. Continuation indentation
                // is syntax padding, not part of a title's semantic value.
                if continuation {
                    while start < range.end && matches!(self.source.as_bytes()[start], b' ' | b'\t')
                    {
                        start += 1;
                    }
                }
                result.append(decode_string(self.source, start..range.end));
            } else {
                // A label keeps the spaces at the start of its lines, so the columns of a partly
                // consumed tab are written into it as spaces, as the line means them.
                if continuation && spaces > 0 {
                    result.append(Text::Literal(&"   "[..spaces]));
                }
                result.append(Text::Source(range.clone()));
            }
            if range.end == end {
                break;
            }
            let (range, next) = cursor
                .remaining
                .next()
                .expect("value endpoint was scanned in these fragments");
            spaces = next;
            cursor.at = range.start;
            cursor.range = range;
            continuation = true;
        }
        result.finish()
    }
}

/// Content fragments stop at block interruptions. Failed next-line titles roll back to the destination-only checkpoint.
pub(super) fn scan(
    source: &str,
    fragments: impl Iterator<Item = (Range<usize>, usize)> + Clone,
) -> Option<Metadata> {
    let mut cursor = Cursor::new(source, fragments);
    cursor.spaces();
    // Block dispatch only calls this scanner at an opening label bracket.
    cursor.bump();
    let label_start = cursor.clone();
    let mut content = false;
    // Counted as `InlineParser`'s `label` counts it, which says where cmark-gfm counts otherwise.
    let mut length = 0;
    loop {
        if length > crate::util::constant::LINK_LABEL_LENGTH_LIMIT {
            return None;
        }
        match cursor.byte()? {
            b'[' => return None,
            b']' => break,
            b'\\' => {
                content = true;
                cursor.bump();
                length += 1;
                if matches!(cursor.byte(), Some(b'[' | b']' | b'\\')) {
                    cursor.bump();
                    length += 1;
                }
            }
            b'\r' | b'\n' => {
                cursor.newline();
                cursor.spaces();
                if matches!(cursor.byte(), None | Some(b'\r' | b'\n')) {
                    return None;
                }
                length += 1;
            }
            // Stored as U+FFFD, three bytes of the limit (`label_byte_length`).
            0 => {
                content = true;
                cursor.bump();
                length += crate::node_syntax::label_byte_length(0);
            }
            byte => {
                content |= !matches!(byte, b' ' | b'\t');
                let count = if matches!(byte, b' ' | b'\t') {
                    1
                } else {
                    let end = cursor.range.end.min(
                        cursor.at + crate::util::constant::LINK_LABEL_LENGTH_LIMIT - length + 1,
                    );
                    LABEL_MARKERS.find(&source.as_bytes()[cursor.at..end])
                };
                length += count;
                cursor.advance(count);
            }
        }
    }
    if !content {
        return None;
    }
    let label_end = cursor.at;
    cursor.bump();
    if cursor.byte() != Some(b':') {
        return None;
    }
    cursor.bump();
    cursor.whitespace();
    let literal = cursor.byte() == Some(b'<');
    if literal {
        cursor.bump();
    }
    // Destinations cannot cross a physical line, so update fragment state once after scanning this contiguous source range.
    let destination_start = cursor.at;
    let bytes = &source.as_bytes()[destination_start..cursor.range.end];
    let mut length = 0;
    let mut depth = 0usize;
    loop {
        match bytes.get(length).copied() {
            Some(b'>') if literal => break,
            None | Some(b'\r' | b'\n' | b'<') if literal => return None,
            None | Some(b' ' | b'\t' | b'\r' | b'\n') if !literal => break,
            Some(b'\\') => {
                length += 1;
                if bytes.get(length).is_some_and(u8::is_ascii_punctuation) {
                    length += 1;
                }
            }
            Some(b'(') if !literal => {
                depth += 1;
                length += 1;
            }
            Some(b')') if !literal => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                length += 1;
            }
            Some(1..=0x1f | 0x7f) if !literal => return None,
            Some(_) => length += 1,
            None => unreachable!("both destination forms handle end of input above"),
        }
    }
    let destination_end = destination_start + length;
    if depth != 0 || (!literal && length == 0) {
        return None;
    }
    cursor.advance(length + usize::from(literal));
    let checkpoint = cursor.line_end();
    let after_destination = cursor.consumed;
    cursor.whitespace();
    let mut title = None;
    let mut title_end = None;
    let end = if cursor.consumed > after_destination
        && matches!(cursor.byte(), Some(b'"' | b'\'' | b'('))
    {
        let marker = match cursor.byte().unwrap() {
            b'(' => b')',
            byte => byte,
        };
        cursor.bump();
        let title_start = cursor.clone();
        if title_close(&mut cursor, marker) {
            let end = cursor.at;
            cursor.bump();
            if let Some(line_end) = cursor.line_end() {
                if end > title_start.at {
                    title = Some(title_start.value(end, true));
                }
                title_end = Some(end);
                line_end
            } else {
                checkpoint?
            }
        } else {
            checkpoint?
        }
    } else {
        checkpoint?
    };
    Some(Metadata {
        label: label_start.value(label_end, false),
        label_end,
        destination: decode_string(source, destination_start..destination_end),
        title,
        title_end,
        end,
    })
}

/// Move `cursor`, in a title, to the `marker` that closes it, `)` for one opened with `(`, and
/// whether one does: no blank line, end of input or, in parentheses, unescaped `(` comes first.
fn title_close<I: Iterator<Item = (Range<usize>, usize)> + Clone>(
    cursor: &mut Cursor<'_, I>,
    marker: u8,
) -> bool {
    let markers = match marker {
        b'"' => &DOUBLE_TITLE_MARKERS,
        b'\'' => &SINGLE_TITLE_MARKERS,
        _ => &PAREN_TITLE_MARKERS,
    };
    loop {
        match cursor.byte() {
            Some(byte) if byte == marker => return true,
            None => return false,
            Some(b'(') if marker == b')' => return false,
            Some(b'\\') => {
                cursor.bump();
                if cursor
                    .byte()
                    .is_some_and(|byte| byte.is_ascii_punctuation())
                {
                    cursor.bump();
                }
            }
            Some(b'\r' | b'\n') => {
                cursor.newline();
                cursor.spaces();
                if matches!(cursor.byte(), None | Some(b'\r' | b'\n')) {
                    return false;
                }
            }
            Some(_) => {
                let count = markers.find(&cursor.source.as_bytes()[cursor.at..cursor.range.end]);
                cursor.advance(count);
            }
        }
    }
}

/// Where the `marker` that closes a title going on at `source[from..]`, with no container
/// prefixes, is, where one closes it with only spaces or tabs after it on its line, as `scan`
/// ends a title (`definition_title_end`).
pub(super) fn title_end(source: &str, from: usize, marker: u8) -> Option<usize> {
    let mut cursor = Cursor::new(source, core::iter::once((from..source.len(), 0)));
    if !title_close(&mut cursor, marker) {
        return None;
    }
    let end = cursor.at;
    cursor.bump();
    cursor.line_end().map(|_| end)
}

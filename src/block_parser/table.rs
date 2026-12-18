// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Source ranges for unescaped table rows; no per-cell temporary allocation.
use crate::AlignKind;
use core::ops::Range;

pub(super) fn trim(bytes: &[u8], mut range: Range<usize>) -> Range<usize> {
    while range.start < range.end && matches!(bytes[range.start], b' ' | b'\t') {
        range.start += 1;
    }
    while range.end > range.start && matches!(bytes[range.end - 1], b' ' | b'\t') {
        range.end -= 1;
    }
    range
}

pub(super) struct Cells<'a> {
    bytes: &'a [u8],
    start: usize,
    end: usize,
    span_start: usize,
    span_end: usize,
    finished: bool,
}

impl<'a> Cells<'a> {
    pub fn new(bytes: &'a [u8], range: Range<usize>) -> Self {
        let mut content = trim(bytes, range.clone());
        if bytes.get(content.start) == Some(&b'|') && content.start < content.end {
            content.start = after_pipe(bytes, content.start + 1, content.end);
        }
        // A trailing pipe, with any line tabulations and form feeds after it, which it takes, as
        // `[|] spacechar*` does in cmark-gfm (#403).
        let mut end = content.end;
        while end > content.start && delimiter_space(bytes[end - 1]) {
            end -= 1;
        }
        if end > content.start && bytes[end - 1] == b'|' && !escaped(bytes, end - 1) {
            content.end = end - 1;
        }
        Self {
            bytes,
            start: content.start,
            end: content.end,
            span_start: range.start,
            span_end: range.end,
            finished: false,
        }
    }
}

impl Iterator for Cells<'_> {
    type Item = (Range<usize>, Range<usize>);
    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        let mut cursor = self.start;
        let pipe = loop {
            let Some(offset) = memchr::memchr(b'|', &self.bytes[cursor..self.end]) else {
                break None;
            };
            let pipe = cursor + offset;
            if !escaped(self.bytes, pipe) {
                break Some(pipe);
            }
            cursor = pipe + 1;
        };
        if let Some(pipe) = pipe {
            let cell = (self.span_start..pipe, trim(self.bytes, self.start..pipe));
            self.span_start = pipe;
            self.start = after_pipe(self.bytes, pipe + 1, self.end);
            Some(cell)
        } else {
            self.finished = true;
            Some((
                self.span_start..self.span_end,
                trim(self.bytes, self.start..self.end),
            ))
        }
    }
}

/// Where a cell starts after a pipe at `start - 1`: after the spaces, tabs, line tabulations and
/// form feeds that follow it, which cmark-gfm's `[|] spacechar*` takes with the pipe (#403).
fn after_pipe(bytes: &[u8], mut start: usize, end: usize) -> usize {
    while start < end && delimiter_space(bytes[start]) {
        start += 1;
    }
    start
}

/// Whether `byte` is a space, tab, line tabulation or form feed, the whitespace that may stand
/// around a delimiter row's hyphens and colons, as in cmark-gfm, whose `table_marker` takes
/// `spacechar` there, and the GFM spec's whitespace (#403).
pub(super) fn delimiter_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | 0x0b | 0x0c)
}

pub(super) fn alignment(bytes: &[u8]) -> Option<AlignKind> {
    let start = bytes.iter().position(|&byte| !delimiter_space(byte))?;
    let bytes = &bytes[start..];
    let end = bytes.len()
        - bytes
            .iter()
            .rev()
            .take_while(|&&byte| delimiter_space(byte))
            .count();
    let bytes = &bytes[..end];
    let left = bytes.first() == Some(&b':');
    let right = bytes.last() == Some(&b':');
    let begin = usize::from(left);
    let end = bytes.len().saturating_sub(usize::from(right));
    if begin >= end || !bytes[begin..end].iter().all(|&byte| byte == b'-') {
        return None;
    }
    Some(match (left, right) {
        (true, true) => AlignKind::Center,
        (true, false) => AlignKind::Left,
        (false, true) => AlignKind::Right,
        (false, false) => AlignKind::None,
    })
}

/// Whether `value`, written in a table cell with a backslash before each `|`, is that cell's
/// content as the parser reads it: each of its `|` follows an even number of backslashes, none
/// too. The parser ends a cell at each `|` that an even number of backslashes precedes, and takes
/// out the backslash right before each `|` of an autolink or code span in it, as cmark-gfm takes
/// it out of the cell before it reads the cell's content (#477), so it reads back no `|` after an
/// odd number.
pub(crate) fn writable_with_pipes(value: &str) -> bool {
    let bytes = value.as_bytes();
    !memchr::memchr_iter(b'|', bytes).any(|at| escaped(bytes, at))
}

pub(crate) fn escaped(bytes: &[u8], at: usize) -> bool {
    let mut start = at;
    while start > 0 && bytes[start - 1] == b'\\' {
        start -= 1;
    }
    (at - start) % 2 == 1
}

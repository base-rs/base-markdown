// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Byte recognition for raw inline HTML and complete HTML block tags.
//! Input starts immediately after `<`. Grammar callers supply normalized bytes;
//! compact callers stop at physical line boundaries and retain source ranges.
use alloc::string::String;
use core::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum HtmlText {
    #[default]
    Open,
    DeclarationOpen,
    CommentOpen,
    Comment,
    CommentDash,
    CommentEnd,
    CdataOpen(u8),
    Cdata,
    CdataBracket,
    CdataEnd,
    Declaration,
    Instruction,
    InstructionQuestion,
    CloseStart,
    CloseName,
    /// After the `:` of a namespaced closing tag name, before its local name.
    CloseLocalStart,
    CloseLocalName,
    CloseSpace,
    Name,
    /// After the `:` of a namespaced open tag name, before its local name.
    LocalStart,
    LocalName,
    Between,
    Attribute,
    AfterAttribute,
    BeforeValue,
    Quoted(u8),
    AfterQuoted,
    Unquoted,
    End,
}

impl HtmlText {
    /// The length of the inline HTML construct at the start of `bytes`, which start immediately
    /// after `<`, or `None` when they do not start with one. A carriage return reads as a line
    /// feed, so a `\r\n` is a line ending as the compact parser sees it.
    #[inline]
    pub fn scan(bytes: &[u8], namespaces: bool) -> Option<usize> {
        match Self::read(bytes, namespaces) {
            (length, Read::Html) => Some(length),
            (_, Read::Rejected | Read::Unclosed) => None,
        }
    }

    /// Read the inline HTML construct at the start of `bytes`, as `scan` does: the number of bytes
    /// read, and how the scan ended.
    #[inline]
    fn read(bytes: &[u8], namespaces: bool) -> (usize, Read) {
        let mut html = Self::default();
        for (offset, &byte) in bytes.iter().enumerate() {
            let byte = if byte == b'\r' { b'\n' } else { byte };
            match html.advance(byte, namespaces) {
                Some(true) => return (offset + 1, Read::Html),
                Some(false) => {}
                None => return (offset + 1, Read::Rejected),
            }
        }
        (bytes.len(), Read::Unclosed)
    }

    /// Whether `value`, which holds no CR, is a value of inline HTML that reads back as itself:
    /// empty, which writes nothing, or exactly one inline HTML construct as the inline parser
    /// reads it, an open tag, a closing tag, a comment, a processing instruction, a declaration
    /// or CDATA, with nothing after it, in the form the parser stores. Namespace prefixes in tag
    /// names are allowed when `namespaces`, as `ParseOptions::html_tag_namespaces` reads them.
    ///
    /// No angle autolink is such a value under any options: a tag name holds no `@`, which an
    /// email needs, and a namespaced one has a letter after its `:`, where a host scheme needs
    /// `//` and a phone scheme `+` or a digit.
    pub fn is_inline(value: &str, namespaces: bool) -> bool {
        let bytes = value.as_bytes();
        match bytes.split_first() {
            None => true,
            Some((b'<', rest)) => {
                Self::scan(rest, namespaces) == Some(rest.len()) && continuation_lines_start(bytes)
            }
            _ => false,
        }
    }

    /// Consume one byte: `Some(true)` completes HTML, `None` rejects it.
    pub fn advance(&mut self, byte: u8, namespaces: bool) -> Option<bool> {
        use HtmlText::{
            AfterAttribute, AfterQuoted, Attribute, BeforeValue, Between, Cdata, CdataBracket,
            CdataEnd, CdataOpen, CloseLocalName, CloseLocalStart, CloseName, CloseSpace,
            CloseStart, Comment, CommentDash, CommentEnd, CommentOpen, Declaration,
            DeclarationOpen, End, Instruction, InstructionQuestion, LocalName, LocalStart, Name,
            Open, Quoted, Unquoted,
        };
        loop {
            *self = match *self {
                Open => match byte {
                    b'!' => DeclarationOpen,
                    b'/' => CloseStart,
                    b'?' => Instruction,
                    b'A'..=b'Z' | b'a'..=b'z' => Name,
                    _ => return None,
                },
                DeclarationOpen => match byte {
                    b'-' => CommentOpen,
                    b'[' => CdataOpen(0),
                    b'A'..=b'Z' | b'a'..=b'z' => Declaration,
                    _ => return None,
                },
                CommentOpen => {
                    if byte != b'-' {
                        return None;
                    }
                    CommentEnd
                }
                Comment | CommentDash | CommentEnd => match byte {
                    b'>' if matches!(self, CommentEnd) => return Some(true),
                    b'-' if matches!(self, CommentDash | CommentEnd) => CommentEnd,
                    b'-' => CommentDash,
                    _ => Comment,
                },
                CdataOpen(index) => {
                    if byte != b"CDATA["[usize::from(index)] {
                        return None;
                    }
                    if index == 5 {
                        Cdata
                    } else {
                        CdataOpen(index + 1)
                    }
                }
                Cdata | CdataBracket | CdataEnd => match byte {
                    b'>' if matches!(self, CdataEnd) => return Some(true),
                    b']' if matches!(self, CdataBracket | CdataEnd) => CdataEnd,
                    b']' => CdataBracket,
                    _ => Cdata,
                },
                Declaration => {
                    if byte == b'>' {
                        return Some(true);
                    }
                    Declaration
                }
                Instruction | InstructionQuestion => match byte {
                    b'>' if matches!(self, InstructionQuestion) => return Some(true),
                    b'?' => InstructionQuestion,
                    _ => Instruction,
                },
                CloseStart => {
                    if !byte.is_ascii_alphabetic() {
                        return None;
                    }
                    CloseName
                }
                // A tag name is a letter, then letters, digits and `-`. With `namespaces` it may
                // also be a prefix and a local name of that form divided by one `:`.
                Name | CloseName | LocalName | CloseLocalName
                    if byte.is_ascii_alphanumeric() || byte == b'-' =>
                {
                    *self
                }
                Name if namespaces && byte == b':' => LocalStart,
                CloseName if namespaces && byte == b':' => CloseLocalStart,
                LocalStart | CloseLocalStart => {
                    if !byte.is_ascii_alphabetic() {
                        return None;
                    }
                    if matches!(self, LocalStart) {
                        LocalName
                    } else {
                        CloseLocalName
                    }
                }
                CloseName | CloseLocalName => {
                    *self = CloseSpace;
                    continue;
                }
                CloseSpace => match byte {
                    b' ' | b'\t' | b'\n' => CloseSpace,
                    b'>' => return Some(true),
                    _ => return None,
                },
                Name | LocalName => {
                    if !matches!(byte, b' ' | b'\t' | b'\n' | b'/' | b'>') {
                        return None;
                    }
                    *self = Between;
                    continue;
                }
                Between => match byte {
                    b' ' | b'\t' | b'\n' => Between,
                    b'/' => End,
                    b':' | b'_' | b'A'..=b'Z' | b'a'..=b'z' => Attribute,
                    b'>' => return Some(true),
                    _ => return None,
                },
                Attribute
                    if byte.is_ascii_alphanumeric()
                        || matches!(byte, b'-' | b'.' | b':' | b'_') =>
                {
                    Attribute
                }
                Attribute => {
                    *self = AfterAttribute;
                    continue;
                }
                AfterAttribute => match byte {
                    b' ' | b'\t' | b'\n' => AfterAttribute,
                    b'=' => BeforeValue,
                    _ => {
                        *self = Between;
                        continue;
                    }
                },
                BeforeValue => match byte {
                    b'<' | b'=' | b'>' | b'`' => return None,
                    b' ' | b'\t' | b'\n' => BeforeValue,
                    b'"' | b'\'' => Quoted(byte),
                    _ => Unquoted,
                },
                Quoted(quote) => {
                    if byte == quote {
                        AfterQuoted
                    } else {
                        *self
                    }
                }
                AfterQuoted => {
                    if !matches!(byte, b' ' | b'\t' | b'\n' | b'/' | b'>') {
                        return None;
                    }
                    *self = Between;
                    continue;
                }
                Unquoted => match byte {
                    b'"' | b'\'' | b'<' | b'=' | b'`' => return None,
                    b' ' | b'\t' | b'\n' | b'/' | b'>' => {
                        *self = Between;
                        continue;
                    }
                    _ => Unquoted,
                },
                End => {
                    if byte == b'>' {
                        return Some(true);
                    }
                    return None;
                }
            };
            return Some(false);
        }
    }
}

/// Inline HTML `value`, which holds no CR, respelled so that a container written on one line holds
/// it, a table cell where `cell` or a heading of level 3 to 6 (`stream::spells_on_one_line`), where
/// it holds a line ending, or, in a cell, a `|` after an odd number of backslashes, from which the
/// parser takes the last backslash out before it reads the cell (`stream::cell_html`), decided by
/// the maintainer on 2026-12-30. Inside an attribute value, quoted or unquoted, as `HtmlText::advance` reads it,
/// such a line ending becomes `&#xA;` and such a `|` becomes `&#x7C;`, which a browser decodes
/// there; elsewhere, between attributes, in a closing tag, a comment, a processing instruction, a
/// declaration or CDATA, a line ending becomes a space, and such a `|` gets a space before it, as
/// inline code in a cell does. After an unclosed raw-text element in the same cell, as `<style>`,
/// a browser reads the tag as text and decodes no reference, and escaped HTML shows the
/// references, which is accepted. Each byte is read once, and each run of backslashes passed once.
pub(crate) fn one_line_respelled(value: &str, namespaces: bool, cell: bool) -> String {
    let bytes = value.as_bytes();
    let mut respelled = String::with_capacity(value.len() + 8);
    let mut html = HtmlText::default();
    let mut from = 0;
    for (at, &byte) in bytes.iter().enumerate().skip(1) {
        let before = html;
        // The value is one construct the inline parser reads, so the scan completes at its end.
        let _ = html.advance(byte, namespaces);
        let in_value = matches!((before, html), (HtmlText::Quoted(_), HtmlText::Quoted(_)))
            || html == HtmlText::Unquoted;
        let spelled = match byte {
            b'\n' if in_value => "&#xA;",
            b'\n' => " ",
            b'|' if cell && crate::block_parser::table::escaped(bytes, at) => {
                if in_value {
                    "&#x7C;"
                } else {
                    " |"
                }
            }
            _ => continue,
        };
        respelled.push_str(&value[from..at]);
        respelled.push_str(spelled);
        from = at + 1;
    }
    respelled.push_str(&value[from..]);
    respelled
}

/// How a scan of inline HTML ended.
enum Read {
    /// With a construct, at its last byte.
    Html,
    /// With no construct, at the byte that rejects one.
    Rejected,
    /// With no construct, as the bytes end before one does.
    Unclosed,
}

/// The kinds of inline HTML that, once open, run to an ending that nothing else ends or rejects.
#[derive(Clone, Copy, Debug)]
enum Ending {
    /// A processing instruction, which ends at `?>`.
    Instruction,
    /// A comment, which ends at `-->`.
    Comment,
    /// CDATA, which ends at `]]>`.
    Cdata,
    /// A declaration, which ends at `>`.
    Declaration,
}

impl Ending {
    /// The kind of ending that the bytes after a `<` look for, when they open a processing
    /// instruction, a comment, CDATA or a declaration, or would but for a byte of the opener, in
    /// which case they fail whether or not a record fails them at once.
    fn after(after: &[u8]) -> Option<Self> {
        match after {
            [b'?', ..] => Some(Self::Instruction),
            [b'!', b'-', ..] => Some(Self::Comment),
            [b'!', b'[', ..] => Some(Self::Cdata),
            [b'!', letter, ..] if letter.is_ascii_alphabetic() => Some(Self::Declaration),
            _ => None,
        }
    }
}

/// Where scans for the endings of inline HTML found none, so that a later opener whose scan
/// would find none either fails at once, as in cmark, and the bytes of a paragraph are scanned
/// for each kind of ending at most once (#317). One record serves the openers of one scan of a
/// paragraph, in the coordinates of the bytes it scans.
///
/// Once open, nothing but its ending ends or rejects a processing instruction, a comment, CDATA
/// or a declaration. A scan inside one that reads the opener of a later one of the same kind is
/// then in the state that a scan from that opener starts in, or, after `<?`, just after a `?`,
/// where it would end sooner, so the later scan ends no sooner than the earlier one. So when a
/// scan from an opener reaches the end of its bytes without its ending, a scan from a later
/// opener of that kind, over bytes that end no later, does too.
///
/// Tags need no record, as no two running scans of tags are ever both outside quoted values, or
/// both inside values quoted with the same quote, so that at most three read any byte. A scan
/// outside a quoted value rejects a `<`, so where a later scan starts, every earlier one still
/// running is inside a quoted value. A scan enters a value quoted with `"` or `'` only by reading
/// that quote, which ends the value of any scan inside one quoted with it, and a scan outside a
/// value that reads a quote enters a value or rejects it, so each quote keeps the two apart.
#[derive(Debug, Default)]
pub(crate) struct Unclosed {
    /// For each kind of ending, by `Ending`, the range from the `<` of an opener whose scan
    /// reached the end of the range without finding it to that end, or an empty range.
    ranges: [Range<usize>; 4],
    /// The length of the bytes that the record's scans read, once one has.
    length: Option<usize>,
    /// The bytes that scans have read, which tests count.
    #[cfg(test)]
    scanned: usize,
}

impl Unclosed {
    /// The end of the inline HTML construct whose `<` is at `start` in `bytes`, in the bytes
    /// before `limit`, or `None` when none starts there, as `HtmlText::scan` reads it. Each call
    /// with the same record must scan the same bytes.
    ///
    /// A record serves only openers in a range that ends no later than the one it was made in.
    /// In the inline parser, the range is always the same: it scans one range of a paragraph
    /// after another and gives up a pass at the first opener that fails in a range other than the
    /// last, so it makes records in the last range only.
    pub fn scan(
        &mut self,
        bytes: &[u8],
        start: usize,
        limit: usize,
        namespaces: bool,
    ) -> Option<usize> {
        debug_assert!(
            self.length.is_none_or(|length| length == bytes.len()),
            "a record serves scans of the same bytes"
        );
        self.length = Some(bytes.len());
        let after = &bytes[start + 1..limit];
        let ending = Ending::after(after);
        if let Some(ending) = ending {
            let range = &self.ranges[ending as usize];
            if range.start < start && limit <= range.end {
                return None;
            }
        }
        let (read, end) = HtmlText::read(after, namespaces);
        #[cfg(test)]
        {
            self.scanned += read;
        }
        match end {
            Read::Html => Some(start + 1 + read),
            Read::Rejected => None,
            Read::Unclosed => {
                if let Some(ending) = ending {
                    self.ranges[ending as usize] = start..limit;
                }
                None
            }
        }
    }
}

// Whether each line ending in `bytes` is followed by something other than a space, a tab or
// another line ending. The parser strips the spaces and tabs at the start of each continuation line
// of inline HTML, as of its paragraph (#256), and a blank line would end the paragraph.
fn continuation_lines_start(bytes: &[u8]) -> bool {
    !bytes
        .windows(2)
        .any(|pair| pair[0] == b'\n' && matches!(pair[1], b'\n' | b' ' | b'\t'))
}

#[cfg(test)]
mod tests {
    use super::{HtmlText, Unclosed};
    use alloc::string::String;

    /// Scan each `<` of `source` with one record, skipping the HTML found, as the inline parser
    /// does, and check each result against a scan of its own: the bytes read. This drives the
    /// record directly, not through the inline parser; `unclosed_inline_html_is_linear` in
    /// `tests/linear_time.rs` checks that the parser keeps one record for each pass over a
    /// paragraph.
    fn scanned(source: &str, namespaces: bool) -> usize {
        let bytes = source.as_bytes();
        let mut unclosed = Unclosed::default();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] != b'<' {
                at += 1;
                continue;
            }
            let end = unclosed.scan(bytes, at, bytes.len(), namespaces);
            let alone = HtmlText::scan(&bytes[at + 1..], namespaces).map(|length| at + 1 + length);
            assert_eq!(end, alone, "{source:?} at {at}");
            at = end.unwrap_or(at + 1);
        }
        unclosed.scanned
    }

    #[test]
    fn unclosed_inline_html_is_scanned_once_for_each_ending() {
        // The bytes are scanned to their end once for each kind of ending, and at most three
        // scans of tags read any byte, as `Unclosed` describes, so the bytes read stay within a
        // small multiple of the source, where a scan from each opener to the end would read
        // about the square of the openers over 2 times the length of one.
        for unit in [
            "<?",
            "<!--",
            "<![CDATA[",
            "<!A",
            "<?\nb ",
            "<!--\nb",
            "<?<!--<![CDATA[<!A",
            "<a b=\"",
            "<a b='\"",
            "</a ",
            "<a:b c=\"",
            "<!-x<![x<!",
        ] {
            for count in [1, 64, 512] {
                let source = String::from("a ") + &unit.repeat(count);
                for namespaces in [false, true] {
                    let read = scanned(&source, namespaces);
                    assert!(read <= 4 * source.len(), "{:?} x {}: {}", unit, count, read);
                }
            }
        }
        // Closed constructs, between and after unclosed ones, are still found.
        for source in [
            "<? <?x?> <? <!-- --> <!-- <![CDATA[ ]]> <!A> <!A",
            "<?<!--?>--><![CDATA[<!A]]>>",
            "<a b=\"<?\"><? <a b='<!--'>",
            "<!---> <!--> <?> ?> <![CDATA[]]]>",
        ] {
            scanned(source, true);
        }
    }
}

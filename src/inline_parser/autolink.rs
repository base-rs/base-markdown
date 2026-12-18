// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Literal URL and email recognition over source bytes, without tokens or owned strings.
use super::AutolinkPrefix;
use crate::util::{
    char::{classify, Kind},
    character_reference::{self, Reference},
    scheme::{scheme, SchemeKind, SCHEME_LENGTH_LIMIT},
};
use alloc::vec::Vec;

pub(super) struct Match {
    pub start: usize,
    pub end: usize,
    pub prefix: AutolinkPrefix,
}

/// Terminal punctuation depends on the rest of the word, not its URL prefix. Reuse that lookahead when an invalid domain leaves later prefixes to be scanned in the same fragment.
///
/// The last domain scanned is reused the same way: a `www` after `_` starts a domain inside the
/// one before it, which ends at the same byte, so each byte is scanned a constant number of times.
#[derive(Default)]
pub(super) struct Trail {
    start: usize,
    tail: usize,
    boundary: usize,
    limit: usize,
    host: Host,
    /// Whether the literals are in a table cell, where `\\|` is read as `|` (#477).
    cell: bool,
}

impl Trail {
    /// A trail for literals in a table cell, where `cell` holds, or elsewhere.
    pub(super) fn in_cell(cell: bool) -> Self {
        Self {
            cell,
            ..Self::default()
        }
    }

    fn suffix(&mut self, source: &str, start: usize, limit: usize) -> (usize, usize) {
        if self.limit == limit && start >= self.start && start < self.boundary {
            return (self.tail.max(start), self.boundary);
        }
        let (tail, boundary) = terminal_suffix(source, start, limit, self.cell);
        *self = Self {
            start,
            tail,
            boundary,
            limit,
            host: Host::default(),
            cell: self.cell,
        };
        (tail, boundary)
    }

    /// [`domain`] from `start`, with the `tail` and `boundary` of the last [`Trail::suffix`].
    ///
    /// A domain that starts inside the last one scanned with this suffix ends where it does: the
    /// bytes that end a domain do so wherever it starts, and the trailing `.` or `_` that end it
    /// are at or after its tail, which is the same or later for the later start but before the
    /// end of the last domain. So only its validity is decided again, from what was recorded.
    fn domain(
        &mut self,
        source: &str,
        start: usize,
        tail: usize,
        boundary: usize,
    ) -> (usize, bool) {
        if start < self.host.start || start >= self.host.end {
            self.host = Host::scan(source, start, tail, boundary);
        }
        (self.host.end, self.host.valid(source.as_bytes(), start))
    }
}

/// A scanned domain, which decides whether any domain that starts within it is valid.
#[derive(Default)]
struct Host {
    start: usize,
    end: usize,
    /// A domain that starts within this one before this offset has an `_`, or two separators in
    /// a row that make an empty label or a label that starts or ends with `-`.
    clean: usize,
}

impl Host {
    /// Where the domain that starts at `at` ends, and what makes the domains that start within it
    /// invalid. The domain runs up to the first byte that cannot be in one or the trailing
    /// punctuation before the end of the literal, and an `_` in it makes it invalid rather than
    /// ending it, so `www.a_b.c` is no link at all rather than a link to `www.a`.
    fn scan(source: &str, start: usize, tail: usize, boundary: usize) -> Self {
        let bytes = source.as_bytes();
        let mut at = start;
        let mut clean = start;
        while at < boundary {
            match bytes[at] {
                b'.' | b'_' if at >= tail => break,
                b'_' => {
                    clean = at + 1;
                    at += 1;
                }
                // Two separators in a row, except `--`, make an empty label or one that starts
                // or ends with `-`.
                byte @ (b'.' | b'-') => {
                    if at > start && matches!((bytes[at - 1], byte), (b'.', _) | (b'-', b'.')) {
                        clean = at;
                    }
                    at += 1;
                }
                // NUL is read as U+FFFD (#359), so it is classified with other characters.
                byte if byte.is_ascii() && byte != 0 => {
                    if ascii_whitespace(byte) || byte.is_ascii_punctuation() {
                        break;
                    }
                    at += 1;
                }
                _ => {
                    let character = source[at..boundary].chars().next().unwrap();
                    if classify(character) != Kind::Other {
                        break;
                    }
                    at += character.len_utf8();
                }
            }
        }
        Self {
            start,
            end: at,
            clean,
        }
    }

    /// Whether the domain from `start` within this one is a host name: not empty, with no `_`
    /// and no two separators in a row other than `--`, and neither starting nor ending with `.` or
    /// `-`.
    fn valid(&self, bytes: &[u8], start: usize) -> bool {
        let separator = |byte: u8| matches!(byte, b'.' | b'-');
        start >= self.clean
            && start < self.end
            && !separator(bytes[start])
            && !separator(bytes[self.end - 1])
    }
}

/// The prefix the parser adds to `text` to form its destination, when all of `text`, with
/// nothing around it, is one GFM literal autolink.
///
/// The parser looks for `www.` and scheme literals at each `.` and `:` before it looks for emails,
/// so an email is one only where no such literal forms in its text, judged at each marker as the
/// parser judges it, on the text as it is: `www.a` in `_www.a@b.cd` takes the `www.`, while
/// `www.a.@b.cd`, whose `www.` domain `a.` ends in a dot and so is no host name, is an email. Such an
/// email forms in phrasing only after an opener that no `]` closes, or a character such as `:`,
/// where no `www.` literal starts: `text` is judged after a character that lets one start, or,
/// unless `www_start`, after one that does not, after which `www.a@b.cd` is an email.
pub(crate) fn literal_autolink_prefix(text: &str, www_start: bool) -> Option<&'static str> {
    let whole = |found: Option<Match>| {
        found
            .filter(|found| found.start == 0 && found.end == text.len())
            .map(|found| found.prefix.as_str())
    };
    let bytes = text.as_bytes();
    let www = bytes.len() >= 4 && bytes[..4].eq_ignore_ascii_case(b"www.");
    let marker = if www {
        www_start.then_some(3)
    } else {
        text.find(':')
    };
    marker
        .and_then(|marker| whole(web(text, 0, marker, text.len(), &mut Trail::default())))
        .or_else(|| {
            let at = text.find('@')?;
            let mut trail = Trail::default();
            // The `www` that the text starts with starts no literal unless `www_start`.
            if memchr::memchr2_iter(b'.', b':', bytes)
                .filter(|&marker| www_start || !www || marker != 3)
                .any(|marker| web(text, 0, marker, text.len(), &mut trail).is_some())
            {
                return None;
            }
            whole(email(text, 0, at, text.len()))
        })
}

/// Add to `markers`, in order, the offsets from `from` on in `text` of the bytes that make GFM
/// literal autolinks of `text` as it is written in phrasing: the colon after a scheme, the dot
/// after `www`, and the `@` of an email. A backslash before each of them leaves no literal at it,
/// and one before a colon or dot also ends a URL or `www.` literal before it, though an email is
/// read through it (#360). The text before `from` is written already, and `www_start` says whether
/// what comes before `text` lets `www` start a literal. In a table cell (`cell`), `text` is read
/// as the parser reads it there, with `\|` as `|` (#477).
///
/// Whether a literal forms is decided within `text`. In phrasing, what follows it is another
/// node, which is written starting with punctuation. That ends a domain, except `_` from `_`
/// attention, which a host name cannot have, so a domain that runs on into the next node is never
/// valid, and `www.` or `https://` at the end of `text` needs no escape. A literal that would run on into a following text
/// sibling, which only a tree that is not normalized has, is not found. The scan
/// is linear: domains are scanned once, except that a `www` after `_` within a scanned domain is
/// taken to form, and an email's local part is scanned back to the byte before it.
pub(crate) fn literal_markers(
    text: &str,
    from: usize,
    www_start: bool,
    cell: bool,
    markers: &mut Vec<usize>,
) {
    let bytes = text.as_bytes();
    let mut suffixes = Trail::in_cell(cell);
    let mut scanned = 0;
    // Literals whose domains are invalid, which an escape before a later `@` can make valid.
    let mut invalid = Vec::new();
    for marker in memchr::memchr2_iter(b':', b'.', &bytes[from..]).map(|at| from + at) {
        let Some((start, domain_start, _)) = web_prefix(bytes, 0, marker, bytes.len()) else {
            continue;
        };
        if start == 0 && bytes[marker] == b'.' && !www_start {
            continue;
        }
        if domain_start < scanned {
            markers.push(marker);
            continue;
        }
        let (tail, boundary) = suffixes.suffix(text, domain_start, bytes.len());
        let (end, valid) = domain(text, domain_start, tail, boundary);
        scanned = end;
        if valid {
            markers.push(marker);
        } else {
            invalid.push((marker, domain_start, end));
        }
    }
    let web = markers.len();
    // An email is read through escapes, those in `text` and those written before the markers, as
    // the parser reads one (#360), so the escapes change no email but those at their own `@`:
    // `www.a@b.cd`, written `www\.a\@b.cd`, would link `www.a@b.cd` with its `@` unescaped, and
    // `a@b.c@d.ef`, which links `b.c@d.ef`, is written `a@b.c\@d.ef`, as the domain `b.c` runs into
    // the `@` escaped or not (#301).
    for at in memchr::memchr_iter(b'@', &bytes[from..]).map(|at| from + at) {
        if email(text, 0, at, bytes.len()).is_some() {
            markers.push(at);
        }
    }
    // An escape that a later email gets ends a literal at its `@`, which leaves out the trailing
    // punctuation before it, so `www.a..@b.cd` links `www.a` once its `@` is escaped. Such a domain
    // ends at the `@`: what is between is in the local part, and the only byte there that ends a
    // domain before it is `+`, which is not trailing. Each domain is scanned once more at most.
    let emails = markers.len();
    let mut next = web;
    for (marker, domain_start, end) in invalid {
        while next < emails && markers[next] < end {
            next += 1;
        }
        let Some(&at) = markers[web..emails].get(next - web) else {
            break;
        };
        if end == at {
            let (tail, boundary) = terminal_suffix(text, domain_start, at, cell);
            if domain(text, domain_start, tail, boundary).1 {
                markers.push(marker);
            }
        }
    }
    // The web markers found first and the emails are each in order, and so are those found last.
    if markers.len() > emails || (emails > web && web > 0) {
        markers.sort_unstable();
    }
}

/// Recognize a protocol colon or the dot after `www`. The lower bound excludes stripped container prefixes and preceding inline constructs.
pub(super) fn web(
    source: &str,
    minimum_start: usize,
    marker: usize,
    limit: usize,
    suffix_cache: &mut Trail,
) -> Option<Match> {
    let bytes = source.as_bytes();
    let (start, domain_start, prefix) = web_prefix(bytes, minimum_start, marker, limit)?;
    let (tail, boundary) = suffix_cache.suffix(source, domain_start, limit);
    let (mut at, valid) = suffix_cache.domain(source, domain_start, tail, boundary);
    if !valid {
        return None;
    }
    let mut opening = 0;
    let mut closing = 0;
    while at < boundary {
        let byte = bytes[at];
        if at >= tail && is_trailing(byte) && (byte != b')' || closing >= opening) {
            break;
        }
        if byte == b'(' {
            opening += 1;
        }
        if byte == b')' {
            closing += 1;
        }
        at += if byte.is_ascii() {
            1
        } else {
            source[at..limit].chars().next().unwrap().len_utf8()
        };
    }
    Some(Match {
        start,
        end: at,
        prefix,
    })
}

/// The start, the domain start and the prefix of a literal whose protocol colon or `www` dot is
/// at `marker`, judged from what comes before the domain.
fn web_prefix(
    bytes: &[u8],
    minimum_start: usize,
    marker: usize,
    limit: usize,
) -> Option<(usize, usize, AutolinkPrefix)> {
    match bytes[marker] {
        b':' => {
            if marker + 3 > limit || &bytes[marker + 1..marker + 3] != b"//" {
                return None;
            }
            let start = scheme_start(bytes, minimum_start, marker, u8::is_ascii_alphabetic);
            if !scheme(&bytes[start..marker]).is_some_and(|scheme| scheme.kind == SchemeKind::Host)
            {
                return None;
            }
            Some((start, marker + 3, AutolinkPrefix::None))
        }
        b'.' => {
            // A bare `www.` is no link, whether the text or the literal ends after it.
            if marker < minimum_start + 3
                || !bytes[marker - 3..marker].eq_ignore_ascii_case(b"www")
                || marker + 1 == limit
                || bytes[marker + 1] == b'\\'
            {
                return None;
            }
            let start = marker - 3;
            if start > minimum_start && !www_previous(bytes[start - 1]) {
                return None;
            }
            // The domain is what follows `www.`, so `www.` needs one: `www. a` is no link.
            Some((start, marker + 1, AutolinkPrefix::Https))
        }
        _ => None,
    }
}

/// Whether `www` after `byte` can start a literal: after whitespace, `*`, `_`, `~` or `(`, as in
/// cmark-gfm and the GFM spec. Not after `[` or `]`, which micromark allows: a `[` that opens a
/// link keeps any literal from starting while it is pending, and one that is escaped, as `\[`, or a
/// `]`, as `]www.a.com`, lets none start after it (#298).
pub(crate) fn www_previous(byte: u8) -> bool {
    matches!(
        byte,
        b'\t' | b'\r' | b'\n' | b' ' | b'(' | b'*' | b'_' | b'~'
    )
}

/// Where the domain that starts at `at` ends, and whether it is a host name as RFC 952 and RFC
/// 1123 define it, with non-ASCII alphanumerics allowed for internationalized names (RFC 5890):
/// labels of letters, digits and `-`, separated by `.`, none empty and none starting or ending
/// with `-`. See [`Host::scan`] for where it ends.
fn domain(source: &str, at: usize, tail: usize, boundary: usize) -> (usize, bool) {
    let host = Host::scan(source, at, tail, boundary);
    (host.end, host.valid(source.as_bytes(), at))
}

/// Find the terminal punctuation run once, so each URL needs linear work even with long punctuation or entity-like suffixes.
///
/// In a table cell (`cell`), `\\|` is read as `|`, which is no trailing punctuation, as cmark-gfm
/// takes the backslash out of the cell before it reads the cell's content (#477).
fn terminal_suffix(source: &str, start: usize, limit: usize, cell: bool) -> (usize, usize) {
    let bytes = source.as_bytes();
    let mut at = start;
    let mut tail = start;
    while at < limit {
        match bytes[at] {
            b'\\' if cell && at + 1 < limit && bytes[at + 1] == b'|' => {
                at += 2;
                tail = at;
            }
            // A backslash is never part of a host or URI, and browsers read it as `/`, so it ends the literal like the end of the text would.
            b'<' | b'\\' => break,
            b'&' => {
                let mut end = at + 1;
                while end < limit && bytes[end].is_ascii_alphabetic() {
                    end += 1;
                }
                if end > at + 1 && bytes.get(end) == Some(&b';') && end < limit {
                    at = end + 1;
                } else {
                    at += 1;
                    tail = at;
                }
            }
            byte if is_trailing(byte) => at += 1,
            byte if byte.is_ascii() => {
                if ascii_whitespace(byte) {
                    break;
                }
                at += 1;
                tail = at;
            }
            _ => {
                let character = source[at..limit].chars().next().unwrap();
                if classify(character) == Kind::Whitespace {
                    break;
                }
                at += character.len_utf8();
                tail = at;
            }
        }
    }
    (tail, at)
}

/// The start of the run of `word` bytes before the `:` at `colon`, scanning back at most one byte past the longest scheme so the work stays constant. A longer run is not a scheme.
fn scheme_start(bytes: &[u8], minimum_start: usize, colon: usize, word: fn(&u8) -> bool) -> usize {
    let mut start = colon;
    while start > minimum_start && colon - start <= SCHEME_LENGTH_LIMIT && word(&bytes[start - 1]) {
        start -= 1;
    }
    start
}

fn ascii_whitespace(byte: u8) -> bool {
    // Unicode classification also treats vertical tab as whitespace, unlike u8::is_ascii_whitespace.
    matches!(byte, b'\t'..=b'\r' | b' ')
}

/// Punctuation that a literal does not end in, as GFM and cmark-gfm's `autolink_delim` trim it:
/// `?`, `!`, `.`, `,`, `:`, `*`, `_`, `~`, `'` and `"`, a `)` that closes no `(` in the literal, and
/// `;` and `&` of what looks like a character reference. Not `]`, which cmark-gfm keeps, so a
/// literal runs on through a reference after it, as `www.c[r][]` is one link (#300); no `[`
/// before the literal is pending, or the literal would not start.
fn is_trailing(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'"' | b'\'' | b')' | b'*' | b',' | b'.' | b':' | b';' | b'?' | b'_' | b'~' | b'&'
    )
}

/// Whether `byte` can be in the local part of an email literal.
fn local_part(byte: u8) -> bool {
    matches!(byte, b'+' | b'-' | b'.' | b'0'..=b'9' | b'A'..=b'Z' | b'_' | b'a'..=b'z')
}

/// Whether an email literal can start after `byte` in the run of text it is found in: a byte that
/// its local part cannot hold, so that the local part starts after it, including `/` and `\`, as
/// in cmark-gfm, so `x/a@b.c` and `\a@b.c` link `a@b.c` (#302). An email always starts at the start
/// of a run, which other nodes end, but not an escape or character reference (#360).
pub(crate) fn email_may_follow(byte: u8) -> bool {
    !local_part(byte)
}

/// Whether the byte at `at` is escaped: whether an odd number of backslashes from `minimum_start`
/// on come directly before it. Only ASCII punctuation is escaped, which the caller checks.
fn escaped(bytes: &[u8], minimum_start: usize, at: usize) -> bool {
    bytes[minimum_start..at]
        .iter()
        .rev()
        .take_while(|&&byte| byte == b'\\')
        .count()
        % 2
        == 1
}

/// The longest character reference, `&` and a name of
/// [`CHARACTER_REFERENCE_NAMED_LENGTH_LIMIT`](crate::util::constant::CHARACTER_REFERENCE_NAMED_LENGTH_LIMIT)
/// and `;`, longer than any numeric one.
const REFERENCE_LENGTH_LIMIT: usize =
    crate::util::constant::CHARACTER_REFERENCE_NAMED_LENGTH_LIMIT + 2;

/// The byte that a character reference stands for, or 0 for one that stands for more than one
/// ASCII byte, which no email holds.
fn reference_byte(reference: &Reference) -> u8 {
    match reference {
        Reference::Named(index) => match crate::util::constant::CHARACTER_REFERENCES[*index]
            .1
            .as_bytes()
        {
            &[byte] if byte.is_ascii() => byte,
            _ => 0,
        },
        Reference::Numeric(character) if character.is_ascii() => *character as u8,
        Reference::Numeric(_) => 0,
    }
}

/// The character that the run of text holds at `at`, where one starts, and how many bytes spell
/// it: an escaped character, a character reference, read as cmark-gfm reads them before it looks
/// for emails, or the byte itself. `limit` is where the run ends.
fn unit(source: &str, at: usize, limit: usize) -> (u8, usize) {
    let bytes = source.as_bytes();
    match bytes[at] {
        b'\\' if at + 1 < limit && bytes[at + 1].is_ascii_punctuation() => (bytes[at + 1], 2),
        b'&' => character_reference::scan(source, at, limit)
            .map_or((b'&', 1), |(end, reference)| {
                (reference_byte(&reference), end - at)
            }),
        byte => (byte, 1),
    }
}

/// The character that ends at `at`, where one ends, read back as [`unit`] reads it, in a run that
/// starts at `minimum_start`, and where it starts. A character reference ends in `;`, and starts
/// at the last `&` before it, unescaped, not too far back, as no reference holds an `&`.
fn unit_before(source: &str, minimum_start: usize, at: usize) -> (u8, usize) {
    let bytes = source.as_bytes();
    let byte = bytes[at - 1];
    if byte == b';' {
        let from = at.saturating_sub(REFERENCE_LENGTH_LIMIT).max(minimum_start);
        if let Some(ampersand) =
            memchr::memrchr(b'&', &bytes[from..at - 1]).map(|index| from + index)
        {
            if !escaped(bytes, minimum_start, ampersand) {
                if let Some((end, reference)) = character_reference::scan(source, ampersand, at) {
                    if end == at {
                        return (reference_byte(&reference), ampersand);
                    }
                }
            }
        }
    }
    if byte.is_ascii_punctuation() && escaped(bytes, minimum_start, at - 1) {
        (byte, at - 2)
    } else {
        (byte, at - 1)
    }
}

/// Email expansion follows inline resolution and sees only a contiguous ordinary text run, which
/// starts at `minimum_start`, with its escapes and character references. Protocols already present
/// in the source retain their spelling.
///
/// As in cmark-gfm, which looks for emails in the text after escapes and character references,
/// each is read as the character it stands for (`unit`): in the local part, the `:` after an
/// address scheme and the scheme, the `@`, the domain and an `xmpp` resource, so `x\_a@b\-c.d`
/// links `x_a@b-c.d` (#360), and `a&#64;b&#46;c` links `a@b.c`. An escaped `@` ends a domain as
/// one does, but no email is found at it, so that an address can be written as text: `a\@b.c` is
/// text, though GitHub links it. Each run of backslashes is counted for the character after it
/// alone, and each reference read back no further than the longest one, so the scan stays linear.
pub(super) fn email(source: &str, minimum_start: usize, at: usize, limit: usize) -> Option<Match> {
    let bytes = source.as_bytes();
    let (byte, width) = unit(source, at, limit);
    if byte != b'@' || escaped(bytes, minimum_start, at) {
        return None;
    }
    let mut start = at;
    while start > minimum_start {
        let (byte, before) = unit_before(source, minimum_start, start);
        if !local_part(byte) {
            break;
        }
        start = before;
    }
    if start == at {
        return None;
    }
    let mut prefix = AutolinkPrefix::Mailto;
    let mut resource = false;
    if start > minimum_start {
        let (byte, colon) = unit_before(source, minimum_start, start);
        if byte == b':' {
            // The scheme, read back, at most one byte longer than the longest, which no scheme is.
            let mut name = [0; SCHEME_LENGTH_LIMIT + 1];
            let mut length = 0;
            let mut protocol = colon;
            while protocol > minimum_start && length < name.len() {
                let (byte, before) = unit_before(source, minimum_start, protocol);
                if !byte.is_ascii_alphanumeric() {
                    break;
                }
                length += 1;
                name[name.len() - length] = byte;
                protocol = before;
            }
            if let Some(SchemeKind::Address { resource: allowed }) =
                scheme(&name[name.len() - length..]).map(|scheme| scheme.kind)
            {
                start = protocol;
                prefix = AutolinkPrefix::None;
                // GFM lets an `xmpp:` address end in a `/resource`.
                resource = allowed;
            }
        }
    }
    // The domain must be a host name, as for `www.` and URLs, though the local part and an `xmpp`
    // resource may have `_`: each label of what comes before a resource holds something, no `_`,
    // and no `-` at either end.
    let mut end = at + width;
    let mut dot = false;
    let mut last = b'@';
    let mut host = true;
    let mut label = 0;
    let mut valid = true;
    while end < limit {
        let (byte, width) = unit(source, end, limit);
        match byte {
            b'-' | b'0'..=b'9' | b'A'..=b'Z' | b'_' | b'a'..=b'z' => {}
            b'/' if resource => {}
            b'.' if end + width < limit
                && unit(source, end + width, limit).0.is_ascii_alphanumeric() =>
            {
                dot = true;
            }
            _ => break,
        }
        if host {
            if matches!(byte, b'.' | b'/') {
                valid &= label > 0 && last != b'-';
                label = 0;
                host = byte == b'.';
            } else {
                label += 1;
                valid &= byte != b'_' && !(label == 1 && byte == b'-');
            }
        }
        last = byte;
        end += width;
    }
    if host {
        valid &= label > 0 && last != b'-';
    }
    // A domain that runs into another `@`, escaped or not, is no domain: as in cmark-gfm and
    // comrak, the address is the one at that `@`, whose local part is what comes between, judged on
    // its own, as comrak does, without the dots or address scheme before it (#301): `a@b.c@d.ef`
    // links `b.c@d.ef`, and `a@b.c@d` is text, where cmark-gfm counts the dot of `b.c` for `d` and
    // links `b.c@d`.
    if end < limit && unit(source, end, limit).0 == b'@' {
        return None;
    }
    if end == at + width || !dot || !valid || !matches!(last, b'.' | b'A'..=b'Z' | b'a'..=b'z') {
        return None;
    }
    Some(Match { start, end, prefix })
}

#[cfg(test)]
mod tests {
    use super::{email, web, Trail};
    use alloc::string::ToString;

    #[test]
    fn web_domains_paths_and_terminal_suffixes() {
        for (source, expected, prefix) in [
            ("https://example.com", "https://example.com", ""),
            (
                "(HTTPS://example.com/a(b)))",
                "HTTPS://example.com/a(b)",
                "",
            ),
            ("www.example.com&xxx;. ", "www.example.com", "https://"),
            (
                "www.example.com&xxx;b ",
                "www.example.com&xxx;b",
                "https://",
            ),
            ("www.example.com&. ", "www.example.com&", "https://"),
            (
                "www.example.com/?q=a(business)\".",
                "www.example.com/?q=a(business)",
                "https://",
            ),
            (
                "www.example.com/?q=(business))+ok",
                "www.example.com/?q=(business))+ok",
                "https://",
            ),
            // As in cmark-gfm, `]` is neither trailing punctuation nor an end (#300).
            (
                "www.example.com](target)",
                "www.example.com](target)",
                "https://",
            ),
            ("www.example.com]] ", "www.example.com]]", "https://"),
            ("www.example.com]. ", "www.example.com]", "https://"),
            ("www.example.com]x", "www.example.com]x", "https://"),
            ("www.example.com<after", "www.example.com", "https://"),
            (
                "www.點看.com/界\u{2003}after",
                "www.點看.com/界",
                "https://",
            ),
            ("www.例.jp", "www.例.jp", "https://"),
            ("www.a-b.c-d", "www.a-b.c-d", "https://"),
            ("www.a.b._", "www.a.b", "https://"),
            ("http://x.org\0", "http://x.org\0", ""),
            // A backslash ends the literal like the end of the text, so trailing punctuation before it is excluded.
            ("www.a\\_b.com", "www.a", "https://"),
            ("http://a.b/x\\y", "http://a.b/x", ""),
            ("https://a.b/c.\\", "https://a.b/c", ""),
        ] {
            let marker = source
                .find(':')
                .unwrap_or_else(|| source.find('.').unwrap());
            let found = web(source, 0, marker, source.len(), &mut Trail::default())
                .expect("valid web fixture has a literal autolink");
            assert_eq!(&source[found.start..found.end], expected, "{source:?}");
            assert_eq!(found.prefix.as_str(), prefix, "{source:?}");
        }
    }

    #[test]
    fn web_prefixes_and_domain_rejections() {
        for source in [
            "www.",
            // `www.` needs a domain after it.
            "www. ",
            "www.$",
            "www._a",
            "awww.example.com",
            ":www.example.com",
            "ahttp://example.com",
            "http:/example.com",
            "gopher://example.com",
            "tel://example.com",
            "sshh://example.com",
            "http://",
            "http://---/x",
            "www.aaa_bbb.ccc",
            // Domains are host names: no `_`, no empty label, and no label that starts or ends
            // with `-`. An invalid domain is no link, rather than a shorter one.
            "www.-a..b.c",
            "www.aaa_bbb.ccc.ddd",
            "www._a.b.c",
            "www.-a.b",
            "www.a-.b",
            "www.a..b",
            "www.a./b",
            "http://_a.b.c",
            "https://a_b.com",
            "www.aaa.bbb_ccc",
            "http://a_b.c/d",
            "www.\\x",
            "http://\\x",
        ] {
            let marker = source
                .find(':')
                .unwrap_or_else(|| source.find('.').unwrap());
            assert!(
                web(source, 0, marker, source.len(), &mut Trail::default()).is_none(),
                "{:?}",
                source
            );
        }
        assert!(web("www.a", 1, 3, 5, &mut Trail::default()).is_none());
        assert!(web("http://a", 1, 4, 8, &mut Trail::default()).is_none());
        assert!(web("www.a", 0, 0, 5, &mut Trail::default()).is_none());
        let source = "xwww.a";
        assert_eq!(
            web(source, 1, 4, source.len(), &mut Trail::default())
                .unwrap()
                .start,
            1
        );
    }

    #[test]
    fn repeated_invalid_domains_share_terminal_lookahead() {
        let repeated = "http://a_b.c/".repeat(4096);
        let source = repeated.clone() + "http://good.org/a(b))).";
        let mut trail = Trail::default();
        for start in (0..repeated.len()).step_by("http://a_b.c/".len()) {
            assert!(web(&source, 0, start + 4, source.len(), &mut trail).is_none());
            // Later candidates reuse the first domain's lookahead rather than replacing it with another whole-suffix scan.
            assert_eq!(trail.start, 7);
            assert_eq!(trail.boundary, source.len());
        }
        let found = web(&source, 0, repeated.len() + 4, source.len(), &mut trail).unwrap();
        assert_eq!(&source[found.start..found.end], "http://good.org/a(b)");
        assert_eq!(trail.start, 7);
    }

    #[test]
    fn domains_within_an_invalid_domain_share_its_scan() {
        let source = "www.a_".repeat(4096) + "www.a.b-c";
        let mut trail = Trail::default();
        for marker in (3..source.len() - 9).step_by("www.a_".len()) {
            assert!(web(&source, 0, marker, source.len(), &mut trail).is_none());
            // Later domains reuse the first domain's scan, which ran to the end.
            assert_eq!((trail.host.start, trail.host.end), (4, source.len()));
        }
        let found = web(&source, 0, source.len() - 6, source.len(), &mut trail).unwrap();
        assert_eq!(&source[found.start..], "www.a.b-c");
        assert_eq!(trail.host.start, 4);
        // Each domain is decided alone, from the defects recorded after its start.
        let source = "www.a_www.b-.c_www.-d..e_www.f--g";
        for (marker, valid) in [(3, false), (9, false), (18, false), (28, true)] {
            assert_eq!(
                web(source, 0, marker, source.len(), &mut trail).is_some(),
                valid,
                "{marker}"
            );
        }
    }

    #[test]
    fn terminal_cache_respects_boundaries_limits_and_ascii_classes() {
        let source = "http://a_b.c http://good.org).";
        let mut trail = Trail::default();
        assert!(web(source, 0, 4, source.len(), &mut trail).is_none());
        let old_boundary = trail.boundary;
        let marker = source.rfind(':').unwrap();
        let found = web(source, 0, marker, source.len(), &mut trail).unwrap();
        assert_eq!(trail.start, marker + 3);
        assert!(trail.start > old_boundary);
        assert_eq!(&source[found.start..found.end], "http://good.org");
        // Shorter views cannot reuse a boundary from a previous fragment.
        assert_eq!(trail.suffix(source, 0, 4), (4, 4));
        assert_eq!(trail.limit, 4);
        // A later candidate consisting entirely of trailing punctuation starts at its own offset.
        let source = "abc.)";
        assert_eq!(trail.suffix(source, 0, source.len()), (3, 5));
        assert_eq!(trail.suffix(source, 4, source.len()), (4, 5));
        // Moving backward similarly refreshes the cache.
        assert_eq!(trail.suffix(source, 1, source.len()), (3, 5));
        assert_eq!(trail.suffix(source, 0, source.len()), (3, 5));
        for byte in 0..=0x7f {
            let mut source = "http://x/".to_string();
            source.push(char::from(byte));
            source.push('x');
            let found = web(&source, 0, 4, source.len(), &mut Trail::default()).unwrap();
            assert_eq!(
                found.end < source.len(),
                char::from(byte).is_whitespace() || byte == b'<' || byte == b'\\',
                "{byte}"
            );
        }
    }

    #[test]
    fn email_protocols_domain_rules_and_text_boundaries() {
        for (source, expected, prefix) in [
            ("a.b-c_d@a.b.", "a.b-c_d@a.b", "mailto:"),
            ("，example@example.com", "example@example.com", "mailto:"),
            ("mailto:a@example.org/path", "mailto:a@example.org", ""),
            ("XMPP:a@example.org/path.", "XMPP:a@example.org/path", ""),
            ("mmmmailto:a@example.org", "a@example.org", "mailto:"),
            ("a@b.c\\d", "a@b.c", "mailto:"),
            ("a_b@c-d.e", "a_b@c-d.e", "mailto:"),
            ("xmpp:a@b.c/x_y", "xmpp:a@b.c/x_y", ""),
            // As on GitHub, after `/` and `\` (#302).
            ("/a@a.b", "a@a.b", "mailto:"),
            ("\\a@a.b", "a@a.b", "mailto:"),
            // Through escapes (#360).
            ("x\\_a@b\\-c\\.d", "x\\_a@b\\-c\\.d", "mailto:"),
            ("mailto\\:a@b.c", "mailto\\:a@b.c", ""),
            ("xmpp:a@b.c\\/r", "xmpp:a@b.c\\/r", ""),
            ("\\\\_a@b.c", "_a@b.c", "mailto:"),
            ("mailto\\\\:a@b.c", "a@b.c", "mailto:"),
            ("a@b.c\\\\", "a@b.c", "mailto:"),
        ] {
            let at = source.find('@').unwrap();
            let found = email(source, 0, at, source.len())
                .expect("valid email fixture has a literal autolink");
            assert_eq!(&source[found.start..found.end], expected, "{source:?}");
            assert_eq!(found.prefix.as_str(), prefix, "{source:?}");
        }
        for source in [
            "a@domain",
            "a@domain.",
            "a@a.b-",
            "a@a.b_",
            "a@a.b0",
            "@a.b",
            // A domain that runs into another `@` is none (#301).
            "a@b.c@d.e",
            "a@b@c.d",
            "a@界.com",
            "a@a_b.c",
            "aaa@a.b_.c",
            "a@b_c.com",
            "a@-b.com",
            "a@b-.com",
            "a@.b.com",
            // Escaped (#360).
            "a\\@b.c",
            "a@b.c\\@d.e",
            "a@b.c\\-",
            "a@b\\_c.d",
            "a@\\-b.c",
            "a@b.\\.c",
        ] {
            let at = source.find('@').unwrap();
            assert!(email(source, 0, at, source.len()).is_none(), "{:?}", source);
        }
        assert!(email("aa@a.b", 2, 2, 6).is_none());
    }
}

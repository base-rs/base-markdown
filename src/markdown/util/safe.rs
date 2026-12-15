// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! JS equivalent <https://github.com/syntax-tree/mdast-util-to-markdown/blob/fd6a508/lib/util/safe.js>
use alloc::string::String;
use core::fmt::Write as _;

/// Backslash-escape ASCII punctuation when allowed, otherwise use a character reference.
pub fn write_literal(output: &mut String, character: char, backslash: bool) {
    if backslash && character.is_ascii_punctuation() {
        output.push('\\');
        output.push(character);
    } else {
        write!(output, "&#x{:X};", u32::from(character)).expect("String writing is infallible");
    }
}

/// Escape the character at `position` in place.
pub fn escape_at(output: &mut String, position: usize) {
    let character = output[position..]
        .chars()
        .next()
        .expect("an escaped position is a character boundary");
    let mut written = String::new();
    write_literal(&mut written, character, true);
    output.replace_range(position..position + character.len_utf8(), &written);
}

/// Whether `text` ends in an odd number of backslashes.
pub fn escapes_next(text: &str) -> bool {
    text.bytes().rev().take_while(|&byte| byte == b'\\').count() % 2 == 1
}

pub struct EscapeInfos {
    pub after: bool,
    pub before: bool,
    /// Only the rule that keeps a `*` or `_` from taking part in attention asks for it, which a
    /// run that can neither open nor close attention does not need (#293).
    pub attention: bool,
    /// Apply only if the escaped `<` would otherwise start an email autolink in the written text.
    pub email: bool,
}

/// JS: <https://github.com/syntax-tree/mdast-util-to-markdown/blob/fd6a508/lib/util/safe.js#L148>.
pub fn write_backslashes(value: &str, after: &str, results: &mut String) {
    let mut start = 0;
    let bytes = value.as_bytes();
    let mut at = 0;
    while let Some(offset) = memchr::memchr(b'\\', &bytes[at..]) {
        let position = at + offset;
        let next = bytes.get(position + 1).or_else(|| after.as_bytes().first());
        if next.is_some_and(u8::is_ascii_punctuation) {
            results.push_str(&value[start..position]);
            results.push('\\');
            start = position;
        }
        // Upstream matches with a lookahead, so the next backslash is checked as well.
        at = position + 1;
    }
    results.push_str(&value[start..]);
}

#[cfg(test)]
pub fn escape_backslashes(value: &str, after: &str) -> String {
    let mut output = String::new();
    write_backslashes(value, after, &mut output);
    output
}

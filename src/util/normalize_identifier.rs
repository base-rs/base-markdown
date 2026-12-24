// Released under the MIT License.
// Copyright, 2022-2025, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! Normalize identifiers.
use crate::byte_scan::AsciiSet;
use alloc::string::String;

static WHITESPACE: AsciiSet = AsciiSet::new(b" \t\r\n");

/// Normalize an identifier, as found in [references][label_end] and
/// [definitions][definition], so it can be compared when matching.
///
/// This collapses whitespace found in markdown (`\t`, `\r`, `\n`, and ` `)
/// into one space, trims it (as in, dropping the first and last space), and
/// then performs unicode case folding twice: first by lowercasing uppercase
/// characters, and then uppercasing lowercase characters.
///
/// The identifier is that of the label as the parser stores it, where a NUL
/// is U+FFFD, as `CommonMark` asks (§2.3), so a label read from the source,
/// which holds the NUL, and one stored, which holds U+FFFD, normalize alike.
/// Line endings need nothing of the kind, as whitespace is collapsed.
///
/// Some characters are considered “uppercase”, such as U+03F4 (`ϴ`), but if
/// their lowercase counterpart (U+03B8 (`θ`)) is uppercased will result in a
/// different uppercase character (U+0398 (`Θ`)).
/// Hence, to get that form, we perform both lower- and uppercase.
///
/// Performing these steps in that order works, but the inverse does not work.
/// To illustrate, say the source markdown contains two identifiers
/// `SS` (U+0053 U+0053) and `ẞ` (U+1E9E), which would be lowercased to
/// `ss` (U+0073 U+0073) and `ß` (U+00DF), and those in turn would both
/// uppercase to `SS` (U+0053 U+0053).
/// If we’d inverse the steps, for `ẞ`, we’d first uppercase without a
/// change, and then lowercase to `ß`, which would not match `ss`.
///
/// ## Examples
///
/// ```rust ignore
/// base_markdown::util::normalize_identifier::normalize_identifier;
///
/// assert_eq!(normalize_identifier(" a "), "A");
/// assert_eq!(normalize_identifier("a\t\r\nb"), "A B");
/// assert_eq!(normalize_identifier("ПРИВЕТ"), "ПРИВЕТ");
/// assert_eq!(normalize_identifier("Привет"), "ПРИВЕТ");
/// assert_eq!(normalize_identifier("привет"), "ПРИВЕТ");
/// ```
///
/// ## References
///
/// * [`micromark-util-normalize-identifier` in `micromark`](https://github.com/micromark/micromark/tree/main/packages/micromark-util-normalize-identifier)
///
/// [definition]: crate::definitions
/// [label_end]: crate::inline_parser
pub fn normalize_identifier(value: &str) -> String {
    // Note: it’ll grow a bit smaller for consecutive whitespace.
    let mut result = String::with_capacity(value.len());
    normalize_identifier_into(value, &mut result);
    result
}

/// Normalize into reusable storage. ASCII labels need no allocation after capacity is established.
/// Whether `value` normalizes to `identifier` ([`normalize_identifier`]), found without building
/// the normalized form where `value` is ASCII, as every label of most documents is, which a
/// document checks for each footnote call and definition it is given (#212).
pub(crate) fn normalizes_to(value: &str, identifier: &str) -> bool {
    if !plain(value.as_bytes()) {
        return normalize_identifier(value) == identifier;
    }
    // The words of `value`, apart by runs of whitespace, uppercased, with one space between them.
    let mut expected = identifier.bytes();
    let mut words = value
        .split([' ', '\t', '\r', '\n'])
        .filter(|word| !word.is_empty());
    let mut first = true;
    words.all(|word| {
        let apart = first || expected.next() == Some(b' ');
        first = false;
        apart
            && word
                .bytes()
                .all(|byte| expected.next() == Some(byte.to_ascii_uppercase()))
    }) && expected.next().is_none()
}

pub(crate) fn normalize_identifier_into(value: &str, result: &mut String) {
    collapse_whitespace_into(value, result);
    if plain(result.as_bytes()) {
        result.make_ascii_uppercase();
    } else {
        store_nul(result);
        *result = fold_unicode_identifier(result);
    }
}

/// Reference matching uses lowercase ASCII so canonical source labels can be borrowed.
/// Footnote identifiers retain the original uppercase form because it is visible in HTML.
pub(crate) fn normalize_reference_identifier_into(value: &str, result: &mut String) {
    collapse_whitespace_into(value, result);
    if plain(result.as_bytes()) {
        result.make_ascii_lowercase();
    } else {
        store_nul(result);
        *result = fold_unicode_identifier(result);
        result.make_ascii_lowercase();
    }
}

/// Whether `bytes` are ASCII without a NUL, each in `1..=0x7F`, as nearly every label is, whose
/// identifier needs no Unicode folding and no U+FFFD ([`normalize_identifier`]). It costs what
/// [`str::is_ascii`] does, eight bytes at a time: a word's bytes are all in the range exactly where
/// neither it nor it less one in each byte has a high bit set, as a zero byte borrows into its own.
#[inline]
fn plain(bytes: &[u8]) -> bool {
    const ONES: u64 = u64::from_ne_bytes([0x01; 8]);
    const HIGHS: u64 = u64::from_ne_bytes([0x80; 8]);
    let plain_word = |word: &[u8; 8]| {
        let word = u64::from_ne_bytes(*word);
        (word | word.wrapping_sub(ONES)) & HIGHS == 0
    };
    match bytes.as_rchunks::<8>().1.last() {
        // The last eight bytes, which may overlap the words before them, end the check.
        Some(last) => bytes.as_chunks::<8>().0.iter().all(plain_word) && plain_word(last),
        None => bytes.iter().all(|&byte| byte.wrapping_sub(1) < 0x7F),
    }
}

/// Write each NUL of `value` as the U+FFFD it is stored as.
fn store_nul(value: &mut String) {
    if memchr::memchr(0, value.as_bytes()).is_some() {
        *value = value.replace('\0', "\u{FFFD}");
    }
}

fn fold_unicode_identifier(value: &str) -> String {
    // Only non-ASCII uppercase scalars can change the composed uppercase result when lowercased first. Other scalars can uppercase directly.
    if value
        .chars()
        .any(|character| !character.is_ascii() && character.is_uppercase())
    {
        value.to_lowercase().to_uppercase()
    } else {
        value.to_uppercase()
    }
}

fn collapse_whitespace_into(value: &str, result: &mut String) {
    result.clear();
    let mut remaining = value;
    while !remaining.is_empty() {
        let end = WHITESPACE.find(remaining.as_bytes());
        if end > 0 {
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(&remaining[..end]);
        }
        remaining = &remaining[end..];
        let padding = remaining
            .bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
            .count();
        remaining = &remaining[padding..];
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;

    // `plain` reads bytes eight at a time, the last eight overlapping, and finds a label ASCII
    // without a NUL exactly where every byte is in `1..=0x7F`: every byte, at each place in labels
    // of up to 24 bytes, short and long, which the words and the last of them cover.
    #[test]
    fn plain_bytes_are_ascii_without_nul() {
        for length in 0..=24 {
            for at in 0..length {
                for byte in 0..=u8::MAX {
                    let mut bytes = alloc::vec![b'a'; length];
                    bytes[at] = byte;
                    assert_eq!(
                        super::plain(&bytes),
                        (1..=0x7F).contains(&byte),
                        "{byte:#x} at {at} of {length}"
                    );
                }
            }
            assert!(super::plain(&alloc::vec![0x7F; length]));
        }
    }

    #[test]
    fn unicode_folding_matches_string_casing_for_every_scalar() {
        use core::convert::TryFrom;
        // Each scalar folds as `str` casing folds it, but for whitespace, which collapses to
        // nothing, and NUL, which is the U+FFFD it is stored as. The scalars are checked in
        // blocks, on a few threads.
        const BLOCK: u32 = 0x1000;
        let blocks = usize::try_from(u32::from(char::MAX) / BLOCK + 1).unwrap();
        crate::test_parallel::map(blocks, |block| {
            let block = u32::try_from(block).unwrap() * BLOCK;
            let mut value = String::new();
            let mut result = String::new();
            for character in (block..block + BLOCK).filter_map(char::from_u32) {
                value.clear();
                value.push(character);
                let expected = if matches!(character, ' ' | '\t' | '\r' | '\n') {
                    String::new()
                } else if character == '\0' {
                    String::from('\u{FFFD}')
                } else {
                    value.to_lowercase().to_uppercase()
                };
                super::normalize_identifier_into(&value, &mut result);
                assert_eq!(result, expected, "{character:?}");
                super::normalize_reference_identifier_into(&value, &mut result);
                assert_eq!(result, expected.to_ascii_lowercase());
            }
        });
    }

    #[test]
    fn contextual_casing_and_expansion() {
        let mut result = String::from("stale scratch");
        for value in [
            "ΟΣ",
            "ΟΣΑ",
            "ΟΣ\u{301}",
            "ΣΣ",
            "Σ\u{345}Σ",
            "Σ'Σ",
            " Σ\tΣ\r\nΣ ",
            "ẞ ß SS",
            "İ ı I i",
            "ϴ θ Θ",
            "ﬃ ǰ ΐ",
            "a\u{a0}B\u{2003}Σ",
        ] {
            let collapsed = value
                .split([' ', '\t', '\r', '\n'])
                .filter(|part| !part.is_empty())
                .collect::<alloc::vec::Vec<_>>()
                .join(" ");
            let expected = collapsed.to_lowercase().to_uppercase();
            super::normalize_identifier_into(value, &mut result);
            assert_eq!(result, expected);
            super::normalize_reference_identifier_into(value, &mut result);
            assert_eq!(result, expected.to_ascii_lowercase());
        }
    }

    // `normalizes_to` agrees with comparing `normalize_identifier`'s result, without building it
    // for an ASCII value (#212).
    #[test]
    fn normalizes_to_matches_normalizing() {
        let values = [
            "a",
            "A",
            "ab",
            " a\tb\r\nc ",
            "a  b",
            "",
            " ",
            "a b",
            "ab ",
            "Σ",
            "ß",
            "a\u{a0}b",
            "x y z",
        ];
        for value in values {
            for identifier in values
                .iter()
                .map(|value| super::normalize_identifier(value))
                .chain([
                    "A B C".into(),
                    "AB".into(),
                    "A".into(),
                    "A ".into(),
                    " A".into(),
                ])
            {
                assert_eq!(
                    super::normalizes_to(value, &identifier),
                    super::normalize_identifier(value) == identifier,
                    "{value:?} {identifier:?}"
                );
            }
        }
    }

    #[test]
    fn labels_preserve_collapsed_spaces_and_unicode_folding() {
        assert_eq!(super::normalize_identifier(" a\tb\r\nc "), "A B C");
        assert_eq!(super::normalize_identifier(""), "");
        assert_eq!(super::normalize_identifier("a  b"), "A B");
        assert_ne!(
            super::normalize_identifier("a b"),
            super::normalize_identifier("ab")
        );
        assert_eq!(super::normalize_identifier("ẞ ϴ"), "SS Θ");
    }

    #[test]
    fn labels_collapse_only_markdown_whitespace() {
        assert_eq!(super::normalize_identifier(" \t\r\n "), "");
        assert_eq!(
            super::normalize_identifier("a\u{a0}b\u{2003}c"),
            "A\u{a0}B\u{2003}C"
        );
        assert_eq!(super::normalize_identifier("İ\tẞ\nϴ"), "I\u{307} SS Θ");
    }

    #[test]
    fn labels_scan_whole_runs_across_chunk_boundaries() {
        for length in [15, 16, 17, 31, 32, 33, 63, 64, 65] {
            let word = "a".repeat(length);
            let value = alloc::format!("\t{word}\r\n  \t{word}\n");
            let expected = alloc::format!("{} {}", word.to_uppercase(), word.to_uppercase());
            let mut result = alloc::string::String::from("old value");
            super::normalize_identifier_into(&value, &mut result);
            assert_eq!(result, expected);
        }
    }
}

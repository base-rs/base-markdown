// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use super::InlineParser;
use crate::{EventParser, ParseOptions};
use alloc::{format, string::String, vec::Vec};

/// The column of `at` as found by scanning back to the start of its line, as the parser once did
/// for each tab in a label.
fn scanned(source: &str, at: usize) -> usize {
    let bytes = source.as_bytes();
    let start = memchr::memrchr2(b'\r', b'\n', &bytes[..at]).map_or(0, |index| index + 1);
    bytes[start..at].iter().fold(1, |column, byte| {
        column
            + if *byte == b'\t' {
                4 - (column - 1) % 4
            } else {
                1
            }
    })
}

#[test]
fn columns_are_counted_on_from_the_last_position_found() {
    let source = "a\tb\t\tc\r\n\t é\td\re\n\n\tf\r\r\n> \t\tg";
    // Forward, backward and back to the start, across every kind of line ending.
    let mut positions: Vec<usize> = (0..=source.len()).collect();
    positions.extend((0..=source.len()).rev());
    positions.extend((0..=source.len()).step_by(3));
    positions.extend([source.len(), 0, source.len(), 9, 3, 12]);
    let mut parser = InlineParser::default();
    for at in positions {
        assert_eq!(parser.column(source, at), scanned(source, at), "at {at}");
    }
}

/// The bytes read to find the columns of tabs in the labels of `source`, as one parse delivers
/// its events.
fn columns_read(source: &str) -> usize {
    let options = ParseOptions::default();
    let mut parser = EventParser::new(source, &options);
    for event in parser.by_ref() {
        event.unwrap();
    }
    parser.columns_read()
}

#[test]
fn finding_the_columns_of_tabs_in_labels_is_linear() {
    // Labels with tabs across a line, in a block quote, in link text, in the cells of a table
    // row as wide as its head, and over the lines of a paragraph that the parser scans again,
    // joined, when a code span opens on one line of a block quote and closes on the next.
    // Scanning back to the start of the line for each label read about the square of the labels
    // times their length over 2.
    //
    // And labels read after `]`, and again as a footnote call, that go on to the next line, which
    // the second read goes back from and goes over again. After long leading spaces, which do not
    // count towards the 999 characters of a label, this reads each space about three times: once
    // by the first read, once by the second, and once going back to the start of the line. That
    // is the most, as labels do not overlap and the pass that scans a paragraph fragment by
    // fragment stops at the first label that crosses a line, so the bound here is four times.
    let spaces = " ".repeat(4000);
    let shapes: [(&str, &dyn Fn(usize) -> String); 8] = [
        ("one line", &|count| "[^\t]".repeat(count)),
        ("references", &|count| {
            String::from("[a]: /u\n\n") + &"[x][\ta] ".repeat(count)
        }),
        ("block quote", &|count| {
            String::from("> ") + &"[^\t]".repeat(count)
        }),
        ("link text", &|count| {
            String::from("[a]: /u\n\n") + &"[y [x][\ta]](u) ".repeat(count)
        }),
        ("table row", &|count| {
            format!(
                "[a]: /u\n\n{}|\n{}|\n{}|\n",
                "|a".repeat(count),
                "|-".repeat(count),
                "|[x][\ta]".repeat(count)
            )
        }),
        ("joined again", &|count| {
            String::from("[a]: /u\n\n> ") + &"[x][\ta] [x][\ta] `\n> `".repeat(count) + "\n"
        }),
        ("read again", &|count| {
            String::from("[a]: /u\n\n") + &"[x][\ta] [][^\tb\nc\td ".repeat(count)
        }),
        ("read again after spaces", &|count| {
            String::from("[a]: /u\n\n[x][^\tb\n")
                + &format!("{spaces}c\td [x][^\te\n").repeat(count)
        }),
    ];
    for (name, shape) in shapes {
        for count in [1, 64, 512] {
            let source = shape(count);
            let read = columns_read(&source);
            assert!(read > 0, "{} x {}", name, count);
            assert!(
                read <= 4 * source.len(),
                "{} x {}: {} bytes read for {}",
                name,
                count,
                read,
                source.len()
            );
        }
    }
    // A label without a tab needs no column.
    assert_eq!(columns_read(&String::from("[^a] [x][a]\n\n[a]: /u")), 0);
}

// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_serializer_table.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::markdown_serializer_table::built_table;
use base_markdown::{to_markdown, AlignKind, Document, ParseOptions};
use pretty_assertions::assert_eq;
use support::unchanged_by_normalize;

#[test]
fn rows_are_written_with_the_cells_they_have() {
    // Each row is written with its cells, and a row of none with one empty cell, and the
    // delimiter row has a cell for each cell of the head, which defines the columns, aligned as
    // the table aligns its column, or not where it has no alignment for it, as normalizing gives
    // them, so that the table reads back as the normalized one.
    for (alignments, rows, expected) in [
        (
            &[AlignKind::Left, AlignKind::Right][..],
            &[&["a"][..], &[], &["b", "c", "d"]][..],
            "| a |\n| :--- |\n|  |\n| b | c | d |\n",
        ),
        (
            &[AlignKind::Center],
            &[&["a", "b"][..], &["c"]],
            "| a | b |\n| :---: | --- |\n| c |\n",
        ),
        (&[], &[&[][..], &["c"]], "|  |\n| --- |\n| c |\n"),
    ] {
        let document = unsettled(built_table(alignments, rows));
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, expected);
        let normalized = support::normalized(document.clone());
        assert_eq!(to_markdown(&normalized).unwrap(), output);
        let read = Document::parse(output.as_str(), &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&read));
        assert_eq!(to_markdown(&read).unwrap(), output);
    }
}

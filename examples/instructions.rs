// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Run one stage on one workload, for the instruction gate, `cargo bake benchmark:instructions`,
//! which counts the instructions of the stage's function alone under callgrind
//! (`design/performance.md`):
//!
//! ```sh
//! instructions STAGE PRESET FILE
//! ```
//!
//! `STAGE` is `events`, `parse`, `html`, `normalize`, `commit` or `markdown`. `PRESET` is `cm` or
//! `gfm`, as the comparison harness runs them (`benches/comparison/`), CommonMark, or GFM without
//! footnotes, or `default`, [`Options::default`], which most callers use; each with raw HTML and
//! every protocol allowed. What a stage needs first, such as the session that `normalize` and
//! `commit` take and the document that `markdown` takes, is made outside its function, and each
//! operation is counted by one stage alone.
//!
//! The gate counts each stage with `--toggle-collect=*::stage_NAME`, which toggles callgrind's
//! counting at each entry to a function the pattern names and at its exit, nested ones too. So a
//! stage's function must be neither generic nor recursive, and hold nothing whose path ends in
//! its name, such as a nested `fn` of that name (a closure's path ends in `{{closure}}`), so that
//! the pattern names it once and nothing inside it. A lifetime parameter, as a session's brand,
//! leaves one function.

use base_markdown::stream::EventKind;
use base_markdown::{Document, Editor, EventParser, MarkdownOptions, Options};
use std::hint::black_box;

#[inline(never)]
fn stage_events(source: &str, options: &Options) {
    for event in EventParser::new(source, &options.parse) {
        let _ = black_box(event);
    }
}

#[inline(never)]
fn stage_parse<'a>(source: &'a str, options: &Options) -> Document<&'a str> {
    Document::parse(source, &options.parse).unwrap()
}

#[inline(never)]
fn stage_html(source: &str, options: &Options) -> String {
    base_markdown::to_html_with_options(source, options)
}

/// `Editor::normalize` alone, of a parsed document, in a session that `committed` opens and
/// commits (`design/spelling.md`, *Scope*).
#[inline(never)]
fn stage_normalize(editor: &mut Editor<'_, &str>) {
    editor.normalize();
}

/// A plain commit alone, of a session that detached each top-level block of a committed document
/// and attached it back where it was (`edit_every_block`): so every block is edited, and so marked
/// once settling marks, and the commit normalizes the root's tree, keeps every spelling and
/// compacts. It measures the commit that
/// compacts, as where a session unlinked or made a node, not one that gives the arena back as it
/// is (`design/spelling.md`, *The commit's compaction*). Until settling replaces it, most of the
/// count is the interim `normalize`, so a change to the compaction alone moves it by a fraction.
#[inline(never)]
fn stage_commit<'a>(editor: Editor<'_, &'a str>) -> Document<&'a str> {
    editor.commit()
}

/// The parsed `document`, normalized, which the `normalize` stage counts, and committed, as
/// `commit` and `markdown` take it.
fn committed(document: Document<&str>) -> Document<&str> {
    document.edit(MarkdownOptions::default(), |mut editor| {
        stage_normalize(&mut editor);
        editor.commit()
    })
}

/// Where `document`'s arena is, by its root's slot: a commit that compacts moves the tree into a
/// fresh arena while the old one still holds it, so its root's slot is elsewhere after, and one
/// that gives the arena back as it is leaves it in place.
fn arena(document: &Document<&str>) -> usize {
    document
        .slots()
        .next()
        .flatten()
        .map_or(0, |root| core::ptr::from_ref(root) as usize)
}

/// Detach each top-level block of the session's document, and attach it back before the node
/// that followed it, which leaves the tree as it was, with every block edited, and give how many
/// it detached.
fn edit_every_block(editor: &mut Editor<'_, &str>) -> usize {
    let root = editor.view().root();
    let blocks: Vec<_> = root
        .children()
        .filter(|node| !matches!(node.kind(), EventKind::Separator { .. }))
        .map(|node| (node.id(), node.next_sibling().map(|next| next.id())))
        .collect();
    let root = root.id();
    for &(block, next) in &blocks {
        editor.detach(block).unwrap();
        editor.attach(root, block, next).unwrap();
    }
    blocks.len()
}

/// The canonical write, of a normalized document (`design/layers.md`).
#[inline(never)]
fn stage_markdown(document: &Document<&str>) -> Option<String> {
    base_markdown::to_markdown(document).ok()
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, stage, preset, path] = arguments.as_slice() else {
        panic!("usage: instructions STAGE PRESET FILE");
    };
    let source = std::fs::read_to_string(path).unwrap();
    let mut options = match preset.as_str() {
        "cm" => Options::commonmark(),
        "gfm" => Options::gfm(),
        "default" => Options::default(),
        other => panic!("unknown preset {}", other),
    };
    if preset == "gfm" {
        options.parse.footnote = false;
    }
    options.compile.allow_dangerous_html = true;
    options.compile.allow_dangerous_protocol = true;
    let source = black_box(source.as_str());
    match stage.as_str() {
        "events" => stage_events(source, &options),
        "parse" => drop(black_box(stage_parse(source, &options))),
        "html" => drop(black_box(stage_html(source, &options))),
        "normalize" => drop(black_box(committed(stage_parse(source, &options)))),
        "commit" => {
            let document = committed(stage_parse(source, &options));
            let before = arena(&document);
            let mut detached = 0;
            let document = document.edit(MarkdownOptions::default(), |mut editor| {
                detached = edit_every_block(&mut editor);
                stage_commit(editor)
            });
            // The stage measures the commit that compacts, so a change that stopped it compacting
            // here fails the gate rather than shrinking the stage. A document with no top-level
            // block has nothing to detach, and its commit gives the arena back as it is.
            assert!(
                detached == 0 || arena(&document) != before,
                "the commit stage's commit compacts where it detached a top-level block"
            );
            drop(black_box(document));
        }
        "markdown" => {
            let document = committed(stage_parse(source, &options));
            drop(black_box(stage_markdown(&document)));
        }
        other => panic!("unknown stage {}", other),
    }
}

// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// The editing session (`design/semantic-api.md`): the bindings that it lends are those that
// `Document::resolve` builds, after any edit made through it.

mod support;

use base_markdown::stream::{EventKind, Reference, Tag, Target, Text};
use base_markdown::{
    Document, Editor, InsertOptions, MarkdownOptions, NodeId, ParseOptions, ReferenceKind,
    Resolution,
};
use std::collections::BTreeSet;
use support::corpus::{Random, BLOCKY};

// What `resolution` gives for each of `ids`: where it leads, and the events of the subtree under
// it, which show each reference and footnote call bound or as its text.
fn bound<S: AsRef<str>>(resolution: &Resolution<'_, S>, ids: &BTreeSet<NodeId>) -> Vec<String> {
    ids.iter()
        .map(|&id| {
            let events: Vec<_> = resolution.subtree_events(id).collect();
            format!("{:?} {:?}", resolution.destination(id), events)
        })
        .collect()
}

// Assert that the editor's bindings give, for every node that an ID can name, what a fresh
// resolution gives, where `ids` holds every such node of the arena, and `unnamed` counts the
// slots that none names: the nodes that normalizing freed, those it added among them.
fn assert_bindings(
    editor: &mut Editor<'_, String>,
    ids: &BTreeSet<NodeId>,
    unnamed: usize,
    context: &str,
) {
    let arena = editor.document().slots().len();
    assert_eq!(ids.len() + unnamed, arena, "{}", context);
    let fresh = bound(&editor.document().resolve(), ids);
    assert_eq!(bound(&editor.resolution(), ids), fresh, "{}", context);
}

fn kind_of<'e>(editor: &'e Editor<'_, String>, id: NodeId) -> &'e EventKind<'static> {
    &editor.document().node(id).unwrap().kind
}

// Note in `ids` every node of each tree that holds one of them, the attached document's and each
// detached tree's, and the subtrees under `added`.
fn note(editor: &Editor<'_, String>, ids: &mut BTreeSet<NodeId>, added: &[NodeId]) {
    let document = editor.document();
    let roots: Vec<_> = ids
        .iter()
        .copied()
        .filter(|&id| document.node(id).unwrap().parent().is_none())
        .chain([document.root()])
        .chain(added.iter().copied())
        .collect();
    for root in roots {
        ids.extend(document.descendants(root));
    }
}

#[test]
fn the_session_keeps_its_bindings_those_of_a_fresh_resolution_across_edits() {
    let other = Document::parse(
        String::from("[a] [b][a] [^a] c\n\n[a]: /x\n\n[^a]: y\n\n> [b]: /z\n"),
        &ParseOptions::gfm(),
    )
    .unwrap();
    let pasted: Vec<_> = other.children(other.root()).collect();
    let section = Document::parse(String::from("# h\n\n[c]: /w\n"), &ParseOptions::gfm()).unwrap();
    for seed in 0..300u64 {
        let mut random = Random(seed * 2 + 1);
        let options = random.parse_options();
        let source = random.concatenate(BLOCKY, 24);
        let mut document = Document::parse(source.clone(), &options).unwrap();
        let mut ids = BTreeSet::new();
        let mut editor = document.edit(MarkdownOptions::default());
        assert_eq!(
            editor.options().line_wrapping,
            MarkdownOptions::default().line_wrapping
        );
        let mut unnamed = 0;
        note(&editor, &mut ids, &[]);
        assert_bindings(&mut editor, &ids, unnamed, &source);
        for step in 0..30 {
            let all: Vec<_> = ids.iter().copied().collect();
            let pick = |random: &mut Random| all[random.below(all.len())];
            let holds = |editor: &Editor<'_, String>, id: NodeId| {
                matches!(
                    kind_of(editor, id),
                    EventKind::Start(
                        Tag::Document { .. }
                            | Tag::BlockQuote
                            | Tag::Item { .. }
                            | Tag::FootnoteDefinition { .. }
                    )
                )
            };
            let containers: Vec<_> = all
                .iter()
                .copied()
                .filter(|&id| holds(&editor, id))
                .collect();
            let container = containers[random.below(containers.len())];
            let which = random.below(3);
            let label = Text::Literal(["a", "b", "c"][which]);
            // A footnote identifier is its label normalized, as the parser stores it.
            let identifier = Text::Literal(["A", "B", "C"][which]);
            let mut added = Vec::new();
            match random.below(13) {
                0 => {
                    // A paragraph of a reference and a footnote call, which the tree that the
                    // paragraph joins binds, or not.
                    let paragraph =
                        editor.append_child(container, EventKind::Start(Tag::Paragraph));
                    if let Ok(paragraph) = paragraph {
                        let kind = ReferenceKind::Shortcut;
                        let reference = Target::Reference(Box::new(Reference {
                            kind,
                            label: label.clone(),
                        }));
                        let link =
                            editor.append_child(paragraph, EventKind::Start(Tag::Link(reference)));
                        if let Ok(link) = link {
                            let text = EventKind::Text(Text::Literal("t"));
                            added.extend(editor.append_child(link, text));
                            added.push(link);
                        }
                        let call = EventKind::FootnoteReference {
                            identifier,
                            label: Some(label),
                        };
                        added.extend(editor.append_child(paragraph, call));
                        added.push(paragraph);
                    }
                }
                1 => {
                    let destination = Text::Literal("/n");
                    let kind = EventKind::Definition {
                        label,
                        destination,
                        title: None,
                    };
                    added.extend(editor.append_child(container, kind));
                }
                2 => {
                    let kind = EventKind::Start(Tag::FootnoteDefinition {
                        identifier,
                        label: Some(label),
                    });
                    added.extend(editor.append_child(container, kind));
                }
                3 => {
                    let id = pick(&mut random);
                    let kind = match kind_of(&editor, id) {
                        EventKind::Definition {
                            destination, title, ..
                        } => EventKind::Definition {
                            label,
                            destination: destination.clone(),
                            title: title.clone(),
                        },
                        EventKind::Text(_) => EventKind::Text(Text::Literal("s")),
                        other => other.clone(),
                    };
                    let _ = editor.set_kind(id, kind);
                }
                4 => {
                    let _ = editor.set_text(pick(&mut random), "u");
                }
                5 => {
                    let _ = editor.detach(pick(&mut random));
                }
                6 => {
                    let id = pick(&mut random);
                    let _ = editor.attach(container, id, None);
                }
                7 => {
                    let _ = editor.extract_children(container);
                }
                8 => {
                    let at = [pasted[random.below(pasted.len())]];
                    let inserted =
                        editor.insert_from(container, None, &other, at, &InsertOptions::default());
                    if let Ok(inserted) = inserted {
                        added.extend(inserted.nodes);
                    }
                }
                9 => {
                    let _ = editor.set_syntax(pick(&mut random), None);
                }
                10 => {
                    let _ = editor.replace_heading_section(container, 0, &section, true, false);
                    // Its copies join `container`, which can be in a detached tree.
                    added.push(container);
                }
                11 => {
                    let _ = editor.set_parse_options(random.parse_options());
                }
                _ if random.below(4) == 0 => {
                    editor.normalize();
                    ids.retain(|&id| editor.document().node(id).is_some());
                    note(&editor, &mut ids, &[]);
                    unnamed = editor.document().slots().len() - ids.len();
                }
                _ => {}
            }
            note(&editor, &mut ids, &added);
            // Reading after some edits, not all, so that both a run of edits that keep the bindings
            // and one that marks them are read.
            if random.below(2) == 0 {
                let context = format!("{:?} step {}", source, step);
                assert_bindings(&mut editor, &ids, unnamed, &context);
            }
        }
        assert_bindings(&mut editor, &ids, unnamed, &source);
    }
}

// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// The editing session (`design/semantic-api.md`): the bindings that it lends are those that
// `Document::resolve` builds, after any edit made through it.

mod support;

use base_markdown::stream::{EventKind, Reference, Tag, Target, Text};
use base_markdown::{
    to_markdown, CompileOptions, Document, Editor, HeadingOptions, InsertOptions, MarkdownOptions,
    NodeId, ParseOptions, ReferenceKind, Resolution, ViewResolution,
};
use std::collections::BTreeSet;
use support::corpus::{Random, BLOCKY};
use support::session::Read;

// What `resolution` gives for each of `ids`: where it leads, and the events of the subtree under
// it, which show each reference and footnote call bound or as its text.
fn bound<'id, S: AsRef<str>>(
    resolution: &ViewResolution<'_, 'id, S>,
    ids: &BTreeSet<NodeId<'id>>,
) -> Vec<String> {
    ids.iter()
        .map(|&id| {
            let node = resolution.node(id).unwrap();
            let events: Vec<_> = node.subtree_events().collect();
            format!("{:?} {:?}", node.destination(), events)
        })
        .collect()
}

// Assert that the editor's bindings give, for every node that an ID can name, what a fresh
// resolution gives, where `ids` holds every such node of the arena, and `unnamed` counts the
// slots that none names: the nodes that normalizing freed, those it added among them.
fn assert_bindings<'id>(
    editor: &mut Editor<'id, String>,
    ids: &BTreeSet<NodeId<'id>>,
    unnamed: usize,
    context: &str,
) {
    let arena = editor.view().slots().len();
    assert_eq!(ids.len() + unnamed, arena, "{}", context);
    let fresh = bound(&editor.view().resolve(), ids);
    assert_eq!(bound(&editor.resolution(), ids), fresh, "{}", context);
}

fn kind_of<'a, 'id>(editor: &'a Editor<'id, String>, id: NodeId<'id>) -> &'a EventKind<'static> {
    editor.view().node(id).unwrap().kind()
}

// Note in `ids` every node of each tree that holds one of them, the attached document's and each
// detached tree's, and the subtrees under `added`.
fn note<'id>(editor: &Editor<'id, String>, ids: &mut BTreeSet<NodeId<'id>>, added: &[NodeId<'id>]) {
    let document = editor.view();
    let roots: Vec<_> = ids
        .iter()
        .copied()
        .filter(|&id| document.node(id).unwrap().parent().is_none())
        .chain([document.root().id()])
        .chain(added.iter().copied())
        .collect();
    for root in roots {
        ids.extend(
            document
                .node(root)
                .unwrap()
                .descendants()
                .map(|node| node.id()),
        );
    }
}

#[test]
fn the_session_keeps_its_bindings_those_of_a_fresh_resolution_across_edits() {
    let other = Document::parse(
        String::from("[a] [b][a] [^a] c\n\n[a]: /x\n\n[^a]: y\n\n> [b]: /z\n"),
        &ParseOptions::gfm(),
    )
    .unwrap();
    let pasted: Vec<_> = other.root().children().collect();
    let section = Document::parse(String::from("# h\n\n[c]: /w\n"), &ParseOptions::gfm()).unwrap();
    for seed in 0..300u64 {
        let mut random = Random(seed * 2 + 1);
        let options = random.parse_options();
        let source = random.concatenate(BLOCKY, 24);
        let document = Document::parse(source.clone(), &options).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let mut ids = BTreeSet::new();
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
                fn holds<'id>(editor: &Editor<'id, String>, id: NodeId<'id>) -> bool {
                    matches!(
                        kind_of(editor, id),
                        EventKind::Start(
                            Tag::Document { .. }
                                | Tag::BlockQuote
                                | Tag::Item { .. }
                                | Tag::FootnoteDefinition { .. }
                        )
                    )
                }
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
                            let link = editor
                                .append_child(paragraph, EventKind::Start(Tag::Link(reference)));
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
                            editor.insert_from(container, None, at, &InsertOptions::default());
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
                        ids.retain(|&id| editor.view().node(id).is_some());
                        note(&editor, &mut ids, &[]);
                        unnamed = editor.view().slots().len() - ids.len();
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
        });
    }
}

/// A commit normalizes the document's tree and compacts it, where the session or normalizing
/// unlinked or made a node, leaving behind every tree that its session left detached, the subtrees
/// that edits detach, and every node that the session freed, as each operation of attention frees
/// the old children it replaces at once, so a loop of sessions that leave the tree as it was leaves
/// an arena as long as the tree: a committed document is exactly its tree. A session that changes
/// nothing gives the document back as it was.
#[test]
fn a_commit_leaves_behind_what_its_session_left_detached() {
    let arena_len = |document: &Document| document.slots().len();
    let mut document = Document::parse(String::from("a b\n\nc\n"), &ParseOptions::gfm()).unwrap();
    let nodes = arena_len(&document);
    for _ in 0..8 {
        let committed = document.edit(MarkdownOptions::default(), |mut editor| {
            let paragraph = editor.children(editor.root_id()).next().unwrap();
            editor.emphasize(paragraph, 0..1).unwrap();
            editor.commit()
        });
        assert_eq!(
            arena_len(&committed),
            committed.root().descendants().count()
        );
        document = committed.edit(MarkdownOptions::default(), |mut editor| {
            let paragraph = editor.children(editor.root_id()).next().unwrap();
            editor.unemphasize(paragraph, 0..1).unwrap();
            editor.commit()
        });
        assert_eq!(arena_len(&document), nodes);
    }
    assert_eq!(to_markdown(&document).unwrap(), "a b\n\nc\n");
    // A paragraph built and detached in the session, and one detached from the tree.
    let committed = document.edit(MarkdownOptions::default(), |mut editor| {
        let last = editor
            .view()
            .root()
            .children()
            .filter(|node| matches!(node.kind(), EventKind::Start(Tag::Paragraph)))
            .last()
            .unwrap()
            .id();
        let root = editor.view().root();
        let built = editor
            .append_child(root.id(), EventKind::Start(Tag::Paragraph))
            .unwrap();
        let text = editor
            .append_child(built, EventKind::Text(Text::Literal("d")))
            .unwrap();
        editor.detach(built).unwrap();
        editor.detach(last).unwrap();
        assert!(editor.view().node(text).is_some());
        editor.commit()
    });
    assert_eq!(to_markdown(&committed).unwrap(), "a b\n");
    assert_eq!(
        arena_len(&committed),
        committed.root().descendants().count()
    );
    let slots = format!("{:?}", committed.slots().collect::<Vec<_>>());
    // A session whose edits are each refused changes nothing.
    document = committed.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        assert!(editor.set_text(root, "e").is_err());
        assert!(editor.detach(root).is_err());
        editor.commit()
    });
    let after = format!("{:?}", document.slots().collect::<Vec<_>>());
    assert_eq!(
        after, slots,
        "a session that changed nothing changes nothing"
    );
}

/// The session's view and resolution read what the document and its resolution read, each read
/// forwarded, so that a session reads its tree as a settled document is read.
#[test]
fn the_view_and_its_resolution_read_what_the_document_reads() {
    let source = "---\nt: 1\n---\n# h\n\n[a] [^n] *b*\n\n## i\n\n[a]: /u \"t\"\n\n[^n]: f\n";
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::gfm()
    };
    let document = Document::parse(String::from(source), &options).unwrap();
    let copy = document.clone();
    let root = copy.root();
    let heading = root.children().next().unwrap();
    document.edit(MarkdownOptions::default(), |mut editor| {
        let view = editor.view();
        // The heading, found in the view as in the copy.
        let view_heading = view.root().children().next().unwrap().id();
        // A view is `Copy`, and cloning one gives the same view.
        fn cloned<T: Clone>(value: &T) -> T {
            value.clone()
        }
        let same = cloned(&view);
        assert_eq!(format!("{:?}", same), "View { .. }");
        assert_eq!(same.root(), view.root());
        // A node formats as its node's ID, so the view's and the copy's are compared by their formats.
        assert_eq!(format!("{:?}", view.root()), format!("{:?}", root));
        assert_eq!(view.source(), copy.source());
        assert_eq!(view.parse_options(), copy.parse_options());
        assert_eq!(view.frontmatter(), copy.frontmatter());
        assert_eq!(view.node(view_heading).unwrap().syntax(), heading.syntax());
        assert_eq!(view.slots().len(), copy.slots().len());
        assert_eq!(events(view.events()), events(copy.events()));
        assert_eq!(
            format!(
                "{:?}",
                view.node(view_heading).unwrap().heading_section_last(true)
            ),
            format!("{:?}", heading.heading_section_last(true))
        );
        let compile = CompileOptions::default();
        let mut expected = String::new();
        copy.render_html(&compile, &mut expected).unwrap();
        let mut html = String::new();
        view.render_html(&compile, &mut html).unwrap();
        assert_eq!(html, expected);
        let fresh = copy.resolve();
        reads_as(&view.resolve(), &fresh, &expected);
        reads_as(&editor.resolution(), &fresh, &expected);
    });
}

/// A view's nodes are `Copy`; two are equal, and hash alike, where they name the same node of the
/// same document, so a node of another document, a copy, is another node, as a committed
/// document's are, and another session's cannot be compared, as its brand is another; each formats
/// as its node's ID, as a committed document's node does. Their children and subtrees clone. A node that is not a heading has no
/// section, and a heading with no heading after it has its following siblings.
#[test]
fn a_views_nodes_are_equal_where_they_name_one_node_of_one_document() {
    let document = Document::parse(String::from("# h\n\nb\n"), &ParseOptions::default()).unwrap();
    let copy = document.clone();
    let committed: std::collections::HashSet<_> =
        vec![document.root(), copy.root(), document.root()]
            .into_iter()
            .collect();
    assert_eq!(committed.len(), 2);
    document.edit(MarkdownOptions::default(), |editor| {
        let view = editor.view();
        let root = view.root();
        let heading = root.first_child().unwrap();
        fn cloned<T: Clone>(value: &T) -> T {
            value.clone()
        }
        assert_eq!(cloned(&heading), heading);
        assert_eq!(editor.view().root(), root);
        assert_ne!(heading, root);
        let nodes: std::collections::HashSet<_> = vec![root, heading, editor.view().root()]
            .into_iter()
            .collect();
        assert_eq!(nodes.len(), 2);
        assert_eq!(
            format!("{:?}", heading),
            format!("NodeRef({:?})", heading.id())
        );
        // A committed document's node, which gives no ID, formats as the same node of a session's.
        let committed =
            Document::parse(String::from("# h\n\nb\n"), &ParseOptions::default()).unwrap();
        let committed_heading = committed.root().first_child().unwrap();
        assert_eq!(format!("{:?}", committed_heading), format!("{:?}", heading));
        let children = root.children();
        assert_eq!(format!("{:?}", children), "Children { .. }");
        assert_eq!(
            cloned(&children).collect::<Vec<_>>(),
            children.collect::<Vec<_>>()
        );
        let descendants = root.descendants();
        assert_eq!(format!("{:?}", descendants), "Descendants { .. }");
        assert_eq!(
            cloned(&descendants).collect::<Vec<_>>(),
            descendants.collect::<Vec<_>>()
        );
        assert_eq!(root.heading_section_last(true), None);
        assert_eq!(heading.heading_section_last(false), root.children().last());
    });
}

fn events(events: base_markdown::DocumentEvents<'_, String>) -> String {
    format!("{:?}", events.collect::<Vec<_>>())
}

// Assert that `resolution`, a session's, reads what `fresh` reads of the same document, whose
// HTML is `expected`. A node formats as its node's ID, so the session's nodes and the document's
// are compared by their formats.
fn reads_as(resolution: &ViewResolution<'_, '_>, fresh: &Resolution<'_>, expected: &str) {
    let document = fresh.document();
    let root = document.root();
    let same = |in_session: &dyn core::fmt::Debug, settled: &dyn core::fmt::Debug| {
        assert_eq!(format!("{:?}", in_session), format!("{:?}", settled));
    };
    same(&resolution.view().root(), &root);
    same(&resolution.definition("a"), &fresh.definition("a"));
    assert!(resolution.definition("a").is_some());
    same(
        &resolution.footnote_definition("N"),
        &fresh.footnote_definition("N"),
    );
    assert!(resolution.footnote_definition("N").is_some());
    let options = HeadingOptions::default();
    same(&resolution.headings(&options), &fresh.headings(&options));
    let compile = CompileOptions::default();
    let mut html = String::new();
    resolution.render_html(&compile, &mut html).unwrap();
    assert_eq!(html, expected);
    // Each node, as the session's view and the document give it in document order.
    let ids: Vec<NodeId> = resolution
        .view()
        .root()
        .descendants()
        .map(|node| node.id())
        .collect();
    let nodes: Vec<_> = root.descendants().collect();
    assert_eq!(ids.len(), nodes.len());
    for (id, node) in ids.into_iter().zip(nodes) {
        let (in_session, settled) = (resolution.node(id).unwrap(), fresh.at(node).unwrap());
        assert_eq!(in_session.destination(), settled.destination());
        assert_eq!(
            events(in_session.subtree_events()),
            events(settled.subtree_events())
        );
        assert_eq!(in_session.text_content(), settled.text_content());
        let (mut kept, mut built) = (String::new(), String::new());
        let kept_result = in_session.render_node(&compile, &mut kept);
        let built_result = settled.render_node(&compile, &mut built);
        assert_eq!((kept_result.is_ok(), kept), (built_result.is_ok(), built));
        let parsed = |fragment: Result<Document<String>, _>| {
            format!("{:?}", fragment.map(|fragment| events(fragment.events())))
        };
        assert_eq!(
            parsed(in_session.parse_children("[a] x")),
            parsed(settled.parse_children("[a] x"))
        );
    }
}

/// An edit that reports changing nothing, as `replace_heading_section` giving `false`, leaves the
/// commit nothing to do, so the document comes back as it was.
#[test]
fn a_commit_after_an_edit_that_changed_nothing_changes_nothing() {
    let document = Document::parse(
        String::from("a\\*b &amp; c\n\n# h\n"),
        &ParseOptions::default(),
    )
    .unwrap();
    let live = document.slots().flatten().count();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        let other = Document::parse("x\n", &ParseOptions::default()).unwrap();
        assert!(!editor
            .replace_heading_section(root, 0, &other, true, false)
            .unwrap());
        editor.commit()
    });
    assert_eq!(document.slots().len(), live);
    assert_eq!(document.slots().flatten().count(), live);
}

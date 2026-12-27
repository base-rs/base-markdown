// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! References are names and definitions bindings: a document stores a reference by its label
//! alone, and it leads where the first definition of that label in document order does, which
//! is found when asked, so it follows every edit to the definitions.

mod support;

use base_markdown::{
    markdown::{to_markdown, to_markdown_node},
    stream::{Event, EventKind, Reference, Resolved, StreamError, Tag, Target, Text},
    to_html, AstBuilder, Document, Editor, EventParser, NodeId, ParseOptions, ReferenceKind,
    Resolution, View,
};
use support::fixture::canonical;
use support::linear::timed;
use support::session::{commit_unchanged, edit, normalize_and_commit, Read};
use support::{normalized, unchanged_by_normalize};

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

/// What the helpers read of a tree beyond `Read`, a document's or the one that a session's view
/// reads, so that a session's tree is read before its commit, which frees what it detaches and
/// normalizes it: where a label's definition is.
trait Lookup: Read {
    fn definition(&self, label: &str) -> Option<NodeId>;
}

impl<S: AsRef<str>> Lookup for Document<S> {
    fn definition(&self, label: &str) -> Option<NodeId> {
        self.resolve().definition(label)
    }
}

impl<S: AsRef<str>> Lookup for View<'_, S> {
    fn definition(&self, label: &str) -> Option<NodeId> {
        self.resolve().definition(label)
    }
}

fn html(document: &impl Read) -> String {
    document.html_with(&base_markdown::Options::gfm().compile)
}

/// The first node of `document`'s attached tree, in document order, for which `find` holds.
fn find(document: &impl Lookup, find: impl Fn(&EventKind<'_>) -> bool) -> NodeId {
    document
        .descendants(document.root())
        .find(|&id| find(&document.node(id).unwrap().kind))
        .unwrap()
}

/// The definition of `label`, as the parser reads its label.
fn definition(document: &impl Lookup, label: &str) -> NodeId {
    document.definition(label).unwrap()
}

/// Normalize the tree of `editor`'s session once and commit it, checking that the commit's own
/// normalize then changes nothing, and write it as `reads_back` does, returning what was written.
fn round_trip(editor: Editor<String>) -> String {
    reads_back(normalize_and_commit(editor))
}

/// `round_trip` for a session whose tree is normalized once already, by `Editor::normalize` or
/// `support::session::normalize_unchanged`: the commit, whose own normalize is then the second, is checked to
/// change nothing.
fn round_trip_normalized(editor: Editor<String>) -> String {
    reads_back(commit_unchanged(editor))
}

/// Check that normalizing `document` changes nothing, write it, and check that it reads back as
/// the same tree and renders the same, and return what was written.
fn reads_back(document: Document) -> String {
    assert!(unchanged_by_normalize(&document));
    let written = to_markdown(&document).unwrap();
    let reparsed = parse(&written);
    assert_eq!(canonical(&reparsed), canonical(&document), "{:?}", written);
    assert_eq!(html(&reparsed), html(&document), "{:?}", written);
    assert_eq!(to_html(&written), html(&document), "{:?}", written);
    written
}

const SOURCE: &str =
    "[a] [b][x] ![c][] [^n]\n\n[a]: /1\n\n[x]: /2\n\n[c]: /3\n\n[A]: /4\n\n[^n]: note\n";

/// Each edit to the definitions changes where the references lead, and normalizing makes each
/// reference that no definition binds any longer the text it reads back as, so that the
/// document is written as a tree that reads back as itself.
#[test]
fn references_follow_edits_to_definitions() {
    // Nothing edited: everything is bound, and the copy of `a` stays.
    let document = parse(SOURCE);
    assert!(unchanged_by_normalize(&document));
    assert_eq!(round_trip(edit(document)), SOURCE);

    // Removing a definition unbinds its references.
    let document = parse(SOURCE);
    let x = definition(&document, "x");
    let mut editor = edit(document);
    editor.detach(x).unwrap();
    assert!(!support::session::normalize_unchanged(&mut editor));
    let written = round_trip_normalized(editor);
    assert!(
        written.starts_with("[a] \\[b]\\[x] ![c][] [^n]\n"),
        "{:?}",
        written
    );

    // Removing the first definition of a label binds the next one.
    let document = parse(SOURCE);
    let a = definition(&document, "a");
    let mut editor = edit(document);
    editor.detach(a).unwrap();
    assert!(html(&editor.view()).contains("<a href=\"/4\">a</a>"));
    assert!(support::session::normalize_unchanged(&mut editor));
    let written = round_trip(editor);
    assert!(written.starts_with("[a] [b][x]"), "{:?}", written);

    // Relabelling a definition unbinds the references to its old label and binds those to its new
    // one, unless a definition of that label comes before it, when it is a copy.
    let relabelled = |label| EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal("/5"),
        title: None,
    };
    let document = parse(SOURCE);
    let id = definition(&document, "c");
    let x = definition(&document, "x");
    let mut editor = edit(document);
    editor.set_kind(id, relabelled("X")).unwrap();
    assert_eq!(editor.view().resolve().definition("X"), Some(x));
    assert!(html(&editor.view()).contains("<a href=\"/2\">b</a>"));
    let written = round_trip(editor);
    assert!(written.contains("\n\n[X]: /5\n"), "{:?}", written);
    let document = parse(SOURCE);
    let id = definition(&document, "c");
    let mut editor = edit(document);
    editor.set_kind(id, relabelled("q")).unwrap();
    assert_eq!(editor.view().resolve().definition("Q"), Some(id));
    assert!(html(&editor.view()).contains("<a href=\"/2\">b</a>"));
    assert!(!support::session::normalize_unchanged(&mut editor));
    let written = round_trip_normalized(editor);
    assert!(
        written.starts_with("[a] [b][x] !\\[c]\\[] [^n]\n"),
        "{:?}",
        written
    );

    // Moving a definition of a label defined more than once before the one that binds it makes it
    // the binding, and the other a copy, and the one left of a label moves with its binding.
    let document = parse(SOURCE);
    let first = document.children(document.root()).next().unwrap();
    fn last(document: &impl Lookup) -> NodeId {
        document
            .descendants(document.root())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Definition { .. }
                )
            })
            .unwrap()
    }
    let copy = last(&document);
    let mut moved = edit(document.clone());
    let root = document.root();
    moved.attach(root, copy, Some(first)).unwrap();
    assert_eq!(moved.view().resolve().definition("a"), Some(copy));
    assert!(html(&moved.view()).contains("<a href=\"/4\">a</a>"));
    round_trip(moved);
    let mut editor = edit(document);
    editor.detach(copy).unwrap();
    let upper = last(&editor.view());
    editor.attach(root, upper, Some(first)).unwrap();
    assert!(html(&editor.view()).contains("<img src=\"/3\" alt=\"c\" />"));
    let written = round_trip(editor);
    assert!(
        written.starts_with("[c]: /3\n\n[a] [b][x]"),
        "{:?}",
        written
    );

    // Adding a definition binds a reference by name that was unbound, and one of a label already
    // bound after the binding is a copy, which changes nothing it binds.
    let document = parse(SOURCE);
    let root = document.root();
    let added = EventKind::Definition {
        label: Text::Literal("C"),
        destination: Text::Literal("/6"),
        title: None,
    };
    let mut copied = edit(document.clone());
    copied.append_child(root, added.clone()).unwrap();
    assert!(html(&copied.view()).contains("<img src=\"/3\" alt=\"c\" />"));
    round_trip(copied);
    let c = definition(&document, "c");
    // Normalizing would make the unbound image text before the definition is added, so the
    // removal alone is checked in a session of its own.
    let mut removed = edit(document.clone());
    removed.detach(c).unwrap();
    assert!(!support::session::normalize_unchanged(&mut removed));
    let mut editor = edit(document);
    editor.detach(c).unwrap();
    editor.append_child(root, added).unwrap();
    assert!(html(&editor.view()).contains("<img src=\"/6\" alt=\"c\" />"));
    let written = round_trip(editor);
    assert!(written.ends_with("[C]: /6\n"), "{:?}", written);

    // Removing a footnote definition unbinds its calls.
    let document = parse(SOURCE);
    let note = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    let mut editor = edit(document);
    editor.detach(note).unwrap();
    assert!(!support::session::normalize_unchanged(&mut editor));
    let written = round_trip_normalized(editor);
    assert!(
        written.starts_with("[a] [b][x] ![c][] \\[^n]\n"),
        "{:?}",
        written
    );
}

/// Spec example 564, `*[foo*]`, reads as a link only with a definition of `foo*`, so its text is
/// written so that it reads back as itself after a definition is added, and the link as text
/// after its definition is removed.
#[test]
fn bracketed_text_reads_back_as_itself_whatever_the_definitions() {
    // A definition added: the text stays text, as its brackets are escaped.
    let document = parse("*[foo*]\n");
    let root = document.root();
    let mut editor = edit(document);
    editor
        .append_child(
            root,
            EventKind::Definition {
                label: Text::Literal("foo*"),
                destination: Text::Literal("/url"),
                title: None,
            },
        )
        .unwrap();
    assert!(support::session::normalize_unchanged(&mut editor));
    assert_eq!(round_trip(editor), "*\\[foo*]\n\n[foo*]: /url\n");

    // The only definition removed: the link becomes its text.
    let document = parse("*[foo*]\n\n[foo*]: /url\n");
    assert!(html(&document).contains("<a href=\"/url\">foo*</a>"));
    let id = definition(&document, "foo*");
    let mut editor = edit(document);
    editor.detach(id).unwrap();
    assert_eq!(html(&editor.view()), "<p>*[foo*]</p>\n");
    assert!(!support::session::normalize_unchanged(&mut editor));
    assert_eq!(round_trip_normalized(editor), "\\*\\[foo\\*]\n");
}

/// An unbound reference renders as the text it reads back as, with its label decoded, and
/// normalizing makes it that text.
#[test]
fn unbound_references_render_as_their_text() {
    for (kind, label, expected) in [
        (ReferenceKind::Shortcut, "*b*", "<p>[<em>b</em>]</p>\n"),
        (ReferenceKind::Collapsed, "*b*", "<p>![<em>b</em>][]</p>\n"),
        (
            ReferenceKind::Full,
            "x\\*  \n  &amp;y",
            "<p>[<em>b</em>][x* &amp;y]</p>\n",
        ),
    ] {
        let document = parse("*b*\n");
        let paragraph = document.children(document.root()).next().unwrap();
        let emphasis = document.children(paragraph).next().unwrap();
        let target = Target::Reference(Box::new(Reference {
            kind,
            label: Text::Literal(label),
        }));
        let tag = if kind == ReferenceKind::Collapsed {
            Tag::Image(target)
        } else {
            Tag::Link(target)
        };
        let mut editor = edit(document);
        let link = editor
            .append_child(paragraph, EventKind::Start(tag))
            .unwrap();
        editor.attach(link, emphasis, None).unwrap();
        assert_eq!(editor.view().resolve().destination(link), None);
        assert_eq!(html(&editor.view()), expected);
        // Normalized, in the same session, as it cannot be cloned, it renders the same.
        editor.normalize();
        assert_eq!(html(&editor.view()), expected);
        round_trip_normalized(editor);
    }
}

/// The lookups agree with the parser: labels match as the parser matches them, the first
/// definition wins, and a detached subtree binds its own references.
#[test]
fn lookups_find_the_first_definition_of_a_label() {
    let document = parse(
        "[a][Foo  Bar] [^n]\n\n> [FOO bar]: /1 \"t\"\n\n[foo bar]: /2\n\n[^n]: x\n\n[^n]: y\n",
    );
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let first = document.resolve().definition("foo\tbar").unwrap();
    assert!(matches!(
        document.node(first).unwrap().kind,
        EventKind::Definition { destination: Text::Source(ref range), .. } if &document.source()[range.clone()] == "/1"
    ));
    assert_eq!(
        document.resolve().destination(link),
        Some(("/1", Some("t")))
    );
    let bindings = document.resolve();
    assert_eq!(bindings.definition("FOO BAR"), Some(first));
    assert_eq!(bindings.destination(link), Some(("/1", Some("t"))));
    assert_eq!(bindings.definition("other"), None);
    let note = bindings.footnote_definition("N").unwrap();
    assert_eq!(document.resolve().footnote_definition("N"), Some(note));
    assert_eq!(document.resolve().text_content(note), "x");
    assert_eq!(bindings.destination(note), None);

    // A detached subtree is not part of the document, so it binds only its own references.
    let document = parse("> [a]\n>\n> [a]: /inner\n\n[a]: /outer\n");
    let quote = document.children(document.root()).next().unwrap();
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(document.resolve().destination(link), Some(("/inner", None)));
    let mut editor = edit(document);
    editor.detach(quote).unwrap();
    let view = editor.view();
    assert_eq!(view.resolve().destination(link), Some(("/inner", None)));
    assert_eq!(
        view.resolve().destination(definition(&view, "a")),
        None,
        "a definition is not a link"
    );
    let mut rendered = String::new();
    view.resolve()
        .render_node(quote, &Default::default(), &mut rendered)
        .unwrap();
    assert!(rendered.contains("href=\"/inner\""), "{}", rendered);
    // Normalizing keeps it, as it is bound in its own tree; the session's commit would free it.
    editor.normalize();
    assert!(support::session::normalize_unchanged(&mut editor));
    assert_eq!(
        editor.view().resolve().destination(link),
        Some(("/inner", None))
    );
}

/// A parsed document's events are the parser's: each bound reference is given resolved, with
/// its definition's destination and title. A builder keeps only the name of one bound to the
/// same target, and a document's edits store a resolved reference as a resource, as its
/// destination would not follow its definitions.
#[test]
fn events_resolve_and_documents_store_names() {
    let source = "[a][x] ![b][x] [c]\n\n[x]: /u \"t\"\n";
    let document = parse(source);
    let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
    let parsed: Vec<Event<'_>> = EventParser::new(source, &ParseOptions::gfm())
        .map(Result::unwrap)
        .collect();
    let kinds = |events: &[Event<'_>]| {
        events
            .iter()
            .map(|event| format!("{:?}", event.kind.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(&events), kinds(&parsed));
    let resolved = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::Start(Tag::Link(Target::Resolved(resolved))) => Some(resolved.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(resolved.destination.resolve(source).unwrap(), "/u");
    for node in document.slots().flatten() {
        assert!(!matches!(
            node.kind,
            EventKind::Start(Tag::Link(Target::Resolved(_)) | Tag::Image(Target::Resolved(_)))
        ));
    }
    let mut builder = AstBuilder::new();
    builder
        .consume(&mut parsed.into_iter().map(Ok), usize::MAX)
        .unwrap();
    let built = builder.finish(source).unwrap();
    assert_eq!(html(&built), html(&document));

    let document = parse(source);
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let paragraph = document.node(link).unwrap().parent().unwrap();
    let resolved = EventKind::Start(Tag::Link(Target::Resolved(Box::new(Resolved {
        reference: Reference {
            kind: ReferenceKind::Full,
            label: Text::Literal("x"),
        },
        destination: Text::Literal("/v"),
        title: None,
    }))));
    // A resolved reference is stored as a resource to where it leads, whatever the document's
    // definitions of its label.
    let resource = EventKind::Start(Tag::Link(Target::Resource {
        destination: Text::Literal("/v"),
        title: None,
    }));
    let mut editor = edit(document);
    editor.set_kind(link, resolved.clone()).unwrap();
    assert_eq!(editor.view().node(link).unwrap().kind, resource);
    let appended = editor.append_child(paragraph, resolved).unwrap();
    let view = editor.view();
    assert_eq!(view.node(appended).unwrap().kind, resource);
    assert_eq!(view.resolve().destination(appended), Some(("/v", None)));
}

/// A subtree is written with references only to the definitions it holds that are the bindings
/// of its references in the document; any other bound reference is written as a resource to
/// where it leads, so the subtree reads back leading where it did.
#[test]
fn subtrees_write_references_bound_outside_as_resources() {
    let document = parse("> [a] [b]\n>\n> [b]: /inner\n>\n> [a]: /shadowed\n\n[a]: /outer\n");
    let quote = document.children(document.root()).next().unwrap();
    // `[a]: /outer` comes later, so `[a]: /shadowed` is the first `a` in document order.
    assert_eq!(
        to_markdown_node(&document.resolve(), quote, &Default::default()).unwrap(),
        "> [a] [b]\n>\n> [b]: /inner\n>\n> [a]: /shadowed\n"
    );
    let document = parse("[a]: /outer\n\n> [a] [b]\n>\n> [b]: /inner\n>\n> [a]: /shadowed\n");
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    assert_eq!(
        to_markdown_node(&document.resolve(), quote, &Default::default()).unwrap(),
        "> [a](/outer) [b]\n>\n> [b]: /inner\n>\n> [a]: /shadowed\n"
    );
}

/// The edges of binding: footnote definitions with an edited identifier, labels that end with a
/// line ending, lookups of nodes that are not references, a renderer whose output fails, an
/// unbound shortcut whose text no longer fits its label, and a titled definition written outside
/// the subtree that uses it.
#[test]
fn binding_edges() {
    // A footnote definition can take an identifier another one has: coming first, it binds the
    // calls of the identifier, and the other is a copy.
    let document = parse("[^n] [^m]\n\n[^n]: note\n\n[^m]: other\n");
    let note = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    let renamed = EventKind::Start(Tag::FootnoteDefinition {
        identifier: Text::Value("M".into()),
        label: Some(Text::Value("m".into())),
    });
    let other = document.resolve().footnote_definition("M").unwrap();
    let mut editor = edit(document);
    editor.set_kind(note, renamed).unwrap();
    assert_eq!(editor.view().resolve().footnote_definition("M"), Some(note));
    assert_ne!(other, note);
    assert!(!support::session::normalize_unchanged(&mut editor));
    let written = round_trip_normalized(editor);
    assert!(written.starts_with("\\[^n] [^m]\n"), "{:?}", written);

    // A label that ends with a line ending reads back with a space for it.
    let document = parse("[a][b\n]\n\n[b\n]: /u\n");
    let b = definition(&document, "b");
    let mut editor = edit(document);
    editor.detach(b).unwrap();
    assert_eq!(html(&editor.view()), "<p>[a][b ]</p>\n");
    let written = round_trip(editor);
    assert_eq!(written, "\\[a]\\[b ]\n");

    // A resource leads where it says; a node that is not a link, or not in the document, leads
    // nowhere.
    let document = parse("[a](/r \"t\") b\n");
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(
        document.resolve().destination(link),
        Some(("/r", Some("t")))
    );
    assert_eq!(
        document.resolve().destination(link),
        Some(("/r", Some("t")))
    );
    let paragraph = document.children(document.root()).next().unwrap();
    assert_eq!(document.resolve().destination(paragraph), None);
    let larger = parse(&"a\n\n".repeat(16));
    let outside = larger.descendants(larger.root()).last().unwrap();
    assert_eq!(document.resolve().destination(outside), None);
    assert_eq!(document.resolve().destination(outside), None);

    // An unbound reference's text that fails to be written fails the render.
    struct Failing;
    impl std::fmt::Write for Failing {
        fn write_str(&mut self, value: &str) -> std::fmt::Result {
            if value.contains('[') {
                Err(std::fmt::Error)
            } else {
                Ok(())
            }
        }
    }
    let document = parse("[a]\n\n[a]: /u\n");
    let a = definition(&document, "a");
    let mut editor = edit(document);
    editor.detach(a).unwrap();
    assert!(editor
        .view()
        .render_html(&base_markdown::Options::gfm().compile, &mut Failing)
        .is_err());

    // An unbound shortcut whose text is no longer its label is written as a full reference, which
    // reads back as the same text.
    let source = "[foo]\n\n[foo]: /u\n";
    let document = parse(source);
    let foo = definition(&document, "foo");
    let text = find(&document, |kind| matches!(kind, EventKind::Text(_)));
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let mut editor = edit(document);
    editor.detach(foo).unwrap();
    editor
        .set_kind(text, EventKind::Text(Text::Literal("bar")))
        .unwrap();
    assert_eq!(html(&editor.view()), "<p>[bar]</p>\n");
    // A session's tree is written only once committed, which makes the unbound reference text,
    // so what is written is the tree the edits leave given as the parsed events with the same
    // edits, which a builder keeps unbound: the reference to `label`, its text `bar`, and no
    // definition.
    let unbound = |label: Text<'static>| -> Document {
        let events: Vec<_> = parsed_events(source, |kind| match kind {
            EventKind::Start(Tag::Link(_)) => {
                *kind = EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: ReferenceKind::Shortcut,
                    label: label.clone(),
                }))));
            }
            EventKind::Text(_) => *kind = EventKind::Text(Text::Literal("bar")),
            _ => {}
        })
        .into_iter()
        .filter(|event| !matches!(event.kind, EventKind::Definition { .. }))
        .collect();
        let mut builder = AstBuilder::with_options(ParseOptions::gfm());
        builder
            .consume(&mut events.into_iter().map(Ok), usize::MAX)
            .unwrap();
        builder.finish(source.to_owned()).unwrap()
    };
    let built = unbound(Text::Literal("foo"));
    assert_eq!(html(&built), html(&editor.view()));
    assert_eq!(to_markdown(&built).unwrap(), "[bar][foo]\n");

    // One whose label is too long for a full reference to read back is written as one all the
    // same, as text reads back as text. Its label is then part of that text, which the document
    // does not render, so a document is normalized before it is written to read back as itself.
    let label = "a".repeat(1000);
    editor
        .set_kind(
            link,
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Shortcut,
                label: Text::Value(label.clone().into()),
            })))),
        )
        .unwrap();
    let built = unbound(Text::Value(label.clone().into()));
    let written = to_markdown(&built).unwrap();
    assert_eq!(written, format!("[bar][{}]\n", label));
    assert_eq!(to_html(&written), format!("<p>[bar][{}]</p>\n", label));
    assert_eq!(html(&editor.view()), "<p>[bar]</p>\n");
    assert_eq!(html(&built), html(&editor.view()));
    assert_eq!(round_trip(editor), "\\[bar]\n");

    // A reference bound outside the written subtree is written as a resource with its title.
    let document = parse("[a]: /outer \"T\"\n\n> [a]\n");
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    assert_eq!(
        to_markdown_node(&document.resolve(), quote, &Default::default()).unwrap(),
        "> [a](/outer \"T\")\n"
    );
}

/// How much more the time of `run` grows over `SCALE` times the input than the control's does.
/// Building the large input of each pair the same way as its small one, timed in the same run,
/// means a slower machine or build slows both alike.
fn growth_against_control(
    label: &str,
    make: impl Fn(usize, bool) -> Document,
    run: impl Fn(&Document),
) {
    growth_against_control_from(1 << 6, label, make, run);
}

/// [`growth_against_control`] from `small` items, for work whose quadratic part shows only at
/// larger sizes.
fn growth_against_control_from(
    small: usize,
    label: &str,
    make: impl Fn(usize, bool) -> Document,
    run: impl Fn(&Document),
) {
    growth_given_a_resolution_from(small, label, make, |document, _| run(document));
}

/// [`growth_against_control_from`] of work given a [`Resolution`] of each document, built before
/// it is timed, as a caller builds one for many queries, so that what is timed is the queries.
fn growth_given_a_resolution_from(
    small: usize,
    label: &str,
    make: impl Fn(usize, bool) -> Document,
    run: impl Fn(&Document, &Resolution<'_>),
) {
    let _timing = support::linear::TIMING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let large = small * support::linear::SCALE;
    let documents = [
        make(small, false),
        make(large, false),
        make(small, true),
        make(large, true),
    ];
    let resolutions: Vec<Resolution<'_>> = documents.iter().map(Document::resolve).collect();
    let mut ratios = Vec::new();
    for _ in 0..3 {
        let mut times = [f64::MAX; 4];
        for _ in 0..3 {
            for ((time, document), resolution) in times.iter_mut().zip(&documents).zip(&resolutions)
            {
                *time = time.min(timed(|| run(document, resolution)).as_secs_f64());
            }
        }
        let ratio = (times[1] / times[0]) / (times[3] / times[2]);
        eprintln!("linear {label}: {times:?}, {ratio:.2}x the control's growth");
        if ratio < 2.5 {
            return;
        }
        ratios.push(ratio);
    }
    panic!("{}: grew {:?} times the control's growth", label, ratios);
}

/// [`growth_against_control`] of work on an editing session over each document, opened and given
/// `prepare` before it is timed, as a session cannot be cloned, so that what is timed is `run`.
fn growth_of_sessions(
    label: &str,
    make: impl Fn(usize, bool) -> Document,
    prepare: impl Fn(&mut Editor<String>),
    run: impl Fn(&mut Editor<String>),
) {
    growth_of_sessions_from(1 << 6, label, make, prepare, run);
}

/// [`growth_of_sessions`] from `small` items.
fn growth_of_sessions_from(
    small: usize,
    label: &str,
    make: impl Fn(usize, bool) -> Document,
    prepare: impl Fn(&mut Editor<String>),
    run: impl Fn(&mut Editor<String>),
) {
    let _timing = support::linear::TIMING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let large = small * support::linear::SCALE;
    let documents = [
        make(small, false),
        make(large, false),
        make(small, true),
        make(large, true),
    ];
    let mut ratios = Vec::new();
    for _ in 0..3 {
        let mut times = [f64::MAX; 4];
        for _ in 0..3 {
            for (time, document) in times.iter_mut().zip(&documents) {
                let mut editor = edit(document.clone());
                prepare(&mut editor);
                *time = time.min(timed(|| run(&mut editor)).as_secs_f64());
            }
        }
        let ratio = (times[1] / times[0]) / (times[3] / times[2]);
        eprintln!("linear {label}: {times:?}, {ratio:.2}x the control's growth");
        if ratio < 2.5 {
            return;
        }
        ratios.push(ratio);
    }
    panic!("{}: grew {:?} times the control's growth", label, ratios);
}

/// Resolving, rendering, writing and normalizing references takes time linear in the document,
/// however many references and definitions it has: each is timed against a control of as many resources, whose growth the references' would exceed
/// `SCALE` times if a lookup scanned the document.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reference_work_is_linear() {
    // `count` references to as many definitions, or as many resources, in a block quote, with a
    // footnote.
    let bound = |count: usize, control: bool| {
        let mut source = String::from("> ");
        for index in 0..count {
            if control {
                source.push_str(&format!("[l](/{index}) "));
            } else {
                source.push_str(&format!("[l][{index}] "));
            }
        }
        source.push_str("[^n]\n\n");
        for index in 0..count {
            source.push_str(&format!("[{index}]: /{index}\n"));
        }
        source.push_str("\n[^n]: x\n");
        parse(&source)
    };
    growth_against_control("render", bound, |document| {
        html(document);
    });
    growth_against_control_from(1 << 5, "write", bound, |document| {
        to_markdown(document).unwrap();
    });
    growth_against_control_from(1 << 5, "write a subtree", bound, |document| {
        let quote = document.children(document.root()).next().unwrap();
        to_markdown_node(&document.resolve(), quote, &Default::default()).unwrap();
    });
    growth_against_control("bindings", bound, |document| {
        let bindings = document.resolve();
        for id in document.descendants(document.root()) {
            bindings.destination(id);
        }
    });
    growth_of_sessions(
        "normalize",
        bound,
        |_| {},
        |editor| std::hint::black_box(editor).normalize(),
    );
    // With the definitions removed, in the session before it is timed, as its commit would
    // normalize, normalizing makes each reference text.
    let unbind = |editor: &mut Editor<String>| {
        let view = editor.view();
        let definitions: Vec<_> = view
            .children(view.root())
            .filter(|&id| matches!(view.node(id).unwrap().kind, EventKind::Definition { .. }))
            .collect();
        for id in definitions {
            editor.detach(id).unwrap();
        }
    };
    growth_of_sessions("normalize", bound, unbind, |editor| editor.normalize());
    // `count` references, or as many resources, in a block quote nested `count` deep, bound
    // outside it: writing the deepest quote finds the tree it is in once, not once a reference.
    let deep = |count: usize, control: bool| {
        let mut source = "> ".repeat(count);
        for _ in 0..count {
            source.push_str(if control { "[a](/u) " } else { "[a] " });
        }
        source.push_str("\n\n[a]: /u\n");
        parse(&source)
    };
    growth_against_control_from(1 << 5, "write a deep subtree", deep, |document| {
        let quote = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::BlockQuote)
                )
            })
            .last()
            .unwrap();
        to_markdown_node(&document.resolve(), quote, &Default::default()).unwrap();
    });
}

/// The per-subtree operations look a reference up in the table of a `Resolution`, so calling one
/// on each section of a document, given one `Resolution`, takes time linear in the document: each
/// is timed against a control of as many resources.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn per_section_work_is_linear() {
    // `count` sections, each a heading that holds a reference, or a resource, to its own
    // definition and another to `d`, whose definition comes before the sections and, with
    // `copies`, has copies spread among them, halfway and after them, with the sections'
    // definitions after them. A binding is found at once, wherever its copies are.
    let sections = |copies: bool| {
        move |count: usize, control: bool| {
            let mut source = String::from("[d]: /d\n\n");
            for index in 0..count {
                if control {
                    source.push_str(&format!("# h [a{index}](/u) [d](/d)\n\n"));
                } else {
                    source.push_str(&format!("# h [a{index}] [d]\n\n"));
                }
                if copies && index == count / 2 {
                    source.push_str("[d]: /2\n\n");
                }
            }
            if copies {
                source.push_str("[d]: /3\n\n");
            }
            for index in 0..count {
                source.push_str(&format!("[a{index}]: /u\n"));
            }
            parse(&source)
        }
    };
    let each = |document: &Document, run: &dyn Fn(NodeId)| {
        for id in document.children(document.root()) {
            run(id);
        }
    };
    {
        let make = sections(true);
        growth_against_control("text_content", make, |document| {
            let resolution = document.resolve();
            each(document, &|id| {
                resolution.text_content(id);
            });
        });
        growth_against_control("render_node", make, |document| {
            let resolution = document.resolve();
            each(document, &|id| {
                resolution
                    .render_node(id, &Default::default(), &mut String::new())
                    .unwrap();
            });
        });
        growth_against_control_from(1 << 5, "to_markdown_node", make, |document| {
            let resolution = document.resolve();
            each(document, &|id| {
                to_markdown_node(&resolution, id, &Default::default()).unwrap();
            });
        });
        growth_against_control("subtree_events", make, |document| {
            let resolution = document.resolve();
            each(document, &|id| {
                resolution.subtree_events(id).for_each(drop);
            });
        });
        growth_against_control("headings", make, |document| {
            drop(document.resolve().headings(&Default::default()));
        });
    }
}

/// Writing a node deep in the attached document finds the tree that binds its references at
/// once, given a `Resolution`, not by walking up to the root: on each of a few references in a
/// paragraph `depth` lists deep, against a control of as many in a paragraph one list deep, so
/// the time of each call stays the same however deep the node is. The `Resolution`, which takes
/// time linear in the document, is built before the calls are timed.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_deep_attached_nodes_is_linear() {
    let make = |depth: usize, control: bool| {
        let depth = if control { 1 } else { depth };
        parse(&format!(
            "[a]: /0\n\n{}{}\n",
            "- ".repeat(depth),
            "[a] ".repeat(64)
        ))
    };
    growth_given_a_resolution_from(
        1 << 9,
        "to_markdown_node in deep lists",
        make,
        |document, resolution| {
            let links: Vec<NodeId> = document
                .descendants(document.root())
                .filter(|&id| {
                    matches!(
                        document.node(id).unwrap().kind,
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .collect();
            for id in links {
                to_markdown_node(resolution, id, &Default::default()).unwrap();
            }
        },
    );
}

/// A per-node call on a node of the attached document takes time linear in the node's subtree,
/// not in its depth: on each reference, or each text, of `count` emphases nested in each
/// other, each holding one, against a control of as many emphases, each in a paragraph of its
/// own. Parsed inline nesting is as deep as the input is long.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn per_node_work_on_deep_nesting_is_linear() {
    let nested = |references: bool| {
        move |count: usize, control: bool| {
            let item = if references { "*a [x] " } else { "*a " };
            let mut source = String::new();
            if control {
                for _ in 0..count {
                    source.push_str(item);
                    source.push_str("b*\n\n");
                }
            } else {
                source.push_str(&item.repeat(count));
                source.push('b');
                source.push_str(&"*".repeat(count));
            }
            source.push_str("\n\n[x]: /u\n");
            parse(&source)
        }
    };
    let each = |document: &Document, kind: fn(&EventKind<'_>) -> bool, run: &dyn Fn(NodeId)| {
        let ids: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|&id| kind(&document.node(id).unwrap().kind))
            .collect();
        for id in ids {
            run(id);
        }
    };
    let link = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Link(_)));
    let text = |kind: &EventKind<'_>| matches!(kind, EventKind::Text(_));
    // An edited document takes the same path as a parsed one, as nothing records whether its
    // names are bound.
    let edited = |count: usize, control: bool| {
        let document = nested(true)(count, control);
        let paragraph = document.children(document.root()).next().unwrap();
        let mut editor = edit(document);
        editor
            .append_child(paragraph, EventKind::Text(Text::from(String::from("c"))))
            .unwrap();
        editor.commit()
    };
    for (label, make) in [
        ("parsed", &nested(true) as &dyn Fn(usize, bool) -> Document),
        ("edited", &edited),
    ] {
        let make = |count, control| make(count, control);
        growth_against_control(&format!("{label} text_content"), make, |document| {
            let resolution = document.resolve();
            each(document, link, &|id| drop(resolution.text_content(id)));
        });
        growth_against_control(&format!("{label} render_node"), make, |document| {
            let resolution = document.resolve();
            each(document, link, &|id| {
                resolution
                    .render_node(id, &Default::default(), &mut String::new())
                    .unwrap();
            });
        });
        growth_against_control(&format!("{label} to_markdown_node"), make, |document| {
            let resolution = document.resolve();
            each(document, link, &|id| {
                to_markdown_node(&resolution, id, &Default::default()).unwrap();
            });
        });
        // The cheapest of the calls on a link shows a walk to the root, were there one, at
        // these sizes; the others take enough more per call to hide it.
        growth_against_control_from(
            1 << 9,
            &format!("{label} subtree_events"),
            make,
            |document| {
                let resolution = document.resolve();
                each(document, link, &|id| {
                    resolution.subtree_events(id).for_each(drop)
                });
            },
        );
        growth_against_control(&format!("{label} destination"), make, |document| {
            let resolution = document.resolve();
            each(document, link, &|id| {
                assert!(resolution.destination(id).is_some())
            });
        });
    }
    let plain = nested(false);
    growth_against_control("text_content of text", plain, |document| {
        let resolution = document.resolve();
        each(document, text, &|id| drop(resolution.text_content(id)));
    });
    growth_of_sessions(
        "detach each text",
        plain,
        |_| {},
        |editor| {
            let view = editor.view();
            let ids: Vec<NodeId> = view
                .descendants(view.root())
                .filter(|&id| text(&view.node(id).unwrap().kind))
                .collect();
            for id in ids {
                editor.detach(id).unwrap();
            }
        },
    );
    // Detaching each emphasis from the outside in moves each out of the attached document
    // once.
    growth_of_sessions(
        "detach outside in",
        plain,
        |_| {},
        |editor| {
            let view = editor.view();
            let ids: Vec<NodeId> = view
                .descendants(view.root())
                .filter(|&id| {
                    matches!(view.node(id).unwrap().kind, EventKind::Start(Tag::Emphasis))
                })
                .collect();
            for id in ids {
                editor.detach(id).unwrap();
            }
        },
    );
}

/// A label defined twice, with the copies far apart from the first definitions, costs a
/// lookup no more than one defined once, in every pass over the whole document: `count`
/// references, then a definition of each, then a copy of each, against a control whose second
/// definitions have labels of their own.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn whole_document_work_with_copies_far_apart_is_linear() {
    let source = |count: usize, control: bool| {
        let mut source = String::new();
        for index in 0..count {
            source.push_str(&format!("[a{index}] "));
        }
        source.push_str("\n\n");
        for index in 0..count {
            source.push_str(&format!("[a{index}]: /1\n\n"));
        }
        let second = if control { "b" } else { "a" };
        for index in 0..count {
            source.push_str(&format!("[{second}{index}]: /2\n\n"));
        }
        source
    };
    let make = |count, control| parse(&source(count, control));
    growth_against_control_from(1 << 7, "parse", make, |document| {
        drop(parse(document.source()));
    });
    growth_against_control_from(1 << 7, "render_html", make, |document| {
        drop(html(document));
    });
    growth_against_control_from(1 << 5, "to_markdown", make, |document| {
        to_markdown(document).unwrap();
    });
    growth_against_control_from(1 << 7, "headings", make, |document| {
        drop(document.resolve().headings(&Default::default()));
    });
    growth_of_sessions("normalize", make, |_| {}, |editor| editor.normalize());
}

/// The events of `source`, from the parser, with `edit` applied to each.
fn parsed_events(source: &str, edit: impl Fn(&mut EventKind<'_>)) -> Vec<Event<'_>> {
    EventParser::new(source, &ParseOptions::gfm())
        .map(Result::unwrap)
        .map(|mut event| {
            edit(&mut event.kind);
            event
        })
        .collect()
}

/// A document built from `events` of `source`.
fn build<'s>(events: Vec<Event<'s>>, source: &'s str) -> Document<&'s str> {
    let mut builder = AstBuilder::new();
    builder
        .consume(&mut events.into_iter().map(Ok), usize::MAX)
        .unwrap();
    builder.finish(source).unwrap()
}

fn rewrite(destination: &mut Text<'_>) {
    *destination = Text::Literal("/rewritten");
}

/// A resolved reference never loses its meaning: a builder keeps its name only when it binds to
/// a definition with the destination and title it was resolved to in the built document, and
/// otherwise stores it as a resource to them, whatever edited its events or left its definition
/// out.
#[test]
fn built_references_keep_their_targets() {
    let source = "[a][x] [b](/r)\n\n[x]: /u\n";
    let link = |document: &Document<&str>| {
        document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap()
    };
    // Each link's destination rewritten, but not the definition's: both lead to the rewritten
    // destination, so the reference is stored as a resource.
    let built = build(
        parsed_events(source, |kind| match kind {
            EventKind::Start(Tag::Link(Target::Resolved(resolved))) => {
                rewrite(&mut resolved.destination);
            }
            EventKind::Start(Tag::Link(Target::Resource { destination, .. })) => {
                rewrite(destination);
            }
            _ => {}
        }),
        source,
    );
    assert_eq!(
        html(&built),
        "<p><a href=\"/rewritten\">a</a> <a href=\"/rewritten\">b</a></p>\n"
    );
    assert_eq!(
        built.node(link(&built)).unwrap().kind,
        EventKind::Start(Tag::Link(Target::Resource {
            destination: Text::Literal("/rewritten"),
            title: None,
        }))
    );
    // The definition rewritten too: the reference binds to it, so it keeps its name.
    let built = build(
        parsed_events(source, |kind| match kind {
            EventKind::Start(Tag::Link(Target::Resolved(resolved))) => {
                rewrite(&mut resolved.destination);
            }
            EventKind::Definition { destination, .. } => rewrite(destination),
            _ => {}
        }),
        source,
    );
    assert!(matches!(
        built.node(link(&built)).unwrap().kind,
        EventKind::Start(Tag::Link(Target::Reference(_)))
    ));
    assert_eq!(
        built.resolve().destination(link(&built)),
        Some(("/rewritten", None))
    );
    // A different title, or no definition, leaves a resource to where it led.
    for edit in [
        (|kind: &mut EventKind<'_>| {
            if let EventKind::Definition { title, .. } = kind {
                *title = Some(Text::Literal("t"));
            }
        }) as fn(&mut EventKind<'_>),
        |kind| {
            if let EventKind::Definition { label, .. } = kind {
                *label = Text::Literal("y");
            }
        },
    ] {
        let built = build(parsed_events(source, edit), source);
        assert!(matches!(
            built.node(link(&built)).unwrap().kind,
            EventKind::Start(Tag::Link(Target::Resource { .. }))
        ));
        assert_eq!(
            built.resolve().destination(link(&built)),
            Some(("/u", None))
        );
    }
    let events = parsed_events(source, |_| {})
        .into_iter()
        .filter(|event| !matches!(event.kind, EventKind::Definition { .. }))
        .collect();
    let built = build(events, source);
    assert_eq!(
        built.resolve().destination(link(&built)),
        Some(("/u", None))
    );

    // The events of a subtree bound to a definition outside it build a subtree that leads where
    // it did, and render as it does in the document.
    let source = "> [a] ![b][a]\n\n[a]: /u \"t\"\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    let quote = document.children(document.root()).next().unwrap();
    let mut rendered = String::new();
    document
        .resolve()
        .render_node(quote, &base_markdown::Options::gfm().compile, &mut rendered)
        .unwrap();
    assert_eq!(
        rendered,
        "<blockquote>\n<p><a href=\"/u\" title=\"t\">a</a> <img src=\"/u\" alt=\"b\" title=\"t\" /></p>\n</blockquote>"
    );
    let mut events = vec![Event {
        kind: EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        span: 0..0,
    }];
    let resolution = document.resolve();
    events.extend(resolution.subtree_events(quote).map(Result::unwrap));
    events.push(Event {
        kind: EventKind::End(base_markdown::stream::TagKind::Document),
        span: source.len()..source.len(),
    });
    let built = build(events, source);
    assert_eq!(html(&built).trim_end(), rendered.trim_end());
}

/// A detached subtree's references are bound by its own definitions, as it renders, which
/// [`base_markdown::Resolution::destination`] gives, as for the attached document.
#[test]
fn detached_references_are_bound_in_their_own_tree() {
    let document = parse("> [a]\n>\n> [a]: /inner\n\n[a]: /outer\n");
    let quote = document.children(document.root()).next().unwrap();
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(document.resolve().destination(link), Some(("/inner", None)));
    let mut editor = edit(document);
    editor.detach(quote).unwrap();
    let mut rendered = String::new();
    editor
        .view()
        .resolve()
        .render_node(quote, &base_markdown::Options::gfm().compile, &mut rendered)
        .unwrap();
    assert!(rendered.contains("href=\"/inner\""), "{}", rendered);
}

/// A reference or footnote call that nothing binds renders, reads and gives its heading the
/// text it reads back as, as it is once normalized.
#[test]
fn unbound_references_are_text_everywhere() {
    let document = parse("# [b] and ![c][b] x[^n]\n\n[b]: /u\n\n[^n]: note\n");
    let b = definition(&document, "b");
    let footnote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    let heading = document.children(document.root()).next().unwrap();
    let mut editor = edit(document);
    editor.detach(b).unwrap();
    editor.detach(footnote).unwrap();
    let expected = "[b] and ![c][b] x[^n]";
    let view = editor.view();
    assert_eq!(view.resolve().text_content(heading), expected);
    let headings = view.resolve().headings(&Default::default());
    assert_eq!(headings[0].text, expected);
    let rendered = html(&view);
    // Normalized, in the same session once it is read, as it cannot be cloned, and committed.
    let normalized = normalize_and_commit(editor);
    let written = to_markdown(&normalized).unwrap();
    let reparsed = parse(&written);
    let mut read = reparsed.resolve().headings(&Default::default());
    read[0].node = headings[0].node;
    assert_eq!(read, headings);
    // It renders as text, with the heading's id, and no footnote section.
    assert_eq!(rendered, html(&normalized));
    assert_eq!(rendered, to_html(&written));
    assert!(!rendered.contains("footnote"), "{}", rendered);
}

/// A footnote call whose definition is detached renders as the text it reads back as, without
/// an error or a footnote section.
#[test]
fn unbound_footnote_calls_render_as_text() {
    let document = parse("x [^n]\n\n[^n]: x\n");
    let footnote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    let mut editor = edit(document);
    editor.detach(footnote).unwrap();
    let view = editor.view();
    assert_eq!(html(&view), "<p>x [^n]</p>\n");
    let call = find(&view, |kind| {
        matches!(kind, EventKind::FootnoteReference { .. })
    });
    let mut rendered = String::new();
    view.resolve()
        .render_node(call, &base_markdown::Options::gfm().compile, &mut rendered)
        .unwrap();
    assert_eq!(rendered, "[^n]");
}

/// Normalizing leaves the root of a detached subtree as it is, even a reference nothing in its
/// tree binds, and forgets the syntax of a reference it makes text.
#[test]
fn normalizing_detached_references() {
    let document = parse("x [a]\n\n[a]: /u\n");
    assert!(unchanged_by_normalize(&document));
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let mut editor = edit(document);
    editor.detach(link).unwrap();
    assert!(support::session::normalize_unchanged(&mut editor));
    editor.normalize();
    // Read in the session, as its commit frees the detached link.
    assert!(matches!(
        editor.view().node(link).unwrap().kind,
        EventKind::Start(Tag::Link(Target::Reference(_)))
    ));

    let document = parse("x [a]\n\n[a]: /u\n");
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let a = definition(&document, "a");
    let mut editor = edit(document);
    editor
        .set_syntax(
            link,
            Some(base_markdown::NodeSyntax::Link {
                form: base_markdown::LinkForm::Explicit,
            }),
        )
        .unwrap();
    editor.detach(a).unwrap();
    assert!(!support::session::normalize_unchanged(&mut editor));
    // Its text is joined into the text before it, so its ID is freed, with its spelling.
    assert!(editor.view().node(link).is_none());
    assert_eq!(editor.view().syntax(link), None);
}

/// A stream that carries a reference by name, which no definition binds in it, renders it as
/// the text it reads back as.
#[test]
fn streamed_references_by_name_are_rejected() {
    use base_markdown::stream::TagKind;
    // A stream carries resolved targets only, as a reference by name leads nowhere without the
    // definitions of a document.
    let event = |kind| Event { kind, span: 0..0 };
    for image in [false, true] {
        let target = Target::Reference(Box::new(Reference {
            kind: ReferenceKind::Full,
            label: Text::Literal("x"),
        }));
        let (start, end) = if image {
            (Tag::Image(target), TagKind::Image)
        } else {
            (Tag::Link(target), TagKind::Link)
        };
        let events = vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(EventKind::Start(Tag::Paragraph)),
            event(EventKind::Start(start)),
            event(EventKind::Text(Text::Literal("a"))),
            event(EventKind::End(end)),
            event(EventKind::End(TagKind::Paragraph)),
            event(EventKind::End(TagKind::Document)),
        ];
        let mut output = String::new();
        assert!(matches!(
            base_markdown::render_events(
                "",
                events.into_iter().map(Ok),
                &base_markdown::Options::gfm().compile,
                &mut output,
            ),
            Err(StreamError::InvalidValue)
        ));
    }
}

/// A document keeps its index of definitions as it is edited: after each edit of a random
/// sequence, every lookup finds what a walk of the attached document finds.
#[test]
fn lookups_follow_every_edit() {
    let labels = ["a", "A", "a  b", "A\nB", "b", "ä", "Ä", "c"];
    let identifiers = ["N", "M", "O"];
    let source = "# s\n\n[a]: /1\n> [A]: /2\n> - [b]: /3\n>\n> [^N]: x [c] [^M]\n\n# t [b]\n\n[a  b]: /4\n[^m]: y [ä]\n[ä]: /5\n\n# u\n\n[a][] [^n] [x][c]\n\n[c]: /c\n";
    let replacement = parse("[c]: /6\n[A]: /7\n\n> [^o]: z\n> [b]: /8\n");
    // The session's bindings, which it keeps as it is edited, find what a resolution of the tree
    // as it is, which builds its own, finds.
    let check = |editor: &mut Editor<String>| {
        let fresh: Vec<_> = labels
            .iter()
            .map(|&label| editor.view().resolve().definition(label))
            .chain(
                identifiers
                    .iter()
                    .map(|&identifier| editor.view().resolve().footnote_definition(identifier)),
            )
            .collect();
        let bindings = editor.resolution();
        let kept: Vec<_> = labels
            .iter()
            .map(|&label| bindings.definition(label))
            .chain(
                identifiers
                    .iter()
                    .map(|&identifier| bindings.footnote_definition(identifier)),
            )
            .collect();
        assert_eq!(kept, fresh);
    };
    let attached = |document: View<'_, String>, mut id: NodeId| {
        while let Some(parent) = document.node(id).unwrap().parent() {
            id = parent;
        }
        id == document.root()
    };
    for seed in 0..64_u64 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            std::convert::TryFrom::try_from(state % bound as u64).unwrap()
        };
        let mut editor = edit(parse(source));
        check(&mut editor);
        // Every node met, attached or detached, but for those that normalizing freed.
        let mut known: Vec<NodeId> = Vec::new();
        for _ in 0..64 {
            let view = editor.view();
            for id in view.descendants(view.root()) {
                if !known.contains(&id) {
                    known.push(id);
                }
            }
            let id = known[next(known.len())];
            let other = known[next(known.len())];
            match next(7) {
                0 => {
                    let label = labels[next(labels.len())];
                    let kind = match &editor.view().node(id).unwrap().kind {
                        EventKind::Definition { .. } => EventKind::Definition {
                            label: Text::from(label.to_owned()),
                            destination: Text::Literal("/e"),
                            title: None,
                        },
                        EventKind::Start(Tag::FootnoteDefinition { .. }) => {
                            EventKind::Start(Tag::FootnoteDefinition {
                                identifier: Text::Literal(identifiers[next(identifiers.len())]),
                                label: None,
                            })
                        }
                        _ => continue,
                    };
                    let _ = editor.set_kind(id, kind);
                }
                1 => {
                    let label = labels[next(labels.len())];
                    let identifier = Text::Literal(identifiers[next(identifiers.len())]);
                    let kind = match next(4) {
                        0 => EventKind::Definition {
                            label: Text::Literal(label),
                            destination: Text::Literal("/n"),
                            title: None,
                        },
                        1 => EventKind::Start(Tag::FootnoteDefinition {
                            identifier,
                            label: None,
                        }),
                        2 => EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                            kind: ReferenceKind::Full,
                            label: Text::Literal(label),
                        })))),
                        _ => EventKind::FootnoteReference {
                            identifier,
                            label: None,
                        },
                    };
                    if let Ok(id) = editor.append_child(id, kind) {
                        known.push(id);
                    }
                }
                2 => {
                    let _ = editor.detach(id);
                }
                3 => {
                    let _ = editor.attach(id, other, None);
                }
                4 => {
                    let _ = editor.extract_children(id);
                }
                5 => {
                    let _ = editor.replace_heading_section(
                        id,
                        next(8),
                        &replacement,
                        next(2) == 0,
                        next(2) == 0,
                    );
                }
                _ => {
                    editor.normalize();
                    let document = editor.view();
                    // What normalizing took out of the tree is freed; the session keeps what its
                    // edits detached until its commit.
                    known.retain(|&id| document.node(id).is_some());
                    // Normalizing leaves no reference or footnote call unbound in the attached
                    // document, and leaves detached trees as they are.
                    let bindings = document.resolve();
                    for &id in &known {
                        let node = document.node(id).unwrap();
                        match &node.kind {
                            EventKind::Start(Tag::Link(Target::Reference(_)))
                            | EventKind::Start(Tag::Image(Target::Reference(_)))
                                if attached(document, id) =>
                            {
                                assert!(
                                    document.resolve().destination(id).is_some(),
                                    "seed {}",
                                    seed
                                );
                            }
                            EventKind::FootnoteReference { identifier, .. }
                                if attached(document, id) =>
                            {
                                let identifier = identifier.resolve(document.source()).unwrap();
                                assert!(bindings.footnote_definition(identifier).is_some());
                            }
                            _ => {}
                        }
                    }
                }
            }
            check(&mut editor);
        }
    }
}

/// The text an unbound reference opens with is an event at its start, with an empty span, as
/// its children follow it.
#[test]
fn unbound_reference_text_starts_where_it_does() {
    let source = "a [b][x] c\n\n[x]: /u\n";
    let document = parse(source);
    let x = definition(&document, "x");
    let mut editor = edit(document);
    editor.detach(x).unwrap();
    let view = editor.view();
    let link = find(&view, |kind| matches!(kind, EventKind::Start(Tag::Link(_))));
    let start = view.node(link).unwrap().span.start;
    let resolution = view.resolve();
    let events: Vec<_> = resolution
        .subtree_events(link)
        .map(Result::unwrap)
        .collect();
    assert!(
        matches!(&events[0].kind, EventKind::Text(text) if text.resolve(source).ok() == Some("["))
    );
    assert_eq!(events[0].span, start..start);
}

/// Of several definitions of a label, the first in document order binds it, also where one holds
/// another, and edits of a detached tree leave the document's lookups as they are.
#[test]
fn lookups_order_nested_and_detached_definitions() {
    let footnote = |identifier| {
        EventKind::Start(Tag::FootnoteDefinition {
            identifier: Text::Literal(identifier),
            label: None,
        })
    };
    // A definition can be nested in one of its own identifier, in either order, and the inner
    // one, which ends first, binds it (2.2).
    let document = parse("[^n]\n\n[^n]: x\n");
    let outer = document.resolve().footnote_definition("N").unwrap();
    let mut editor = edit(document);
    let note = |editor: &Editor<String>, identifier| {
        editor.view().resolve().footnote_definition(identifier)
    };
    let inner = editor.append_child(outer, footnote("N")).unwrap();
    assert_eq!(note(&editor, "N"), Some(inner));
    editor.set_kind(outer, footnote("Z")).unwrap();
    assert_eq!(note(&editor, "N"), Some(inner));
    assert_eq!(note(&editor, "Z"), Some(outer));
    editor.set_kind(outer, footnote("N")).unwrap();
    assert_eq!(note(&editor, "N"), Some(inner));
    editor.detach(inner).unwrap();
    assert_eq!(note(&editor, "N"), Some(outer));
    assert_eq!(note(&editor, "Z"), None);

    let document = parse("> # a\n>\n> [x]: /1\n\n[r][x]\n");
    let root = document.root();
    let quote = document.children(root).next().unwrap();
    let mut editor = edit(document);
    editor.detach(quote).unwrap();
    let replacement = parse("[^x]\n\n[^x]: 2\n");
    assert!(editor
        .replace_heading_section(quote, 0, &replacement, true, true)
        .unwrap());
    assert_eq!(editor.view().resolve().definition("x"), None);
    assert_eq!(note(&editor, "X"), None);
    editor.attach(root, quote, None).unwrap();
    let x = note(&editor, "X").unwrap();
    assert_eq!(editor.view().resolve().text_content(x), "2");
}

/// Normalizing a normalized document looks nothing up, but any edit after it can unbind a
/// reference or add one that nothing binds, which the next normalizing then makes text.
#[test]
fn edits_after_normalizing_unbind() {
    let is_text = |document: View<'_, String>, id: NodeId| {
        matches!(document.node(id).unwrap().kind, EventKind::Text(_))
    };
    // A reference appended without a definition.
    let document = parse("a\n");
    let paragraph = document.children(document.root()).next().unwrap();
    let mut editor = edit(document);
    editor.normalize();
    let link = editor
        .append_child(
            paragraph,
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Full,
                label: Text::Literal("x"),
            })))),
        )
        .unwrap();
    editor
        .append_child(link, EventKind::Text(Text::Literal("t")))
        .unwrap();
    assert!(!support::session::normalize_unchanged(&mut editor));
    // Its text is joined into the text before it, which frees it.
    assert!(editor.view().node(link).is_none());
    assert!(support::session::normalize_unchanged(&mut editor));
    // A definition moved into a detached tree.
    let document = parse("> q\n\n[x][y]\n\n[y]: /u\n");
    let quote = document.children(document.root()).next().unwrap();
    let mut editor = edit(document);
    editor.detach(quote).unwrap();
    editor.normalize();
    let view = editor.view();
    let link = find(&view, |kind| matches!(kind, EventKind::Start(Tag::Link(_))));
    let y = definition(&view, "y");
    editor.attach(quote, y, None).unwrap();
    assert!(!support::session::normalize_unchanged(&mut editor));
    assert!(is_text(editor.view(), link));
}

/// A built document whose stream gave a reference by name, or a footnote call without its
/// definition, has them unbound, so normalizing makes them text, but with
/// `ParseOptions::unbound_references`, where they read back as themselves and stay.
#[test]
fn built_names_without_definitions_are_unbound() {
    use base_markdown::stream::TagKind;
    let event = |kind| Event { kind, span: 0..0 };
    for (name, end) in [
        (
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Shortcut,
                label: Text::Literal("x"),
            })))),
            Some(TagKind::Link),
        ),
        (
            EventKind::FootnoteReference {
                identifier: Text::Literal("X"),
                label: None,
            },
            None,
        ),
    ] {
        let mut events = vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(EventKind::Start(Tag::Paragraph)),
            event(name),
        ];
        if let Some(end) = end {
            events.push(event(EventKind::Text(Text::Literal("x"))));
            events.push(event(EventKind::End(end)));
        }
        events.push(event(EventKind::End(TagKind::Paragraph)));
        events.push(event(EventKind::End(TagKind::Document)));
        for unbound in [false, true] {
            let mut builder = AstBuilder::with_options(ParseOptions {
                unbound_references: unbound,
                ..ParseOptions::default()
            });
            builder
                .consume(&mut events.clone().into_iter().map(Ok), usize::MAX)
                .unwrap();
            let document = builder.finish("").unwrap();
            assert_eq!(unchanged_by_normalize(&document), unbound);
            let document = normalized(document);
            assert!(unchanged_by_normalize(&document));
            let paragraph = document.children(document.root()).next().unwrap();
            assert_eq!(
                document
                    .children(paragraph)
                    .all(|id| matches!(document.node(id).unwrap().kind, EventKind::Text(_))),
                !unbound
            );
        }
    }
}

/// A label is looked up by its key, in which a run of spaces is one space.
#[test]
fn labels_with_runs_of_spaces_bind_by_their_key() {
    let document = parse("[x][a  b]\n\n[a b]: /u\n");
    let id = definition(&document, "a b");
    assert_eq!(document.resolve().definition("a  b"), Some(id));
    assert_eq!(document.resolve().definition("a  b"), Some(id));
    assert_eq!(html(&document), "<p><a href=\"/u\">x</a></p>\n");
    let document = parse("[x][a b]\n\n[a  b]: /u\n");
    assert_eq!(
        document.resolve().definition("a b"),
        document.resolve().definition("a  b")
    );
    assert_eq!(html(&document), "<p><a href=\"/u\">x</a></p>\n");
}

/// What a test compares to check that a document is unchanged. Its Markdown is an error where
/// an edit left a shortcut or collapsed reference's text without a spelling of its label.
fn state(document: &Document) -> (String, String, String, usize) {
    (
        format!("{:?}", canonical(document)),
        html(document),
        to_markdown(document).unwrap_or_else(|error| {
            assert!(
                support::round_trip::refuses_reference_text(document, &error),
                "{}",
                error
            );
            error.to_string()
        }),
        document.slots().len(),
    )
}

/// Check that `edit` is rejected as adding a copy of a binding, and leaves `document` as it was.
fn link_definition(label: &'static str) -> EventKind<'static> {
    EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal("/new"),
        title: None,
    }
}

fn footnote_definition(identifier: &'static str) -> EventKind<'static> {
    EventKind::Start(Tag::FootnoteDefinition {
        identifier: Text::Literal(identifier),
        label: None,
    })
}

// Check that each label of `document`'s attached tree is bound by its first definition in
// document order, as the start of each comes, as no footnote definition here holds another,
// and that normalizing keeps every copy and reads back.
fn binds_first(editor: Editor<String>, context: &str) {
    let document = editor.view();
    let source = document.source();
    let resolution = document.resolve();
    let mut labels = std::collections::HashSet::new();
    let mut identifiers = std::collections::HashSet::new();
    let mut copies = 0;
    for id in document.descendants(document.root()) {
        match &document.node(id).unwrap().kind {
            EventKind::Definition { label, .. } => {
                let label = label.resolve(source).unwrap().to_lowercase();
                if labels.insert(label.clone()) {
                    assert_eq!(resolution.definition(&label), Some(id), "{}", context);
                } else {
                    copies += 1;
                }
            }
            EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) => {
                let identifier = identifier.resolve(source).unwrap().to_owned();
                if identifiers.insert(identifier.clone()) {
                    assert_eq!(
                        resolution.footnote_definition(&identifier),
                        Some(id),
                        "{}",
                        context
                    );
                } else {
                    copies += 1;
                }
            }
            _ => {}
        }
    }
    // The session's tree, read, is normalized and committed, as it cannot be cloned.
    let normalized = normalize_and_commit(editor);
    let written = to_markdown(&normalized).unwrap();
    assert_eq!(
        canonical(&parse(&written)),
        canonical(&normalized),
        "{}: {:?}",
        context,
        written
    );
    let kept = normalized
        .descendants(normalized.root())
        .filter(|&id| {
            matches!(
                normalized.node(id).unwrap().kind,
                EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .count();
    assert_eq!(
        kept,
        labels.len() + identifiers.len() + copies,
        "{}",
        context
    );
}

/// Every edit that adds a definition of a label or identifier already defined is accepted, by
/// every edit that adds definitions, and the first definition in document order binds it
/// (contract 2.2, 2.4); the others are copies, which normalizing keeps (2.3).
#[test]
fn edits_that_add_a_copy_bind_by_document_order() {
    type Edit = fn(&mut Editor<String>);
    let edits: [(&str, Edit); 9] = [
        ("append at the root", |editor| {
            let root = editor.view().root();
            editor.append_child(root, link_definition("A")).unwrap();
            editor.append_child(root, footnote_definition("N")).unwrap();
        }),
        ("append in a footnote definition", |editor| {
            let note = editor.view().resolve().footnote_definition("N").unwrap();
            editor.append_child(note, link_definition("a")).unwrap();
        }),
        ("append in a block quote", |editor| {
            let quote = find(&editor.view(), |kind| {
                matches!(kind, EventKind::Start(Tag::BlockQuote))
            });
            editor.append_child(quote, link_definition("a")).unwrap();
        }),
        ("prepend in a block quote", |editor| {
            let quote = find(&editor.view(), |kind| {
                matches!(kind, EventKind::Start(Tag::BlockQuote))
            });
            let root = editor.view().root();
            let first = editor.view().children(root).next();
            editor.attach(root, quote, first).unwrap();
            editor.append_child(quote, link_definition("a")).unwrap();
        }),
        ("relabel", |editor| {
            let root = editor.view().root();
            let b = editor.append_child(root, link_definition("b")).unwrap();
            editor.set_kind(b, link_definition("a")).unwrap();
            let other = editor.append_child(root, footnote_definition("O")).unwrap();
            editor.set_kind(other, footnote_definition("N")).unwrap();
        }),
        ("attach a tree", |editor| {
            let root = editor.view().root();
            let detached = editor
                .append_child(root, EventKind::Start(Tag::BlockQuote))
                .unwrap();
            editor.detach(detached).unwrap();
            editor.append_child(detached, link_definition("a")).unwrap();
            editor.append_child(detached, link_definition("a")).unwrap();
            editor.attach(root, detached, None).unwrap();
        }),
        ("move the binding after its copy", |editor| {
            let root = editor.view().root();
            let first = editor.view().resolve().definition("a").unwrap();
            editor.append_child(root, link_definition("a")).unwrap();
            editor.attach(root, first, None).unwrap();
        }),
        ("move a copy before its binding", |editor| {
            let root = editor.view().root();
            let copy = editor.append_child(root, link_definition("a")).unwrap();
            let first = editor.view().children(root).next();
            editor.attach(root, copy, first).unwrap();
        }),
        ("replace a section", |editor| {
            let root = editor.view().root();
            let replacement = parse("# s\n\n[a]: /3\n\n[A]: /4\n\n> [^n]: a\n>\n> [^n]: b\n");
            assert!(editor
                .replace_heading_section(root, 0, &replacement, true, false)
                .unwrap());
        }),
    ];
    for (context, edit_with) in edits {
        let mut editor = edit(parse(
            "# s\n\n[a] [^n]\n\n[a]: /1\n\n[^n]: note\n\n> quote\n",
        ));
        edit_with(&mut editor);
        binds_first(editor, context);
    }
    // The only definition of a label, detached, can be attached again.
    let document = parse("[a] [^n]\n\n[a]: /1\n\n[^n]: note\n");
    let root = document.root();
    let note = document.resolve().footnote_definition("N").unwrap();
    let mut editor = edit(document);
    editor.detach(note).unwrap();
    assert!(html(&editor.view()).contains("[^n]"));
    editor.attach(root, note, None).unwrap();
    assert_eq!(editor.view().resolve().footnote_definition("N"), Some(note));
    assert!(html(&editor.view()).contains("data-footnote-ref"));
}

/// Removing the binding of a label makes its next copy in document order the binding, and
/// removing a copy leaves the binding as it is.
#[test]
fn removing_a_binding_binds_its_next_copy() {
    let source = "[x]\n\n[x]: /1\n\n> [x]: /2\n\n- [x]: /3\n\n[x]: /4\n";
    let destination = |document: View<'_, String>| {
        let link = find(&document, |kind| {
            matches!(kind, EventKind::Start(Tag::Link(_)))
        });
        assert_eq!(
            document.resolve().destination(link),
            document.resolve().destination(link)
        );
        document
            .resolve()
            .destination(link)
            .map(|(destination, _)| destination.to_owned())
    };
    let definitions = |document: View<'_, String>| -> Vec<NodeId> {
        document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Definition { .. }
                )
            })
            .collect()
    };
    let mut editor = edit(parse(source));
    let ids = definitions(editor.view());
    assert_eq!(destination(editor.view()).as_deref(), Some("/1"));
    // A copy goes, and the binding stays.
    editor.detach(ids[2]).unwrap();
    assert_eq!(destination(editor.view()).as_deref(), Some("/1"));
    // The binding goes, by a new label, and the next copy binds, then by detaching.
    editor.set_kind(ids[0], link_definition("y")).unwrap();
    assert_eq!(destination(editor.view()).as_deref(), Some("/2"));
    let quote = editor.view().node(ids[1]).unwrap().parent().unwrap();
    editor.extract_children(quote).unwrap();
    assert_eq!(destination(editor.view()).as_deref(), Some("/4"));
    assert!(html(&editor.view()).contains("<a href=\"/4\">x</a>"));
    editor.detach(ids[3]).unwrap();
    assert_eq!(destination(editor.view()), None);

    // Replacing the section that holds the binding binds the copy after it.
    let document = parse("[x]\n\n# s\n\n[x]: /1\n\n# t\n\n[x]: /2\n");
    let root = document.root();
    let index = document
        .children(root)
        .position(|id| document.resolve().text_content(id) == "s")
        .unwrap();
    let mut editor = edit(document);
    assert!(editor
        .replace_heading_section(root, index, &parse("# s\n"), true, false)
        .unwrap());
    assert_eq!(destination(editor.view()).as_deref(), Some("/2"));
}

/// Detaching a definition leaves the others bound.
#[test]
fn detaching_a_definition_keeps_the_others_bound() {
    let labels = ["k0", "k1"];
    let source = format!(
        "[{0}] [{1}]\n\n[{0}]: /0\n\n[{1}]: /1\n",
        labels[0], labels[1]
    );
    let document = parse(&source);
    let links: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .collect();
    let first = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Definition { .. }
            )
        })
        .unwrap();
    let mut editor = edit(document);
    editor.detach(first).unwrap();
    let view = editor.view();
    let destination = |link| {
        view.resolve()
            .destination(link)
            .map(|(destination, _)| destination.to_owned())
    };
    assert_eq!(destination(links[0]), None);
    assert_eq!(destination(links[1]).as_deref(), Some("/1"));
}

/// Whether each lookup of `document`, through its index, finds what a walk of it from scratch
/// does, for each label and identifier it has.
fn lookups_match_a_walk(editor: &mut Editor<String>, context: &str) {
    let document = editor.view();
    let mut labels = Vec::new();
    let mut identifiers = Vec::new();
    for node in document.slots().flatten() {
        match &node.kind {
            EventKind::Definition { label, .. } => {
                labels.push(label.resolve(document.source()).unwrap().to_owned());
            }
            EventKind::Start(Tag::FootnoteDefinition { identifier, .. })
            | EventKind::FootnoteReference { identifier, .. } => {
                identifiers.push(identifier.resolve(document.source()).unwrap().to_owned());
            }
            EventKind::Start(Tag::Link(Target::Reference(reference))) => {
                labels.push(
                    reference
                        .label
                        .resolve(document.source())
                        .unwrap()
                        .to_owned(),
                );
            }
            _ => {}
        }
    }
    // A resolution of the tree as it is builds its own index, from scratch; the session's is the
    // one it keeps as it is edited.
    let walked = document.resolve();
    let definitions: Vec<_> = labels
        .iter()
        .map(|label| walked.definition(label))
        .collect();
    let notes: Vec<_> = identifiers
        .iter()
        .map(|identifier| walked.footnote_definition(identifier))
        .collect();
    let bindings = editor.resolution();
    for (label, found) in labels.iter().zip(definitions) {
        assert_eq!(
            bindings.definition(label),
            found,
            "{}: {:?}",
            context,
            label
        );
    }
    for (identifier, found) in identifiers.iter().zip(notes) {
        assert_eq!(
            bindings.footnote_definition(identifier),
            found,
            "{}: {:?}",
            context,
            identifier
        );
    }
}

/// Normalize `document`, and check that it then is normalized, that normalizing again changes
/// nothing, that its lookups find what a walk does, and that detaching any of its definitions
/// and normalizing again keeps all of that.
fn normalizes_soundly(mut editor: Editor<String>, context: &str) -> Document {
    editor.normalize();
    assert!(
        support::session::normalize_unchanged(&mut editor),
        "{}",
        context
    );
    lookups_match_a_walk(&mut editor, context);
    // Committed, as a session cannot be cloned, checking that the commit's own normalize changes
    // nothing.
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document), "{}", context);
    let once = state(&document);
    let again = normalized(document.clone());
    assert_eq!(state(&again), once, "{}", context);
    lookups_match_a_walk(&mut edit(document.clone()), context);
    let definitions: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .collect();
    for id in definitions {
        let mut detached = edit(document.clone());
        detached.detach(id).unwrap();
        lookups_match_a_walk(&mut detached, context);
        detached.normalize();
        assert!(
            support::session::normalize_unchanged(&mut detached),
            "{}: {:?}",
            context,
            id
        );
        lookups_match_a_walk(&mut detached, context);
    }
    document
}

/// Random documents of footnote definitions nested in each other, copies of each other or
/// not, holding definitions and calls, each normalize soundly, with some of their nodes
/// detached and some of those attached elsewhere first, and so does each loaded from what it
/// serializes to, to the same document.
#[test]
fn normalizing_random_nested_copies() {
    fn blocks(next: &mut dyn FnMut(usize) -> usize, depth: usize, out: &mut String) {
        let indent = "    ".repeat(depth);
        for _ in 0..1 + next(3) {
            match next(if depth < 3 { 6 } else { 4 }) {
                0 => out.push_str(&format!(
                    "{indent}[{}]: /{}\n\n",
                    ["a", "b"][next(2)],
                    next(9)
                )),
                1 => out.push_str(&format!(
                    "{indent}[{}] [^{}]\n\n",
                    ["a", "b"][next(2)],
                    ["x", "y"][next(2)]
                )),
                2 => out.push_str(&format!("{indent}> [{}]: /q\n\n", ["a", "b"][next(2)])),
                3 => out.push_str(&format!("{indent}- [{}]: /i\n\n", ["a", "b"][next(2)])),
                _ => {
                    out.push_str(&format!("{indent}[^{}]: t\n\n", ["x", "y", "z"][next(3)]));
                    blocks(next, depth + 1, out);
                }
            }
        }
    }
    // `NESTED_COPIES_SEEDS=10000` runs more seeds than the default 100.
    let seeds = std::env::var("NESTED_COPIES_SEEDS")
        .ok()
        .filter(|value| !value.is_empty())
        .map_or(100_u64, |value| {
            value
                .parse()
                .unwrap_or_else(|_| panic!("NESTED_COPIES_SEEDS={:?} is not a count", value))
        });
    for seed in 0..seeds {
        let mut random = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = |bound: usize| -> usize {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            std::convert::TryFrom::try_from(random % bound as u64).unwrap()
        };
        let mut source = String::new();
        blocks(&mut next, 0, &mut source);
        blocks(&mut next, 0, &mut source);
        let document = parse(&source);
        let context = format!("seed {}: {:?}", seed, source);
        let ids: Vec<NodeId> = document.descendants(document.root()).skip(1).collect();
        let root = document.root();
        let mut editor = edit(document);
        lookups_match_a_walk(&mut editor, &context);
        for _ in 0..next(3) {
            let _ = editor.detach(ids[next(ids.len())]);
        }
        // Some of what was detached moves under another node, attached or not, unless that
        // would add a copy or the nesting is not one Markdown has.
        let roots: Vec<NodeId> = ids
            .iter()
            .copied()
            .filter(|&id| editor.view().node(id).unwrap().parent().is_none())
            .collect();
        for _ in 0..next(3).min(roots.len()) {
            let moved = roots[next(roots.len())];
            let parent = [root, ids[next(ids.len())]][next(2)];
            let _ = editor.attach(parent, moved, None);
        }
        lookups_match_a_walk(&mut editor, &context);
        // A session's document is serialized only once committed, which frees what it detached,
        // so what is loaded is the normalized, committed document.
        let document = normalizes_soundly(editor, &context);
        let loaded = reloaded(&document);
        assert_eq!(state(&loaded), state(&document), "{}", context);
        lookups_match_a_walk(&mut edit(loaded.clone()), &context);
        let loaded = normalizes_soundly(edit(loaded), &context);
        assert_eq!(state(&loaded), state(&document), "{}", context);
        let again = reloaded(&document);
        assert!(unchanged_by_normalize(&again), "{}", context);
        let again = normalized(again);
        assert_eq!(state(&again), state(&document), "{}", context);
    }
}

/// `document` serialized and deserialized, where serde is enabled, and cloned otherwise.
#[cfg(feature = "serde")]
fn reloaded(document: &Document) -> Document {
    serde_json::from_str(&serde_json::to_string(document).unwrap()).unwrap()
}

/// `document` serialized and deserialized, where serde is enabled, and cloned otherwise.
#[cfg(not(feature = "serde"))]
fn reloaded(document: &Document) -> Document {
    document.clone()
}

/// Normalizing many copies of one label, and detaching its binding again and again, takes time
/// linear in them: against a control of as many distinct labels. Footnote definitions are
/// indexed by the same code, keyed by identifier instead.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn copies_of_one_key_go_in_linear_time() {
    // A quadratic part of handling copies one at a time would show only from thousands of them.
    let small = 1 << 12;
    let source = |count: usize, control: bool| {
        let mut source = String::new();
        for index in 0..count {
            if control {
                source.push_str(&format!("[a{index}]: /u\n"));
            } else {
                source.push_str("[a]: /u\n");
            }
        }
        source
    };
    // Both checks take the same documents, parsed once.
    let documents: Vec<((usize, bool), Document)> = [small, small * support::linear::SCALE]
        .iter()
        .flat_map(|&count| [false, true].map(|control| (count, control)))
        .map(|key| (key, parse(&source(key.0, key.1))))
        .collect();
    let make = |count: usize, control: bool| {
        documents
            .iter()
            .find(|(key, _)| *key == (count, control))
            .unwrap()
            .1
            .clone()
    };
    growth_of_sessions_from(
        small,
        "normalize copies",
        make,
        |_| {},
        |editor| editor.normalize(),
    );
    growth_of_sessions_from(
        small,
        "detach bindings",
        make,
        |_| {},
        |editor| {
            let root = editor.view().root();
            while let Some(id) = editor.view().children(root).next() {
                editor.detach(id).unwrap();
            }
        },
    );
}

/// Normalizing many trees that hold copies takes time linear in the document, not in the trees
/// times the arena: copies of a footnote definition that hold copies of a definition, which go
/// with them, against controls whose trees hold no copy. So does resolving detached block quotes
/// that hold copies, each a tree of its own, which `normalize` leaves as they are.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn many_trees_with_copies_normalize_in_linear_time() {
    let copies = |count: usize, control: bool| {
        let second = if control { "b" } else { "a" };
        let mut source = String::from("[a]: /0\n\n[^x]: y\n\n");
        for _ in 0..count {
            source.push_str(&format!("[^x]:\n    [a]: /1\n\n    [{second}]: /2\n\n"));
        }
        source.push_str("[a] [^x]\n");
        parse(&source)
    };
    let quotes = |count: usize, control: bool| {
        let second = if control { "b" } else { "a" };
        parse(&format!("> [a]: /1\n>\n> [{second}]: /2\n\n").repeat(count))
    };
    // The quotes are detached in the session before it is timed, as its commit would free them.
    let detach_quotes = |editor: &mut Editor<String>| {
        let root = editor.view().root();
        while let Some(id) = editor.view().children(root).next() {
            editor.detach(id).unwrap();
        }
    };
    // Allocating the arena's size for each tree shows only from hundreds of them.
    growth_of_sessions_from(
        1 << 8,
        "normalize copies holding copies",
        copies,
        |_| {},
        |editor| editor.normalize(),
    );
    growth_of_sessions_from(
        1 << 8,
        "resolve detached quotes",
        quotes,
        detach_quotes,
        |editor| {
            std::hint::black_box(editor.view().resolve());
        },
    );
}

/// `render_node` renders a footnote call bound outside the subtree as it resolves a reference
/// bound outside it, by its binding in the tree: the definitions the subtree's calls bind, and
/// those their calls bind, are rendered as its own, so a subtree that is a document's only block
/// beside its definitions renders as the document does, here, and nothing fails partway (#221). A
/// copy in the subtree of a definition bound outside it renders nothing, and the binding renders.
#[test]
fn render_node_renders_the_footnote_definitions_a_subtree_calls() {
    for source in [
        "> x [^n] [a]\n\n[^n]: note\n\n[a]: /u\n",
        "> x [^a]\n\n[^a]: see [^b]\n\n[^b]: bee [^a]\n",
        "> x [^b] [^a]\n\n[^a]: a\n\n    [^b]: bee\n",
        "> x [^a] [^b]\n\n[^a]: a\n\n    [^b]: bee\n",
        "[^n]: first\n\n> x [^n]\n>\n> [^n]: copy\n",
        "> x [^n] [^n]\n>\n> [^m]: inner\n\n[^n]: outer [^m]\n",
    ] {
        let document = parse(source);
        let quote = document
            .children(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::BlockQuote)
                )
            })
            .unwrap();
        let mut output = String::new();
        document
            .resolve()
            .render_node(quote, &base_markdown::Options::gfm().compile, &mut output)
            .unwrap();
        assert_eq!(output, html(&document), "{:?}", source);
    }
    // Detached, the quote's tree defines nothing, so its call is text.
    let document = parse("> x [^n]\n\n[^n]: note\n");
    let quote = document.children(document.root()).next().unwrap();
    let mut editor = edit(document);
    editor.detach(quote).unwrap();
    let mut output = String::new();
    editor
        .view()
        .resolve()
        .render_node(quote, &base_markdown::Options::gfm().compile, &mut output)
        .unwrap();
    assert_eq!(output, "<blockquote>\n<p>x [^n]</p>\n</blockquote>");
}

/// `render_node` of any node writes all of its output or fails before writing, and every back
/// reference it writes leads to a call it writes: a call whose binding holds the subtree renders
/// as its text, as its definition cannot follow the subtree without rendering it twice. A copy
/// around a binding outside the subtree does not take its place, and a footnote definition
/// rendered alone stands for its identifier, so the binding of a copy is not rendered beside it
/// (#221).
#[test]
fn render_node_renders_every_back_reference_to_a_call() {
    let options = base_markdown::Options::gfm().compile;
    for source in [
        "[^A]: a\n\n    [^C]: c [^A]\n",
        "> q [^B]\n>\n> [^B]: in quote [^E]\n\n[^A]: deep\n\n    [^C]: deeper [^A]\n\n        \
         [^B]: deepest [^E]\n\n  [^E]: in item [^B]\n",
        "[^C]: outer\n\n    [^D]: inner\n\np [^B] [^D]\n\n[^D]: outer\n\n    [^B]: inner\n",
    ] {
        let document = parse(source);
        for id in document.descendants(document.root()) {
            let mut output = String::new();
            document
                .resolve()
                .render_node(id, &options, &mut output)
                .unwrap();
            // Only rendered calls count, so every back reference leads to a call written (#225).
            for (at, _) in output.match_indices("href=\"#user-content-fnref-") {
                let rest = &output[at + 7..];
                let target = &rest[..rest.find('"').unwrap()];
                assert!(
                    output.contains(&format!("id=\"{}\"", target)),
                    "{:?} {:?}: {}",
                    source,
                    id,
                    output
                );
            }
        }
    }
    // The call to the definition that holds the subtree is text.
    let document = parse("[^A]: a\n\n    [^C]: c [^A]\n");
    let call = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::FootnoteReference { .. }
            )
        })
        .unwrap();
    let paragraph = document.node(call).unwrap().parent().unwrap();
    let mut output = String::new();
    document
        .resolve()
        .render_node(paragraph, &options, &mut output)
        .unwrap();
    assert_eq!(output, "<p>c [^A]</p>");
    // `B`'s binding is inside the outer `[^D]`, a copy, which does not come with it, so `D` is
    // the inner one, as in the document.
    let document =
        parse("[^C]: outer\n\n    [^D]: inner\n\np [^B] [^D]\n\n[^D]: outer\n\n    [^B]: inner\n");
    let paragraph = document
        .children(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Paragraph)
            )
        })
        .unwrap();
    let mut output = String::new();
    document
        .resolve()
        .render_node(paragraph, &options, &mut output)
        .unwrap();
    assert_eq!(output, html(&document));
    assert!(!output.contains("outer"), "{}", output);
}

/// When a footnote definition holds a call, the document counts it in its order, and the subtree
/// counts the calls as it renders them: here the document's first call to `b` is in its own
/// definition, and the paragraph's is the second, where alone it is the first (#221).
#[test]
fn render_node_counts_the_calls_it_renders() {
    let document = parse("[^b]: note [^b]\n\np [^b]\n");
    let paragraph = document
        .children(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Paragraph)
            )
        })
        .unwrap();
    let mut output = String::new();
    document
        .resolve()
        .render_node(
            paragraph,
            &base_markdown::Options::gfm().compile,
            &mut output,
        )
        .unwrap();
    assert!(html(&document)
        .starts_with("<p>p <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b-2\""));
    assert!(
        output.starts_with("<p>p <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b\""),
        "{}",
        output
    );
}

/// A footnote definition renders only where a call that counts binds it, and in a footnote
/// definition rendered alone none does, as only rendered calls count, so a copy that calls
/// itself renders nothing, as it does in its document (#225).
#[test]
fn render_node_renders_a_footnote_definition_only_where_a_call_binds_it() {
    let document = parse("[^n]: first\n\n> [^n]: copy [^n]\n\nx [^n]\n");
    let copy = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .nth(1)
        .unwrap();
    let mut output = String::new();
    document
        .resolve()
        .render_node(copy, &base_markdown::Options::gfm().compile, &mut output)
        .unwrap();
    assert_eq!(output, "");
}

// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Reading a tree, a document's or the one an editing session lends its view of, and ending the
//! sessions that the tests edit in.

use base_markdown::stream::{Event, EventKind};
use base_markdown::{
    Children, CompileOptions, Descendants, Document, DocumentBuilder, DocumentNode, Editor,
    MarkdownOptions, NodeId, NodeSyntax, ParseOptions, View,
};

/// An editing session over `document`, for the default options.
pub fn edit<S: AsRef<str>>(document: Document<S>) -> Editor<S> {
    document.edit(MarkdownOptions::default())
}

/// What the tests read of a tree: a document's, or the one an editing session lends its view of.
pub trait Read {
    fn root(&self) -> NodeId;
    fn node(&self, id: NodeId) -> Option<&DocumentNode>;
    fn children(&self, id: NodeId) -> Children<'_>;
    fn descendants(&self, id: NodeId) -> Descendants<'_>;
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>>;
    fn source(&self) -> &str;
    fn parse_options(&self) -> &ParseOptions;
    /// Each slot of the arena, live or freed, in the order of the IDs.
    fn slots(&self) -> Vec<Option<&DocumentNode>>;
    /// The HTML that the tree renders as, under `options`.
    fn html_with(&self, options: &CompileOptions) -> String;
    /// The HTML that the tree renders as, under the default options.
    fn html(&self) -> String {
        self.html_with(&CompileOptions::default())
    }
}

impl<S: AsRef<str>> Read for Document<S> {
    fn root(&self) -> NodeId {
        Document::root(self)
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        Document::node(self, id)
    }
    fn children(&self, id: NodeId) -> Children<'_> {
        Document::children(self, id)
    }
    fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Document::descendants(self, id)
    }
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        Document::syntax(self, id)
    }
    fn source(&self) -> &str {
        Document::source(self)
    }
    fn parse_options(&self) -> &ParseOptions {
        Document::parse_options(self)
    }
    fn slots(&self) -> Vec<Option<&DocumentNode>> {
        Document::slots(self).collect()
    }
    fn html_with(&self, options: &CompileOptions) -> String {
        let mut html = String::new();
        self.render_html(options, &mut html).unwrap();
        html
    }
}

impl<S: AsRef<str>> Read for View<'_, S> {
    fn root(&self) -> NodeId {
        View::root(self)
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        View::node(self, id)
    }
    fn children(&self, id: NodeId) -> Children<'_> {
        View::children(self, id)
    }
    fn descendants(&self, id: NodeId) -> Descendants<'_> {
        View::descendants(self, id)
    }
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        View::syntax(self, id)
    }
    fn source(&self) -> &str {
        View::source(self)
    }
    fn parse_options(&self) -> &ParseOptions {
        View::parse_options(self)
    }
    fn slots(&self) -> Vec<Option<&DocumentNode>> {
        View::slots(self).collect()
    }
    fn html_with(&self, options: &CompileOptions) -> String {
        let mut html = String::new();
        self.render_html(options, &mut html).unwrap();
        html
    }
}

/// A session's tree, as its view lends it (`Editor::view`): a built tree, which a `DocumentBuilder`
/// gives in a session, is read there, before the commit normalizes it.
impl<S: AsRef<str>> Read for Editor<S> {
    fn root(&self) -> NodeId {
        self.view().root()
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        self.view().node(id)
    }
    fn children(&self, id: NodeId) -> Children<'_> {
        self.view().children(id)
    }
    fn descendants(&self, id: NodeId) -> Descendants<'_> {
        self.view().descendants(id)
    }
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        self.view().syntax(id)
    }
    fn source(&self) -> &str {
        self.view().source()
    }
    fn parse_options(&self) -> &ParseOptions {
        self.view().parse_options()
    }
    fn slots(&self) -> Vec<Option<&DocumentNode>> {
        self.view().slots().collect()
    }
    fn html_with(&self, options: &CompileOptions) -> String {
        self.view().html_with(options)
    }
}

/// The tree that `tree`'s root holds, node by node: each node's ID, links, kind, span and syntax,
/// in document order.
pub fn tree_state<T: Read + ?Sized>(tree: &T) -> Vec<String> {
    tree.descendants(tree.root())
        .map(|id| format!("{:?} {:?} {:?}", id, tree.node(id), tree.syntax(id)))
        .collect()
}

/// The whole arena of `tree`: each slot, live or freed, with its node's links, kind and span, and
/// the syntax of each node of the root's tree (`tree_state`).
pub fn arena_state<T: Read + ?Sized>(tree: &T) -> (Vec<String>, Vec<String>) {
    let slots = tree
        .slots()
        .iter()
        .map(|slot| format!("{:?}", slot))
        .collect();
    (slots, tree_state(tree))
}

/// Normalize the tree of `editor`'s session, and say whether that changed nothing, read through
/// the view before and after it (`arena_state`): what `support::unchanged_by_normalize` says of a
/// document, for a tree that the session's edits made.
pub fn normalize_unchanged<S: AsRef<str>>(editor: &mut Editor<S>) -> bool {
    let before = arena_state(&editor.view());
    editor.normalize();
    arena_state(&editor.view()) == before
}

/// Normalize the tree of `editor`'s session once and commit it, checking that the commit's own
/// normalize then changes nothing (`commit_unchanged`), and say whether that one normalize changed
/// nothing (`normalize_unchanged`).
pub fn normalize_and_compare<S: AsRef<str>>(mut editor: Editor<S>) -> (Document<S>, bool) {
    let unchanged = normalize_unchanged(&mut editor);
    (commit_unchanged(editor), unchanged)
}

/// Commit `editor`'s session so that the commit normalizes the tree, checking that it leaves the
/// root's tree as the session's view showed it: no node, link, kind, span or syntax of it
/// changes. A commit right after `Editor::normalize` does not normalize again, so a no-op edit
/// first makes it normalize (`commit_normalizing_once`), and after `normalize` this checks that
/// normalizing a normalized tree changes nothing (contract 3.2). Only the root's tree is
/// compared, not the arena: the commit still frees what the session left detached, and the
/// arena keeps the freed slots.
///
/// # Panics
/// Where the commit's normalize changes the tree.
pub fn commit_unchanged<S: AsRef<str>>(editor: Editor<S>) -> Document<S> {
    let before = tree_state(&editor.view());
    let document = commit_normalizing_once(editor);
    assert_eq!(
        tree_state(&document),
        before,
        "the commit changed the session's tree"
    );
    document
}

/// Normalize `editor`'s tree, then commit the session, checking that the commit's normalize, the
/// second, which `commit_unchanged` asks for, changes nothing, as normalizing a normalized tree
/// must not (contract 3.2). So every call checks idempotence.
///
/// # Panics
/// Where normalizing the normalized tree changes it.
pub fn normalize_and_commit<S: AsRef<str>>(mut editor: Editor<S>) -> Document<S> {
    editor.normalize();
    commit_unchanged(editor)
}

/// Commit `editor`'s session so that the commit normalizes the tree exactly once, unchecked,
/// whatever the session's edits were: the commit of a session in which an edit succeeded since
/// its last `Editor::normalize`, if any, normalizes the tree, so one more edit sets the root's
/// kind to the kind it has, which changes nothing and costs no more than checking that kind. For
/// a timed part that must time one normalize and nothing else, and for a check that reports a
/// normalize that is not idempotent as its own failure rather than a panic.
pub fn commit_normalizing_once<S: AsRef<str>>(mut editor: Editor<S>) -> Document<S> {
    let root = editor.view().root();
    let kind = editor.view().node(root).unwrap().kind.clone();
    editor
        .set_kind(root, kind)
        .expect("a node takes the kind it has");
    editor.commit()
}

/// `document`, normalized exactly once and unchecked (`commit_normalizing_once`). Elsewhere,
/// `support::normalized` also checks the result.
pub fn normalized_once<S: AsRef<str>>(document: Document<S>) -> Document<S> {
    commit_normalizing_once(edit(document))
}

/// The tree of `view`'s root, as a document of its own, given to a `DocumentBuilder` as events, as
/// a producer gives them, in the session that `DocumentBuilder::finish` opens over it, so that what
/// reads its view meets the tree as the session left it, which a commit would normalize. Each event
/// is a node's kind as stored, so a reference that nothing binds stays a reference, where the
/// session's own events give it as its text. Events carry no syntax and the builder numbers the
/// nodes in document order, so the copy has the syntax that the builder reads from the source, not
/// one that an edit set, and its own IDs; what the session left detached is not in it. Only the
/// crate's own tests, of writing trees that are not normalized, end that session without its commit
/// (`src/markdown/tests.rs`).
///
/// # Panics
/// Where the copy does not hold the session's tree, kind for kind in document order.
pub fn as_built<S: AsRef<str>>(view: View<'_, S>) -> Editor<String> {
    let mut builder = DocumentBuilder::with_options(view.parse_options().clone());
    builder
        .consume(&mut stored_events(view).into_iter().map(Ok), usize::MAX)
        .unwrap();
    let copy = builder
        .finish(
            view.source().to_owned(),
            base_markdown::MarkdownOptions::default(),
        )
        .unwrap();
    let kinds = |tree: &dyn Read| -> Vec<String> {
        tree.descendants(tree.root())
            .map(|id| format!("{:?}", tree.node(id).unwrap().kind))
            .collect()
    };
    assert_eq!(
        kinds(&copy.view()),
        kinds(&view),
        "the copy holds the session's tree"
    );
    copy
}

/// The tree of `view`'s session, rebuilt by [`as_built`] and committed, for a tree that is
/// normalized, as a document of its own.
///
/// # Panics
/// Where the commit's normalize changes the copy, as for a tree that is not normalized.
pub fn rebuilt<S: AsRef<str>>(view: View<'_, S>) -> Document<String> {
    commit_unchanged(as_built(view))
}

/// The events of the tree of `view`'s root, each node's kind as stored, so a reference that nothing
/// binds stays a reference, where the view's own events give it as its text, as a document's
/// events do (`Document::events`), with each node's span, and a container's end at its end.
pub fn stored_events<'a, S: AsRef<str>>(view: View<'a, S>) -> Vec<Event<'static>> {
    let mut events = Vec::new();
    // Each node's event, and a container's end after its children, in document order.
    let mut work = vec![(view.root(), false)];
    while let Some((id, leaving)) = work.pop() {
        let node = view.node(id).unwrap();
        let span = node.span.clone();
        if leaving {
            let EventKind::Start(tag) = &node.kind else {
                unreachable!("only a container is left")
            };
            events.push(Event {
                kind: EventKind::End(tag.kind()),
                span: span.end..span.end,
            });
            continue;
        }
        let kind = node.kind.clone();
        if matches!(kind, EventKind::Start(_)) {
            work.push((id, true));
            let children: Vec<NodeId> = view.children(id).collect();
            work.extend(children.into_iter().rev().map(|child| (child, false)));
        }
        events.push(Event { kind, span });
    }
    events
}

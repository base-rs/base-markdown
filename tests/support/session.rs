// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Reading a tree, a document's or the one an editing session lends its view of, and ending the
//! sessions that the tests edit in.

use base_markdown::stream::{Event, EventKind};
use base_markdown::{
    Committed, CompileOptions, Document, DocumentBuilder, DocumentNode, Editor, MarkdownOptions,
    NodeId, NodeRef, NodeSyntax, ParseOptions, RepairClass, RepairKind, Report, ResolvedRef,
    Session, View,
};

/// Commit `editor`'s session, and give the document and the kinds of the repairs its commit
/// reported, in order, checking that a report whose repairs are all transparent says so.
pub fn commit_reported<S: AsRef<str>>(editor: Editor<'_, S>) -> (Document<S>, Vec<RepairKind>) {
    let mut report = Report::new();
    let document = editor.commit_into(&mut report);
    let kinds: Vec<RepairKind> = report.entries().iter().map(|entry| entry.kind()).collect();
    assert_eq!(
        report.transparent(),
        kinds
            .iter()
            .all(|kind| kind.class() == RepairClass::Transparent),
        "{:?}",
        kinds
    );
    (document, kinds)
}

/// Commit `editor`'s session, and say whether the commit gave a block a leading space, as its
/// first line would read as another block (`RepairKind::FirstLineReadsAsBlock`), a structural
/// repair, which `commit_reported` checks the report records.
pub fn commit_spaced<S: AsRef<str>>(editor: Editor<'_, S>) -> (Document<S>, bool) {
    let (document, kinds) = commit_reported(editor);
    let spaced = kinds.contains(&RepairKind::FirstLineReadsAsBlock);
    assert!(!spaced || RepairKind::FirstLineReadsAsBlock.class() == RepairClass::Structural);
    (document, spaced)
}

/// An editing session over `document`, for the default options, which `edit` is given, and what
/// it returns.
pub fn edit<S: AsRef<str>, R>(
    document: Document<S>,
    edit: impl for<'id> FnOnce(Editor<'id, S>) -> R,
) -> R {
    document.edit(MarkdownOptions::default(), edit)
}

/// What the tests read of a tree through its nodes, alike for a committed document and the tree
/// that an editing session lends its view of: its root, as a node of the tree's own marker, and its
/// source, options, arena and HTML.
pub trait Tree {
    /// Whose nodes they are: `Committed` for a document, `Session` for a session's tree.
    type Marker;
    /// The source the tree's document holds.
    type Text: AsRef<str>;
    /// The root, whose reads walk the tree.
    fn root_node(&self) -> NodeRef<'_, Self::Marker, Self::Text>;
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
    /// Where link `node`, one of the tree's, leads, by a resolution of the tree as it is.
    fn destination(&self, node: NodeRef<'_, Self::Marker, Self::Text>) -> Option<String>;
    /// The definition of `label`, by a resolution of the tree as it is.
    fn definition(&self, label: &str) -> Option<NodeRef<'_, Self::Marker, Self::Text>>;
    /// The first node of the attached tree, in document order, whose kind `matches` accepts.
    ///
    /// # Panics
    /// Where no node's kind is accepted.
    fn find(&self, matches: impl Fn(&EventKind) -> bool) -> NodeRef<'_, Self::Marker, Self::Text>
    where
        Self: Sized,
    {
        let mut nodes = self.root_node().descendants();
        nodes.find(|node| matches(node.kind())).unwrap()
    }
    /// Each node of the attached tree, in document order, whose kind `matches` accepts.
    fn all(
        &self,
        matches: impl Fn(&EventKind) -> bool,
    ) -> Vec<NodeRef<'_, Self::Marker, Self::Text>>
    where
        Self: Sized,
    {
        let nodes = self.root_node().descendants();
        nodes.filter(|node| matches(node.kind())).collect()
    }
}

// Where `resolved`, a link, leads.
fn destination_of<B, S: AsRef<str>>(resolved: Option<ResolvedRef<'_, '_, B, S>>) -> Option<String> {
    let destination = resolved.expect("the tree's own node").destination();
    destination.map(|(to, _)| to.to_owned())
}

impl<S: AsRef<str>> Tree for Document<S> {
    type Marker = Committed;
    type Text = S;
    fn root_node(&self) -> NodeRef<'_, Committed, S> {
        self.root()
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
    fn destination(&self, node: NodeRef<'_, Committed, S>) -> Option<String> {
        destination_of(self.resolve().at(node))
    }
    fn definition(&self, label: &str) -> Option<NodeRef<'_, Committed, S>> {
        self.resolve().definition(label)
    }
    fn html_with(&self, options: &CompileOptions) -> String {
        let mut html = String::new();
        self.render_html(options, &mut html).unwrap();
        html
    }
}

impl<'id, S: AsRef<str>> Tree for View<'_, 'id, S> {
    type Marker = Session<'id>;
    type Text = S;
    fn root_node(&self) -> NodeRef<'_, Session<'id>, S> {
        self.root()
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
    fn destination(&self, node: NodeRef<'_, Session<'id>, S>) -> Option<String> {
        destination_of(self.resolve().at(node))
    }
    fn definition(&self, label: &str) -> Option<NodeRef<'_, Session<'id>, S>> {
        self.resolve().definition(label)
    }
    fn html_with(&self, options: &CompileOptions) -> String {
        let mut html = String::new();
        self.render_html(options, &mut html).unwrap();
        html
    }
}

/// A session's tree, as its view lends it (`Editor::view`): a built tree, which a `DocumentBuilder`
/// gives in a session, is read there, before the commit normalizes it.
impl<'id, S: AsRef<str>> Tree for Editor<'id, S> {
    type Marker = Session<'id>;
    type Text = S;
    fn root_node(&self) -> NodeRef<'_, Session<'id>, S> {
        self.view().root()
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
    fn destination(&self, node: NodeRef<'_, Session<'id>, S>) -> Option<String> {
        destination_of(self.view().resolve().at(node))
    }
    fn definition(&self, label: &str) -> Option<NodeRef<'_, Session<'id>, S>> {
        self.view().resolve().definition(label)
    }
    fn html_with(&self, options: &CompileOptions) -> String {
        self.view().html_with(options)
    }
}

/// What the tests read of the tree that an editing session lends its view of, by the IDs that its
/// edits take. A committed document gives no ID, so its tree is read through its nodes (`Tree`).
pub trait Read<'id>: Tree<Marker = Session<'id>> {
    /// The node that `id` names, as `View::node` gives it.
    fn node(&self, id: NodeId<'id>) -> Option<NodeRef<'_, Session<'id>, Self::Text>>;
    /// The root's ID, where `View::root` gives the root's node.
    fn root_id(&self) -> NodeId<'id> {
        self.root_node().id()
    }
    fn children<'a>(&'a self, id: NodeId<'id>) -> Box<dyn Iterator<Item = NodeId<'id>> + 'a>
    where
        'id: 'a,
    {
        let children = self.node(id).into_iter().flat_map(NodeRef::children);
        Box::new(children.map(NodeRef::id))
    }
    fn descendants<'a>(&'a self, id: NodeId<'id>) -> Box<dyn Iterator<Item = NodeId<'id>> + 'a>
    where
        'id: 'a,
    {
        let descendants = self.node(id).into_iter().flat_map(NodeRef::descendants);
        Box::new(descendants.map(NodeRef::id))
    }
    fn syntax(&self, id: NodeId<'id>) -> Option<NodeSyntax<'_>> {
        self.node(id)?.syntax()
    }
}

impl<'id, S: AsRef<str>> Read<'id> for View<'_, 'id, S> {
    fn node(&self, id: NodeId<'id>) -> Option<NodeRef<'_, Session<'id>, S>> {
        View::node(self, id)
    }
}

impl<'id, S: AsRef<str>> Read<'id> for Editor<'id, S> {
    fn node(&self, id: NodeId<'id>) -> Option<NodeRef<'_, Session<'id>, S>> {
        self.view().node(id)
    }
}

/// The place of each node of the tree under a root in the tree's document order, so that a tree
/// prints alike wherever its nodes are in the arena: a session's commit renumbers them.
pub struct Places<'a, B, S>(std::collections::HashMap<NodeRef<'a, B, S>, usize>);

impl<'a, B, S: AsRef<str>> Places<'a, B, S> {
    /// The places of the nodes under `root`.
    pub fn of(root: NodeRef<'a, B, S>) -> Self {
        Self(
            root.descendants()
                .enumerate()
                .map(|(at, node)| (node, at))
                .collect(),
        )
    }

    /// The place of `node`, which the tree holds.
    pub fn at(&self, node: NodeRef<'a, B, S>) -> usize {
        self.0[&node]
    }

    /// The places of `node`'s parent, first child and next sibling, each in the tree or none.
    pub fn links(&self, node: NodeRef<'a, B, S>) -> (Option<usize>, Option<usize>, Option<usize>) {
        let at = |link: Option<NodeRef<'a, B, S>>| link.map(|link| self.at(link));
        (
            at(node.parent()),
            at(node.first_child()),
            at(node.next_sibling()),
        )
    }
}

/// The tree that `root` holds, node by node: each node's links, kind, span and syntax, in
/// document order, alike for a committed document's nodes and a session's, and before and after a
/// commit, as each link prints as its place (`Places`).
pub fn tree_state<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<String> {
    tree_state_by(root, Clone::clone)
}

/// The tree that `root` holds, as `tree_state` prints it, each node's kind as `kind` gives it.
pub fn tree_state_by<B, S: AsRef<str>>(
    root: NodeRef<'_, B, S>,
    kind: impl Fn(&EventKind<'static>) -> EventKind<'static>,
) -> Vec<String> {
    let places = Places::of(root);
    root.descendants()
        .map(|node| {
            let links = places.links(node);
            let (kind, span, syntax) = (kind(node.kind()), node.span(), node.syntax());
            format!("{links:?} {kind:?} {span:?} {syntax:?}")
        })
        .collect()
}

/// Assert that `document`'s arena is its tree numbered in document order: each slot holds the
/// node at its place, as a commit numbers them, linked to its parent, first child, next sibling
/// and `previous` link, the sibling before it or, for a first child, its parent's last child,
/// each by its place, as the slot's `Debug` shows them.
///
/// # Panics
/// Where a slot holds another node, or a link to another place.
pub fn assert_numbered_in_document_order<S: AsRef<str>>(document: &Document<S>) {
    let root = document.root();
    let places = Places::of(root);
    let nodes: Vec<_> = root.descendants().collect();
    assert_eq!(
        document.slots().len(),
        nodes.len(),
        "the arena holds only the tree"
    );
    let mut previous = vec![None; nodes.len()];
    for &node in &nodes {
        let children: Vec<usize> = node.children().map(|child| places.at(child)).collect();
        for (at, &child) in children.iter().enumerate() {
            previous[child] = Some(if at == 0 {
                children[children.len() - 1]
            } else {
                children[at - 1]
            });
        }
    }
    let id = |place: Option<usize>| {
        place.map_or(String::from("None"), |at| {
            format!("Some(NodeId({}))", at + 1)
        })
    };
    for (at, (slot, &node)) in document.slots().zip(&nodes).enumerate() {
        let (parent, first_child, next_sibling) = places.links(node);
        let expected = format!(
            "Some(Node {{ kind: {:?}, span: {:?}, parent: {}, first_child: {}, next_sibling: {}, previous: {} }})",
            node.kind(),
            node.span(),
            id(parent),
            id(first_child),
            id(next_sibling),
            id(previous[at]),
        );
        assert_eq!(format!("{slot:?}"), expected, "slot {at}");
    }
}

/// The whole arena of `view`'s session: each slot, live or freed, with its node's links, kind and
/// span, and the syntax of each node of the root's tree (`tree_state`).
pub fn arena_state<S: AsRef<str>>(view: View<'_, '_, S>) -> (Vec<String>, Vec<String>) {
    let slots = view.slots().map(|slot| format!("{:?}", slot)).collect();
    (slots, tree_state(view.root()))
}

/// Normalize the tree of `editor`'s session, and say whether that changed nothing, read through
/// the view before and after it (`arena_state`): what `support::unchanged_by_normalize` says of a
/// document, for a tree that the session's edits made.
pub fn normalize_unchanged<S: AsRef<str>>(editor: &mut Editor<'_, S>) -> bool {
    let before = arena_state(editor.view());
    editor.normalize();
    arena_state(editor.view()) == before
}

/// Normalize the tree of `editor`'s session once and commit it, checking that the commit's own
/// normalize then changes nothing (`commit_unchanged`), and say whether that one normalize changed
/// nothing (`normalize_unchanged`).
pub fn normalize_and_compare<S: AsRef<str>>(mut editor: Editor<'_, S>) -> (Document<S>, bool) {
    let unchanged = normalize_unchanged(&mut editor);
    (commit_unchanged(editor), unchanged)
}

/// Commit `editor`'s session so that the commit normalizes the tree, checking that it leaves the
/// root's tree as the session's view showed it: no node, link, kind, span or syntax of it
/// changes, though the commit numbers the nodes anew (`tree_state`), each by its place in document
/// order (`assert_numbered_in_document_order`). A commit right after
/// `Editor::normalize` does not normalize again, so a no-op edit first makes it normalize
/// (`commit_normalizing_once`), and after `normalize` this checks that normalizing a normalized
/// tree changes nothing (contract 3.2). Only the root's tree is compared: the commit leaves
/// behind what the session left detached.
///
/// # Panics
/// Where the commit's normalize changes the tree.
pub fn commit_unchanged<S: AsRef<str>>(editor: Editor<'_, S>) -> Document<S> {
    let before = tree_state(editor.view().root());
    let document = commit_normalizing_once(editor);
    assert_eq!(
        tree_state(document.root()),
        before,
        "the commit changed the session's tree"
    );
    assert_numbered_in_document_order(&document);
    document
}

/// Normalize `editor`'s tree, then commit the session, checking that the commit's normalize, the
/// second, which `commit_unchanged` asks for, changes nothing, as normalizing a normalized tree
/// must not (contract 3.2). So every call checks idempotence.
///
/// # Panics
/// Where normalizing the normalized tree changes it.
pub fn normalize_and_commit<S: AsRef<str>>(mut editor: Editor<'_, S>) -> Document<S> {
    editor.normalize();
    commit_unchanged(editor)
}

/// Commit `editor`'s session so that the commit normalizes the tree exactly once, unchecked,
/// whatever the session's edits were: the commit of a session in which an edit succeeded since
/// its last `Editor::normalize`, if any, normalizes the tree, so one more edit sets the root's
/// kind to the kind it has, which changes nothing and costs no more than checking that kind. For
/// a timed part that must time one normalize and nothing else, and for a check that reports a
/// normalize that is not idempotent as its own failure rather than a panic.
pub fn commit_normalizing_once<S: AsRef<str>>(mut editor: Editor<'_, S>) -> Document<S> {
    let root = editor.view().root();
    let kind = root.kind().clone();
    let root = root.id();
    editor
        .set_kind(root, kind)
        .expect("a node takes the kind it has");
    editor.commit()
}

/// `document`, normalized exactly once and unchecked (`commit_normalizing_once`). Elsewhere,
/// `support::normalized` also checks the result.
pub fn normalized_once<S: AsRef<str>>(document: Document<S>) -> Document<S> {
    edit(document, commit_normalizing_once)
}

/// The tree of `view`'s root, as a document of its own, given to a `DocumentBuilder` as events, as
/// a producer gives them, in the session that `DocumentBuilder::finish` opens over it, which `edit`
/// is given, and what it returns, so that what reads its view meets the tree as the session left
/// it, which a commit would normalize. Each event is a node's kind as stored, so a reference that
/// nothing binds stays a reference, where the session's own events give it as its text. Events
/// carry no syntax and the builder numbers the nodes in document order, so the copy has the syntax
/// that the builder reads from the source, not one that an edit set, and its own IDs; what the
/// session left detached is not in it. Only the crate's own tests, of writing trees that are not
/// normalized, end that session without its commit (`src/markdown/tests.rs`).
///
/// # Panics
/// Where the copy does not hold the session's tree, kind for kind in document order.
pub fn as_built<S: AsRef<str>, R>(
    view: View<'_, '_, S>,
    edit: impl for<'copy> FnOnce(Editor<'copy, String>) -> R,
) -> R {
    let mut builder = DocumentBuilder::with_options(view.parse_options().clone());
    builder
        .consume(&mut stored_events(view).into_iter().map(Ok), usize::MAX)
        .unwrap();
    fn kinds<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<String> {
        root.descendants()
            .map(|node| format!("{:?}", node.kind()))
            .collect()
    }
    let source = view.source().to_owned();
    let options = base_markdown::MarkdownOptions::default();
    builder
        .finish(source, options, |copy| {
            let (built, kept) = (kinds(copy.view().root()), kinds(view.root()));
            assert_eq!(built, kept, "the copy holds the session's tree");
            edit(copy)
        })
        .unwrap()
}

/// The tree of `view`'s session, rebuilt by [`as_built`] and committed, for a tree that is
/// normalized, as a document of its own.
///
/// # Panics
/// Where the commit's normalize changes the copy, as for a tree that is not normalized.
pub fn rebuilt<S: AsRef<str>>(view: View<'_, '_, S>) -> Document<String> {
    as_built(view, commit_unchanged)
}

/// The events of the tree of `view`'s root, each node's kind as stored, so a reference that nothing
/// binds stays a reference, where the view's own events give it as its text, as a document's
/// events do (`Document::events`), with each node's span, and a container's end at its end.
pub fn stored_events<'a, S: AsRef<str>>(view: View<'a, '_, S>) -> Vec<Event<'static>> {
    let mut events = Vec::new();
    // Each node's event, and a container's end after its children, in document order.
    let mut work = vec![(view.root(), false)];
    while let Some((node, leaving)) = work.pop() {
        let span = node.span();
        if leaving {
            let EventKind::Start(tag) = node.kind() else {
                unreachable!("only a container is left")
            };
            events.push(Event {
                kind: EventKind::End(tag.kind()),
                span: span.end..span.end,
            });
            continue;
        }
        let kind = node.kind().clone();
        if matches!(kind, EventKind::Start(_)) {
            work.push((node, true));
            let children: Vec<_> = node.children().collect();
            work.extend(children.into_iter().rev().map(|child| (child, false)));
        }
        events.push(Event { kind, span });
    }
    events
}

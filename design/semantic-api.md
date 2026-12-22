# Semantic API

## Requirement

Edits in Markdown's terms, the fourth layer of `design/layers.md`, each give a tree that has a spelling, or refuse and change nothing, so that their callers never meet the writer's refusals.

- **An editing session.** `document.edit(options)` returns an `Editor`, which holds `&mut Document`, the `MarkdownOptions` that its guarantee is for, and the bindings of a `Resolution`, which it keeps valid. Every operation is a method of the editor, which plans against those bindings, checks that the block it changes has a spelling under those options, and only then changes the document, so a refused operation changes nothing, as contract 6.1 asks of every edit, and needs no undo. The first operation is:

  ```rust
  impl<S: AsRef<str>> Document<S> {
      /// Start an editing session, whose edits each give a tree that `options` write.
      pub fn edit(&mut self, options: MarkdownOptions) -> Editor<'_, S>;
  }
  impl<S: AsRef<str>> Editor<'_, S> {
      /// Emphasize the characters `range` of the visible text of `block`.
      pub fn emphasize(&mut self, block: NodeId, range: Range<usize>) -> Result<(), Refusal>;
  }
  ```

  Plan, then apply stays the shape inside each operation; nothing else can come between them, as the editor holds the document's only mutable borrow, so no plan is public and none can go stale.
- **The guarantee.** A block that an operation changes has a spelling under the editor's options: the operation writes it with the writer before it changes the document, in its place (*Scope*). An operation on a normalized document leaves it normalized.
- **The ancestor rules.** An operation checks the rules that look at ancestors (`Reach`, `design/layers.md`) for the nodes it adds or moves, locally, as it knows where it puts them.
- **Coordinates.** A range is in characters, Unicode scalar values, of the block's *visible text*: what the block renders as characters, in document order.
  - Text and the value of inline code count, each character as one.
  - A soft break counts as one character, as it renders a line ending. *Default:* a hard break counts as one too.
  - A task item's checkbox is not visible text: it is the item's, not a node of its paragraph, so the paragraph's first character is the one after it.
  - The brackets of a reference that nothing binds count, as it renders as its text (contract 2.5): `[` before its children and `]` after them, and the second pair of a full or collapsed reference. A bound reference shows only its children. Whether a reference is bound is the editor's bindings'.
    - An unbound **full** reference shows `[label]` after its children, so its label's characters count too. A label is a value, not nodes, so an end inside it is refused, as an end inside an atom is.
    - Where such a reference is a node, a range across its bracket is split there, as at a link's edge, and the bracket stays unemphasized, as syntax: emphasizing `see [1` of `see [1]` gives `*see* [*1*]`. Where `normalize` has made it text, the bracket is text (*Scope*).
  - A bound image, or one with a destination of its own, and an inline HTML node each count as one character, as U+FFFC stands for an object in an editor's text; their alternative text and source do not count. A range that covers one takes it whole, and no end may fall inside one. An image reference that nothing binds renders as its text, so it counts as an unbound reference does, its `!` with its brackets.
  - A footnote call that nothing binds renders as its text, `[^x]`, whose characters count. It is a leaf, so an end inside that text is refused, as inside an atom. A call inside a link renders as its text even when bound, as a link cannot hold the link it renders (contract 5.4), so it counts the same in a tree that breaks that ancestor rule, which only an edit or a built tree gives. In a normalized tree an unbound call is text (contract 2.5), counted as text. *Open:* a bound call elsewhere, which renders a number; the proposal is one character, as an image.
  - An end inside a grapheme cluster is accepted, not checked, as checking would need segmentation tables, and a caller that selects by grapheme never gives one.
- **One block, one call.** `block` is a paragraph, a heading or a table cell, the blocks whose content is phrasing, and a range is within one block. *Default:* a selection across blocks is a loop of calls, one for each block, each refusing on its own.
- **Emphasis on a range** is the first operation.
  - `strong` and `strike` are the same operation for `Tag::Strong` and `Tag::Delete`, and `unemphasize` is its inverse, all sharing one function parameterized by the kind of attention.
  - Emphasis is a style of characters, and the tree decides how many nodes it takes: `a [b c](u) d` with `b c d` selected becomes `a [*b c*](u) *d*`, which renders `<em>` around exactly the selected characters.
  - Emphasis merges rather than nests: emphasizing `b` of `*a*b*c*` gives `*abc*`, and emphasizing a range that holds emphasis gives one span. This uses the rules for phrasing that `normalize` already has, so the two cannot disagree.
  - Whitespace at the edges of the range is left outside the span, as `normalize` moves it out.
  - The tree stores no marker: whether a span is written with `*` or `_` is the writer's choice, from its neighbours, as for a parsed tree.
  - *Default:* inline code that the range covers whole is emphasized as a unit, as `` *`c`* `` writes it, but for code with a language, which attention next to it cannot always spell (contract 3.3), and which is refused.
- **Refusals.** `Refusal` gives a reason and names the node in the way, in the form of the writer's `Message`. `emphasize` refuses when:
  - the range is empty, out of the block, or holds only whitespace and breaks, which leaves nothing once whitespace is left out;
  - an end falls inside inline code, an autolink's text, an image or inline HTML that counts as one character, a footnote call that counts as its text, or an unbound full reference's label, none of which has a spelling cut in two; the caller can widen the range to the whole node;
  - `block` holds no phrasing;
  - the block would have no spelling, which the writer finds. The only known class for `emphasize` is attention next to inline code with a language (contract 3.3); `unemphasize` can also reach one that depends on the block's place (*Scope*).

## Rationale

"Correctness doesn't come from handling edge cases, but simplifying until there are none." `design/layers.md` keeps the tree's edits local and cheap, and leaves spellability that depends on context to the semantic layer, which knows what the caller means and where it puts each node. So the writer need not guard every tree that could exist, and a caller that edits through this layer never reaches its refusals.

The maintainers decided the shape of the API in December 2026. What a range means depends on what is defined: an unbound reference's brackets are visible characters, a bound reference's are not. Only a `Resolution` knows that, and an edit cannot borrow one while it changes the document. So an operation plans by reading bindings, then changes the document, as `resolution.parse_children` and `insert_from` do; planning first also makes a refusal free, as nothing has changed, so nothing is undone. They decided that a session holds both: the mutable borrow and the bindings, kept valid across its edits.

- **No stale plan.** A plan made with a `Resolution` and applied with `&mut Document` after it is dropped can meet a document that other edits have changed since, in the block or in a binding the plan read. Inside a session nothing comes between planning and applying, so there is nothing to detect, and no `Edit`, `apply` or error for a stale one.
- **Edits in a loop stay linear.** `Document::resolve` takes time linear in the document. A loop that resolves again after each edit, as a plan made with a `Resolution` would, takes quadratic time; a session builds its bindings once and keeps them.
- **One place for the options.** Spellability depends on `MarkdownOptions`: under `LineWrapping::Unwrap` a setext heading is written as ATX, and a soft break as a space, so a block that one caller's options write can be one that another's refuse. The guarantee is for the options the caller will write with, which the session holds, rather than for options that each call passes again.

Coordinates are characters of the visible text because that is what a person selects, and what an editor's selection maps to. Positions in the source would not survive edits; node IDs and offsets within leaves would leave the splitting to the caller, who would then have to know how attention, links and references nest. Counting an image or inline HTML as one character, as editors count an embedded object, keeps every visible thing addressable without exposing its source.

Merging by `normalize`'s own rules, and leaving the marker to the writer, keeps one definition of what emphasis looks like: an edit and a parse of the same text give the same tree.

## Scope

**What exists today: the editing session** (`src/editor.rs`): `Document::edit` and `Editor`, which keeps the bindings of a `Resolution` (`resolution::Bindings`) and lends a `Resolution` over them, and forwards the tree's edits, keeping the bindings or marking them to be rebuilt (*Low-level edits through the session*). No semantic operation exists yet. The building blocks are in place:

- `Document::resolve` and `Resolution` (`src/resolution.rs`), with `text_content`, `subtree_events`, `render_node`, `parse_children` and `to_markdown_node`, which takes a `&Resolution`;
- the tree's edits, `extract_children`, `attach`, `set_kind`, and `insert_from`, which copies as pasting (contract 6.3);
- `normalize`'s rules for phrasing, `normalize_subtree` in `src/document.rs`, which unwrap attention in attention of its kind, join adjacent text and attention, and move whitespace out of attention's edges, top-down over one subtree;
- the writer (`src/markdown/`), with its attention planner (`plan.rs`, #294), which chooses each run's marker, and its checks of a block's place, as `continues_definition` (`state.rs`).

**The first PRs** add, in a module of their own, the session first:

- `Editor`, `Document::edit` and `Refusal`;
- the bindings that a `Resolution` holds, its tree of each node and each tree's table of definitions, as a value that the editor owns, of which it lends a `Resolution` borrowing its document, so `Resolution` itself is unchanged for its callers;
- the map from a block's visible text to its leaves and offsets, one walk of the block, which every semantic operation reads ranges through;
- `Editor::emphasize`, `strong` and `strike`.

`unemphasize` follows, through the same map. Later operations of the layer, making a link, inserting text and setting a heading level, are planned with their own designs.

**How `emphasize` works.**

1. **Map the range.** One walk of the block's phrasing finds the leaf where each end falls and the offset in it, linear in the block.
2. **Split text at each end.** A `Text::Source` range splits into two ranges without a copy, and a `Text::Value` into two values. An end inside an atom is refused (above).
3. **Wrap the covered siblings.** Between the ends, each maximal run of siblings that the range covers whole, one run for each parent, is wrapped in the kind of attention: where the range starts inside a link and ends after it, the run inside and the run after are two runs.
4. **Merge.** `normalize`'s rules for phrasing run on the block's new phrasing, built as a fragment, a document of its own, so that the merge touches only the block, in time linear in it.
5. **Check.** The writer writes the fragment's block, in full, as `to_markdown_node` does, into a buffer the plan then drops, and where its first line would start an HTML block, checks its place (below). If either refuses, the operation returns the writer's reason, and the document is untouched.
6. **Apply.** The operation replaces the block's children with the fragment's, as `extract_children` and `insert_from` would, copying values and names, and keeps its bindings valid (below).

**The check sees the block in its place.** `to_markdown_node` writes a block alone, but one refusal of contract 3.3 depends on the block before it: a paragraph or setext heading whose first line would start an HTML block, as one that starts with `<div>`, has a spelling only as the continuation of a definition right before it (#193, #296). `unemphasize` reaches it: `*<div>* a` becomes `<div> a`. So the check asks, under the editor's options, the writer's own predicate for that place, `continues_definition`, of the block's previous sibling in the document and the fragment's phrasing, wherever the fragment's first line would start an HTML block, and refuses where it does not hold. It is the one refusal that depends on a block's neighbours that a change of phrasing can reach; the others of contract 3.3 that depend on place concern HTML blocks, lists and definitions, which an edit of phrasing neither makes nor moves. For a setext heading, the options decide it too, as `LineWrapping::Unwrap` writes one as ATX (contract 3.3).

**Emphasis alone reaches no refusal that depends on place.** It adds a run of `*` or `_` at the start of each span, and the span starts with a character that is not whitespace, as whitespace is left outside it. A line that such a run starts is no list item, thematic break or setext underline, which need whitespace or the marker alone after it, and starts no HTML block, which starts with `<`. So emphasis can make a first line stop starting an HTML block, as `<div> a` becomes `*<div>* a`, but never start one. Its check is the write of the block alone; the property test below checks that the place never refuses it.

**The ancestor rules.** Emphasis is none of the nodes they restrict: footnote calls in links, breaks in table cells and in headings of level 3 to 6, and, in a table cell, inline HTML that holds a line ending, and code or inline HTML that holds a `|` after an odd number of backslashes. `emphasize` adds only attention and moves no restricted node into another container, so no ancestor rule can newly fail, and it checks none.

**Bindings.** Emphasis changes no binding. A reference keeps its label, which is separate from its children, so emphasizing inside or around one changes what it shows, not what it binds to; the writer writes a shortcut reference whose children changed in full form. No definition is added or moved, and text never becomes a reference, as the writer escapes text that would read as one.

**Unbound references.** `normalize` makes a reference that nothing binds into text (contract 2.5), so in a normalized tree its brackets are text, and a range splits them as any text: emphasizing `see [1` of an unbound `see [1]` gives `*see \[1*\]`, the bracket emphasized with the rest. A reference that nothing binds stays a node only in a tree that is not normalized, where the bracket stays syntax. So the order matters: editing and then normalizing gives `*see* \[*1*\]`, normalizing and then editing `*see \[1*\]`. Each renders `<em>` around exactly what its tree has emphasized, and the two differ by whether the bracket is inside it.

A planned parse option reads bracket shapes as references independently of what is defined (see `design/resolution.md`), so a parsed tree would hold many more references that nothing binds:

- The coordinates do not change: an unbound reference renders as its text either way, so the visible text, and what each position names, are the same.
- What changes is the structure a range falls in: where the shape is a node, its brackets are syntax, and stay outside `<em>`.
- If `normalize` under that option keeps unbound references as nodes, that applies to normalized trees too; if it still makes them text, the option changes only unnormalized trees. The option's own design decides which, and this layer follows the tree as it is.

**Keeping the bindings valid.** An operation that changes no binding, as emphasis, keeps them, in time linear in what it touches: the arena never moves or frees a node, so the editor files each node the operation adds under the tree of the block, and each it detaches, as attention that a merge unwraps, under a new tree with no definitions, as phrasing holds none. A later operation that changes a binding, by adding, moving or relabeling a definition, or moving a subtree between trees, marks them to be rebuilt, which the editor does on the next operation or query that reads them, in one pass over the arena (contract 4.1).

- **The bound.** A rebuild takes time linear in the document, once for each run of operations that change bindings, not once for each of them. A session's time is the sum of its operations' own, each linear in what it touches, and of one rebuild for each time an operation that reads bindings follows one that changed them. A batch of edits that change bindings, then a batch that read them, cost one rebuild. A loop that alternates them costs one each time round, quadratic in all; an operation that changes bindings and must be cheap in such a loop updates the bindings itself, which its own design states.

**Ending the session.** Dropping the editor ends its borrow, and leaves the document holding only data, as `design/derived-state.md` asks: the bindings are derived state outside the document, built when needed and borrowed while used, so the borrow checker keeps them fresh, and the options are the caller's, which the document never held. The document cannot be edited, rendered or resolved past the editor while it lives; the editor lends `&Document`, and a `Resolution` over its bindings, rebuilt first if they are marked, for reading.

**Low-level edits through the session.** *Recommended:* the editor also offers the tree's edits, `append_child`, `set_kind`, `set_text`, `set_syntax`, `attach`, `detach`, `extract_children`, `insert_from` and the rest, which forward to the document's and keep the bindings or mark them to be rebuilt, so a caller has one place to edit, and need not end a session to make a structural edit and start another, whose bindings would be built again. These are the tree's edits, of layer 1, with its checks of what is local only: the guarantee of a spelling covers the editor's semantic operations, not them. An edit keeps the bindings where it adds a node, or sets a kind, text or syntax, and no definition is among what it adds or changes, or becomes one, filing a node it adds in the tree that holds its parent; every other edit marks them, as `detach`, `attach` and `insert_from` move or copy subtrees between trees, and `set_parse_options` and `normalize` change what is bound. The alternative, an editor with only semantic operations, needs the session dropped for every low-level edit, and its bindings built again after it.

## Validation

- **The oracle.** Walking a block's `subtree_events`, counting visible characters by the rules of *Coordinates*, gives for each kind of attention the set of characters inside it. Every property below compares these sets, not HTML.
- **The property.** For `emphasize`, `strong` and `strike` alike, and for each block of each document of the round-trip fuzz corpora and the contract tests' inputs, both as parsed and normalized, and built trees with unbound references and footnote calls in links, and every character range of a small block, or random ranges of a large one, in one editor with the default options and in one with `LineWrapping::Unwrap`, the operation either refuses, leaving the document unchanged, or changes it so that:
  - the changed block writes, with no refusal, in its place, under the editor's options;
  - a normalized document is still normalized, and writes and reads back as itself (`support::round_trip`);
  - the block's visible text is unchanged, the set for the operation's kind is the set before together with the range's characters, but for whitespace at its edges and the brackets of a reference that is a node, and the sets of the other kinds are unchanged;
  - every other block's events are unchanged.
- **The inverse.** `unemphasize` of arbitrary ranges, not only of ones just emphasized: the set for its kind is the set before without the range's characters, and the rest as above. It is the operation whose check sees the block's place, which the inputs exercise with paragraphs that start with inline HTML of kinds 1–6 after a definition and after other blocks.
- **Refusals.** Every refusal is of a kind listed in *Requirement*. A sweep counts those for no spelling: for `emphasize`, `strong` and `strike`, only attention next to inline code with a language, never one of place.
- **Merging.** Emphasizing a range twice gives the same tree as once, and emphasizing a range that overlaps emphasis gives one span.
- **Atomicity.** A refused operation leaves the document as it was, compared by snapshot, as the contract tests compare edits (contract 6.1), and the editor's bindings equal those that `Document::resolve` builds.
- **Bindings kept valid.** After every operation of the property's sweeps, and after random low-level edits through the editor, the bindings it lends, rebuilt if marked, equal a fresh `Document::resolve`'s, compared for every node.
- **The borrow.** Two `compile_fail` doctests of `Document::edit`, each with one error, so each shows its own: one edits the document directly while an editor lives, `document.append_child(root, kind)` before a later `editor.emphasize(block, 0..1)`, and one renders it, `document.render_html(&options)` in the same place.
- **Coordinates.** Tests of each counting rule: soft and hard breaks, a task item's checkbox, an unbound reference's brackets and a full one's label, in a normalized tree and in one that is not, a bound and an unbound image reference, an image and inline HTML, a footnote call unbound, bound and inside a link, an end inside each atom, and an end inside a grapheme cluster.
- **Cost.** `tests/linear_time.rs` times `emphasize` against the size of the block, and checks that an operation on one block of a large document takes time independent of the others, in a session whose bindings are built (`design/linear-time.md`). It also times a loop of `emphasize` over every block of a large document, in one session, which must take time linear in the document in total, and a batch of low-level edits that change bindings followed by a batch of `emphasize`, which must cost one rebuild.

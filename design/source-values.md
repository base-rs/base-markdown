# Source Values

## Requirement

The events and the nodes of a document hold what the source says, and each fact once. A value is stored where the parser reads it from the source, or where an edit gives it; anything that follows from other values, of the node or of the nodes around it, is worked out by whatever needs it, the HTML renderer, the writer or `Document::normalize`, as it reads them.

- **Public values are source facts.** Every field of an `EventKind` or a `Tag`, every node, and every `NodeSyntax` value records something that the source says, as content or as syntax, and holds no syntax as content. `Tag::List`'s `tight` and an item's spread are facts of the source too: whether blank lines were there, between the list's items or among an item's blocks, which nothing else in the tree records.
- **Each fact in one place.** A fact about a container is stored on the container, not copied onto what it holds: a paragraph is tight exactly when its parent is an item of a tight list, so only the list says so, and a table holds the alignment of each column once, `Tag::Table { alignments }`, not on each cell.
- **Private indexes may be derived.** The arena may keep values derived from the tree, such as each node's link to its previous sibling, each tree's index of definitions by label and its counts of footnote calls, and whether a link, a table cell or a heading of level 3 to 6 is above a node, when each is private, is not serialized, is rebuilt when a document is built or deserialized, and is kept current by every edit in time linear in what the edit touches, as `design/linear-time.md` requires.

## Rationale

A derived value stored in the tree has to be kept in step by every edit of what it derives from, and the edit that changes one node rarely knows which values stored elsewhere depend on it: it walks to find them, and repeated edits then take quadratic time. A tree that is built or deserialized, rather than parsed, can also contradict itself, with one answer for the renderer and another for the writer. A value worked out when it is read follows every edit for free, and the reader, which visits the nodes it derives from anyway, pays nothing more for it. A value that holds syntax as content is wrong the other way: the tree then says something the source did not, which the writer has to undo and `normalize` has to keep.

The maintainers decided each of these in turn:

- **`block_end` (#335, #355).** `Tag::Item` stored whether its closing tag needs a line break before it, which follows from its last child other than definitions, footnote definitions and separators. Every edit inside an item recomputed it by walking back past the definitions at the item's end, so repeated edits of an item that ends in many of them took quadratic time. It was removed: the renderer records, as each child of an item starts, whether it is a tight paragraph, so nothing in the tree is kept in step, and parsing, `to_html` and `normalize` got slightly cheaper.
- **`Paragraph.tight` (#353, #358).** Every paragraph stored whether it renders without `<p>`, though that is fixed by whether its parent is an item of a tight list. Detaching or attaching a container of blocks walked every block below it to refresh the field, so tearing a nest of block quotes apart from the outside in took quadratic time, and a built paragraph could contradict its list. It was removed: the renderer carries a list's tightness in its item frames, and `render_node` looks it up at most two steps up, so every tree renders by one rule. Serde still reads the older form with the field, and ignores it.
- **The task separator (#199).** The spaces and tabs after a task item's checkbox were stored at the start of its paragraph's text, though the GFM spec makes them part of the task marker. So the text held syntax: a task whose text was whitespace lost its checkbox when written unwrapped, and `normalize` added a space before a task's text for the writer to write as the separator. The maintainers decided in December 2026 that they are the marker's syntax: no text holds them, the renderer writes `<input …/> ` and the writer writes `[ ] ` before the text, and a task with no text is a task.

Other changes went the same way: the renderer starts a tight paragraph after another block of its item on a line of its own, as cmark-gfm does, rather than taking that line ending from a separator, which an edit that moves a block in does not add (#449); table rows hold the cells the source has, and the renderer pads short rows only in HTML (#342, #356), and a reference stores its name, which is bound to a definition when asked rather than stored as a destination (#220).

## Scope

The values of `EventKind`, `Tag` and `TagKind` in `stream.rs`, `DocumentNode` and `NodeSyntax`, and the serialized form of a document; the HTML renderer, the writer and `Document::normalize`, which work out what is not stored; and the private indexes of `Document`.

## Validation

- A change that adds a field to an event, a tag, a node or `NodeSyntax` states which fact of the source the field records and why no other value gives it. A value that other values give is worked out by its reader instead.
- A private index is checked against a recomputation from the tree after random edits, as `random_edits_keep_the_previous_links` in `src/document/edit_tests.rs` checks the previous-sibling links, and is rebuilt by deserialization rather than read from it.
- The edits that a stored value would make walk the tree are timed in `tests/linear_time.rs`, such as `editing_an_item_that_ends_in_many_definitions_is_linear`, `detaching_a_nest_of_block_quotes_outside_in_is_linear` and `wrapping_an_attached_nest_of_block_quotes_is_linear`, which `cargo bake test:linear-time` runs.

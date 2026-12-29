// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The misuses of a session's brand that the compiler refuses, as `compile_fail` doctests, which
//! only `cargo test --doc` builds.
//!
//! A session's [`Editor`](crate::Editor) carries a brand, a lifetime `'id` that its closure is
//! generic over, and so does each [`NodeId`](crate::NodeId), [`View`](crate::View),
//! [`Refusal`](crate::Refusal) and [`Inserted`](crate::Inserted) it gives. Nothing branded
//! leaves the closure, and a session takes only its own brand, so an ID never reaches another
//! session or outlives its own: there is no run-time check of whose an ID is. `Document::edit`
//! documents the rule with an ID held across a commit, into another session's edit, and
//! `node_ref` a node held across an edit and a committed node's ID; each other misuse is here,
//! once.
//!
//! An ID escaping its closure:
//!
//! ```compile_fail
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let id = document.edit(MarkdownOptions::default(), |editor| editor.view().root().id());
//! ```
//!
//! An ID of another session, into a read of the view (an edit is `Document::edit`'s example):
//!
//! ```compile_fail,E0521
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let left = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let right = Document::parse("b\n", &ParseOptions::default()).unwrap();
//! left.edit(MarkdownOptions::default(), |left| {
//!     let root = left.view().root().id();
//!     right.edit(MarkdownOptions::default(), |right| {
//!         right.view().node(root);
//!     });
//! });
//! ```
//!
//! or into a read of the resolution, by ID:
//!
//! ```compile_fail,E0521
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let left = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let right = Document::parse("b\n", &ParseOptions::default()).unwrap();
//! left.edit(MarkdownOptions::default(), |left| {
//!     let root = left.view().root().id();
//!     right.edit(MarkdownOptions::default(), |mut right| {
//!         right.resolution().node(root);
//!     });
//! });
//! ```
//!
//! or by node:
//!
//! ```compile_fail,E0521
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let left = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let right = Document::parse("b\n", &ParseOptions::default()).unwrap();
//! left.edit(MarkdownOptions::default(), |left| {
//!     let root = left.view().root();
//!     right.edit(MarkdownOptions::default(), |mut right| {
//!         right.resolution().at(root);
//!     });
//! });
//! ```
//!
//! Two sessions' nodes compared, which no brand of either admits:
//!
//! ```compile_fail,E0521
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let left = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let right = Document::parse("b\n", &ParseOptions::default()).unwrap();
//! left.edit(MarkdownOptions::default(), |left| {
//!     let root = left.view().root();
//!     right.edit(MarkdownOptions::default(), |right| {
//!         assert!(right.view().root() != root);
//!     });
//! });
//! ```
//!
//! The editor escaping its closure:
//!
//! ```compile_fail,E0521
//! use base_markdown::{Document, MarkdownOptions, ParseOptions};
//!
//! let document = Document::parse("a\n", &ParseOptions::default()).unwrap();
//! let mut kept = None;
//! document.edit(MarkdownOptions::default(), |editor| kept = Some(editor));
//! ```
//!
//! A refusal, which names a node of the session, escaping its closure inside an error of the
//! caller's own, into `Box<dyn Error>`, which is `'static`, where
//! [`EditFailure`](crate::EditFailure), which carries no brand, goes:
//!
//! ```compile_fail
//! use base_markdown::{Document, MarkdownOptions, ParseOptions, Refusal};
//!
//! #[derive(Debug)]
//! struct Failure<'id>(Refusal<'id>);
//! impl core::fmt::Display for Failure<'_> {
//!     fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
//!         core::fmt::Display::fmt(&self.0, formatter)
//!     }
//! }
//! impl std::error::Error for Failure<'_> {}
//!
//! fn emphasized(document: Document) -> Result<Document, Box<dyn std::error::Error>> {
//!     document.edit(MarkdownOptions::default(), |mut editor| {
//!         let root = editor.view().root().id();
//!         editor.emphasize(root, 0..1).map_err(Failure)?;
//!         Ok(editor.commit())
//!     })
//! }
//! ```

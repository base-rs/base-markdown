// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Markdown construct formatting adapted from `mdast-util-to-markdown`.
use super::{
    configure::IndentOptions,
    construct_name::ConstructName,
    plan::{item_number, marker_width, ItemPlan, ItemPlans, QuotePlan},
    state::{flow_children, Info, Position, State},
    util::{
        contains_control_or_whitespace::contains_control_or_whitespace,
        format_link_as_auto_link::{boundary, written_link, WrittenLink},
        scan::longest_run,
    },
};
use crate::{
    message::Message,
    stream::{EventKind, Tag},
    util::character_reference::{self, Reference},
    util::line_ending::trim_terminal_ending,
    CodeFence, Document, NodeIndex, ReferenceKind,
};
use alloc::{borrow::Cow, string::String, vec::Vec};
use core::{fmt::Write, mem};

impl State<'_> {
    pub(super) fn blockquote<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
    ) -> Result<(), Message> {
        let position = self.position;
        // A quote that a list or footnote definition ends with, before a block that would
        // continue its last paragraph lazily, ends with a line of `>` alone (`quote_end_within`).
        let ends = self.quote_ends.last() == Some(&node);
        if ends {
            self.quote_ends.pop();
        }
        self.enter(ConstructName::Blockquote);
        let start = self.output.len();
        // Up to three spaces before `>` move the quote's content to another column, which an HTML
        // block whose first line's indentation holds a tab needs to be no indented code there
        // (#266), and one whose later line, after blank lines under
        // `ParseOptions::html_block_blank_lines`, holds a tab before a block of kinds 1–5 that
        // continues it needs to continue it (#509). The first line takes those that what it holds
        // needs, where it can, and each later line that an HTML block writes those it needs, its
        // first line's apart from its other lines', which `html_block` records. Where the first
        // line can take too few, after a marker or a list whose last item a line indented as far
        // would continue, the quote starts with a line of `>` alone, and its first block starts
        // on the next (`plan.rs`). Where no plan fits, the first is written, and the line writer
        // records the block that does not fit (`misfit`).
        let choice = self.first_plan(|state| state.quote_choice(document, node, position, 0));
        let plan = choice.unwrap_or(QuotePlan::Spaces(0));
        self.misfit |= choice.is_none();
        let lines = self.quote_lines.len();
        let first = match plan {
            QuotePlan::Spaces(spaces) => spaces,
            QuotePlan::Alone => {
                self.output.push('\n');
                0
            }
        };
        self.frames.push(plan.frame(position));
        self.quote_starts.push(self.output.len());
        let result = self.container_flow(document, node);
        self.quote_starts.pop();
        self.frames.pop();
        // The lines, by their index in the quote, that start with spaces before `>`.
        let mut spaces = Vec::new();
        let (mut line, mut at) = (0, start);
        for (offset, count) in self.quote_lines.drain(lines..) {
            line += memchr::memchr_iter(b'\n', &self.output.as_bytes()[at..offset]).count();
            at = offset;
            spaces.push((line, count));
        }
        result?;
        // The lines come in order, so the spaces are read with a cursor that only moves forward,
        // as an HTML block's other lines can record spaces for each line.
        let next = core::cell::Cell::new(0);
        self.indent_lines(start, |line, index, blank, output| {
            let count = if index == 0 {
                first
            } else {
                let mut at = next.get();
                while spaces.get(at).is_some_and(|&(line, _)| line < index) {
                    at += 1;
                }
                next.set(at);
                spaces
                    .get(at)
                    .filter(|&&(line, _)| line == index)
                    .map_or(0, |&(_, count)| count)
            };
            output.extend(core::iter::repeat_n(' ', count));
            output.push('>');
            if !blank {
                output.push(' ');
            }
            output.push_str(line);
        });
        if ends {
            self.output.push_str("\n>");
        }
        self.exit();
        Ok(())
    }

    /// A break is written as a backslash and a line ending. Of the headings, only a setext one
    /// can hold a break, and a heading of rank 1 or 2 that holds one is written setext
    /// (`format_heading_as_setext`); in an ATX heading, where a line ending would end it, a break
    /// has no spelling (`State::spells_here`).
    pub(super) fn hard_break(&mut self) {
        self.output.push_str("\\\n");
    }

    /// Code is always fenced: a fence writes any value, and starts and ends wherever a block can,
    /// so no block before or after it continues it and it interrupts a paragraph (#620).
    /// `value` is the stored value, whose lines each end in a line ending except perhaps the last, so a body of one blank line is `"\n"` and an empty body is `""`.
    pub(super) fn code(&mut self, value: &str, info: Option<&str>) -> Result<(), Message> {
        let content = trim_terminal_ending(value);
        let marker = self.options.check_fence()?;
        let size = (longest_run(content, marker as u8) + 1).max(3);
        self.output.extend(core::iter::repeat_n(marker, size));
        if let Some(info) = info {
            self.enter(if marker == '`' {
                ConstructName::CodeFencedInfoGraveAccent
            } else {
                ConstructName::CodeFencedInfoTilde
            });
            // The info string is its own context, after the fence, so that a `~` at its start in
            // a tilde fence is escaped rather than lengthening the fence, and the spaces and tabs
            // at its edges, which the parser trims, are encoded.
            self.write_safe(info, &Info::new("", ""), Some('`'));
            self.exit();
        }
        self.output.push('\n');
        if !value.is_empty() {
            // Grow once for the body, closing fence and terminating line ending.
            self.output.reserve(content.len() + size + 2);
            self.output.push_str(content);
            self.output.push('\n');
        }
        self.output.extend(core::iter::repeat_n(marker, size));
        Ok(())
    }

    pub(super) fn definition(
        &mut self,
        label: &str,
        destination: &str,
        title: Option<&str>,
    ) -> Result<(), Message> {
        let quote = self.options.check_quote()?;
        let start = self.output.len();
        self.output.push('[');
        self.write_label(label);
        self.output.push_str("]: ");
        self.destination_title(
            start,
            destination,
            title,
            quote,
            destination.is_empty() || raw_destination_unsafe(destination),
        );
        Ok(())
    }

    /// Write `destination` and `title`, and give where the title's opening quote is, where it
    /// has one.
    fn destination_title(
        &mut self,
        start: usize,
        destination: &str,
        title: Option<&str>,
        quote: char,
        literal: bool,
    ) -> Option<usize> {
        if literal {
            self.enter(ConstructName::DestinationLiteral);
            self.output.push('<');
            self.write_safe(destination, &Info::at(start, self.output.len(), ">"), None);
            self.output.push('>');
        } else {
            self.enter(ConstructName::DestinationRaw);
            self.write_safe(
                destination,
                &Info::at(
                    start,
                    self.output.len(),
                    if title.is_some() { " " } else { ")" },
                ),
                None,
            );
        }
        self.exit();
        let title = title?;
        {
            self.enter(if quote == '"' {
                ConstructName::TitleQuote
            } else {
                ConstructName::TitleApostrophe
            });
            self.output.push(' ');
            let open = self.output.len();
            self.output.push(quote);
            let mut buffer = [0u8; 4];
            self.write_safe(
                title,
                &Info::new(destination, quote.encode_utf8(&mut buffer)),
                None,
            );
            self.output.push(quote);
            self.exit();
            Some(open)
        }
    }

    pub(super) fn heading<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        rank: u8,
    ) -> Result<(), Message> {
        let start = self.output.len();
        use super::util::format_heading_as_setext::{format_heading_as_setext, Setext};
        // A heading that its container judged ATX is judged again only under unwrapping, where
        // its reference may have no spelling there ([`Setext::Label`]).
        let atx = core::mem::take(&mut self.atx_heading);
        let form = if atx && self.options.line_wrapping != crate::markdown::LineWrapping::Unwrap {
            Setext::No
        } else {
            format_heading_as_setext(document, node, self)
        };
        if !atx && self.setext_as(document, node, form) {
            self.enter(ConstructName::Phrasing);
            self.container_phrasing(document, node, &Info::new("\n", "\n"))?;
            self.exit();
            let content = &self.output[start..];
            let last_line = content.rfind('\n').map_or(0, |index| index + 1);
            let size = content.len() - last_line;
            // An empty last line, after a hard break, or of a heading without content, makes no
            // underline, and the parser drops a break at the end of a heading, so none reads back
            // (#270, #271).
            if size == 0 {
                self.no_spelling_of(node);
            }
            self.output.push('\n');
            self.output.extend(core::iter::repeat_n(
                if rank == 1 { '=' } else { '-' },
                size,
            ));
            return Ok(());
        }
        // Where setext would make a tight list loose, a reference whose label keeps a line ending
        // at an edge has no spelling, as an ATX heading cannot hold that line ending, and
        // `&#xA;` would spell another label, as under `LineWrapping::Preserve` (contract 3.3).
        if let Setext::Label(reference) = form {
            self.no_spelling_of(reference);
        }
        self.enter(ConstructName::HeadingAtx);
        self.enter(ConstructName::Phrasing);
        self.output
            .extend(core::iter::repeat_n('#', usize::from(rank)));
        self.output.push(' ');
        let content_start = self.output.len();
        // The content is written from the start of its context, where text writes a space or
        // tab that the parser would strip as a reference.
        self.container_phrasing(document, node, &Info::new("", "\n"))?;
        if self.output.len() == content_start {
            self.output.pop();
        }
        if self.options.close_atx {
            self.output.push(' ');
            self.output
                .extend(core::iter::repeat_n('#', usize::from(rank)));
        }
        self.exit();
        self.exit();
        Ok(())
    }

    pub(super) fn paragraph<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        info: &Info,
    ) -> Result<(), Message> {
        self.enter(ConstructName::Phrasing);
        self.container_phrasing(document, node, info)?;
        self.exit();
        Ok(())
    }

    pub(super) fn thematic_break(&mut self) -> Result<(), Message> {
        let mut marker = self.options.check_rule()?;
        if core::mem::take(&mut self.rule_after_text) && marker == '-' {
            marker = '*';
        }
        for index in 0..self.options.check_rule_repetition()? {
            if index > 0 && self.options.rule_spaces {
                self.output.push(' ');
            }
            self.output.push(marker);
        }
        Ok(())
    }

    pub(super) fn inline_code(&mut self, content: &str, language: Option<&str>) {
        if let Some(language) = language {
            self.output.push_str(language);
            self.output.push(':');
        }
        // After a label that may leave a backtick run open, no delimiter has its size (`OpenLabel`).
        let size = self.code_delimiter(content);
        self.output.extend(core::iter::repeat_n('`', size));
        let pad = super::util::scan::code_padded(content) || self.pads_code(content);
        if pad {
            self.output.push(' ');
        }
        // GFM splits table cells before parsing code, so its pipes need escapes too.
        let cell = self.stack.contains(&ConstructName::TableCell);
        let open = self.output.len();
        push_piped(&mut self.output, content, cell);
        if self.in_first_link && content.contains(']') {
            self.record_quotes = true;
            if !pad && self.label_code.is_none() {
                self.label_code = Some((open, self.output.len()));
            }
        }
        if pad {
            self.output.push(' ');
        }
        self.output.extend(core::iter::repeat_n('`', size));
    }

    /// Write text of `value`, as `State::text_value` gives it.
    pub(super) fn text(&mut self, value: &str, info: &Info) -> Result<(), Message> {
        // One call writes all of the text, as `write_safe` sets `defer_literals` for it alone.
        self.write_safe(value, info, None);
        Ok(())
    }

    /// Whether the output ends at a boundary that a bare link may be written after.
    pub(super) fn after_boundary(&self) -> bool {
        self.output.len() == self.line_start || self.output.chars().next_back().is_none_or(boundary)
    }

    pub(super) fn resource<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        destination: &str,
        title: Option<&str>,
        image: bool,
    ) -> Result<(), Message> {
        let quote = self.options.check_quote()?;
        let start = self.output.len();
        if !image {
            let after_boundary = self.after_boundary();
            match written_link(
                document,
                node,
                destination,
                title.is_some(),
                after_boundary,
                self,
            ) {
                WrittenLink::Bare(text) => {
                    // Between boundaries, or before closing runs and a language, nothing next to
                    // the link can change where it ends (`written_link`). In a cell, each `|` is
                    // written escaped, which the literal there reads through as `|` (#477).
                    let cell = self.stack.contains(&ConstructName::TableCell);
                    push_piped(&mut self.output, text, cell);
                    return Ok(());
                }
                WrittenLink::Angle(text) => {
                    let cell = self.stack.contains(&ConstructName::TableCell);
                    let stack = mem::take(&mut self.stack);
                    self.enter(ConstructName::Autolink);
                    // Autolinks do not process escapes, and `auto_link_text` only accepts text that reads back unchanged.
                    self.output.push('<');
                    // In a cell, each `|` is written escaped, which the parser takes out of an
                    // autolink there, as cmark-gfm does (#477).
                    push_piped(&mut self.output, text, cell);
                    self.output.push('>');
                    self.exit();
                    self.stack = stack;
                    return Ok(());
                }
                WrittenLink::Explicit => {}
            }
        }
        self.link_label(document, node, image, "](", false)?;
        self.output.push_str("](");
        let open = self.destination_title(
            start,
            destination,
            title,
            quote,
            destination.is_empty() && title.is_some() || raw_destination_unsafe(destination),
        );
        if let Some(open) = open.filter(|_| self.record_quotes && self.link_title.is_none()) {
            self.link_title = Some((open, self.output.len() - 1));
        }
        self.output.push(')');
        Ok(())
    }

    /// Write reference link or image `node` of `kind` and `label`, which reads back as a
    /// reference where `bound` is set and which a definition binds where `defined` is, or return `false`, having written nothing, where it is to be written as a
    /// resource.
    ///
    /// A shortcut or collapsed reference reads back bound by its text as written, normalized as
    /// a label, so its text is written with a spelling that reads back as the text and
    /// normalizes as its label does (#211, #210). The writer's own spelling of the text is one
    /// where it is the label. Otherwise the label as it is, as authored, is one where it reads
    /// back as the text there, as the label of a parsed reference whose text is as parsed does,
    /// as its source shows, which `label_text` checks by parsing it; then the writer's own
    /// spelling where it normalizes as the label does, as where they differ only in whitespace
    /// and case; then the label where it leaves a code span, autolink or HTML open, which
    /// the rest of the block is written to keep open (`OpenLabel`); and last the writer's own
    /// spelling with its breaks written as two spaces (`spaced_breaks`). So the label is kept as
    /// authored where it can be. Under `LineWrapping::Unwrap`, one that no definition binds and
    /// that none is under unwrapping is written as without it, where that has one. Where none is,
    /// as for a reference whose text an edit changed, the text has no such spelling, and a bound
    /// reference is unwritable; it is written as a full reference.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reference<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        kind: ReferenceKind,
        label: &str,
        image: bool,
        after: &str,
        (bound, defined): (bool, bool),
    ) -> Result<bool, Message> {
        let start = self.output.len();
        let after_footnote = !image && self.label_end == Some((start, true));
        let unwritable = self.unwritable;
        // Put back where the reference gives way to a resource, which `link_label` takes.
        let first_link = self.first_link;
        let mut text = self.link_label(
            document,
            node,
            image,
            "]",
            !matches!(kind, ReferenceKind::Full),
        )?;
        self.output.push_str("][");
        let mut reference_start = self.output.len();
        self.write_label(label);
        let cell = self.stack.contains(&ConstructName::TableCell);
        if cell {
            super::util::label_text::escape_table_pipes(&mut self.output, reference_start);
        }
        // The spelling of the text: `None` for none, `Some(None)` for the writer's own, which is
        // written, and `Some(Some((label, open)))` for the label as authored.
        let mut spelling = None;
        if !matches!(kind, ReferenceKind::Full) && !text.is_empty() {
            let own = &self.output[text.clone()];
            let written = &self.output[reference_start..];
            // In a cell, the writer's spelling binds as the label only where the parser reads
            // its escaped pipes as the label holds them (#209).
            let binds = !cell || self.binds_in_cell(own, label, image);
            if own == written && binds {
                spelling = Some(None);
            } else {
                let same = binds && same_label(own, written);
                let unwrap = (self.options.line_wrapping == crate::markdown::LineWrapping::Unwrap)
                    .then(|| [false, true].map(|last| self.unwrapped_edge(document, node, last)));
                spelling = match self.label_spelling(
                    document,
                    node,
                    (reference_start, label, cell),
                    unwrap,
                ) {
                    Some((label, false)) => Some(Some((label, false))),
                    _ if same => Some(None),
                    label => label.map(Some),
                };
                // Then its own spelling with each break written as two spaces, which is the
                // label once normalized where the label spells it so (#210).
                if spelling.is_none() {
                    spelling = self
                        .spaced_breaks(document, node, (text.clone(), reference_start, label), cell)
                        .map(Some);
                }
                // One that no definition binds, whose text unwrapping leaves no spelling of its
                // label, though the label spells its text as it is, as where it holds `&#xA;`, or
                // where a line ending that unwrapping keeps at an edge of the block would start a
                // block, is written as without `LineWrapping::Unwrap`, with the label's spelling,
                // which reads back as its text, and so has its HTML (contract 3.3), but in an ATX
                // heading or a table cell, which are one line, where it holds a line ending. A full
                // reference would read back as its text and label in brackets, as an unbound one
                // renders.
                if spelling.is_none()
                    && !defined
                    && unwrap.is_some()
                    && super::util::label_text::link_text_unwraps(document, node, self)
                {
                    let line = cell || self.stack.contains(&ConstructName::HeadingAtx);
                    spelling = self
                        .label_spelling(document, node, (reference_start, label, cell), None)
                        .filter(|(spelling, _)| !line || !spelling.contains('\n'))
                        .map(Some);
                }
            }
        }
        let spelled = spelling.is_some();
        let mut open = false;
        if let Some(Some((label, leaves_open))) = spelling {
            open = leaves_open;
            // What the writer's own spelling recorded as unwritable is not written.
            self.unwritable = unwritable;
            self.output.truncate(text.start);
            self.drop_definition_offsets(text.start);
            self.output.push_str(&label);
            text = text.start..self.output.len();
            self.output.push_str("][");
            reference_start = self.output.len();
            // A footnote call directly before reads as the text of a full reference to this
            // spelling where it binds (#373), as `link_label` checks of the writer's own; the
            // label as authored, which the text is then written as, binds, so it has no spelling
            // there.
            if after_footnote && self.written_binds(document, &label) {
                self.no_spelling_of(node);
            }
        }
        if !spelled {
            // The parser reads a shortcut or collapsed reference's label at any size, but a full
            // reference's only as long as `label_fits` allows: one that is longer is not written.
            let fits = matches!(kind, ReferenceKind::Full) || crate::node_syntax::label_fits(label);
            // Unwrapping may change the text so that no spelling of it is one of its label, as
            // where an encoded line ending in it becomes a space, and the reference is then
            // written full, as the round trip under `LineWrapping::Unwrap` allows (contract 3.3):
            // only where unwrapping is what took the spelling, as the label as authored spells the
            // text as it is.
            let unwrapped_away = fits
                && self.options.line_wrapping == crate::markdown::LineWrapping::Unwrap
                && super::util::label_text::link_text_unwraps(document, node, self)
                && self
                    .label_spelling(document, node, (reference_start, label, cell), None)
                    .is_some();
            if !fits {
                self.output.truncate(start);
                self.drop_definition_offsets(start);
                self.first_link = first_link;
                self.unwritable = unwritable;
            }
            if bound && !matches!(kind, ReferenceKind::Full) && !unwrapped_away {
                self.no_spelling_of(node);
            }
            if !fits {
                return Ok(false);
            }
            // In a cell, a full reference's label is written so that it binds there (#209).
            if cell && bound && matches!(kind, ReferenceKind::Full) {
                self.output.truncate(reference_start);
                if !self.write_cell_label(start, label, None) {
                    self.no_spelling_of(node);
                }
            }
            // An ATX heading is one line, where a line ending in a label written as a full
            // reference's, which only falls back to one, is written as a space, which it
            // normalizes as; a full reference's own label makes the heading setext.
            if self.stack.contains(&ConstructName::HeadingAtx)
                && self.output[reference_start..].contains('\n')
            {
                let label = self.output.split_off(reference_start).replace('\n', " ");
                self.output.push_str(&label);
            }
            self.output.push(']');
        } else {
            self.output.truncate(reference_start);
            // A shortcut reference followed by `[`, such as another reference, would read back
            // as a full reference with what follows as its label, so it is written collapsed, as
            // is one that would read back as a task item's checkbox (#508).
            if matches!(kind, ReferenceKind::Shortcut)
                && !after.starts_with('[')
                && !(!image && self.checkbox_at(document, node, &self.output[text.clone()], after))
            {
                self.output.pop();
                if !image {
                    // Written `[^…]`, it reads as a footnote definition's label before a `:` at
                    // the start of a line too, as a footnote call does.
                    let caret = self.parse.footnote && self.output[text.clone()].starts_with('^');
                    self.label_end = Some((self.output.len(), caret));
                }
            } else {
                self.output.push(']');
            }
            if open {
                let spelling = &self.output[text.clone()];
                let ticks = super::util::label_text::open_ticks(
                    document,
                    node,
                    spelling,
                    &self.parse,
                    self.stack.contains(&ConstructName::TableCell),
                );
                let label = super::state::OpenLabel {
                    node,
                    start: text.start,
                    text_end: text.end,
                    end: self.output.len(),
                    ticks,
                    angle: spelling.contains('<'),
                };
                self.open_label(label);
            }
        }
        Ok(true)
    }

    /// A spelling of the text of shortcut or collapsed reference `node` that its label, written
    /// at `output[label..]` with a cell's pipes escaped where `cell` is set, gives, if one reads
    /// back as the text there (`reference`), and whether it may leave something open
    /// (`OpenLabel`). The label is tried as it is, then with each line ending in it a space,
    /// which it normalizes as, as an ATX heading, which is one line, needs, and as a code span
    /// reads its line endings. Under `LineWrapping::Unwrap`, which writes the text's line endings
    /// as spaces, it is tried first with those that are no hard breaks written as spaces with the
    /// spaces and tabs around them, as the text's are, then so with the line after each hard break
    /// indented, which what unwrapping joins on it could otherwise start a block, then with each a
    /// space, then as it is. The line endings in the run of line endings, spaces and tabs, written
    /// or encoded, that starts or ends the label stay in the first two where `unwrap` has the text
    /// as `LineWrapping::Unwrap` writes it start or end with one, as unwrapping keeps that run at
    /// an edge of the block.
    /// Then each is tried with its code spans written from the code of the text
    /// (`code_rewritten`). Written first in a link's text, `^` would read back as a footnote call
    /// where a footnote definition that is written binds what follows it. Without `unwrap`, the
    /// spelling reads back as the text as it is, as where `LineWrapping::Preserve` writes it.
    fn label_spelling<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        (at, label, cell): (usize, &str, bool),
        unwrap: Option<[bool; 2]>,
    ) -> Option<(String, bool)> {
        let image = matches!(document.linked(node).kind, EventKind::Start(Tag::Image(_)));
        let written = String::from(&self.output[at..]);
        if !image && self.parse.footnote {
            if let Some(identifier) = written.strip_prefix('^') {
                if self.calls_footnote(document, identifier) {
                    return None;
                }
            }
        }
        let one_line = written.contains('\n').then(|| written.replace('\n', " "));
        let mut candidates: Vec<Cow<'_, str>> = Vec::new();
        if let Some([first, last]) = unwrap {
            // The line endings that unwrapping keeps, in inline HTML, stay (#625).
            let mut kept = if written.contains('\n') {
                super::util::label_text::kept_line_endings(
                    document,
                    node,
                    &written,
                    &self.parse,
                    cell,
                )
            } else {
                Vec::new()
            };
            // So do those in the run of line endings, spaces and tabs that starts, or ends, the
            // label, where the text as written starts, or ends, with a line ending.
            kept.extend(label_edge_line_endings(&written, [first, last]));
            candidates.push(super::util::label_text::unwrapped_label(
                &written, false, &kept,
            ));
            candidates.push(super::util::label_text::unwrapped_label(
                &written, true, &kept,
            ));
            candidates.extend(one_line.as_deref().map(Cow::Borrowed));
            candidates.push(Cow::Borrowed(&written));
        } else {
            candidates.push(Cow::Borrowed(&written));
            candidates.extend(one_line.as_deref().map(Cow::Borrowed));
        }
        // In a cell, the label with each of its pipes escaped, where the parser takes the escape
        // out (#209).
        let every_pipe = (cell && label.contains('|'))
            .then(|| super::util::label_text::escape_every_pipe(label));
        candidates.extend(every_pipe.as_deref().map(Cow::Borrowed));
        let mut tried = Vec::new();
        for spelling in candidates {
            if let Some(found) = self.reads_back(
                document,
                node,
                (&spelling, label),
                (cell, unwrap.is_some()),
                &mut tried,
            ) {
                return Some(found);
            }
        }
        // Then each with its code spans written from the code of the text (`code_rewritten`).
        if written.contains('`') {
            for index in 0..tried.len() {
                // An edit can make a code value that the label does not hold.
                let Some(spelling) = super::util::label_text::code_rewritten(
                    document,
                    node,
                    &tried[index],
                    &self.parse,
                    cell,
                )
                .filter(|spelling| same_label(spelling, &written)) else {
                    continue;
                };
                if let Some(found) = self.reads_back(
                    document,
                    node,
                    (&spelling, label),
                    (cell, unwrap.is_some()),
                    &mut tried,
                ) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// Whether the text of link or image `node`, as `LineWrapping::Unwrap` writes it
    /// (`State::text_value`), starts, or ends where `last`, with a line ending past spaces and
    /// tabs, which unwrapping keeps only at an edge of the block: the first, or last, text written
    /// in it that is more than spaces and tabs, at any depth of attention, past sibling texts of
    /// spaces and tabs alone, as a tree as parsed splits a run into, as its own spelling may write
    /// that line ending `&#xA;`.
    pub(super) fn unwrapped_edge<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
        last: bool,
    ) -> bool {
        let blank = [' ', '\t'];
        let edge = |parent: NodeIndex| {
            let first = document.linked(parent).first_child;
            if last {
                first.and_then(|first| document.linked(first).previous)
            } else {
                first
            }
        };
        let mut child = self.nearest_written(document, edge(node), last);
        loop {
            match child.map(|at| (at, &document.linked(at).kind)) {
                Some((at, EventKind::Text(value))) => {
                    let value =
                        self.text_value(document, at, value.resolve(document.source()).unwrap());
                    let rest = if last {
                        value.trim_end_matches(blank)
                    } else {
                        value.trim_start_matches(blank)
                    };
                    if !rest.is_empty() {
                        return if last {
                            rest.ends_with('\n')
                        } else {
                            rest.starts_with('\n')
                        };
                    }
                    let sibling = if last {
                        document.previous_sibling(at)
                    } else {
                        document.linked(at).next_sibling
                    };
                    child = self.nearest_written(document, sibling, last);
                }
                Some((at, EventKind::Start(_))) => {
                    child = self.nearest_written(document, edge(at), last);
                }
                _ => return false,
            }
        }
    }

    /// The writer's own spelling of the text of reference `node`, written at `output[text]`, with
    /// each break written as two spaces and a line ending instead of a backslash and one, if it
    /// holds a break and is then `label`, written at `output[at..]`, once normalized, and reads
    /// back as the text (`reads_back`), and whether it may leave something open. An odd run of
    /// backslashes before a line ending in it is a break, as text writes a backslash as `\\`.
    fn spaced_breaks<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
        (text, at, label): (core::ops::Range<usize>, usize, &str),
        cell: bool,
    ) -> Option<(String, bool)> {
        let own = &self.output[text];
        if !own.contains("\\\n") {
            return None;
        }
        let mut spaced = String::with_capacity(own.len() + 8);
        for line in own.split_inclusive('\n') {
            let content = line.strip_suffix('\n').unwrap_or(line);
            let backslashes = content.len() - content.trim_end_matches('\\').len();
            if line.ends_with('\n') && backslashes % 2 == 1 {
                spaced.push_str(&content[..content.len() - 1]);
                spaced.push_str("  \n");
            } else {
                spaced.push_str(line);
            }
        }
        let unwrap = self.options.line_wrapping == crate::markdown::LineWrapping::Unwrap;
        same_label(&spaced, &self.output[at..])
            .then(|| {
                self.reads_back(
                    document,
                    node,
                    (&spaced, label),
                    (cell, unwrap),
                    &mut Vec::new(),
                )
            })
            .flatten()
    }

    /// `spelling` and whether it may leave something open, if it is no spelling in `tried` and
    /// reads back as the text of reference `node` (`label_spelling`), which it is added to, and,
    /// in a cell, binds as `label` there.
    fn reads_back<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
        (spelling, label): (&str, &str),
        (cell, unwrap): (bool, bool),
        tried: &mut Vec<String>,
    ) -> Option<(String, bool)> {
        let image = matches!(document.linked(node).kind, EventKind::Start(Tag::Image(_)));
        // An ATX heading is one line, but for the text as it is under `LineWrapping::Unwrap`, as
        // `LineWrapping::Preserve` writes a heading that holds a line ending setext.
        let one_line =
            unwrap || self.options.line_wrapping != crate::markdown::LineWrapping::Unwrap;
        if tried.iter().any(|tried| tried == spelling)
            || one_line
                && spelling.contains('\n')
                && self.stack.contains(&ConstructName::HeadingAtx)
        {
            return None;
        }
        tried.push(String::from(spelling));
        if cell && !self.binds_in_cell(spelling, label, image) {
            return None;
        }
        let open = super::util::label_text::reads_back_as_text(
            document,
            node,
            spelling,
            &self.parse,
            cell,
            unwrap.then_some(self),
        )?;
        Some((String::from(spelling), open))
    }

    /// Whether shortcut or collapsed reference text written as `spelling` binds as `label` in
    /// a table cell: it does where it holds no `|`, and otherwise where the parser reads its
    /// escaped pipes as the label holds them (`label_text::binds_in_cell`).
    fn binds_in_cell(&self, spelling: &str, label: &str, image: bool) -> bool {
        !spelling.contains('|')
            || super::util::label_text::binds_in_cell(
                &alloc::format!("{}{spelling}][]", if image { "![" } else { "[" }),
                label,
                None,
                &self.parse,
            )
    }

    /// Write `label`, in a table cell, as the label of the full reference or, where `footnote`
    /// is its identifier, the footnote call written from `start`, and return whether it binds as
    /// `label`, or with that identifier, there (`label_text::cell_label`, #209).
    pub(super) fn write_cell_label(
        &mut self,
        start: usize,
        label: &str,
        footnote: Option<&str>,
    ) -> bool {
        let (spelling, binds) = super::util::label_text::cell_label(
            &self.output[start..],
            label,
            footnote,
            &self.parse,
        );
        self.write_label(&spelling);
        binds
    }

    /// Write the text of link or image `node` between brackets, and return where it is in the
    /// output. `label` says whether the text spells the label, as a shortcut or collapsed
    /// reference's does, so that it cannot be spelled otherwise.
    fn link_label<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        image: bool,
        after: &str,
        label: bool,
    ) -> Result<core::ops::Range<usize>, Message> {
        self.enter(if image {
            ConstructName::ImageLabel
        } else {
            ConstructName::Label
        });
        let start = self.output.len();
        let after_footnote = !image && self.label_end == Some((start, true));
        // A definition's label cannot hold an image's `[`, so only the text of the link that
        // starts the block, outside images, can hold its end.
        let first = self.first_link.take() == Some(start) && !image;
        self.output.push_str(if image { "![" } else { "[" });
        let text_start = self.output.len();
        let info = Info::at(start, text_start, after);
        // An image in the link's text writes none of it, and the link's text goes on after.
        let outer = core::mem::replace(&mut self.in_first_link, first);
        let written = self.container_phrasing(document, node, &info);
        self.in_first_link = outer;
        written?;
        // Text that spells a label, or that is checked against one, is written as it is, as an
        // escape would change the label (`respell_definition_start`).
        if label || after_footnote {
            self.drop_definition_offsets(text_start);
        }
        // `![^` starts no image, as `[^` reads as a footnote call or text instead, and link text
        // that starts with `^` is kept from reading as a footnote call, as it would where no link
        // formed after it, in a dialect with footnotes (#215).
        if (image || self.parse.footnote) && self.output[text_start..].starts_with('^') {
            self.escape_at(text_start);
        }
        // A footnote call directly before reads as the text of a full reference to the label
        // written here where that binds (#373), so the text is spelled otherwise. A shortcut or
        // collapsed reference, whose text is its label, has no other spelling there, nor has
        // text that no spelling keeps from binding, which only an edit puts there.
        if after_footnote
            && self.text_binds(document, text_start)
            && (label || !self.respell_link_text(document, node, text_start))
        {
            self.no_spelling_of(node);
        }
        self.exit();
        Ok(text_start..self.output.len())
    }

    /// Whether link text written from `start` binds as the label of a full reference, as the
    /// parser reads it there: in a cell, with its escaped pipes read as pipes (#209).
    fn text_binds<S: AsRef<str>>(&mut self, document: &Document<S>, start: usize) -> bool {
        let written = String::from(&self.output[start..]);
        self.written_binds(document, &written)
    }

    /// Whether link text written as `written` binds as the label of a full reference, as the
    /// parser reads it where it is written (`text_binds`).
    fn written_binds<S: AsRef<str>>(&mut self, document: &Document<S>, written: &str) -> bool {
        let label = if self.stack.contains(&ConstructName::TableCell) && written.contains("\\|") {
            Cow::Owned(written.replace("\\|", "|"))
        } else {
            Cow::Borrowed(written)
        };
        let label = String::from(label);
        self.label_binds(document, &label)
    }

    /// Write the text of link `node`, written from `start`, with another spelling that reads back
    /// as it but binds as no label (`text_binds`), if one of the first few does. They are tried in
    /// this order: with unbound references, the text with its brackets unescaped; each hard break
    /// written with a backslash written with two spaces; the code spans with each size of backtick
    /// run made one longer; then each character, escape and numeric character reference as a
    /// decimal reference, which the writer never writes otherwise, so none is one already, line
    /// feeds, which read back as the line ending written as it is, last; and with unbound
    /// references each with its leading `^` unescaped after it. Only the characters that the parser
    /// reads as text are spelled so (`label_text::text_ranges`), as those of HTML, code or an
    /// autolink have no other spelling, so they use up no try. Each is checked as the parser reads
    /// the text (`label_text::reads_back_as_text`), as a reference at an edge of attention reads
    /// otherwise. A label that binds is at most 1,000 bytes, and at most `TRIES` spellings are
    /// made, so this takes time linear in it.
    fn respell_link_text<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        start: usize,
    ) -> bool {
        const TRIES: usize = 16;
        let written = String::from(&self.output[start..]);
        let replace = |at: usize, length: usize, with: &str| {
            alloc::format!("{}{with}{}", &written[..at], &written[at + length..])
        };
        let breaks = written
            .match_indices("\\\n")
            .map(|(at, _)| replace(at, 1, "  "));
        let ticks = super::util::label_text::tick_sizes(&written)
            .into_iter()
            .map(|size| longer_ticks(&written, size));
        let cell = self.stack.contains(&ConstructName::TableCell);
        let unwrap = self.options.line_wrapping == crate::markdown::LineWrapping::Unwrap;
        let ranges =
            super::util::label_text::text_ranges(document, node, &written, &self.parse, cell);
        // The units the parser reads as text, but for line feeds, then the line feeds, in one pass
        // each, so a line feed is spelled otherwise only where nothing before it is.
        let units = |line_feeds: bool| {
            let mut ranges = ranges.iter().peekable();
            let mut at = 0;
            let written = &written;
            core::iter::from_fn(move || loop {
                if at >= written.len() {
                    return None;
                }
                let (length, character) = text_unit(&written[at..]);
                let unit = at..at + length;
                at += length;
                // Only a unit that the parser reads as text, whole or in part, as it reads an
                // escape as the character after the backslash; the ranges are in order.
                while ranges.next_if(|range| range.end <= unit.start).is_some() {}
                if !ranges.peek().is_some_and(|range| range.start < unit.end) {
                    continue;
                }
                match character {
                    Some(character) if (character == '\n') == line_feeds => {
                        return Some((unit, character));
                    }
                    _ => {}
                }
            })
        };
        // Then each but a line feed as a hexadecimal reference, where the decimal one is a label
        // that binds too.
        let spell = |(unit, character): (core::ops::Range<usize>, char), hexadecimal: bool| {
            let code = u32::from(character);
            let reference = if hexadecimal {
                alloc::format!("&#x{code:X};")
            } else {
                alloc::format!("&#{code};")
            };
            replace(unit.start, unit.len(), &reference)
        };
        let units = units(false)
            .chain(units(true))
            .map(|unit| spell(unit, false))
            .chain(units(false).map(|unit| spell(unit, true)));
        // With `ParseOptions::unbound_references`, every label makes a full reference
        // after a call but a call's, so only a spelling that is no label, or a call's, keeps the
        // link: first the text with its brackets unescaped, which is none where they hold one
        // another, then each spelling with its leading `^` unescaped too, which is a call's label
        // where what follows spells an identifier, as the parser reads a call's.
        let unbound_references = self.parse.unbound_references;
        let caret = move |text: String| {
            let unescaped = unbound_references
                .then(|| {
                    text.strip_prefix("\\^")
                        .map(|rest| alloc::format!("^{rest}"))
                })
                .flatten();
            core::iter::once(text).chain(unescaped)
        };
        let brackets = unbound_references
            .then(|| written.replace("\\[", "[").replace("\\]", "]"))
            .filter(|candidate| *candidate != written);
        for candidate in core::iter::once(written.clone())
            .chain(brackets)
            .chain(breaks)
            .chain(ticks)
            .chain(units)
            .flat_map(caret)
            .filter(|candidate| *candidate != written)
            .take(TRIES)
        {
            self.output.truncate(start);
            self.drop_definition_offsets(start);
            self.output.push_str(&candidate);
            if !self.text_binds(document, start)
                && super::util::label_text::reads_back_as_text(
                    document,
                    node,
                    &candidate,
                    &self.parse,
                    cell,
                    unwrap.then_some(&*self),
                ) == Some(false)
            {
                return true;
            }
        }
        self.output.truncate(start);
        self.output.push_str(&written);
        false
    }

    pub(super) fn list<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        ordered: bool,
    ) -> Result<(), Message> {
        self.enter(ConstructName::List);
        let bullet_current = self.bullet_current;
        let mut bullet = if ordered {
            self.options.check_bullet_ordered()?
        } else {
            self.options.check_bullet()?
        };
        let bullet_other = if ordered {
            if bullet == '.' {
                ')'
            } else {
                '.'
            }
        } else {
            self.options.check_bullet_other()?
        };
        if ordered {
            if self.bullet_last_used == Some(bullet) {
                bullet = bullet_other;
            }
        } else {
            let rule = self.options.check_rule()?;
            bullet = self.unordered_bullet(
                document,
                || flow_children(document, node),
                [bullet, bullet_other, rule],
            );
        }
        self.bullet_current = Some(bullet);
        let position = self.position;
        self.frames.push(position);
        let result = self.container_flow(document, node);
        self.frames.pop();
        result?;
        self.bullet_last_used = Some(bullet);
        self.bullet_current = bullet_current;
        self.exit();
        Ok(())
    }

    /// The bullet of an unordered list whose items are `items`, or of an item written alone, which
    /// is `items` alone, by one rule for both, so that no bullet makes an item's first line
    /// something else (#608). A bullet is ruled out where it would join the list written before,
    /// where it is the rule's character and an item starts with a rule, as `* ***`, or where it
    /// would make the line it shares with the markers before it there a thematic break, as `- - -`
    /// of empty first items. The preferred one is tried first, then the one that alternates with
    /// it, and else the third, which is never ruled out where both are, so no list is refused for
    /// its bullet and none looks ahead (#257, #594, #604):
    ///
    /// - A list directly after another starts a line of its own, which holds no marker, so only
    ///   the bullet before and the rule's character rule its bullets out, two of the three at
    ///   most.
    /// - A list after none, as the first block of its container, can share its line with markers,
    ///   but `+` makes no thematic break and is no rule's character, so it is never ruled out.
    /// - An item written alone follows no list and comes before none, as neither is written, and
    ///   shares its line with no marker.
    ///
    /// `preferred`, `bullet_other` and `rule` are the options' bullets and rule's character, which
    /// the caller has checked, so the three bullets differ.
    fn unordered_bullet<S: AsRef<str>, I: Iterator<Item = NodeIndex>>(
        &mut self,
        document: &Document<S>,
        items: impl Fn() -> I,
        [preferred, bullet_other, rule]: [char; 3],
    ) -> char {
        let has_rule = items().any(|item| starts_with_rule(document, item));
        // A first item that is empty or starts with a blank line leaves its marker last on the
        // line, which the markers before it there could make a thematic break with whichever
        // bullet they are, as `- - -` of empty first items, the outer lists having taken `-` in
        // `* a\n+ * -\n  * ---\n` under `bullet: '*'` and `rule: '*'`.
        let last_on_line = items().next().is_some_and(|item| {
            let position = self.position;
            flow_children(document, item).next().is_none()
                || self.item_plan(document, item, position, 1).0.blank
        });
        // The markers of the items this list starts, which are written but not yet followed
        // by their spaces, are on the line of the first item's marker too, from the innermost
        // quote's start where it starts on the line: a marker before it is outside the quote,
        // before its `>`, which is written after its content, and joins no thematic break in it.
        let from = self.output.rfind('\n').map_or(0, |index| index + 1);
        let from = from.max(self.quote_starts.last().copied().unwrap_or(0));
        let line = &self.output[from..];
        let third = ['-', '*', '+']
            .iter()
            .copied()
            .find(|&marker| marker != preferred && marker != bullet_other)
            .unwrap_or(bullet_other);
        [preferred, bullet_other]
            .iter()
            .copied()
            .find(|&marker| {
                !(last_on_line && breaks(marker, line))
                    && self.bullet_last_used != Some(marker)
                    && !(rule == marker && has_rule)
            })
            .unwrap_or(third)
    }

    pub(super) fn list_item<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
    ) -> Result<(), Message> {
        let position = self.position;
        let mut bullet = self.bullet_current.unwrap_or(self.options.check_bullet()?);
        let prefix_start = self.output.len();
        let parent = document.linked(node).parent;
        let ordered = parent.is_some_and(|parent| {
            matches!(
                document.linked(parent).kind,
                EventKind::Start(Tag::List { start: Some(_), .. })
            )
        });
        // An item written alone, which no list writes, takes its bullet by the rule a list's
        // items take theirs by, from its own first line (#608).
        if self.bullet_current.is_none() && !ordered {
            // Its options are checked as its list's would be.
            let markers = [
                bullet,
                self.options.check_bullet_other()?,
                self.options.check_rule()?,
            ];
            bullet = self.unordered_bullet(document, || core::iter::once(node), markers);
        }
        // An item of an ordered list is written with the number its syntax records, as it is,
        // and leading zeros too, so a directly serialized item keeps its number in its list.
        let number = item_number(document, node);
        if let Some((value, zeros)) = number {
            if self.bullet_current.is_none() {
                bullet = self.options.check_bullet_ordered()?;
            }
            self.output
                .extend(core::iter::repeat_n('0', usize::from(zeros)));
            write!(self.output, "{value}").expect("writing to a String cannot fail");
        }
        self.output.push(bullet);
        // The checkbox starts the item's content, as in `mdast-util-gfm-task-list-item`, so continuation lines indent to the content start the parser uses, which excludes the checkbox.
        // The space after the marker is its syntax, which the parser keeps out of the text, so the text is written after it as it is.
        let item_task = item_task(document, node);
        let task = item_task.map(|(_, checked)| checkbox(checked));
        let marker = marker_width(number);
        debug_assert_eq!(marker, self.output.len() - prefix_start);
        let (plan, fits) = self.item_plan(document, node, position, marker);
        self.misfit |= !fits;
        let ItemPlan {
            spaces,
            padding,
            blank: blank_start,
        } = plan;
        self.splice(prefix_start..prefix_start, &" ".repeat(spaces));
        let prefix_size = spaces + marker;
        let size = prefix_size + padding;
        self.frames.push(plan.frame(position, marker));
        self.enter(ConstructName::ListItem);
        let start = self.output.len();
        let task_item = self
            .task_item
            .replace((node, item_task.map(|(paragraph, _)| paragraph)));
        let result = self.container_flow(document, node);
        self.frames.pop();
        result?;
        self.last_item = Some((node, size));
        self.task_item = task_item;
        self.indent_lines(start, |line, index, blank, output| {
            if index == 0 {
                if let Some(task) = task {
                    output.extend(core::iter::repeat_n(' ', size - prefix_size));
                    // A task item's first line holds its checkbox, and its paragraph's first line,
                    // after a space, unless the paragraph is empty, an empty task, `- [ ]`.
                    output.push_str(task);
                    if !line.is_empty() {
                        output.push(' ');
                        output.push_str(line);
                    }
                    return;
                }
            }
            if !blank {
                let indent = if index > 0 {
                    size
                } else if blank_start {
                    output.push('\n');
                    size
                } else {
                    size - prefix_size
                };
                output.extend(core::iter::repeat_n(' ', indent));
            }
            output.push_str(line);
        });
        self.exit();
        Ok(())
    }

    /// The padding that item `node` with a marker of width `marker` is written with when its
    /// content allows: one space, or up to the next tab stop where it is expanded.
    fn preferred_padding<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
        marker: usize,
    ) -> usize {
        let expand = match self.options.list_item_indent {
            IndentOptions::Mixed => {
                self.records_spread(document, node)
                    || document
                        .linked(node)
                        .parent
                        .is_some_and(|list| self.records_spread(document, list))
            }
            IndentOptions::Tab => true,
            IndentOptions::One => false,
        };
        if expand {
            (marker + 1).div_ceil(4) * 4 - marker
        } else {
            1
        }
    }

    /// The plan that item `node` at `position`, with a marker `marker` wide, is written with: the
    /// first under which it, and what its width reaches after it, can be written (`plan.rs`),
    /// and whether one can. Where none can, the first, and the line writer records the block
    /// that does not fit (`misfit`).
    pub(super) fn item_plan<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        marker: usize,
    ) -> (ItemPlan, bool) {
        if !self.holds_html(document, node) {
            return (
                self.item_plans(document, node, position, marker).first(),
                true,
            );
        }
        match self.first_plan(|state| state.item_choice(document, node, position, marker, 0)) {
            Some(plan) => (plan, true),
            None => (
                self.item_plans(document, node, position, marker).first(),
                false,
            ),
        }
    }

    /// The plans that item `node` at `position`, with a marker `marker` wide, can be written with,
    /// in order of preference: up to `marker_spaces` spaces before its marker, fewest first, each
    /// with the preferred padding (`preferred_padding`) then the least, and then starting with a
    /// blank line. An empty item has a padding of one, which is not written; one that starts
    /// with code, whose fence starts at its content, takes any padding, the preferred first, but
    /// never starts with a blank line (#423). One that starts with an indented HTML block starts with a blank line so the
    /// padding does not consume the indentation. The first item of a list on the line after a paragraph or
    /// definition, in an item that records no spread, does not start with a blank line unless it
    /// must, as it would not interrupt them, nor a task item, whose checkbox is on its marker's line.
    pub(super) fn item_plans<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        marker: usize,
    ) -> ItemPlans {
        let most = Self::marker_spaces(position, true);
        let mut result = ItemPlans::default();
        let plans = |result: &mut ItemPlans, paddings: &[usize], blank: bool| {
            for spaces in 0..=most {
                for (index, &padding) in paddings.iter().enumerate() {
                    if !paddings[..index].contains(&padding) {
                        result.push(ItemPlan {
                            spaces,
                            padding,
                            blank,
                        });
                    }
                }
            }
        };
        let Some(first) = flow_children(document, node).next() else {
            plans(&mut result, &[1], false);
            return result;
        };
        let preferred = self.preferred_padding(document, node, marker);
        let blank = self.item_starts_blank(document, node);
        match &document.linked(first).kind {
            EventKind::CodeBlock { .. } => {
                // A fence starts at the item's content, wherever its padding puts it, so it
                // takes any, as an HTML block after the item's list may need a wider item, which
                // a line indented as far as the narrow one's content would continue (#423, #620).
                plans(&mut result, &[preferred, 1, 2, 3, 4], false);
                return result;
            }
            _ if !blank => plans(&mut result, &[preferred, 1, 2, 3, 4], false),
            _ => {}
        }
        // The first item of a list follows a paragraph or definition on the line before only in
        // an item that records no spread: outside lists, and in an item that records spread, the
        // two are joined by a blank line (`default_separator`), after which an item that starts
        // with one interrupts nothing (#490).
        let list = document.linked(node).parent;
        let after_text = list.and_then(|list| flow_children(document, list).next()) == Some(node)
            && position.before.is_some_and(|before| {
                matches!(
                    document.linked(before).kind,
                    EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
                )
            })
            && list
                .and_then(|list| document.linked(list).parent)
                .is_some_and(|parent| {
                    super::state::in_list(document, parent)
                        && !self.records_spread(document, parent)
                });
        if blank || !(after_text || item_task(document, node).is_some()) {
            plans(&mut result, &[1], true);
        }
        result
    }

    /// Whether `node` is the paragraph that a task item's checkbox is written before, in the item
    /// being written, which writes the checkbox: a paragraph or its text written on its own has
    /// none before it. The paragraph of the item being written is found once, as it is written,
    /// rather than for each node that asks (#161).
    pub(super) fn is_task_paragraph<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
    ) -> bool {
        let item = document.linked(node).parent;
        matches!(self.task_item, Some((written, paragraph))
            if Some(written) == item && paragraph == Some(node))
    }

    /// Whether `[text]` written for phrasing `node` before `after` reads as a task item's
    /// checkbox: `node` is written first in the paragraph that starts the item being written, which
    /// has no checkbox of its own written before it, and the parser reads `[text]` and the character
    /// after it as one (`task_checked`), as it does `[x]` before whitespace or the end of the
    /// paragraph.
    fn checkbox_at<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
        text: &str,
        after: &str,
    ) -> bool {
        let paragraph = document.linked(node).parent;
        let item = paragraph.and_then(|paragraph| document.linked(paragraph).parent);
        self.parse.task_list_item
            && matches!(self.task_item, Some((written, None)) if Some(written) == item)
            && item.is_some_and(|item| flow_children(document, item).next() == paragraph)
            && paragraph.is_some_and(|paragraph| {
                matches!(
                    document.linked(paragraph).kind,
                    EventKind::Start(Tag::Paragraph)
                )
            })
            // A checkbox holds one character, which saves writing out most labels to ask.
            && text.len() == 1
            && self.is_written_first(document, node)
            && {
                let next = &after[..after.chars().next().map_or(0, char::len_utf8)];
                let written = alloc::format!("[{text}]{next}");
                crate::inline_parser::task_checked(&written, core::iter::once(0..written.len()))
                    .is_some()
            }
    }

    /// The checkbox written before paragraph `node`, which a space follows, if `node` is the
    /// paragraph that a task item's checkbox is written before.
    pub(super) fn task_checkbox<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
    ) -> Option<&'static str> {
        if !self.is_task_paragraph(document, node) {
            return None;
        }
        let item = document.linked(node).parent.unwrap();
        let checked = matches!(
            document.linked(item).kind,
            EventKind::Start(Tag::Item {
                checked: Some(true),
                ..
            })
        );
        Some(checkbox(checked))
    }

    pub(super) fn item_spread<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeIndex,
    ) -> bool {
        matches!(
            document.linked(node).kind,
            EventKind::Start(Tag::Item { spread: true, .. })
        )
    }

    /// Writes frontmatter with `---` or `+++`, the only fences that read back as frontmatter. A
    /// fence of another character, from a hand-built node or syntax recorded before code-fence
    /// frontmatter was removed, is written with `---`, keeping its info as the format hint. A body
    /// with a line that would close the fence switches to the other one, naming the format the
    /// fence implied when there is no hint, and a body that would close both cannot be written.
    /// The body is written as it is: a valid body holds no CR and, unless it is empty, ends in a
    /// line feed, as the parser stores it, so its last line ends before the closing fence.
    pub(super) fn frontmatter(
        &mut self,
        body: &str,
        authored_info: &str,
        fence: CodeFence,
    ) -> Result<(), Message> {
        if authored_info.contains(['\r', '\n']) {
            return Err(Message {
                span: None,
                reason: "Frontmatter info must be a single line".into(),
                rule_id: "invalid-frontmatter",
                source: "mdast-util-to-markdown",
            });
        }
        let mut info = authored_info.trim_matches([' ', '\t']);
        let closes = |marker: char| {
            body.split('\n').any(|line| {
                let line = line.trim_end_matches([' ', '\t']);
                line.len() == 3 && line.chars().all(|character| character == marker)
            })
        };
        let preferred = if fence.character == '+' { '+' } else { '-' };
        let other = if preferred == '+' { '-' } else { '+' };
        let marker = if !closes(preferred) {
            preferred
        } else if !closes(other) {
            if info.split_ascii_whitespace().next().is_none() {
                info = if preferred == '-' { "yaml" } else { "toml" };
            }
            other
        } else {
            return Err(Message {
                span: None,
                reason: "Frontmatter cannot be written when its body has both a `---` line and a `+++` line".into(),
                rule_id: "invalid-frontmatter",
                source: "mdast-util-to-markdown",
            });
        };
        let fence = if marker == '+' { "+++" } else { "---" };
        self.output.push_str(fence);
        if !info.is_empty() {
            self.output.push(' ');
            self.output.push_str(info);
        }
        self.output.push('\n');
        self.output.reserve(body.len() + fence.len() + 1);
        self.output.push_str(body);
        self.output.push_str(fence);
        Ok(())
    }
}

/// The checkbox of a task item, `[x]` or `[ ]`, which is written with a space after it, the
/// whitespace that is the marker's syntax, before the paragraph's text, or alone, the end of the
/// paragraph following it, where the paragraph is empty.
fn checkbox(checked: bool) -> &'static str {
    if checked {
        "[x]"
    } else {
        "[ ]"
    }
}

/// Whether bullet `marker`, last on `line` after what is written there, would make the line a
/// thematic break. A thematic break is read in any of the containers whose markers are on the
/// line, so the markers count back to the first character that is not `marker` or a space or
/// tab. A `+` makes none.
fn breaks(marker: char, line: &str) -> bool {
    let before = line.trim_end_matches([marker, ' ', '\t']);
    marker != '+' && line[before.len()..].matches(marker).count() >= 2
}

/// Whether item `item` starts with a thematic break.
fn starts_with_rule<S: AsRef<str>>(document: &Document<S>, item: NodeIndex) -> bool {
    flow_children(document, item)
        .next()
        .is_some_and(|first| matches!(document.linked(first).kind, EventKind::Rule))
}

// The paragraph that the checkbox of task item `item` is written before, its first block, and
// whether it is checked.
pub(super) fn item_task<S: AsRef<str>>(
    document: &Document<S>,
    item: NodeIndex,
) -> Option<(NodeIndex, bool)> {
    let EventKind::Start(Tag::Item {
        checked: Some(checked),
        ..
    }) = document.linked(item).kind
    else {
        return None;
    };
    // The checkbox starts the item's first block, which is a paragraph, as the parser reads it.
    let paragraph = flow_children(document, item).next()?;
    if !matches!(
        document.linked(paragraph).kind,
        EventKind::Start(Tag::Paragraph { .. })
    ) {
        return None;
    }
    Some((paragraph, checked))
}

/// Whether `node` is emphasis, strong or strikethrough.
fn is_attention(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
    )
}

/// Whether each emphasis, strong or strikethrough in phrasing block `block`, `block` included, in
/// document order, holds no content: only text of spaces, tabs and line endings, empty inline
/// HTML, and attention that holds none (`unwrapped_values`), found in one walk, as the attention
/// left passes what it holds to the attention around it.
fn blank_attention<S: AsRef<str>>(document: &Document<S>, block: NodeIndex) -> Vec<bool> {
    let mut blank = Vec::new();
    // The attention open around the node, as indexes into `blank`.
    let mut open: Vec<usize> = Vec::new();
    let mut at = Some(block);
    while let Some(node) = at {
        let linked = document.linked(node);
        let content = match &linked.kind {
            kind if is_attention(kind) => {
                blank.push(true);
                if linked.first_child.is_some() {
                    open.push(blank.len() - 1);
                    at = linked.first_child;
                    continue;
                }
                false
            }
            EventKind::Text(value) => !value
                .resolve(document.source())
                .unwrap()
                .bytes()
                .all(|byte| matches!(byte, b' ' | b'\t' | b'\n')),
            EventKind::Html {
                value,
                block: false,
            } => !value.resolve(document.source()).unwrap().is_empty(),
            _ => node != block,
        };
        if content {
            if let Some(&top) = open.last() {
                blank[top] = false;
            }
        }
        if linked.first_child.is_some() {
            at = linked.first_child;
            continue;
        }
        let mut current = node;
        at = loop {
            if current == block {
                break None;
            }
            let linked = document.linked(current);
            if linked.next_sibling.is_some() {
                break linked.next_sibling;
            }
            current = linked.parent.expect("the block holds the node");
            if is_attention(&document.linked(current).kind) {
                let left = open.pop().expect("the attention is open");
                if !blank[left] {
                    if let Some(&top) = open.last() {
                        blank[top] = false;
                    }
                }
            }
        };
    }
    blank
}

/// The text values of phrasing block `block` that `LineWrapping::Unwrap` writes otherwise than
/// they are, by node, sorted (contract 3.3). Each run of spaces, tabs and line endings that holds a
/// line ending, and that has content before and after it in the block, is one space; one at an
/// edge of the block, with only the starts of inline containers before it or only their ends
/// after it, is kept, and written as without unwrapping. A run goes on through sibling text, past
/// empty inline HTML, as normalizing joins it; the space is written in the text where the run ends,
/// and the texts before it lose their part of the run. The block is a paragraph, heading, table
/// cell or document, or the node written on its own that holds the text. Text of whitespace alone
/// and what writes nothing is no content, and nor is a container's start before the run, or its
/// end after it, nor the start or end of emphasis, strong or strikethrough that holds no content,
/// as normalizing moves its spaces, tabs and line endings out and removes it, so that the runs of
/// a tree as parsed are written as its normalized tree's are.
/// Line endings in values are LF, and a CR is a character reference, so it is content.
pub(crate) fn unwrapped_values<S: AsRef<str>>(
    document: &Document<S>,
    block: NodeIndex,
) -> Vec<(NodeIndex, String)> {
    let blank = |byte: u8| matches!(byte, b' ' | b'\t' | b'\n');
    // Each text, with how many container ends and other content are before it, how many
    // container starts and other content, and whether it follows the text before it as a sibling,
    // with only what writes nothing between them.
    let mut texts: Vec<(NodeIndex, &str, usize, usize, bool)> = Vec::new();
    let (mut closed, mut opened) = (0, 0);
    // Whether each attention counts, in document order, and so each that is open.
    let mut counts = blank_attention(document, block)
        .into_iter()
        .map(|blank| !blank);
    let mut open = Vec::new();
    let mut sibling = false;
    let mut at = Some(block);
    while let Some(node) = at {
        let linked = document.linked(node);
        match &linked.kind {
            kind @ EventKind::Start(_) => {
                let attention = is_attention(kind);
                let count = !attention || counts.next().expect("each attention is judged");
                opened += usize::from(count);
                sibling = false;
                if linked.first_child.is_some() {
                    if attention {
                        open.push(count);
                    }
                    at = linked.first_child;
                    continue;
                }
                closed += usize::from(count);
            }
            EventKind::Text(value) => {
                let value = value.resolve(document.source()).unwrap();
                texts.push((node, value, closed, opened, sibling));
                sibling = true;
                if !value.bytes().all(blank) {
                    closed += 1;
                    opened += 1;
                }
            }
            EventKind::Html {
                value,
                block: false,
            } if value.resolve(document.source()).unwrap().is_empty() => {}
            _ => {
                closed += 1;
                opened += 1;
                sibling = false;
            }
        }
        // The next node in document order, counting the ends of the containers left.
        let mut current = node;
        at = loop {
            if current == block {
                break None;
            }
            let linked = document.linked(current);
            if linked.next_sibling.is_some() {
                break linked.next_sibling;
            }
            current = linked.parent.expect("the block holds the node");
            let count = !is_attention(&document.linked(current).kind)
                || open.pop().expect("the attention is open");
            closed += usize::from(count);
            sibling = false;
        };
    }
    // Whether content is after text `index`, past its own.
    let after = |index: usize| {
        let (_, value, _, before, _) = texts[index];
        opened - before - usize::from(!value.bytes().all(blank)) > 0
    };
    // The edits, in order: each text's index, the range of the run in it, and what it is written
    // as. The open run: whether content is before it, its first edit, and whether it holds a line
    // ending.
    let mut edits: Vec<(usize, core::ops::Range<usize>, &str)> = Vec::new();
    let mut open: Option<(bool, usize, bool)> = None;
    let close = |edits: &mut Vec<(usize, core::ops::Range<usize>, &str)>,
                 (before, first, line): (bool, usize, bool),
                 after: bool| {
        if line && before && after {
            let last = edits.len() - 1;
            for edit in &mut edits[first..last] {
                edit.2 = "";
            }
            edits[last].2 = " ";
        } else {
            edits.truncate(first);
        }
    };
    for (index, &(_, value, before, _, sibling)) in texts.iter().enumerate() {
        let bytes = value.as_bytes();
        // A run open at the end of the text before goes on only through its sibling, and ends
        // before content.
        if let Some(run) = open {
            if !sibling {
                close(&mut edits, run, after(index - 1));
                open = None;
            } else if bytes.first().is_some_and(|&byte| !blank(byte)) {
                close(&mut edits, run, true);
                open = None;
            }
        }
        let mut start = 0;
        while let Some(offset) = bytes[start..].iter().position(|&byte| blank(byte)) {
            let run = start + offset;
            let end = bytes[run..]
                .iter()
                .position(|&byte| !blank(byte))
                .map_or(bytes.len(), |length| run + length);
            let current = open.get_or_insert((run > 0 || before > 0, edits.len(), false));
            current.2 |= bytes[run..end].contains(&b'\n');
            edits.push((index, run..end, ""));
            if end == bytes.len() {
                break;
            }
            close(&mut edits, open.take().unwrap(), true);
            start = end;
        }
    }
    if let Some(run) = open {
        close(&mut edits, run, after(texts.len() - 1));
    }
    let mut values = Vec::new();
    let mut edits = edits.into_iter().peekable();
    while let Some(&(index, ..)) = edits.peek() {
        let (id, value, ..) = texts[index];
        let mut written = String::with_capacity(value.len());
        let mut from = 0;
        while let Some((_, range, replacement)) = edits.next_if(|edit| edit.0 == index) {
            written.push_str(&value[from..range.start]);
            written.push_str(replacement);
            from = range.end;
        }
        written.push_str(&value[from..]);
        // A run's last piece may be written as it is, as one space.
        if written != value {
            values.push((id, written));
        }
    }
    values.sort_unstable_by_key(|&(id, _)| id);
    values
}

/// Whether link text written as `text` reads back bound to what label `label` is bound to: the
/// parser matches labels normalized, with whitespace collapsed and case folded.
fn same_label(text: &str, label: &str) -> bool {
    let mut text_key = String::new();
    let mut label_key = String::new();
    crate::util::normalize_identifier::normalize_reference_identifier_into(text, &mut text_key);
    crate::util::normalize_identifier::normalize_reference_identifier_into(label, &mut label_key);
    text_key == label_key
}

/// The offsets of the line endings written as they are in the run of line endings, spaces and
/// tabs, written or encoded, that starts `label`, where `first`, and in the one that ends it, where
/// `last`: those that `LineWrapping::Unwrap` keeps in a shortcut or collapsed reference's label
/// where its text as it writes it starts, or ends, with a line ending, as unwrapping keeps that
/// run at an edge of the block (`State::unwrapped_edge`).
pub(super) fn label_edge_line_endings(label: &str, [first, last]: [bool; 2]) -> Vec<usize> {
    if !first && !last {
        return Vec::new();
    }
    let mut units = Vec::new();
    let mut at = 0;
    while at < label.len() {
        let (length, character) = text_unit(&label[at..]);
        units.push((at, matches!(character, Some(' ' | '\t' | '\n'))));
        at += length;
    }
    let leading = units.iter().take_while(|unit| unit.1).count();
    let trailing = units.len() - units.iter().rev().take_while(|unit| unit.1).count();
    (units[..leading].iter().filter(|_| first))
        .chain(units[trailing..].iter().filter(|_| last))
        .map(|&(at, _)| at)
        .filter(|&at| label.as_bytes()[at] == b'\n')
        .collect()
}

/// The first unit of written text `rest`, as `respell_link_text` spells it otherwise: an escape
/// or numeric character reference, as the character it gives, or a character, as itself, but
/// none for a control character other than a tab or line feed, which a reference to would read
/// otherwise. A line feed reads back from `&#10;` as the line ending written as it is. Other
/// text, such as a named reference, is taken a character at a time, and its spellings do not
/// read back.
fn text_unit(rest: &str) -> (usize, Option<char>) {
    let bytes = rest.as_bytes();
    if let Some(&byte) = bytes
        .get(1)
        .filter(|byte| bytes[0] == b'\\' && byte.is_ascii_punctuation())
    {
        return (2, Some(char::from(byte)));
    }
    if let Some((end, Reference::Numeric(character))) = rest
        .starts_with('&')
        .then(|| character_reference::scan(rest, 0, rest.len()))
        .flatten()
    {
        return (end, Some(character));
    }
    let character = rest.chars().next().unwrap();
    (
        character.len_utf8(),
        // A tab in text reads back from `&#9;`, so text whose other characters, such as HTML or a
        // hard break, have no other spelling still has one, and so does a line feed.
        (matches!(character, '\t' | '\n') || !character.is_control()).then_some(character),
    )
}

/// `written` with each of its runs of `size` backticks one longer, which opens and closes the same
/// code spans where the spelling reads back as `written`.
fn longer_ticks(written: &str, size: usize) -> String {
    let mut longer = String::with_capacity(written.len() + 8);
    let mut rest = written;
    while let Some(at) = rest.find('`') {
        let length = rest[at..].bytes().take_while(|&byte| byte == b'`').count();
        longer.push_str(&rest[..at + length]);
        if length == size {
            longer.push('`');
        }
        rest = &rest[at + length..];
    }
    longer.push_str(rest);
    longer
}

/// Whether a destination needs the `<…>` form: a raw destination cannot hold whitespace or controls, and one starting with `<` is read as the bracketed form, so `<a>` written raw reads back as `a`.
fn raw_destination_unsafe(destination: &str) -> bool {
    destination.starts_with('<') || contains_control_or_whitespace(destination)
}

/// Push `value`, in a table cell (`cell`) with a backslash before each `|`, which the parser takes
/// out of the code, autolinks and inline HTML there, as cmark-gfm takes it out of the cell before
/// it reads the cell's content (#477).
pub(super) fn push_piped(output: &mut String, value: &str, cell: bool) {
    if !cell {
        output.push_str(value);
        return;
    }
    for (index, part) in value.split('|').enumerate() {
        if index > 0 {
            output.push_str("\\|");
        }
        output.push_str(part);
    }
}

#[cfg(test)]
mod tests {
    use super::unwrapped_values;
    use crate::{Document, NodeIndex, ParseOptions};
    use alloc::{string::String, vec::Vec};

    /// The value of each text in the first block of `source` as `LineWrapping::Unwrap` writes it,
    /// joined by `|`.
    fn written(source: &str) -> String {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let block = document.linked(NodeIndex::ROOT).first_child.unwrap();
        let values = unwrapped_values(&document, block);
        document
            .nodes()
            .descendants(block)
            .filter_map(|id| match &document.linked(id).kind {
                crate::stream::EventKind::Text(value) => Some(
                    values
                        .iter()
                        .find(|(changed, _)| *changed == id)
                        .map_or_else(
                            || String::from(value.resolve(document.source()).unwrap()),
                            |(_, value)| value.clone(),
                        ),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn unwrapping_joins_runs_between_content_and_keeps_those_at_edges() {
        for (source, expected) in [
            // Between content, a run is one space, and other whitespace stays.
            ("a&#x9; \n \tb\n", "a|| |b"),
            ("\u{e9}&#xA0; \n \t\u{3b1}\n", "\u{e9}|\u{a0}| |\u{3b1}"),
            ("a&#xD;\nb\n", "a|\r| b"),
            ("a\t b\n", "a\t b"),
            // Through sibling text, written as one space where it ends.
            ("a&#x20;\nb\n", "a|| b"),
            ("a\n&#x20;&#x9;b\n", "a|| |b"),
            ("a&#xA;\nb\n", "a|| b"),
            // At the edges of the block, past the edges of containers, it is kept.
            ("&#x20;\nb\n", " |\nb"),
            ("x [a\n](u)\n===\n", "x |a\n"),
            ("x ![a\n](u)\n===\n", "x |a\n"),
            ("[&#xA;a](u) b\n", "\n|a| b"),
            ("a&#xA;\n", "a|\n"),
            // But not past what a container holds, nor its start after it or its end before.
            ("[a](u)&#xA;b\n", "a| |b"),
            ("a&#xA;[](u)\n", "a| "),
            ("![](u)&#xA;b\n", " |b"),
        ] {
            assert_eq!(written(source), expected, "{:?}", source);
        }
    }
}

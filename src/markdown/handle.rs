// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Markdown construct formatting adapted from `mdast-util-to-markdown`.
use super::{
    configure::IndentOptions,
    construct_name::ConstructName,
    plan::{marker_width, ItemPlan, ItemPlans, QuotePlan},
    state::{flow_children, item_starts_blank, Info, Position, State},
    util::{
        contains_control_or_whitespace::contains_control_or_whitespace,
        format_code_as_indented::format_code_as_indented,
        format_heading_as_setext::format_heading_as_setext,
        format_link_as_auto_link::{boundary, written_link, WrittenLink},
        scan::longest_run,
    },
};
use crate::{
    message::Message,
    stream::{EventKind, Tag},
    util::character_reference::{self, Reference},
    util::line_ending::trim_terminal_ending,
    CodeFence, Document, NodeId, ReferenceKind,
};
use alloc::{borrow::Cow, string::String, vec::Vec};
use core::{fmt::Write, mem};

impl State<'_> {
    pub(super) fn blockquote<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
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
        // (#266). The first line takes those that what it holds needs, where it can, and each
        // later line that starts an HTML block those it needs, which `html_block` records. Where
        // the first line can take too few, after a marker or a list whose last item a line
        // indented as far would continue, the quote starts with a line of `>` alone, and its
        // first block starts on the next (`plan.rs`).
        // Where no plan fits, the first is written, and the line writer records the block that
        // does not fit (`misfit`).
        let choice = self.quote_choice(document, node, position, 0);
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
        self.indent_lines(start, |line, index, blank, output| {
            let count = if index == 0 {
                first
            } else {
                spaces
                    .binary_search_by_key(&index, |&(line, _)| line)
                    .map_or(0, |found| spaces[found].1)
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

    /// `value` is the stored value, whose lines each end in a line ending except perhaps the last, so a body of one blank line is `"\n"` and an empty body is `""`.
    /// `fence` is whether the code's place needs a fence whatever the options, as from
    /// `fences_code`.
    pub(super) fn code(
        &mut self,
        value: &str,
        info: Option<&str>,
        fence: bool,
    ) -> Result<(), Message> {
        let content = trim_terminal_ending(value);
        let marker = self.options.check_fence()?;
        let start = self.output.len();
        if !fence && format_code_as_indented(content, info.is_none(), self) {
            self.output.push_str(content);
            self.indent_lines(start, |line, _, blank, output| {
                if !blank {
                    output.push_str("    ");
                }
                output.push_str(line);
            });
            return Ok(());
        }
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

    fn destination_title(
        &mut self,
        start: usize,
        destination: &str,
        title: Option<&str>,
        quote: char,
        literal: bool,
    ) {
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
        if let Some(title) = title {
            self.enter(if quote == '"' {
                ConstructName::TitleQuote
            } else {
                ConstructName::TitleApostrophe
            });
            self.output.push(' ');
            self.output.push(quote);
            let mut buffer = [0u8; 4];
            self.write_safe(
                title,
                &Info::new(destination, quote.encode_utf8(&mut buffer)),
                None,
            );
            self.output.push(quote);
            self.exit();
        }
    }

    pub(super) fn heading<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
        rank: u8,
    ) -> Result<(), Message> {
        let start = self.output.len();
        if !core::mem::take(&mut self.atx_heading) && format_heading_as_setext(document, node, self)
        {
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
        node: NodeId,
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
        push_piped(&mut self.output, content, cell);
        if pad {
            self.output.push(' ');
        }
        self.output.extend(core::iter::repeat_n('`', size));
    }

    pub(super) fn text(&mut self, content: &str, info: &Info) -> Result<(), Message> {
        let value = match self.options.line_wrapping {
            crate::markdown::LineWrapping::Preserve => Cow::Borrowed(content),
            crate::markdown::LineWrapping::Unwrap => unwrap_soft_line_breaks(content),
        };
        self.write_safe(&value, info, None);
        Ok(())
    }

    /// Whether a `www.` literal can start after the output. It cannot after the line ending of a
    /// complete tag alone on a block's first line, which is written `&#xA;` once the block is
    /// written (`separate_html_start`), though scheme and email literals still can (#531). The
    /// line before is found from its end, so each line is looked at once.
    pub(super) fn www_starts(&self) -> bool {
        let Some(first_line) = self.tag_line.map(|start| &self.output.as_bytes()[start..]) else {
            return true;
        };
        first_line.last() != Some(&b'\n')
            || memchr::memrchr(b'\n', &first_line[..first_line.len() - 1]).is_some()
            || !crate::block_parser::complete_tag_starts_html_block(first_line, &self.parse)
    }

    /// Whether the output ends at a boundary that a bare link may be written after.
    pub(super) fn after_boundary(&self) -> bool {
        self.output.len() == self.line_start || self.output.chars().next_back().is_none_or(boundary)
    }

    pub(super) fn resource<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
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
        self.destination_title(
            start,
            destination,
            title,
            quote,
            destination.is_empty() && title.is_some() || raw_destination_unsafe(destination),
        );
        self.output.push(')');
        Ok(())
    }

    /// Write reference link or image `node` of `kind` and `label`, which a definition binds where
    /// `bound` is set, or return `false`, having written nothing, where it is to be written as a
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
    /// authored where it can be. Where none is, as for a reference whose text an edit changed,
    /// the text has no such spelling, and a bound reference is unwritable; it is written as a
    /// full reference, which an unbound one reads back as the text of anyway.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reference<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
        kind: ReferenceKind,
        label: &str,
        image: bool,
        after: &str,
        bound: bool,
    ) -> Result<bool, Message> {
        let start = self.output.len();
        let after_footnote = !image && self.label_end == Some((start, true));
        let unwritable = self.unwritable;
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
            escape_table_pipes(&mut self.output, reference_start);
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
                let unwrap = self.options.line_wrapping == crate::markdown::LineWrapping::Unwrap;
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
            }
        }
        let spelled = spelling.is_some();
        let mut open = false;
        if let Some(Some((label, leaves_open))) = spelling {
            open = leaves_open;
            // What the writer's own spelling recorded as unwritable is not written.
            self.unwritable = unwritable;
            self.output.truncate(text.start);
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
                && super::util::label_text::unwrapping_changes(document, node)
                && self
                    .label_spelling(document, node, (reference_start, label, cell), false)
                    .is_some();
            if !fits {
                self.output.truncate(start);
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
    /// space, then as it is.
    /// Then each is tried with its code spans written from the code of the text
    /// (`code_rewritten`). Written first in a link's text, `^` would read back as a footnote call
    /// where a footnote definition that is written binds what follows it. Without `unwrap`, the
    /// spelling reads back as the text as it is, as where `LineWrapping::Preserve` writes it.
    fn label_spelling<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
        (at, label, cell): (usize, &str, bool),
        unwrap: bool,
    ) -> Option<(String, bool)> {
        let image = matches!(
            document.node(node).unwrap().kind,
            EventKind::Start(Tag::Image(_))
        );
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
        if unwrap {
            candidates.push(super::util::label_text::unwrapped_label(&written, false));
            candidates.push(super::util::label_text::unwrapped_label(&written, true));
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
                (cell, unwrap),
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
                    (cell, unwrap),
                    &mut tried,
                ) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// The writer's own spelling of the text of reference `node`, written at `output[text]`, with
    /// each break written as two spaces and a line ending instead of a backslash and one, if it
    /// holds a break and is then `label`, written at `output[at..]`, once normalized, and reads
    /// back as the text (`reads_back`), and whether it may leave something open. An odd run of
    /// backslashes before a line ending in it is a break, as text writes a backslash as `\\`.
    fn spaced_breaks<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeId,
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
        node: NodeId,
        (spelling, label): (&str, &str),
        (cell, unwrap): (bool, bool),
        tried: &mut Vec<String>,
    ) -> Option<(String, bool)> {
        let image = matches!(
            document.node(node).unwrap().kind,
            EventKind::Start(Tag::Image(_))
        );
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
            unwrap,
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
    /// `label`, or with that identifier, there (#209). A `|` would split the cell, so each is written escaped, as text writes one:
    /// with a backslash before each that does not have one, so that a label that holds an escaped
    /// pipe as `\|` reads back as itself where the parser keeps the escape, and then, where the
    /// parser reads that otherwise, with a backslash before each, which cmark-gfm takes out of a
    /// cell before reading it. Neither binds where the parser keeps every escape and the label
    /// holds a `|` without one, which no cell then spells.
    pub(super) fn write_cell_label(
        &mut self,
        start: usize,
        label: &str,
        footnote: Option<&str>,
    ) -> bool {
        let at = self.output.len();
        self.write_label(label);
        escape_table_pipes(&mut self.output, at);
        if !label.contains('|') {
            return true;
        }
        let parity = String::from(&self.output[at..]);
        let every = super::util::label_text::escape_every_pipe(label);
        for spelling in [&parity, &every] {
            self.output.truncate(at);
            self.output.push_str(spelling);
            if super::util::label_text::binds_in_cell(
                &alloc::format!("{}]", &self.output[start..]),
                label,
                footnote,
                &self.parse,
            ) {
                return true;
            }
        }
        self.output.truncate(at);
        self.output.push_str(&parity);
        false
    }

    /// Write the text of link or image `node` between brackets, and return where it is in the
    /// output. `label` says whether the text spells the label, as a shortcut or collapsed
    /// reference's does, so that it cannot be spelled otherwise.
    fn link_label<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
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
        self.output.push_str(if image { "![" } else { "[" });
        let text_start = self.output.len();
        let info = Info::at(start, text_start, after);
        self.container_phrasing(document, node, &info)?;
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
    /// feeds, which read back as the text a soft break is read as, last; and with unbound
    /// references each with its leading `^` unescaped after it. Only the characters that the parser
    /// reads as text are spelled so (`label_text::text_ranges`), as those of HTML, code or an
    /// autolink have no other spelling, so they use up no try. Each is checked as the parser reads
    /// the text (`label_text::reads_back_as_text`), as a reference at an edge of attention reads
    /// otherwise. A label that binds is at most 1,000 bytes, and at most `TRIES` spellings are
    /// made, so this takes time linear in it.
    fn respell_link_text<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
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
            self.output.push_str(&candidate);
            if !self.text_binds(document, start)
                && super::util::label_text::reads_back_as_text(
                    document,
                    node,
                    &candidate,
                    &self.parse,
                    cell,
                    unwrap,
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
        node: NodeId,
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
        let mut fenced = false;
        if ordered {
            if self.bullet_last_used == Some(bullet) {
                bullet = bullet_other;
            }
        } else {
            let rule = self.options.check_rule()?;
            // The lists that directly follow this one each need a bullet other than the one
            // before, so a bullet is ruled out too where it leaves the next no bullet (#257).
            let next = self.next_bullets(document, node, rule);
            (bullet, fenced) = self.unordered_bullet(
                document,
                node,
                || flow_children(document, node),
                [bullet, bullet_other, rule],
                next,
            );
        }
        if fenced {
            self.fenced_lists.push(node);
        }
        self.bullet_current = Some(bullet);
        let position = self.position;
        self.frames.push(position);
        self.looseness.push((false, false));
        let result = self.container_flow(document, node);
        self.frames.pop();
        // A loose list shows that it is only by a blank line between its items or between the
        // blocks of one, and none can follow an HTML block of kinds 1–5 that no line closes.
        let (shown, lost) = self.looseness.pop().unwrap();
        let loose = matches!(
            document.node(node).unwrap().kind,
            EventKind::Start(Tag::List { tight: false, .. })
        );
        if loose && lost && !shown {
            self.no_spelling_of(node);
        }
        if fenced {
            self.fenced_lists.pop();
        }
        result?;
        self.bullet_last_used = Some(bullet);
        self.bullet_current = bullet_current;
        self.exit();
        Ok(())
    }

    /// The bullet that `node` is written with, an unordered list whose items are `items`, or an
    /// item written alone, which is `items` alone, and whether the code that starts its items is
    /// fenced, by one rule for both, so that no bullet makes an item's first line something else
    /// (#608). A bullet is ruled out where it would join the list written before, where it is
    /// the rule's character and an item starts with a rule, as `* ***`, where it would make a line
    /// of an item's code written indented a thematic break, as `*     **`, or the line it shares,
    /// with the markers before it there, as `- - -` of empty first items, or where it leaves the
    /// list after none of `next`, the bullets that one can take (`next_bullets`); the preferred
    /// one is tried first, then the one that alternates with it, then the third, with the code
    /// indented, and then fenced. An item written alone follows no list and comes before none, as
    /// neither is written, and shares its line with no marker. `preferred`, `bullet_other` and
    /// `rule` are the options' bullets and rule's character, which the caller has checked.
    fn unordered_bullet<S: AsRef<str>, I: Iterator<Item = NodeId>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
        items: impl Fn() -> I,
        [preferred, bullet_other, rule]: [char; 3],
        next: Option<u8>,
    ) -> (char, bool) {
        let (has_rule, mut lines) = self.marker_lines(document, items());
        // A first item that is empty or starts with a blank line leaves its marker last on the
        // line, which the markers before it there could make a thematic break with whichever
        // bullet they are, as `- - -` of empty first items, the outer lists having taken `-` in
        // `* a\n+ * -\n  * ---\n` under `bullet: '*'` and `rule: '*'`.
        if let Some(item) = items().next() {
            let position = self.position;
            if flow_children(document, item).next().is_none()
                || self.item_plan(document, item, position, 1).0.blank
            {
                lines.push((true, "", false));
            }
        }
        // The markers of the items this list starts, which are written but not yet followed
        // by their spaces, are on the line of the first item's marker too, from the innermost
        // quote's start where it starts on the line: a marker before it is outside the quote,
        // before its `>`, which is written after its content, and joins no thematic break in it.
        let from = self.output.rfind('\n').map_or(0, |index| index + 1);
        let from = from.max(self.quote_starts.last().copied().unwrap_or(0));
        let line = &self.output[from..];
        // Each bullet is ruled out where it would join the list before, make a line a thematic
        // break, or be the rule's character before an item that starts with a rule; the
        // preferred one is tried first, then the one that alternates with it, then the third.
        let excluded = |marker: char, code: bool| {
            breaks(marker, line, &lines, code)
                || self.bullet_last_used == Some(marker)
                || rule == marker && has_rule
        };
        let third = ['-', '*', '+']
            .iter()
            .copied()
            .find(|&marker| marker != preferred && marker != bullet_other)
            .unwrap_or(bullet_other);
        let order = [preferred, bullet_other, third];
        let choose = |code: bool| {
            order.iter().copied().find(|&marker| {
                !excluded(marker, code) && next.is_none_or(|next| next & !bit(marker) != 0)
            })
        };
        // Where every bullet is ruled out with the code indented, fence the code.
        let mut fenced = false;
        let chosen = choose(true).or_else(|| {
            let chosen = choose(false);
            fenced = chosen.is_some();
            chosen
        });
        let bullet = chosen.unwrap_or_else(|| {
            self.no_spelling_of(node);
            preferred
        });
        (bullet, fenced)
    }

    /// Whether the items `items` of a list have one that starts with a thematic break, and the
    /// first lines of the items that a bullet before them could make a thematic break: a line of
    /// code written indented, with whether it is in the first item.
    fn marker_lines<'d, S: AsRef<str>>(
        &self,
        document: &'d Document<S>,
        items: impl Iterator<Item = NodeId>,
    ) -> (bool, Vec<(bool, &'d str, bool)>) {
        let mut has_rule = false;
        let mut lines = Vec::new();
        // The content model holds only items in a list.
        for (index, child) in items.enumerate() {
            let Some(first) = flow_children(document, child).next() else {
                continue;
            };
            match &document.node(first).unwrap().kind {
                EventKind::Rule => has_rule = true,
                EventKind::CodeBlock { value, info, .. } => {
                    let value = trim_terminal_ending(value.resolve(document.source()).unwrap());
                    if format_code_as_indented(value, info.is_none(), self) {
                        let line = value.split('\n').next().unwrap_or_default();
                        lines.push((index == 0, line, true));
                    }
                }
                _ => {}
            }
        }
        (has_rule, lines)
    }

    /// The bullets that the unordered list after `list`, directly, can be written with, such
    /// that each list after it has one too, as a set of [`bit`]s, or `None` without one. The sets
    /// of a run of lists are worked out at its first list, last to first, and kept for the
    /// others, so each list is looked at once. A list written alone (`to_markdown_node`) has none:
    /// the lists after it are not written, so none can join it, as none before it can, and a
    /// write reads nothing outside what it writes (`design/linear-time.md`, #594).
    fn next_bullets<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        list: NodeId,
        rule: char,
    ) -> Option<u8> {
        if self.serialization_root == Some(list) {
            return None;
        }
        let unordered = |id: NodeId| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { start: None, .. })
            )
        };
        let next = |id: NodeId| {
            core::iter::successors(document.node(id).unwrap().next_sibling(), |&id| {
                document.node(id).unwrap().next_sibling()
            })
            .find(|&id| !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
            .filter(|&id| unordered(id))
        };
        let planned = self.bullet_plan.last().is_some_and(|&(id, _)| id == list);
        if planned {
            self.bullet_plan.pop();
        }
        let following = next(list)?;
        if !planned {
            // A run of lists starts here: each takes a bullet that leaves the next one one.
            let mut run = Vec::new();
            let mut current = Some(following);
            while let Some(id) = current {
                run.push(id);
                current = next(id);
            }
            let mut after = None;
            for &id in run.iter().rev() {
                let (has_rule, lines) = self.marker_lines(document, flow_children(document, id));
                let bullets = |code: bool| {
                    ['-', '*', '+']
                        .iter()
                        .copied()
                        .filter(|&marker| {
                            !breaks(marker, "", &lines, code)
                                && !(rule == marker && has_rule)
                                && after.is_none_or(|after: u8| after & !bit(marker) != 0)
                        })
                        .fold(0, |set, marker| set | bit(marker))
                };
                // A list that has no bullet with its code indented fences it.
                let mut set = bullets(true);
                if set == 0 {
                    set = bullets(false);
                }
                self.bullet_plan.push((id, set));
                after = Some(set);
            }
        }
        self.bullet_plan.last().map(|&(_, set)| set)
    }

    pub(super) fn list_item<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
    ) -> Result<(), Message> {
        let position = self.position;
        let mut bullet = self.bullet_current.unwrap_or(self.options.check_bullet()?);
        let prefix_start = self.output.len();
        let parent = document.node(node).unwrap().parent();
        let ordered = parent.is_some_and(|parent| {
            matches!(
                document.node(parent).unwrap().kind,
                EventKind::Start(Tag::List { start: Some(_), .. })
            )
        });
        // An item written alone, which no list writes, takes its bullet by the rule a list's
        // items take theirs by, from its own first line (#608). It never fences its code: `+`
        // makes no line a thematic break and is no rule's character, and no list written before
        // or after it rules a bullet out, so `+` is left with the code indented.
        if self.bullet_current.is_none() && !ordered {
            // Its options are checked as its list's would be.
            let markers = [
                bullet,
                self.options.check_bullet_other()?,
                self.options.check_rule()?,
            ];
            let fenced;
            (bullet, fenced) =
                self.unordered_bullet(document, node, || core::iter::once(node), markers, None);
            debug_assert!(
                !fenced,
                "an item written alone has a bullet with its code indented"
            );
        }
        let mut number = None;
        if let Some(parent) = parent {
            if let EventKind::Start(Tag::List {
                start: Some(start), ..
            }) = document.node(parent).unwrap().kind
            {
                if self.bullet_current.is_none() {
                    bullet = self.options.check_bullet_ordered()?;
                }
                let value = self.item_number(start, || {
                    self.index_stack.last().copied().unwrap_or_else(|| {
                        // A directly serialized item retains its position in the source list.
                        flow_children(document, parent)
                            .position(|id| id == node)
                            .expect("item belongs to its parent list")
                    })
                });
                write!(self.output, "{value}").expect("writing to a String cannot fail");
                number = Some(value);
            }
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
        node: NodeId,
        marker: usize,
    ) -> usize {
        let expand = match self.options.list_item_indent {
            IndentOptions::Mixed => {
                self.written_spread(document, node)
                    || document.node(node).unwrap().parent().is_some_and(|parent| {
                        matches!(
                            document.node(parent).unwrap().kind,
                            EventKind::Start(Tag::List { tight: false, .. })
                        )
                    })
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
        node: NodeId,
        position: Position,
        marker: usize,
    ) -> (ItemPlan, bool) {
        if !self.holds_html(document, node) {
            return (
                self.item_plans(document, node, position, marker).first(),
                true,
            );
        }
        match self.item_choice(document, node, position, marker, 0) {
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
    /// blank line. An empty item has a padding of one, which is not written, and one that starts
    /// with indented code a padding of one, before the code, which is written after it; one that
    /// starts with a fence takes any padding, the preferred first, but never starts with a blank
    /// line (#423). One that starts with an indented HTML block starts with a blank line so the
    /// padding does not consume the indentation. The first item of a list on the line after a paragraph or
    /// definition, in an item that records no spread, does not start with a blank line unless it
    /// must, as it would not interrupt them, nor a task item, whose checkbox is on its marker's line.
    pub(super) fn item_plans<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeId,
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
        let blank = item_starts_blank(document, node);
        match &document.node(first).unwrap().kind {
            EventKind::CodeBlock { .. } => {
                // Indented code that starts an item puts its content one column after the
                // marker, whatever the padding before the code, so it has a padding of one
                // (#277). A fence starts at the item's content, wherever its padding puts it,
                // so it takes any, as an HTML block after the item's list may need a wider
                // item, which a line indented as far as the narrow one's content would continue
                // (#423).
                if self.indented_code(document, node, false, None, first) {
                    plans(&mut result, &[1], false);
                } else {
                    plans(&mut result, &[preferred, 1, 2, 3, 4], false);
                }
                return result;
            }
            _ if !blank => plans(&mut result, &[preferred, 1, 2, 3, 4], false),
            _ => {}
        }
        // The first item of a list follows a paragraph or definition on the line before only in
        // an item that records no spread: outside lists, and in an item that records spread, the
        // two are joined by a blank line (`default_separator`), after which an item that starts
        // with one interrupts nothing (#490).
        let list = document.node(node).unwrap().parent();
        let after_text = list.and_then(|list| flow_children(document, list).next()) == Some(node)
            && position.before.is_some_and(|before| {
                matches!(
                    document.node(before).unwrap().kind,
                    EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
                )
            })
            && list
                .and_then(|list| document.node(list).unwrap().parent())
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
        node: NodeId,
    ) -> bool {
        let item = document.node(node).unwrap().parent();
        matches!(self.task_item, Some((written, paragraph))
            if Some(written) == item && paragraph == Some(node))
    }

    /// Whether `[text]` written for phrasing `node` before `after` reads as a task item's
    /// checkbox: `node` starts the paragraph that starts the item being written, which has no
    /// checkbox of its own written before it, and the parser reads `[text]` and the character after
    /// it as one (`task_checked`), as it does `[x]` before whitespace or the end of the paragraph.
    fn checkbox_at<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeId,
        text: &str,
        after: &str,
    ) -> bool {
        let paragraph = document.node(node).unwrap().parent();
        let item = paragraph.and_then(|paragraph| document.node(paragraph).unwrap().parent());
        self.parse.task_list_item
            && matches!(self.task_item, Some((written, None)) if Some(written) == item)
            && item.is_some_and(|item| flow_children(document, item).next() == paragraph)
            && paragraph.is_some_and(|paragraph| {
                matches!(
                    document.node(paragraph).unwrap().kind,
                    EventKind::Start(Tag::Paragraph)
                ) && document.node(paragraph).unwrap().first_child() == Some(node)
            })
            // A checkbox holds one character, which saves writing out most labels to ask.
            && text.len() == 1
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
        node: NodeId,
    ) -> Option<&'static str> {
        if !self.is_task_paragraph(document, node) {
            return None;
        }
        let item = document.node(node).unwrap().parent().unwrap();
        let checked = matches!(
            document.node(item).unwrap().kind,
            EventKind::Start(Tag::Item {
                checked: Some(true),
                ..
            })
        );
        Some(checkbox(checked))
    }

    pub(super) fn item_spread<S: AsRef<str>>(&self, document: &Document<S>, node: NodeId) -> bool {
        matches!(
            document.node(node).unwrap().kind,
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

/// The bit for bullet `marker` in a set of bullets.
fn bit(marker: char) -> u8 {
    match marker {
        '-' => 1,
        '*' => 2,
        _ => 4,
    }
}

/// Whether bullet `marker` would make one of `lines` a thematic break with it, where `line` is
/// what the first item's marker follows on its line, counting lines of code only where `code`.
/// A `+` makes none.
fn breaks(marker: char, line: &str, lines: &[(bool, &str, bool)], code: bool) -> bool {
    marker != '+'
        && lines.iter().any(|&(first, text, is_code)| {
            if is_code && !code {
                return false;
            }
            let mut count = 1;
            // A thematic break is read in any of the containers whose markers are on the line,
            // so the markers count back to the first that is not `marker`.
            let before = if first { line } else { "" };
            let before = before
                .char_indices()
                .rfind(|&(_, c)| c != marker && c != ' ' && c != '\t')
                .map_or(before, |(index, c)| &before[index + c.len_utf8()..]);
            before.chars().chain(text.chars()).all(|c| {
                count += usize::from(c == marker);
                c == marker || c == ' ' || c == '\t'
            }) && count >= 3
        })
}

// The paragraph that the checkbox of task item `item` is written before, its first block, and
// whether it is checked.
pub(super) fn item_task<S: AsRef<str>>(
    document: &Document<S>,
    item: NodeId,
) -> Option<(NodeId, bool)> {
    let EventKind::Start(Tag::Item {
        checked: Some(checked),
        ..
    }) = document.node(item).expect("task item node exists").kind
    else {
        return None;
    };
    // The checkbox starts the item's first block, which is a paragraph, as the parser reads it.
    let paragraph = flow_children(document, item).next()?;
    if !matches!(
        document
            .node(paragraph)
            .expect("task paragraph node exists")
            .kind,
        EventKind::Start(Tag::Paragraph { .. })
    ) {
        return None;
    }
    Some((paragraph, checked))
}

// Line endings in values are LF, and a CR is a character reference, so it is kept.
pub(crate) fn unwrap_soft_line_breaks(value: &str) -> Cow<'_, str> {
    if !value.contains('\n') {
        return Cow::Borrowed(value);
    }
    let mut result = String::with_capacity(value.len());
    let mut characters = value.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            '\n' => {
                while matches!(result.chars().next_back(), Some(' ' | '\t')) {
                    result.pop();
                }

                while characters
                    .peek()
                    .is_some_and(|next| matches!(*next, ' ' | '\t'))
                {
                    characters.next();
                }

                result.push(' ');
            }
            _ => result.push(character),
        }
    }

    Cow::Owned(result)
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

/// Escape each pipe after `start` that an even run of backslashes leaves splitting a table cell.
fn escape_table_pipes(output: &mut String, start: usize) {
    let mut position = start;
    while let Some(offset) = memchr::memchr(b'|', &output.as_bytes()[position..]) {
        let pipe = position + offset;
        let backslashes = output.as_bytes()[start..pipe]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count();
        if backslashes % 2 == 0 {
            output.insert(pipe, '\\');
            position = pipe + 2;
        } else {
            position = pipe + 1;
        }
    }
}

/// The first unit of written text `rest`, as `respell_link_text` spells it otherwise: an escape
/// or numeric character reference, as the character it gives, or a character, as itself, but
/// none for a control character other than a tab or line feed, which a reference to would read
/// otherwise. A line feed reads back from `&#10;` as the text that a soft break is read as. Other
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
    use super::unwrap_soft_line_breaks;
    use alloc::borrow::Cow;

    #[test]
    fn unwrapping_borrows_unchanged_text_and_keeps_non_line_whitespace() {
        for value in ["", "plain", " é\tα \u{a0}\0", "a\rb"] {
            assert!(
                matches!(unwrap_soft_line_breaks(value), Cow::Borrowed(actual) if actual == value)
            );
        }
        for (value, expected) in [
            ("a \t\n \tb", "a b"),
            ("\n\n", " "),
            ("\t\n \t\nb\t ", " b\t "),
            ("é\u{a0} \n \tα", "é\u{a0} α"),
            ("a\r\nb", "a\r b"),
            ("a\0\nb\0", "a\0 b\0"),
        ] {
            assert_eq!(unwrap_soft_line_breaks(value), expected);
        }
    }
}

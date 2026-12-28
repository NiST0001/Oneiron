use super::*;
use gpui_base::input::RopeExt;

// Only materialize lines touching the selection, including adjacent inline markers.
fn selected_lines(editor: &EditorState) -> (usize, String, Range<usize>) {
    let text = editor.text();
    let range = editor.selected_range();
    let first = text.offset_to_point(range.start);
    let last = text.offset_to_point(range.end);
    let base = range.start - first.column;
    let end = text.line_end_offset(last.row);
    (base, text.slice(base..end).to_string(), range.start - base..range.end - base)
}

impl CreationPanel {
    fn text_active_rich_index(&self, window: &Window, cx: &App) -> Option<usize> {
        let doc = self.text.rich.as_ref()?;
        let focused = window.focused(cx);
        if let Some(focused) = focused
            && let Some(index) = doc.blocks.iter().position(|block| block.editor.focus_handle(cx) == focused)
        { return Some(index); }
        doc.active.and_then(|id| doc.blocks.iter().position(|block| block.id == id))
            .or_else(|| (!doc.blocks.is_empty()).then_some(0))
    }

    pub(in crate::creation::text) fn text_toolbar_state(&self, window: &Window, cx: &App) -> ToolState {
        let mut state = ToolState::default();
        if self.text.mode == Mode::Code {
            let Some(editor) = &self.text.editor else { return state; };
            let editor = editor.read(cx);
            let (_, value, selection) = selected_lines(editor);
            let before = &value[..selection.start];
            let line = value.split('\n').next().unwrap_or_default();
            match code_block_prefix(line).1 {
                BlockKind::Heading(level) => state.heading = Some(level),
                BlockKind::Quote => state.quote = true,
                BlockKind::Bullet { .. } => state.bullet = true,
                BlockKind::Ordered { .. } => state.ordered = true,
                _ => {}
            }
            let selected = &value[selection.clone()];
            let after = &value[selection.end..];
            state.bold = marker_around(selected, before, after, "**", "**");
            state.italic = marker_around(selected, before, after, "*", "*")
                && !marker_around(selected, before, after, "**", "**");
            state.strike = marker_around(selected, before, after, "~~", "~~");
            state.code = marker_around(selected, before, after, "`", "`");
            state.underline = marker_around(selected, before, after, "<u>", "</u>");
            state.color = color_around(selected, before, after);
            return state;
        }
        let Some(doc) = &self.text.rich else { return state; };
        let Some(index) = self.text_active_rich_index(window, cx) else { return state; };
        let block = &doc.blocks[index];
        match block.kind {
            BlockKind::Heading(level) => state.heading = Some(level),
            BlockKind::Quote => state.quote = true,
            BlockKind::Bullet { .. } => state.bullet = true,
            BlockKind::Ordered { .. } => state.ordered = true,
            _ => {}
        }
        let selection = block.editor.read(cx).selected_range();
        let ranges = block.styles.ranges(cx);
        let active = |list: &[Range<usize>]| if selection.is_empty() {
            list.iter().any(|range| range.start <= selection.start && selection.start < range.end)
        } else { range_covered(list, &selection) };
        state.bold = active(&ranges.bold);
        state.italic = active(&ranges.italic);
        state.underline = active(&ranges.underline);
        state.strike = active(&ranges.strike);
        state.code = active(&ranges.code);
        state.color = ranges.colors.iter().find_map(|(color, list)| active(list).then_some(*color));
        state
    }

    pub(in crate::creation::text) fn text_apply_format(&mut self, action: FormatAction, window: &mut Window,
        cx: &mut Context<Self>) {
        if !self.ready() { return; }
        if self.text.mode == Mode::Render && self.text.rich.is_some() {
            self.text_rich_format(action, window, cx);
        } else {
            self.text_code_format(action, window, cx);
        }
    }

    fn text_rich_format(&mut self, action: FormatAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.rich.is_none() { return; }
        let Some(index) = self.text_active_rich_index(window, cx) else { return; };
        let palette = self.palette;
        {
            let Some(doc) = self.text.rich.as_mut() else { return; };
            let id = doc.blocks[index].id;
            doc.active = Some(id);
            let block = &mut doc.blocks[index];
            match action {
                FormatAction::Paragraph | FormatAction::Heading(_) | FormatAction::Quote
                | FormatAction::Bullet | FormatAction::Ordered => {
                    let target = block_kind_for(action);
                    block.kind = if same_format(&block.kind, &target) { BlockKind::Paragraph } else { target };
                }
                FormatAction::Clear => {
                    block.kind = BlockKind::Paragraph;
                    let range = block.editor.read(cx).selected_range();
                    block.styles.subtract((!range.is_empty()).then_some(&range), cx);
                }
                inline => {
                    let mut range = block.editor.read(cx).selected_range();
                    if range.is_empty() {
                        let placeholder = crate::i18n::tr("文字");
                        block.editor.update(cx, |state, cx| {
                            state.replace_ranges([(range.clone(), placeholder)], window, cx);
                            range.end += placeholder.len();
                            state.set_selected_range(range.clone(), cx);
                        });
                    }
                    if let FormatAction::Color(color) = inline {
                        block.styles.set_color(color, range, &block.editor, cx);
                    } else {
                        block.styles.toggle(inline, range, palette, cx);
                    }
                }
            }
            let focus = block.editor.focus_handle(cx);
            window.focus(&focus, cx);
        }
        self.text_sync_rich_source(Some(index), cx);
        cx.notify();
    }

    fn text_code_format(&mut self, action: FormatAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.text.editor.clone() else { return; };
        let state = editor.read(cx);
        let (base, text, selection) = selected_lines(state);
        let reversed = state.cursor() == base + selection.start && !selection.is_empty();
        let (edits, range) = markdown_edits(&text, selection, action);
        if !edits.is_empty() || format_is_inline(action) {
            editor.update(cx, |state, cx| {
                // One atomic undo step, with every offset measured before the edit.
                state.replace_ranges(edits.into_iter().map(|(r, s)| (base + r.start..base + r.end, s)), window, cx);
                state.set_selected_range_with_direction(base + range.start..base + range.end, reversed, cx);
            });
            let focus = editor.focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
    }
}

fn block_kind_for(action: FormatAction) -> BlockKind {
    match action {
        FormatAction::Heading(level) => BlockKind::Heading(level.clamp(1, 6)),
        FormatAction::Quote => BlockKind::Quote,
        FormatAction::Bullet => BlockKind::Bullet { indent: 0 },
        FormatAction::Ordered => BlockKind::Ordered { indent: 0, number: 1 },
        _ => BlockKind::Paragraph,
    }
}

fn format_is_inline(action: FormatAction) -> bool {
    matches!(action, FormatAction::Bold | FormatAction::Italic | FormatAction::Underline
        | FormatAction::Strike | FormatAction::InlineCode | FormatAction::Color(_))
}

fn marker_around(selected: &str, before: &str, after: &str, open: &str, close: &str) -> bool {
    if !selected.is_empty() && selected.starts_with(open) && selected.ends_with(close)
        && selected.len() >= open.len() + close.len() { return true; }
    before.ends_with(open) && after.starts_with(close)
}

fn color_around(selected: &str, before: &str, after: &str) -> Option<u32> {
    if !selected.is_empty() && selected.starts_with("<span") && selected.ends_with("</span>") {
        if let Some((_, color)) = color_open(selected) { return Some(color); }
    }
    if after.starts_with("</span>") {
        if let Some(open_at) = before.rfind("<span") {
            let candidate = &before[open_at..];
            if let Some((_, color)) = color_open(candidate)
                && let Some(end) = candidate.find('>')
                && candidate[end + 1..].is_empty()
            { return Some(color); }
        }
    }
    None
}

fn same_format(current: &BlockKind, target: &BlockKind) -> bool {
    match (current, target) {
        (BlockKind::Heading(a), BlockKind::Heading(b)) => a == b,
        (BlockKind::Quote, BlockKind::Quote)
        | (BlockKind::Bullet { .. }, BlockKind::Bullet { .. })
        | (BlockKind::Ordered { .. }, BlockKind::Ordered { .. }) => true,
        _ => false,
    }
}

type MarkdownEdits = (Vec<(Range<usize>, String)>, Range<usize>);

fn markdown_edits(text: &str, selection: Range<usize>, action: FormatAction) -> MarkdownEdits {
    match action {
        FormatAction::Bold => wrap_selection(text, selection, "**", "**", crate::i18n::tr("文字")),
        FormatAction::Italic => wrap_selection(text, selection, "*", "*", crate::i18n::tr("文字")),
        FormatAction::Underline => wrap_selection(text, selection, "<u>", "</u>", crate::i18n::tr("文字")),
        FormatAction::Strike => wrap_selection(text, selection, "~~", "~~", crate::i18n::tr("文字")),
        FormatAction::InlineCode => wrap_selection(text, selection, "`", "`", crate::i18n::tr("代码")),
        FormatAction::Color(Some(color)) => {
            let open = format!("<span style=\"color: #{color:06x}\">");
            wrap_selection(text, selection, &open, "</span>", crate::i18n::tr("文字"))
        }
        FormatAction::Color(None) => remove_color_around(text, selection),
        FormatAction::Clear => {
            let selected = &text[selection.clone()];
            let plain = parse_inline(selected).text;
            if plain == selected { return (vec![], selection); }
            let range = selection.start..selection.start + plain.len();
            (vec![(selection, plain)], range)
        }
        _ => block_edits(text, selection, action),
    }
}

fn wrap_selection(text: &str, selection: Range<usize>, open: &str, close: &str, placeholder: &str)
    -> MarkdownEdits {
    let before = &text[..selection.start];
    let selected = &text[selection.clone()];
    let after = &text[selection.end..];
    if selection.is_empty() {
        let inserted = format!("{open}{placeholder}{close}");
        let start = selection.start + open.len();
        return (vec![(selection, inserted)], start..start + placeholder.len());
    }
    let single_star = open == "*" && close == "*";
    let selected_wrapped = if single_star {
        selected.starts_with('*') && !selected.starts_with("**")
            && selected.ends_with('*') && !selected.ends_with("**")
            && selected.len() >= 2
    } else {
        selected.starts_with(open) && selected.ends_with(close)
            && selected.len() >= open.len() + close.len()
    };
    if selected_wrapped {
        return unwrap_markers(selection, open.len(), close.len());
    }
    let before_wrapped = if single_star {
        before.ends_with('*') && !before.ends_with("**")
    } else {
        before.ends_with(open)
    };
    let after_wrapped = if single_star {
        after.starts_with('*') && !after.starts_with("**")
    } else {
        after.starts_with(close)
    };
    if before_wrapped && after_wrapped {
        return unwrap_markers(selection.start - open.len()..selection.end + close.len(), open.len(), close.len());
    }
    let start = selection.start + open.len();
    (vec![(selection.start..selection.start, open.into()), (selection.end..selection.end, close.into())],
        start..start + selected.len())
}

fn unwrap_markers(full: Range<usize>, open: usize, close: usize) -> MarkdownEdits {
    (vec![(full.start..full.start + open, String::new()), (full.end - close..full.end, String::new())],
        full.start..full.end - open - close)
}

fn remove_color_around(text: &str, selection: Range<usize>) -> MarkdownEdits {
    let selected = &text[selection.clone()];
    if let Some((tag_len, _)) = color_open(selected)
        && selected.ends_with("</span>")
        && !selected[tag_len..selected.len() - "</span>".len()].contains("</span>")
    {
        return unwrap_markers(selection, tag_len, "</span>".len());
    }
    let before = &text[..selection.start];
    if text[selection.end..].starts_with("</span>")
        && let Some(start) = before.rfind("<span")
        && let Some((len, _)) = color_open(&before[start..])
        && start + len == selection.start
    {
        return unwrap_markers(start..selection.end + "</span>".len(), len, "</span>".len());
    }
    (vec![], selection)
}

fn block_edits(text: &str, selection: Range<usize>, action: FormatAction) -> MarkdownEdits {
    let target = block_kind_for(action);
    let first = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    // A selection ending at the next line's start excludes that line.
    let last = if !selection.is_empty() && text[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        selection.end + text[selection.end..].find('\n').unwrap_or(text.len() - selection.end)
    };
    let lines = text[first..last].split('\n');
    let remove = lines.clone().all(|line| same_format(&code_block_prefix(line).1, &target));
    let mut edits = Vec::new();
    let mut range = selection.clone();
    let mut start = first;
    for (i, line) in lines.enumerate() {
        let (mut len, current) = code_block_prefix(line);
        let indent = &line[..line.len() - line.trim_start_matches(' ').len()];
        let prefix = match &target {
            _ if remove => String::new(),
            _ if same_format(&current, &target) => line[..len].to_owned(),
            BlockKind::Heading(level) => format!("{} ", "#".repeat(*level as usize)),
            BlockKind::Quote => "> ".to_owned(),
            BlockKind::Bullet { .. } | BlockKind::Ordered { .. } => {
                len = len.max(indent.len());
                if action == FormatAction::Bullet { format!("{indent}- ") }
                else { format!("{indent}{}. ", i + 1) }
            }
            _ => String::new(),
        };
        if line[..len] != prefix {
            if i == 0 {
                let local = selection.start - start;
                range.start = start + if !selection.is_empty() && local <= len {
                    local.min(prefix.len())
                } else { prefix.len() + local.saturating_sub(len) };
            }
            range.end = range.end - len.min(selection.end - start) + prefix.len();
            edits.push((start..start + len, prefix));
        }
        start += line.len() + 1;
    }
    (edits, range)
}

#[cfg(test)]
pub(super) fn format_code_markdown(text: &str, selection: Range<usize>, action: FormatAction) -> (String, Range<usize>) {
    let (edits, range) = markdown_edits(text, selection, action);
    let mut result = text.to_owned();
    for (span, replacement) in edits.into_iter().rev() { result.replace_range(span, &replacement); }
    (result, range)
}

#[test]
fn only_markers_and_selected_line_prefixes_change() {
    let (edits, range) = markdown_edits("甲乙丙", 3..6, FormatAction::Bold);
    assert_eq!(edits, vec![(3..3, "**".into()), (6..6, "**".into())]);
    assert_eq!(range, 5..8);
    let (text, range) = format_code_markdown("甲\n  乙\n丙", 0..10, FormatAction::Ordered);
    assert_eq!(text, "1. 甲\n  2. 乙\n丙");
    assert_eq!(&text[range.clone()], "1. 甲\n  2. 乙\n");
    let (text, range) = format_code_markdown(&text, range, FormatAction::Ordered);
    assert_eq!((text.as_str(), range), ("甲\n乙\n丙", 0..8));
}

use super::*;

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
            let value = editor.value();
            let selection = editor.selected_range();
            let before = &value[..selection.start.min(value.len())];
            let line_start = before.rfind('\n').map_or(0, |at| at + 1);
            let line_end = value[selection.start.min(value.len())..].find('\n')
                .map_or(value.len(), |at| selection.start.min(value.len()) + at);
            let line = &value[line_start..line_end];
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
                        block.editor.update(cx, |state, cx| state.replace(placeholder, window, cx));
                        let end = block.editor.read(cx).selected_range().end;
                        let start = end.saturating_sub(placeholder.len());
                        range = start..end;
                        block.editor.update(cx, |state, cx| state.set_selected_range(range.clone(), cx));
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
        self.text_sync_rich_source(Some(index), window, cx);
        cx.notify();
    }

    fn text_code_format(&mut self, action: FormatAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.text.editor.clone() else { return; };
        let (text, selection) = {
            let state = editor.read(cx);
            (state.value().to_string(), state.selected_range())
        };
        let (next, range) = format_code_markdown(&text, selection, action);
        if next != text || format_is_inline(action) {
            editor.update(cx, |state, cx| {
                state.replace_all(next.clone(), window, cx);
                state.set_selected_range(range.clone(), cx);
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
        let tail = &before[before.len().saturating_sub(80)..];
        if let Some(open_at) = tail.rfind("<span") {
            let candidate = &tail[open_at..];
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

fn code_format_inline(text: &str, selection: Range<usize>, action: FormatAction) -> (String, Range<usize>) {
    let selection = selection.start.min(text.len())..selection.end.min(text.len());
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
            if selection.is_empty() { return (text.to_owned(), selection); }
            let plain = parse_inline(&text[selection.clone()]).text;
            let end = selection.start + plain.len();
            (format!("{}{}{}", &text[..selection.start], plain, &text[selection.end..]), selection.start..end)
        }
        _ => (text.to_owned(), selection),
    }
}

fn wrap_selection(text: &str, selection: Range<usize>, open: &str, close: &str, placeholder: &str)
    -> (String, Range<usize>) {
    let before = &text[..selection.start];
    let selected = &text[selection.clone()];
    let after = &text[selection.end..];
    if selection.is_empty() {
        let inserted = format!("{open}{placeholder}{close}");
        let start = selection.start + open.len();
        return (format!("{before}{inserted}{after}"), start..start + placeholder.len());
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
        let inner = &selected[open.len()..selected.len() - close.len()];
        let end = selection.start + inner.len();
        return (format!("{before}{inner}{after}"), selection.start..end);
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
        let new_before = &before[..before.len() - open.len()];
        let new_after = &after[close.len()..];
        let start = selection.start - open.len();
        let end = start + selected.len();
        return (format!("{new_before}{selected}{new_after}"), start..end);
    }
    let wrapped = format!("{open}{selected}{close}");
    let start = selection.start + open.len();
    let end = start + selected.len();
    (format!("{before}{wrapped}{after}"), start..end)
}

fn remove_color_around(text: &str, selection: Range<usize>) -> (String, Range<usize>) {
    let selected = &text[selection.clone()];
    if let Some((tag_len, _)) = color_open(selected)
        && selected.ends_with("</span>")
        && !selected[tag_len..selected.len() - "</span>".len()].contains("</span>")
    {
        let inner = &selected[tag_len..selected.len() - "</span>".len()];
        return (format!("{}{}{}", &text[..selection.start], inner, &text[selection.end..]),
            selection.start..selection.start + inner.len());
    }
    (text.to_owned(), selection)
}

pub(super) fn format_code_markdown(text: &str, selection: Range<usize>, action: FormatAction) -> (String, Range<usize>) {
    if format_is_inline(action) {
        return code_format_inline(text, selection, action);
    }
    if action == FormatAction::Clear {
        return code_format_inline(text, selection, FormatAction::Clear);
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let line_ranges = line_byte_ranges(text);
    let selected_line = line_ranges.iter().position(|line|
        selection.start >= line.start && selection.start <= line.end).unwrap_or(0);
    let (prefix_len, current) = code_block_prefix(lines[selected_line]);
    let target = block_kind_for(action);
    let same = same_format(&current, &target);
    let indent = lines[selected_line].chars().take_while(|ch| *ch == ' ').collect::<String>();
    let new_prefix = if same {
        String::new()
    } else {
        match &target {
            BlockKind::Heading(level) => format!("{} ", "#".repeat(*level as usize)),
            BlockKind::Quote => "> ".to_owned(),
            BlockKind::Bullet { .. } => format!("{indent}- "),
            BlockKind::Ordered { .. } => format!("{indent}1. "),
            _ => String::new(),
        }
    };
    let line_start = line_ranges[selected_line].start;
    let new_line = format!("{new_prefix}{}", &lines[selected_line][prefix_len..]);
    let mut out_lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    let delta = new_line.len() as isize - lines[selected_line].len() as isize;
    out_lines[selected_line] = new_line;
    let cursor = selection.start;
    let new_cursor = if cursor <= line_start + prefix_len {
        let local = cursor.saturating_sub(line_start).min(new_prefix.len());
        line_start + local
    } else {
        (cursor as isize + delta).max(0) as usize
    };
    let new_selection = if selection.is_empty() && selection.start <= line_start + prefix_len {
        let at = line_start + new_prefix.len();
        at..at
    } else {
        let end = (selection.end as isize + if selection.end > line_start + prefix_len { delta } else { 0 }).max(0) as usize;
        new_cursor..end
    };
    (out_lines.join("\n"), new_selection)
}

fn line_byte_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            ranges.push(start..index);
            start = index + 1;
        }
    }
    ranges.push(start..text.len());
    ranges
}

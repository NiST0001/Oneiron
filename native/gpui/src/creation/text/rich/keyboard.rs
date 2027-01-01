use super::*;
use gpui_base::input::{Rope, RopeExt};

fn split_block(value: &Rope, selection: Range<usize>, ranges: &InlineRanges)
    -> (Range<usize>, InlineRanges, ParsedInline) {
    let (left, right) = split_ranges(ranges, selection.start, selection.end);
    let text = value.slice(selection.end..).to_string();
    (selection.start..value.len(), left, ParsedInline { text, ranges: right })
}

impl CreationPanel {
    pub(super) fn text_rich_focus_index(&mut self, index: usize, offset: usize, window: &mut Window,
        cx: &mut Context<Self>) {
        let Some(doc) = self.text.rich.as_mut() else { return; };
        let Some(block) = doc.blocks.get(index) else { return; };
        let len = block.editor.read(cx).text().len();
        let position = offset.min(len);
        doc.active = Some(block.id);
        let editor = block.editor.clone();
        editor.update(cx, |state, cx| state.set_selected_range(position..position, cx));
        let focus = editor.focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn text_rich_insert_after(&mut self, index: usize, kind: BlockKind, text: String,
        ranges: InlineRanges, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.text.rich.as_mut() else { return; };
        let source = block_source(&kind, &text, &ranges);
        let block = doc.make_block(ParsedBlock {
            kind, source, inline: ParsedInline { text, ranges },
        }, window, cx);
        let at = index + 1;
        doc.active = Some(block.id);
        let focus = block.editor.focus_handle(cx);
        doc.source_len += 1 + block.source.len();
        doc.blocks.insert(at, block);
        window.focus(&focus, cx);
    }

    pub(in crate::creation::text) fn text_rich_key(&mut self, id: u64, event: &KeyDownEvent,
        window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.text.mode != Mode::Render || !self.ready() { return false; }
        let Some(index) = self.text.rich.as_ref().and_then(|doc|
            doc.blocks.iter().position(|block| block.id == id)) else { return false; };
        let Some(editor) = self.text.rich.as_ref().map(|doc| doc.blocks[index].editor.clone()) else { return false; };
        let composing = editor.update(cx, |state, cx| state.marked_text_range(window, cx).is_some());
        if composing { return false; }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let primary = mods.control || mods.platform;
        let plain = !primary && !mods.alt;
        let (value, selection) = {
            let state = editor.read(cx);
            (state.text().clone(), state.selected_range())
        };
        let cursor = selection.start;
        if key == "enter" && primary {
            let kind = self.text.rich.as_ref().map(|doc| doc.blocks[index].kind.clone())
                .unwrap_or(BlockKind::Paragraph);
            let next_kind = if matches!(kind, BlockKind::Bullet { .. } | BlockKind::Ordered { .. } | BlockKind::Quote) {
                kind
            } else { BlockKind::Paragraph };
            self.text_rich_insert_after(index, next_kind, String::new(), InlineRanges::default(), window, cx);
            self.text_sync_rich_source(None, cx);
            cx.notify();
            return true;
        }
        if key == "enter" && plain {
            let kind = match self.text.rich.as_ref().map(|doc| doc.blocks[index].kind.clone()) {
                Some(BlockKind::Code { .. }) => return false,
                Some(kind) => kind,
                None => return false,
            };
            if value.len() == 0 && !matches!(kind, BlockKind::Paragraph) {
                if let Some(doc) = self.text.rich.as_mut() {
                    doc.blocks[index].kind = BlockKind::Paragraph;
                }
                self.text_sync_rich_source(Some(index), cx);
                cx.notify();
                return true;
            }
            let next_kind = match &kind {
                BlockKind::Heading(_) => BlockKind::Paragraph,
                BlockKind::Bullet { indent } => BlockKind::Bullet { indent: *indent },
                BlockKind::Ordered { indent, number } => BlockKind::Ordered { indent: *indent, number: number.saturating_add(1) },
                BlockKind::Quote => BlockKind::Quote,
                _ => BlockKind::Paragraph,
            };
            let palette = self.palette;
            let Some(doc) = self.text.rich.as_mut() else { return false; };
            let block = &mut doc.blocks[index];
            let (tail, left, right) = split_block(&value, selection, &block.styles.ranges(cx));
            let changed = (!tail.is_empty()).then_some(index);
            if changed.is_some() {
                block.editor.update(cx, |state, cx| state.replace_ranges([(tail, "")], window, cx));
                block.reset_inline(&left, palette, cx);
            }
            self.text_rich_insert_after(index, next_kind, right.text, right.ranges, window, cx);
            self.text_sync_rich_source(changed, cx);
            cx.notify();
            return true;
        }
        let back = key == "backspace" && cursor == 0 && index > 0;
        let forward = key == "delete" && cursor == value.len()
            && self.text.rich.as_ref().is_some_and(|doc| index + 1 < doc.blocks.len());
        if plain && selection.is_empty() && (back || forward) {
            let Some(doc) = self.text.rich.as_mut() else { return false; };
            let left = if back { index - 1 } else { index };
            let right = left + 1;
            let offset = doc.blocks[left].editor.read(cx).text().len();
            let changed = if value.len() == 0 {
                doc.source_len -= doc.blocks.remove(index).source.len() + 1;
                None
            } else {
                let other = if back { left } else { right };
                if matches!(doc.blocks[other].kind, BlockKind::Code { .. }) { return false; }
                let next = doc.blocks.remove(right);
                doc.source_len -= next.source.len() + 1;
                let block = &mut doc.blocks[left];
                let ranges = append_ranges(&block.styles.ranges(cx), &next.styles.ranges(cx), offset);
                let suffix = next.editor.read(cx).value();
                if suffix.is_empty() { None } else {
                    block.editor.update(cx, |state, cx| state.replace_ranges([(offset..offset, suffix)], window, cx));
                    block.reset_inline(&ranges, self.palette, cx);
                    Some(left)
                }
            };
            self.text_rich_focus_index(left, offset, window, cx);
            self.text_sync_rich_source(changed, cx);
            cx.notify();
            return true;
        }
        if plain && index > 0 && ((key == "up" && value.offset_to_point(cursor).row == 0)
            || (key == "left" && selection.is_empty() && cursor == 0)) {
            let prev_len = self.text.rich.as_ref().and_then(|doc| doc.blocks.get(index - 1))
                .map(|block| block.editor.read(cx).text().len()).unwrap_or(0);
            self.text_rich_focus_index(index - 1, prev_len, window, cx);
            return true;
        }
        if plain && ((key == "down" && value.offset_to_point(cursor).row + 1 == value.lines_len())
            || (key == "right" && selection.is_empty() && cursor == value.len()))
            && self.text.rich.as_ref().is_some_and(|doc| index + 1 < doc.blocks.len())
        {
            self.text_rich_focus_index(index + 1, 0, window, cx);
            return true;
        }
        false
    }
}

#[test]
fn split_removes_only_the_tail_and_rebases_styles_after_the_selection() {
    let value = Rope::from("甲🙂乙");
    let ranges = InlineRanges { bold: vec![0..10], ..Default::default() };
    let (tail, left, right) = split_block(&value, 3..7, &ranges);
    assert_eq!(tail, 3..10);
    assert_eq!(right.text, "乙");
    assert_eq!(append_ranges(&left, &right.ranges, tail.start).bold, vec![0..6]);
}

//! Structured Markdown editing for the rendered writing mode.
use super::editor::text_editor_style;
use super::*;
use gpui::{
    Entity, FontWeight, HighlightStyle, KeyDownEvent, SharedString, StrikethroughStyle,
    Subscription, UnderlineStyle,
};
use gpui_base::input::{
    Editor, EditorState, InputAccessibility, InputEvent, TextDecoration, TextDecorationCollection,
};
use std::collections::BTreeMap;
use std::ops::Range;

mod formatting;
mod keyboard;
mod markdown;
mod styles;
mod view;
#[cfg(test)]
mod tests;

use markdown::*;
use styles::*;

pub(super) const TEXT_COLORS: [(u32, &str); 6] = [
    (0xff8a16, "橙色"), (0xff5a5f, "红色"), (0xf2c94c, "黄色"),
    (0x5ad18f, "绿色"), (0x56a8ff, "蓝色"), (0xb58cff, "紫色"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum BlockKind {
    Paragraph,
    Heading(u8),
    Quote,
    Bullet { indent: usize },
    Ordered { indent: usize, number: u32 },
    Code { lang: String },
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct InlineRanges {
    pub(super) bold: Vec<Range<usize>>,
    pub(super) italic: Vec<Range<usize>>,
    pub(super) underline: Vec<Range<usize>>,
    pub(super) strike: Vec<Range<usize>>,
    pub(super) code: Vec<Range<usize>>,
    pub(super) colors: BTreeMap<u32, Vec<Range<usize>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FormatAction {
    Paragraph,
    Heading(u8),
    Bold,
    Italic,
    Underline,
    Strike,
    InlineCode,
    Quote,
    Bullet,
    Ordered,
    Color(Option<u32>),
    Clear,
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct ToolState {
    pub(super) heading: Option<u8>,
    pub(super) quote: bool,
    pub(super) bullet: bool,
    pub(super) ordered: bool,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strike: bool,
    pub(super) code: bool,
    pub(super) color: Option<u32>,
}

pub(in crate::creation) struct RichDoc {
    pub(super) loaded: String,
    pub(super) palette: NativePalette,
    blocks: Vec<RichBlock>,
    source_len: usize,
    pub(super) active: Option<u64>,
    pub(super) next_id: u64,
}

struct RichBlock {
    pub(super) id: u64,
    pub(super) kind: BlockKind,
    pub(super) editor: Entity<EditorState>,
    styles: InlineStyles,
    rows: usize,
    // Preserve the exact spelling of untouched Markdown (including fence and list markers).
    source: String,
    lines: Vec<outline::Line>,
    _subscription: Subscription,
}

fn new_rich_editor(text: &str, palette: NativePalette, label: SharedString, window: &mut Window,
    cx: &mut Context<CreationPanel>) -> Entity<EditorState> {
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .line_number(false)
            .folding(false)
            .auto_close(false)
            .smart_indent(false)
            .indent_guides(false)
            .searchable(false)
            .soft_wrap(true)
            // A block is exactly as tall as its rows: the wheel belongs to the
            // surrounding reading viewport, never to one block's own text.
            .scroll_beyond_last_line(Some(0))
            .default_value(SharedString::from(text.to_owned()));
        state.set_editor_style(text_editor_style(palette));
        state.set_accessibility(InputAccessibility::new(Some(gpui::Role::TextInput))
            .with_label(Some(label)));
        state
    })
}

pub(super) const READING_COLUMN: f32 = 820.;

fn block_source(kind: &BlockKind, text: &str, ranges: &InlineRanges) -> String {
    match kind {
        BlockKind::Code { lang } => {
            let fence = backticks(text, 3);
            if text.is_empty() { format!("{fence}{lang}\n{fence}") }
            else { format!("{fence}{lang}\n{text}\n{fence}") }
        }
        _ => serialize_block_line(kind, &serialize_inline(text, ranges)),
    }
}

// One UTF-8 edit when returning to code mode, preserving the editor's undo history.
fn source_edit<'a>(old: &str, new: &'a str) -> Option<(Range<usize>, &'a str)> {
    let prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    if prefix == old.len() && prefix == new.len() { return None; }
    let start = old.floor_char_boundary(prefix);
    let suffix = old[start..].bytes().rev().zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b).count();
    let end = old.ceil_char_boundary(old.len() - suffix);
    Some((start..end, &new[start..new.len() - (old.len() - end)]))
}

impl RichBlock {
    // Code editors omit the opening fence. Resolve whole lines so Markdown
    // prefixes and UTF-8 widths never become offsets in the other editor.
    fn source_line_start(&self, cx: &App) -> Option<usize> {
        let state = self.editor.read(cx);
        let code = matches!(self.kind, BlockKind::Code { .. });
        if code && state.text().len() == 0 { return None; }
        let row = state.text().offset_to_point(state.selected_range().start).row + usize::from(code);
        if row == 0 { return Some(0); }
        self.source.match_indices('\n').nth(row - 1).map(|(at, _)| at + 1)
    }

    fn editor_line_start(&self, source_offset: usize, cx: &App) -> usize {
        let row = self.source[..source_offset].bytes().filter(|&b| b == b'\n').count();
        let skip = usize::from(matches!(self.kind, BlockKind::Code { .. }));
        self.editor.read(cx).text().line_start_offset(row.saturating_sub(skip))
    }
}

impl RichDoc {
    pub(super) fn preceding_lines(&self, index: usize) -> usize {
        self.blocks[..index].iter().map(|b| b.lines.len()).sum::<usize>()
            + usize::from(matches!(self.blocks[index].kind, BlockKind::Code { .. }))
    }

    pub(super) fn active_source_offset(&self, cx: &App) -> Option<usize> {
        let active = self.active?;
        let mut offset = 0;
        for block in &self.blocks {
            if block.id == active { return Some(offset + block.source_line_start(cx)?); }
            offset += block.source.len() + 1;
        }
        None
    }

    pub(super) fn source(&self) -> String {
        let mut source = String::with_capacity(self.source_len);
        for (index, block) in self.blocks.iter().enumerate() {
            if index > 0 { source.push('\n'); }
            source.push_str(&block.source);
        }
        source
    }

    fn matches_source(&self, mut saved: &str) -> bool {
        if saved.len() != self.source_len { return false; }
        for (index, block) in self.blocks.iter().enumerate() {
            if index > 0 {
                let Some(rest) = saved.strip_prefix('\n') else { return false; };
                saved = rest;
            }
            let Some(rest) = saved.strip_prefix(block.source.as_str()) else { return false; };
            saved = rest;
        }
        saved.is_empty()
    }

    fn make_block(&mut self, block: ParsedBlock, window: &mut Window, cx: &mut Context<CreationPanel>) -> RichBlock {
        let id = self.next_id;
        self.next_id += 1;
        let label = crate::tr_format!("文本第 {id} 段", "Text block {id}").into();
        let editor = new_rich_editor(&block.inline.text, self.palette, label, window, cx);
        let styles = InlineStyles::new(&editor, &block.inline.ranges, self.palette, cx);
        let subscription = cx.subscribe(&editor, move |this, editor, event, cx| {
            this.text_rich_events(id, &editor, event, cx);
        });
        CreationPanel::watch_mentions("text.rich", &editor, window, cx);
        let lines = outline::lines(&block.source).collect();
        RichBlock { id, kind: block.kind, editor, styles, rows: 1, lines,
            source: block.source, _subscription: subscription }
    }
}

impl CreationPanel {
    pub(super) fn rich_motion_target(&self, mut index: usize, mut row: usize, lines: isize, cx: &App)
        -> (usize, usize, Entity<EditorState>) {
        let blocks = &self.text.rich.as_ref().unwrap().blocks;
        let count = |i: usize| blocks[i].editor.read(cx).display_map().display_row_count().max(1);
        let mut remaining = lines.unsigned_abs();
        while remaining > 0 {
            let edge = if lines < 0 { row } else { count(index).saturating_sub(row + 1) };
            let step = remaining.min(edge);
            row = if lines < 0 { row - step } else { row + step };
            remaining -= step;
            if remaining == 0 { break; }
            if lines < 0 && index > 0 {
                index -= 1;
                row = count(index) - 1;
            } else if lines > 0 && index + 1 < blocks.len() {
                index += 1;
                row = 0;
            } else { break; }
            remaining -= 1;
        }
        (index, row, blocks[index].editor.clone())
    }

    pub(in crate::creation) fn active_rich_editor(&self) -> Option<(usize, &Entity<EditorState>)> {
        let doc = self.text.rich.as_ref()?;
        let active = doc.active?;
        doc.blocks.iter().enumerate().find(|(_, block)| block.id == active).map(|(i, block)| (i, &block.editor))
    }

    pub(super) fn text_ensure_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale = self.text.rich.as_ref().is_none_or(|doc|
            doc.loaded != self.text.loaded || doc.palette != self.palette);
        if stale { self.text_build_rich(window, cx); }
    }

    fn text_build_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.text_current_value(cx).unwrap_or_default();
        self.text.commands.reset();
        self.build_rich_source(&source, window, cx);
    }

    pub(super) fn text_rich_edge(&mut self, last: bool, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.text.rich.as_ref().unwrap();
        let index = if last { doc.blocks.len().saturating_sub(1) } else { 0 };
        self.text.preview_motion.cancel();
        let scroll = &self.text.preview_scroll;
        scroll.set_offset(if last { -scroll.max_offset() } else { Default::default() });
        self.text_rich_focus_index(index, 0, window, cx);
    }

    pub(super) fn text_rebuild_rich(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.build_rich_source(source, window, cx);
        self.refresh_rich_source(None, cx);
    }

    fn build_rich_source(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        let parsed = parse_document(source);
        let palette = self.palette;
        let mut doc = RichDoc {
            loaded: self.text.loaded.clone(), palette, blocks: Vec::new(),
            active: None, next_id: 1, source_len: source.len(),
        };
        for block in parsed {
            let row = doc.make_block(block, window, cx);
            doc.blocks.push(row);
        }
        doc.active = doc.blocks.first().map(|block| block.id);
        self.text.rich = Some(Box::new(doc));
    }

    pub(super) fn text_set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.mode == mode { return; }
        match mode {
            Mode::Render => {
                self.text_close_find(cx);
                self.text.mode = Mode::Render;
                self.mention = None;
                self.text_ensure_rich(window, cx);
                self.text_focus_active_rich(window, cx);
            }
            Mode::Code => {
                let rich = self.text.rich.take();
                self.text.mode = Mode::Code;
                if let Some(editor) = self.text.editor.clone() {
                    if let Some(doc) = rich.filter(|doc| doc.loaded == self.text.loaded && self.text.editor_pending.is_none()) {
                        let source = doc.source();
                        if let Some((range, replacement)) = source_edit(&editor.read(cx).value(), &source) {
                            editor.update(cx, |state, cx| {
                                let selection = state.selected_range();
                                let reversed = state.cursor() == selection.start && !selection.is_empty();
                                let remap = |offset: usize| {
                                    if offset < range.start { offset }
                                    else { range.start + replacement.len() + offset.saturating_sub(range.end) }
                                };
                                let selection = remap(selection.start)..remap(selection.end);
                                state.replace_ranges([(range, replacement)], window, cx);
                                state.set_selected_range_with_direction(selection, reversed, cx);
                                state.apply_highlighter_fold_candidates(outline::fold_ranges(&self.text.outline), cx);
                            });
                        }
                    }
                    let focus = editor.focus_handle(cx);
                    window.focus(&focus, cx);
                }
                self.mention = None;
            }
        }
        cx.notify();
    }

    pub(super) fn text_focus_active_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.text.rich.as_mut() else { return; };
        let id = doc.active.or_else(|| doc.blocks.first().map(|block| block.id));
        let Some(index) = id.and_then(|id| doc.blocks.iter().position(|block| block.id == id)) else { return; };
        let editor = doc.blocks[index].editor.clone();
        let focus = editor.focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn text_rich_events(&mut self, id: u64, editor: &Entity<EditorState>,
        event: &InputEvent, cx: &mut Context<Self>) {
        if self.text.mode != Mode::Render { return; }
        let Some(doc) = self.text.rich.as_mut() else { return; };
        let Some(index) = doc.blocks.iter().position(|block| block.id == id && &block.editor == editor) else { return; };
        match event {
            InputEvent::Focus => doc.active = Some(id),
            InputEvent::Change => self.text_sync_rich_source(Some(index), cx),
            _ => return,
        }
        cx.notify();
    }

    // Inserted blocks already carry their source. Only rebuild the edited block's styles.
    fn text_sync_rich_source(&mut self, changed: Option<usize>, cx: &mut Context<Self>) {
        self.text.commands.reset();
        self.refresh_rich_source(changed, cx);
    }

    fn refresh_rich_source(&mut self, changed: Option<usize>, cx: &mut Context<Self>) {
        let Some(doc) = self.text.rich.as_mut() else { return; };
        self.text.report = None;
        self.form["scriptPick"] = Value::Null;
        self.text.source_lines.clear();
        if let Some(index) = changed {
            let block = &mut doc.blocks[index];
            let source = block_source(&block.kind, &block.editor.read(cx).value(), &block.styles.ranges(cx));
            doc.source_len = doc.source_len - block.source.len() + source.len();
            block.source = source;
            block.lines = outline::lines(&block.source).collect();
        }
        (self.text.stats, self.text.outline) = summarize(doc.blocks.iter().flat_map(|b| b.lines.iter().cloned()));
        self.text.dirty = self.text.docs.get(&self.text.loaded).is_some_and(|saved| !doc.matches_source(&saved.content));
        self.text.outline_active = None;
        self.schedule_text_save(self.text.loaded.clone(), cx);
    }

    pub(super) fn text_rich_goto(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.text.rich.as_ref() else { return false; };
        let mut start = 0;
        for (index, block) in doc.blocks.iter().enumerate() {
            let next = start + block.source.len() + 1;
            if offset < next {
                let position = block.editor_line_start(offset - start, cx);
                self.text_rich_focus_index(index, position, window, cx);
                cx.notify();
                return true;
            }
            start = next;
        }
        false
    }
}

//! Structured Markdown editing for the rendered writing mode.
use super::editor::text_editor_style;
use super::*;
use oneiron_native_dev::scroll::SmoothViewport;
use gpui::{
    Entity, FontWeight, HighlightStyle, KeyDownEvent, SharedString, StrikethroughStyle,
    Subscription, UnderlineStyle,
};
use gpui_base::input::{
    Editor, EditorState, InputAccessibility, InputEvent, TextDecoration, TextDecorationCollection,
};
use std::collections::BTreeMap;
use std::ops::Range;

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

#[derive(Clone, Copy, Default)]
struct InlineMask {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
    color: Option<u32>,
}

#[derive(Default)]
struct InlineBuilder {
    plain: String,
    ranges: InlineRanges,
}

impl InlineBuilder {
    fn push_text(&mut self, text: &str, mask: InlineMask) {
        if text.is_empty() { return; }
        let start = self.plain.len();
        self.plain.push_str(text);
        let end = self.plain.len();
        let range = start..end;
        if mask.bold { self.ranges.bold.push(range.clone()); }
        if mask.italic { self.ranges.italic.push(range.clone()); }
        if mask.underline { self.ranges.underline.push(range.clone()); }
        if mask.strike { self.ranges.strike.push(range.clone()); }
        if mask.code { self.ranges.code.push(range.clone()); }
        if let Some(color) = mask.color {
            self.ranges.colors.entry(color).or_default().push(range);
        }
    }

    fn finish(mut self) -> ParsedInline {
        self.ranges.bold = merge_ranges(std::mem::take(&mut self.ranges.bold));
        self.ranges.italic = merge_ranges(std::mem::take(&mut self.ranges.italic));
        self.ranges.underline = merge_ranges(std::mem::take(&mut self.ranges.underline));
        self.ranges.strike = merge_ranges(std::mem::take(&mut self.ranges.strike));
        self.ranges.code = merge_ranges(std::mem::take(&mut self.ranges.code));
        for ranges in self.ranges.colors.values_mut() {
            *ranges = merge_ranges(std::mem::take(ranges));
        }
        ParsedInline { text: self.plain, ranges: self.ranges }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ParsedInline {
    pub(super) text: String,
    pub(super) ranges: InlineRanges,
}

#[derive(Clone, Debug)]
pub(super) struct ParsedBlock {
    pub(super) kind: BlockKind,
    pub(super) inline: ParsedInline,
}

pub(super) fn parse_inline(source: &str) -> ParsedInline {
    let mut out = InlineBuilder::default();
    parse_inline_into(source, InlineMask::default(), &mut out);
    out.finish()
}

fn parse_inline_into(source: &str, mask: InlineMask, out: &mut InlineBuilder) {
    let mut index = 0;
    while index < source.len() {
        let rest = &source[index..];
        if let Some(after) = rest.strip_prefix('\\')
            && let Some(ch) = after.chars().next()
        {
            let mut buffer = [0_u8; 4];
            out.push_text(ch.encode_utf8(&mut buffer), mask);
            index += 1 + ch.len_utf8();
            continue;
        }
        if let Some((tag_len, color)) = color_open(rest)
            && let Some(close) = find_matching_close(&rest[tag_len..], "<span", "</span>")
        {
            let mut nested = mask;
            nested.color = Some(color);
            parse_inline_into(&rest[tag_len..tag_len + close], nested, out);
            index += tag_len + close + "</span>".len();
            continue;
        }
        if rest.starts_with("<u>")
            && let Some(close) = find_matching_close(&rest[3..], "<u>", "</u>")
        {
            parse_inline_into(&rest[3..3 + close], InlineMask { underline: true, ..mask }, out);
            index += 3 + close + "</u>".len();
            continue;
        }
        if rest.starts_with('`') {
            let ticks = rest.chars().take_while(|ch| *ch == '`').count();
            let after = &rest[ticks..];
            if let Some(close) = find_backticks(after, ticks) {
                let mut inner = &after[..close];
                if inner.len() >= 2 && inner.starts_with(' ') && inner.ends_with(' ') {
                    inner = &inner[1..inner.len() - 1];
                }
                if !inner.is_empty() {
                    let mut style = mask;
                    style.code = true;
                    out.push_text(inner, style);
                    index += ticks + close + ticks;
                    continue;
                }
            }
        }
        let mut paired = false;
        for (delimiter, bold, italic) in [
            ("***", true, true), ("___", true, true),
            ("**", true, false), ("__", true, false),
            ("~~", false, false), ("*", false, true), ("_", false, true),
        ] {
            if !rest.starts_with(delimiter) { continue; }
            let after = &rest[delimiter.len()..];
            if after.is_empty() { continue; }
            if delimiter == "*" || delimiter == "_" {
                let first = after.chars().next().unwrap_or(' ');
                if first.is_whitespace() || first == '*' || first == '_' { continue; }
            }
            if delimiter == "~~" {
                if let Some(close) = after.find("~~").filter(|close| *close > 0) {
                    parse_inline_into(&after[..close], InlineMask { strike: true, ..mask }, out);
                    index += 2 + close + 2;
                    paired = true;
                    break;
                }
                continue;
            }
            if let Some(close) = after.find(delimiter).filter(|close| *close > 0) {
                let mut nested = mask;
                if delimiter == "~~" {
                    nested.strike = true;
                } else {
                    nested.bold |= bold;
                    nested.italic |= italic;
                }
                parse_inline_into(&after[..close], nested, out);
                index += delimiter.len() + close + delimiter.len();
                paired = true;
                break;
            }
        }
        if paired { continue; }
        let ch = rest.chars().next().unwrap_or(' ');
        let mut buffer = [0_u8; 4];
        out.push_text(ch.encode_utf8(&mut buffer), mask);
        index += ch.len_utf8();
    }
}

fn find_backticks(source: &str, ticks: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'`' { index += 1; continue; }
        let mut count = 0;
        while index + count < bytes.len() && bytes[index + count] == b'`' { count += 1; }
        if count == ticks { return Some(index); }
        index += count;
    }
    None
}

fn color_open(source: &str) -> Option<(usize, u32)> {
    let lower = source.to_ascii_lowercase();
    if !lower.starts_with("<span") { return None; }
    let end = source.find('>')?;
    let tag = &lower[..=end];
    if !tag.starts_with("<span") { return None; }
    let color_at = tag.find("color")?;
    let after = &tag[color_at + 5..];
    let colon = after.find(':')?;
    let mut value = after[colon + 1..].trim_start();
    value = value.trim_start_matches(['\'', '"']);
    let value = value.strip_prefix('#')?;
    if value.len() < 6 { return None; }
    let hex = u32::from_str_radix(&value[..6], 16).ok()?;
    Some((end + 1, hex))
}

fn find_matching_close(source: &str, open: &str, close: &str) -> Option<usize> {
    let lower = source.to_ascii_lowercase();
    let mut depth = 1_usize;
    let mut pos = 0;
    loop {
        let close_at = lower[pos..].find(close).map(|at| pos + at)?;
        let open_at = lower[pos..].find(open).map(|at| pos + at).filter(|at| *at < close_at);
        if let Some(open_at) = open_at {
            depth += 1;
            pos = open_at + open.len();
        } else {
            depth -= 1;
            if depth == 0 { return Some(close_at); }
            pos = close_at + close.len();
        }
    }
}

pub(super) fn parse_document(source: &str) -> Vec<ParsedBlock> {
    let lines: Vec<&str> = source.split('\n').collect();
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if let Some((fence, fence_len, lang)) = fence_open(line) {
            let mut content = Vec::new();
            index += 1;
            while index < lines.len() {
                if fence_closes(lines[index], fence, fence_len) {
                    index += 1;
                    break;
                }
                content.push(lines[index]);
                index += 1;
            }
            blocks.push(ParsedBlock {
                kind: BlockKind::Code { lang },
                inline: ParsedInline { text: content.join("\n"), ranges: InlineRanges::default() },
            });
            continue;
        }
        let (kind, content) = parse_block_line(line);
        let inline = if matches!(kind, BlockKind::Code { .. }) {
            ParsedInline { text: content.to_owned(), ranges: InlineRanges::default() }
        } else {
            parse_inline(content)
        };
        blocks.push(ParsedBlock { kind, inline });
        index += 1;
    }
    if blocks.is_empty() {
        blocks.push(ParsedBlock { kind: BlockKind::Paragraph,
            inline: ParsedInline { text: String::new(), ranges: InlineRanges::default() } });
    }
    blocks
}

fn fence_open(line: &str) -> Option<(char, usize, String)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 { return None; }
    let fence = trimmed.chars().next()?;
    if fence != '`' && fence != '~' { return None; }
    let len = trimmed.chars().take_while(|ch| *ch == fence).count();
    if len < 3 { return None; }
    let info = trimmed[len..].trim();
    if fence == '`' && info.contains('`') { return None; }
    Some((fence, len, info.to_owned()))
}

fn fence_closes(line: &str, fence: char, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 { return false; }
    let count = trimmed.chars().take_while(|ch| *ch == fence).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn parse_block_line(line: &str) -> (BlockKind, &str) {
    let spaces = line.chars().take_while(|ch| *ch == ' ').count();
    let body = &line[spaces..];
    if spaces <= 3 {
        let hashes = body.chars().take_while(|ch| *ch == '#').count();
        if (1..=6).contains(&hashes)
            && (body.len() == hashes || body.as_bytes()[hashes] == b' ' || body.as_bytes()[hashes] == b'\t')
        {
            let rest = body[hashes..].trim_start();
            return (BlockKind::Heading(hashes as u8), rest.trim_end());
        }
        if let Some(rest) = body.strip_prefix('>') {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            return (BlockKind::Quote, rest);
        }
    }
    if let Some(rest) = body.strip_prefix("- ").or_else(|| body.strip_prefix("* ")).or_else(|| body.strip_prefix("+ "))
        .or_else(|| (body == "-" || body == "*" || body == "+").then_some(""))
    {
        return (BlockKind::Bullet { indent: spaces / 2 }, rest);
    }
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        let after = &body[digits..];
        if let Some(rest) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") "))
            .or_else(|| (after == "." || after == ")").then_some(""))
            && let Ok(number) = body[..digits].parse::<u32>()
        {
            return (BlockKind::Ordered { indent: spaces / 2, number }, rest);
        }
    }
    (BlockKind::Paragraph, line)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|range| range.start < range.end);
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

pub(super) fn normalize_inline(mut ranges: InlineRanges) -> InlineRanges {
    ranges.bold = merge_ranges(std::mem::take(&mut ranges.bold));
    ranges.italic = merge_ranges(std::mem::take(&mut ranges.italic));
    ranges.underline = merge_ranges(std::mem::take(&mut ranges.underline));
    ranges.strike = merge_ranges(std::mem::take(&mut ranges.strike));
    ranges.code = merge_ranges(std::mem::take(&mut ranges.code));
    for list in ranges.colors.values_mut() { *list = merge_ranges(std::mem::take(list)); }
    ranges
}

pub(super) fn serialize_inline(text: &str, ranges: &InlineRanges) -> String {
    let ranges = normalize_inline(ranges.clone());
    let mut boundaries = vec![0, text.len()];
    for list in [&ranges.bold, &ranges.italic, &ranges.underline, &ranges.strike, &ranges.code] {
        for range in list {
            boundaries.push(range.start.min(text.len()));
            boundaries.push(range.end.min(text.len()));
        }
    }
    for list in ranges.colors.values() {
        for range in list {
            boundaries.push(range.start.min(text.len()));
            boundaries.push(range.end.min(text.len()));
        }
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut out = String::new();
    for pair in boundaries.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) { continue; }
        let active = |list: &[Range<usize>]| list.iter().any(|range| range.start <= start && range.end >= end);
        let bold = active(&ranges.bold);
        let italic = active(&ranges.italic);
        let underline = active(&ranges.underline);
        let strike = active(&ranges.strike);
        let code = active(&ranges.code);
        let color = ranges.colors.iter().find_map(|(color, list)|
            active(list).then_some(*color));
        let plain = &text[start..end];
        let mut piece = if code {
            code_span(plain)
        } else {
            let mut piece = escape_plain(plain);
            if strike { piece = wrap_emphasis(&piece, "~~", "~~"); }
            if bold && italic { piece = wrap_emphasis(&piece, "***", "***"); }
            else if bold { piece = wrap_emphasis(&piece, "**", "**"); }
            else if italic { piece = wrap_emphasis(&piece, "*", "*"); }
            piece
        };
        if underline { piece = wrap_emphasis(&piece, "<u>", "</u>"); }
        if let Some(color) = color {
            piece = format!("<span style=\"color: #{color:06x}\">{piece}</span>");
        }
        out.push_str(&piece);
    }
    out
}

fn escape_plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, '\\' | '*' | '_' | '`' | '~' | '<' | '>') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn wrap_emphasis(text: &str, open: &str, close: &str) -> String {
    if text.trim().is_empty() { return text.to_owned(); }
    let lead_len = text.len() - text.trim_start_matches(' ').len();
    let trail_len = text.len() - text.trim_end_matches(' ').len();
    if lead_len + trail_len >= text.len() { return text.to_owned(); }
    let lead = &text[..lead_len];
    let core = &text[lead_len..text.len() - trail_len];
    let trail = &text[text.len() - trail_len..];
    format!("{lead}{open}{core}{close}{trail}")
}

fn code_span(text: &str) -> String {
    let mut max_run = 0;
    let mut count = 0;
    for ch in text.chars() {
        if ch == '`' { count += 1; max_run = max_run.max(count); }
        else { count = 0; }
    }
    let ticks = "`".repeat(max_run + 1);
    if text.starts_with('`') || text.ends_with('`') || text.starts_with(' ') || text.ends_with(' ') {
        format!("{ticks} {text} {ticks}")
    } else {
        format!("{ticks}{text}{ticks}")
    }
}

fn protect_paragraph(markup: &str) -> String {
    if markup.starts_with('\\') { return markup.to_owned(); }
    let mut chars = markup.chars();
    let first = chars.next().unwrap_or_default();
    let starts = if matches!(first, '#' | '>' | '-' | '+') {
        true
    } else if first.is_ascii_digit() {
        let digits = markup.chars().take_while(char::is_ascii_digit).count();
        let after = &markup[digits..];
        after.starts_with(". ") || after.starts_with(") ")
    } else {
        false
    };
    if starts { format!("\\{markup}") } else { markup.to_owned() }
}

pub(super) fn serialize_block_line(kind: &BlockKind, markup: &str) -> String {
    match kind {
        BlockKind::Paragraph => protect_paragraph(markup),
        BlockKind::Heading(level) => format!("{} {markup}", "#".repeat((*level as usize).clamp(1, 6))),
        BlockKind::Quote => format!("> {markup}"),
        BlockKind::Bullet { indent } => format!("{}- {markup}", "  ".repeat(*indent)),
        BlockKind::Ordered { indent, number } => format!("{}{number}. {markup}", "  ".repeat(*indent)),
        BlockKind::Code { .. } => markup.to_owned(),
    }
}

pub(super) fn range_covered(ranges: &[Range<usize>], range: &Range<usize>) -> bool {
    if range.start >= range.end { return false; }
    let merged = merge_ranges(ranges.to_vec());
    let mut position = range.start;
    for item in merged {
        if item.end <= position { continue; }
        if item.start > position { return false; }
        position = position.max(item.end);
        if position >= range.end { return true; }
    }
    false
}

pub(super) fn add_range(ranges: &[Range<usize>], add: Range<usize>) -> Vec<Range<usize>> {
    let mut next = ranges.to_vec();
    next.push(add);
    merge_ranges(next)
}

pub(super) fn subtract_range(ranges: &[Range<usize>], cut: &Range<usize>) -> Vec<Range<usize>> {
    let mut next = Vec::new();
    for range in merge_ranges(ranges.to_vec()) {
        if range.end <= cut.start || range.start >= cut.end {
            next.push(range);
            continue;
        }
        if range.start < cut.start { next.push(range.start..cut.start); }
        if range.end > cut.end { next.push(cut.end..range.end); }
    }
    merge_ranges(next)
}

pub(super) fn toggle_range(ranges: &[Range<usize>], range: Range<usize>) -> Vec<Range<usize>> {
    if range_covered(ranges, &range) { subtract_range(ranges, &range) }
    else { add_range(ranges, range) }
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
    pub(super) blocks: Vec<RichBlock>,
    pub(super) subscriptions: Vec<Subscription>,
    pub(super) active: Option<u64>,
    pub(super) next_id: u64,
}

pub(super) struct RichBlock {
    pub(super) id: u64,
    pub(super) kind: BlockKind,
    pub(super) editor: Entity<EditorState>,
    pub(super) styles: InlineStyles,
    pub(super) rows: usize,
}

pub(super) struct InlineStyles {
    pub(super) bold: TextDecorationCollection,
    pub(super) italic: TextDecorationCollection,
    pub(super) underline: TextDecorationCollection,
    pub(super) strike: TextDecorationCollection,
    pub(super) code: TextDecorationCollection,
    pub(super) colors: BTreeMap<u32, TextDecorationCollection>,
}

fn glyph_style(action: FormatAction, palette: NativePalette) -> HighlightStyle {
    match action {
        FormatAction::Bold => HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() },
        FormatAction::Italic => HighlightStyle { font_style: Some(gpui::FontStyle::Italic), ..Default::default() },
        FormatAction::Underline => HighlightStyle {
            underline: Some(UnderlineStyle { thickness: px(1.5), color: None, wavy: false }), ..Default::default()
        },
        FormatAction::Strike => HighlightStyle {
            strikethrough: Some(StrikethroughStyle { thickness: px(1.5), color: None }), ..Default::default()
        },
        FormatAction::InlineCode => HighlightStyle {
            color: Some(rgb(palette.selection_ink()).into()),
            background_color: Some(style::highlight(palette, 0.15)), ..Default::default()
        },
        _ => HighlightStyle::default(),
    }
}

fn make_collection(editor: &Entity<EditorState>, ranges: &[Range<usize>], style: HighlightStyle,
    cx: &mut Context<CreationPanel>) -> TextDecorationCollection {
    let decorations = ranges.iter().filter(|range| range.start < range.end)
        .cloned().map(|range| TextDecoration::new(range, style.clone())).collect();
    editor.update(cx, |state, cx| state.create_decorations_collection(decorations, cx))
}

impl InlineStyles {
    fn new(editor: &Entity<EditorState>, ranges: &InlineRanges, palette: NativePalette,
        cx: &mut Context<CreationPanel>) -> Self {
        let ranges = normalize_inline(ranges.clone());
        let colors = ranges.colors.iter().map(|(color, list)| {
            let style = HighlightStyle { color: Some(rgb(*color).into()), ..Default::default() };
            (*color, make_collection(editor, list, style, cx))
        }).collect();
        Self {
            bold: make_collection(editor, &ranges.bold, glyph_style(FormatAction::Bold, palette), cx),
            italic: make_collection(editor, &ranges.italic, glyph_style(FormatAction::Italic, palette), cx),
            underline: make_collection(editor, &ranges.underline, glyph_style(FormatAction::Underline, palette), cx),
            strike: make_collection(editor, &ranges.strike, glyph_style(FormatAction::Strike, palette), cx),
            code: make_collection(editor, &ranges.code, glyph_style(FormatAction::InlineCode, palette), cx),
            colors,
        }
    }

    fn dispose(&self, cx: &mut App) {
        for collection in [&self.bold, &self.italic, &self.underline, &self.strike, &self.code] {
            collection.clear(cx);
        }
        for collection in self.colors.values() { collection.clear(cx); }
    }

    fn ranges(&self, cx: &App) -> InlineRanges {
        InlineRanges {
            bold: merge_ranges(self.bold.get_ranges(cx)),
            italic: merge_ranges(self.italic.get_ranges(cx)),
            underline: merge_ranges(self.underline.get_ranges(cx)),
            strike: merge_ranges(self.strike.get_ranges(cx)),
            code: merge_ranges(self.code.get_ranges(cx)),
            colors: self.colors.iter().map(|(color, collection)|
                (*color, merge_ranges(collection.get_ranges(cx)))).collect(),
        }
    }

    fn collection(&self, action: FormatAction) -> Option<&TextDecorationCollection> {
        match action {
            FormatAction::Bold => Some(&self.bold),
            FormatAction::Italic => Some(&self.italic),
            FormatAction::Underline => Some(&self.underline),
            FormatAction::Strike => Some(&self.strike),
            FormatAction::InlineCode => Some(&self.code),
            _ => None,
        }
    }

    fn toggle(&mut self, action: FormatAction, range: Range<usize>, editor: &Entity<EditorState>,
        palette: NativePalette, cx: &mut Context<CreationPanel>) {
        let style = glyph_style(action, palette);
        let current = self.collection(action).expect("inline style").get_ranges(cx);
        let next = toggle_range(&current, range);
        let decorations = next.into_iter().map(|range| TextDecoration::new(range, style.clone())).collect();
        match action {
            FormatAction::Bold => self.bold.set(decorations, cx),
            FormatAction::Italic => self.italic.set(decorations, cx),
            FormatAction::Underline => self.underline.set(decorations, cx),
            FormatAction::Strike => self.strike.set(decorations, cx),
            FormatAction::InlineCode => self.code.set(decorations, cx),
            _ => {}
        }
        let _ = (editor, palette);
    }

    fn set_color(&mut self, color: Option<u32>, range: Range<usize>, editor: &Entity<EditorState>,
        cx: &mut Context<CreationPanel>) {
        let same_covered = color.and_then(|color| self.colors.get(&color))
            .is_some_and(|collection| range_covered(&collection.get_ranges(cx), &range));
        for (key, collection) in &self.colors {
            let current = collection.get_ranges(cx);
            let next = subtract_range(&current, &range);
            let style = HighlightStyle { color: Some(rgb(*key).into()), ..Default::default() };
            let decorations = next.into_iter().map(|range| TextDecoration::new(range, style.clone())).collect();
            collection.set(decorations, cx);
        }
        if let Some(color) = color.filter(|_| !same_covered) {
            if !self.colors.contains_key(&color) {
                let style = HighlightStyle { color: Some(rgb(color).into()), ..Default::default() };
                let collection = make_collection(editor, &[], style, cx);
                self.colors.insert(color, collection);
            }
            let collection = self.colors.get(&color).unwrap();
            let next = add_range(&collection.get_ranges(cx), range);
            let style = HighlightStyle { color: Some(rgb(color).into()), ..Default::default() };
            collection.set(next.into_iter().map(|range| TextDecoration::new(range, style.clone())).collect(), cx);
        }
    }

    fn subtract(&self, range: Option<&Range<usize>>, cx: &mut Context<CreationPanel>) {
        for (action, collection) in [
            (FormatAction::Bold, &self.bold), (FormatAction::Italic, &self.italic),
            (FormatAction::Underline, &self.underline), (FormatAction::Strike, &self.strike),
            (FormatAction::InlineCode, &self.code),
        ] {
            let current = collection.get_ranges(cx);
            let next = match range { Some(range) => subtract_range(&current, range), None => Vec::new() };
            let style = glyph_style(action, NativePalette::DivisionDark);
            collection.set(next.into_iter().map(|range| TextDecoration::new(range, style.clone())).collect(), cx);
        }
        for (color, collection) in &self.colors {
            let current = collection.get_ranges(cx);
            let next = match range { Some(range) => subtract_range(&current, range), None => Vec::new() };
            let style = HighlightStyle { color: Some(rgb(*color).into()), ..Default::default() };
            collection.set(next.into_iter().map(|range| TextDecoration::new(range, style.clone())).collect(), cx);
        }
    }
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

impl RichBlock {
    fn reset_inline(&mut self, ranges: &InlineRanges, palette: NativePalette, cx: &mut Context<CreationPanel>) {
        self.styles.dispose(cx);
        self.styles = InlineStyles::new(&self.editor, ranges, palette, cx);
    }
}

pub(super) const READING_COLUMN: f32 = 820.;

pub(super) fn serialize_rich(doc: &RichDoc, cx: &App) -> String {
    let mut lines: Vec<String> = Vec::new();
    for block in &doc.blocks {
        let text = block.editor.read(cx).value().to_string();
        let ranges = block.styles.ranges(cx);
        match &block.kind {
            BlockKind::Code { lang } => {
                let mut max_run = 0;
                let mut run = 0;
                for ch in text.chars() {
                    if ch == '`' { run += 1; max_run = max_run.max(run); } else { run = 0; }
                }
                let fence = "`".repeat((max_run + 1).max(3));
                lines.push(format!("{fence}{lang}"));
                if !text.is_empty() { lines.extend(text.split('\n').map(str::to_owned)); }
                lines.push(fence);
            }
            kind => {
                let markup = serialize_inline(&text, &ranges);
                lines.push(serialize_block_line(kind, &markup));
            }
        }
    }
    lines.join("\n")
}


impl CreationPanel {
    pub(super) fn text_ensure_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale = self.text.rich.as_ref().is_none_or(|doc|
            doc.loaded != self.text.loaded || doc.palette != self.palette);
        if stale { self.text_build_rich(window, cx); }
    }

    fn text_build_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.text.editor.as_ref()
            .map(|editor| editor.read(cx).value().to_string()).unwrap_or_default();
        let parsed = parse_document(&source);
        let palette = self.palette;
        let mut doc = RichDoc {
            loaded: self.text.loaded.clone(), palette, blocks: Vec::new(),
            subscriptions: Vec::new(), active: None, next_id: 1,
        };
        for block in parsed {
            let id = doc.next_id;
            doc.next_id += 1;
            let label = crate::tr_format!("文本第 {id} 段", "Text block {id}").into();
            let editor = new_rich_editor(&block.inline.text, palette, label, window, cx);
            let styles = InlineStyles::new(&editor, &block.inline.ranges, palette, cx);
            let subscription = cx.subscribe_in(&editor, window,
                move |this, editor, event: &InputEvent, window, cx| {
                    this.text_rich_events(id, editor, event, window, cx);
                });
            doc.subscriptions.push(subscription);
            doc.blocks.push(RichBlock { id, kind: block.kind, editor, styles, rows: 1 });
        }
        doc.active = doc.blocks.first().map(|block| block.id);
        self.text.rich = Some(Box::new(doc));
    }

    pub(super) fn text_set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.mode == mode { return; }
        match mode {
            Mode::Render => {
                self.text.mode = Mode::Render;
                self.mention = None;
                self.text_ensure_rich(window, cx);
                self.text_focus_active_rich(window, cx);
            }
            Mode::Code => {
                self.text_sync_rich_source(window, cx);
                self.text.rich = None;
                self.text.mode = Mode::Code;
                if let Some(editor) = self.text.editor.clone() {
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

    pub(super) fn text_rich_events(&mut self, id: u64, _editor: &Entity<EditorState>,
        event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.mode != Mode::Render { return; }
        match event {
            InputEvent::Focus => {
                if let Some(doc) = &mut self.text.rich
                    && doc.blocks.iter().any(|block| block.id == id)
                {
                    doc.active = Some(id);
                    cx.notify();
                }
            }
            InputEvent::Change => {
                if !self.text.rich.as_ref().is_some_and(|doc|
                    doc.blocks.iter().any(|block| block.id == id)) { return; }
                self.text_sync_rich_source(window, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn text_sync_rich_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.text.rich.as_ref() else { return; };
        let source = serialize_rich(doc, cx);
        let current = self.text.editor.as_ref().map(|editor| editor.read(cx).value().to_string());
        if current.as_deref() != Some(source.as_str())
            && let Some(editor) = self.text.editor.clone()
        {
            editor.update(cx, |state, cx| state.set_value(source.clone(), window, cx));
        }
        self.text_analyze(&source);
        self.text.dirty = self.text.docs.get(&self.text.loaded).is_some_and(|doc| doc.content != source);
        self.text.outline_active = None;
    }

    pub(super) fn text_rich_goto(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.text.rich.as_ref() else { return false; };
        let mut source = 0_usize;
        let mut target = None;
        for block in &doc.blocks {
            let text = block.editor.read(cx).value().to_string();
            let ranges = block.styles.ranges(cx);
            let block_source = match &block.kind {
                BlockKind::Code { .. } => text.len() + 7,
                kind => serialize_block_line(kind, &serialize_inline(&text, &ranges)).len(),
            };
            let next = source + block_source + 1;
            if offset < next {
                target = Some((block.id, offset.saturating_sub(source), text.len()));
                break;
            }
            source = next;
        }
        let Some((id, local, len)) = target else { return false; };
        let Some(doc) = self.text.rich.as_mut() else { return false; };
        let Some(block) = doc.blocks.iter().find(|block| block.id == id) else { return false; };
        doc.active = Some(id);
        let position = local.min(len);
        let editor = block.editor.clone();
        editor.update(cx, |state, cx| state.set_selected_range(position..position, cx));
        let focus = editor.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    fn text_active_rich_index(&self, window: &Window, cx: &App) -> Option<usize> {
        let doc = self.text.rich.as_ref()?;
        let focused = window.focused(cx);
        if let Some(focused) = focused
            && let Some(index) = doc.blocks.iter().position(|block| block.editor.focus_handle(cx) == focused)
        { return Some(index); }
        doc.active.and_then(|id| doc.blocks.iter().position(|block| block.id == id))
            .or_else(|| (!doc.blocks.is_empty()).then_some(0))
    }

    pub(super) fn text_toolbar_state(&self, window: &Window, cx: &App) -> ToolState {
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
            match parse_block_line(line).0 {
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

    pub(super) fn text_apply_format(&mut self, action: FormatAction, window: &mut Window,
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
                    let same = match (&block.kind, &target) {
                        (BlockKind::Heading(a), BlockKind::Heading(b)) => a == b,
                        (BlockKind::Quote, BlockKind::Quote)
                        | (BlockKind::Bullet { .. }, BlockKind::Bullet { .. })
                        | (BlockKind::Ordered { .. }, BlockKind::Ordered { .. }) => true,
                        _ => false,
                    };
                    block.kind = if same { BlockKind::Paragraph } else { target };
                }
                FormatAction::Clear => {
                    block.kind = BlockKind::Paragraph;
                    let range = block.editor.read(cx).selected_range();
                    block.styles.subtract((!range.is_empty()).then_some(&range), cx);
                }
                FormatAction::Color(color) => {
                    let mut range = block.editor.read(cx).selected_range();
                    if range.is_empty() {
                        let placeholder = crate::i18n::tr("文字");
                        block.editor.update(cx, |state, cx| state.replace(placeholder, window, cx));
                        let end = block.editor.read(cx).selected_range().end;
                        let start = end.saturating_sub(placeholder.len());
                        range = start..end;
                        block.editor.update(cx, |state, cx| state.set_selected_range(range.clone(), cx));
                    }
                    block.styles.set_color(color, range, &block.editor, cx);
                }
                inline @ (FormatAction::Bold | FormatAction::Italic | FormatAction::Underline
                | FormatAction::Strike | FormatAction::InlineCode) => {
                    let mut range = block.editor.read(cx).selected_range();
                    if range.is_empty() {
                        let placeholder = crate::i18n::tr("文字");
                        block.editor.update(cx, |state, cx| state.replace(placeholder, window, cx));
                        let end = block.editor.read(cx).selected_range().end;
                        let start = end.saturating_sub(placeholder.len());
                        range = start..end;
                        block.editor.update(cx, |state, cx| state.set_selected_range(range.clone(), cx));
                    }
                    block.styles.toggle(inline, range, &block.editor, palette, cx);
                }
            }
            let focus = block.editor.focus_handle(cx);
            window.focus(&focus, cx);
        }
        self.text_sync_rich_source(window, cx);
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

fn code_block_prefix(line: &str) -> (usize, BlockKind) {
    let spaces = line.chars().take_while(|ch| *ch == ' ').count();
    let body = &line[spaces..];
    if spaces <= 3 {
        let hashes = body.chars().take_while(|ch| *ch == '#').count();
        if (1..=6).contains(&hashes)
            && (body.len() == hashes || matches!(body.as_bytes()[hashes], b' ' | b'\t'))
        {
            let mut prefix = spaces + hashes;
            while prefix < line.len() && matches!(line.as_bytes()[prefix], b' ' | b'\t') { prefix += 1; }
            return (prefix, BlockKind::Heading(hashes as u8));
        }
        if body.starts_with('>') {
            let mut prefix = spaces + 1;
            if line[prefix..].starts_with(' ') { prefix += 1; }
            return (prefix, BlockKind::Quote);
        }
    }
    if let Some(prefix_len) = bullet_prefix_len(line, spaces) {
        return (prefix_len, BlockKind::Bullet { indent: spaces / 2 });
    }
    if let Some((prefix_len, number)) = ordered_prefix_len(line, spaces) {
        return (prefix_len, BlockKind::Ordered { indent: spaces / 2, number });
    }
    (0, BlockKind::Paragraph)
}

fn bullet_prefix_len(line: &str, spaces: usize) -> Option<usize> {
    let body = &line[spaces..];
    if body.starts_with("- ") || body.starts_with("* ") || body.starts_with("+ ") {
        Some(spaces + 2)
    } else if body == "-" || body == "*" || body == "+" {
        Some(spaces + 1)
    } else {
        None
    }
}

fn ordered_prefix_len(line: &str, spaces: usize) -> Option<(usize, u32)> {
    let body = &line[spaces..];
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 { return None; }
    let number = body[..digits].parse::<u32>().ok()?;
    let after = &body[digits..];
    if after.starts_with(". ") || after.starts_with(") ") {
        Some((spaces + digits + 2, number))
    } else if after == "." || after == ")" {
        Some((spaces + digits + 1, number))
    } else {
        None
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

fn format_code_markdown(text: &str, selection: Range<usize>, action: FormatAction) -> (String, Range<usize>) {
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
    let same = match (&current, &target) {
        (BlockKind::Heading(a), BlockKind::Heading(b)) => a == b,
        (BlockKind::Quote, BlockKind::Quote)
        | (BlockKind::Bullet { .. }, BlockKind::Bullet { .. })
        | (BlockKind::Ordered { .. }, BlockKind::Ordered { .. }) => true,
        _ => false,
    };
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


fn rich_block_with_subscription(id: u64, kind: BlockKind, text: &str, ranges: &InlineRanges,
    palette: NativePalette, window: &mut Window, cx: &mut Context<CreationPanel>)
    -> (RichBlock, Subscription) {
    let label = crate::tr_format!("文本第 {id} 段", "Text block {id}").into();
    let editor = new_rich_editor(text, palette, label, window, cx);
    let styles = InlineStyles::new(&editor, ranges, palette, cx);
    let subscription = cx.subscribe_in(&editor, window,
        move |this, editor, event: &InputEvent, window, cx| {
            this.text_rich_events(id, editor, event, window, cx);
        });
    (RichBlock { id, kind, editor, styles, rows: 1 }, subscription)
}

fn split_ranges(ranges: &InlineRanges, start: usize, end: usize) -> (InlineRanges, InlineRanges) {
    fn one(list: &[Range<usize>], start: usize, end: usize) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
        let mut left = Vec::new();
        let mut right = Vec::new();
        for range in list {
            if range.start < start {
                let clipped = range.start..range.end.min(start);
                if clipped.start < clipped.end { left.push(clipped); }
            }
            if range.end > end {
                let clipped = range.start.max(end).saturating_sub(end)..range.end - end;
                if clipped.start < clipped.end { right.push(clipped); }
            }
        }
        (merge_ranges(left), merge_ranges(right))
    }
    let (bold_l, bold_r) = one(&ranges.bold, start, end);
    let (italic_l, italic_r) = one(&ranges.italic, start, end);
    let (underline_l, underline_r) = one(&ranges.underline, start, end);
    let (strike_l, strike_r) = one(&ranges.strike, start, end);
    let (code_l, code_r) = one(&ranges.code, start, end);
    let mut colors_l = BTreeMap::new();
    let mut colors_r = BTreeMap::new();
    for (color, list) in &ranges.colors {
        let (l, r) = one(list, start, end);
        if !l.is_empty() { colors_l.insert(*color, l); }
        if !r.is_empty() { colors_r.insert(*color, r); }
    }
    (
        InlineRanges { bold: bold_l, italic: italic_l, underline: underline_l, strike: strike_l,
            code: code_l, colors: colors_l },
        InlineRanges { bold: bold_r, italic: italic_r, underline: underline_r, strike: strike_r,
            code: code_r, colors: colors_r },
    )
}

fn append_ranges(left: &InlineRanges, right: &InlineRanges, shift: usize) -> InlineRanges {
    fn join(left: &[Range<usize>], right: &[Range<usize>], shift: usize) -> Vec<Range<usize>> {
        let mut out = left.to_vec();
        out.extend(right.iter().map(|range| range.start + shift..range.end + shift));
        merge_ranges(out)
    }
    let mut colors = left.colors.clone();
    for (color, list) in &right.colors {
        colors.entry(*color).or_default().extend(list.iter().map(|range| range.start + shift..range.end + shift));
    }
    for list in colors.values_mut() { *list = merge_ranges(std::mem::take(list)); }
    InlineRanges {
        bold: join(&left.bold, &right.bold, shift),
        italic: join(&left.italic, &right.italic, shift),
        underline: join(&left.underline, &right.underline, shift),
        strike: join(&left.strike, &right.strike, shift),
        code: join(&left.code, &right.code, shift),
        colors,
    }
}

impl CreationPanel {
    fn text_rich_focus_index(&mut self, index: usize, offset: usize, window: &mut Window,
        cx: &mut Context<Self>) {
        let Some(doc) = self.text.rich.as_mut() else { return; };
        let Some(block) = doc.blocks.get(index) else { return; };
        let len = block.editor.read(cx).value().len();
        let position = offset.min(len);
        doc.active = Some(block.id);
        let editor = block.editor.clone();
        editor.update(cx, |state, cx| state.set_selected_range(position..position, cx));
        let focus = editor.focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn text_rich_insert_after(&mut self, index: usize, kind: BlockKind, text: String,
        ranges: InlineRanges, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let palette = self.palette;
        let Some(doc) = self.text.rich.as_mut() else { return; };
        let id = doc.next_id;
        doc.next_id += 1;
        let (block, subscription) = rich_block_with_subscription(id, kind, &text, &ranges, palette, window, cx);
        let at = (index + 1).min(doc.blocks.len());
        doc.blocks.insert(at, block);
        doc.subscriptions.push(subscription);
        if focus {
            doc.active = Some(id);
            let editor = doc.blocks[at].editor.clone();
            let focus = editor.focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    fn text_rich_remove(&mut self, index: usize) {
        if let Some(doc) = self.text.rich.as_mut()
            && index < doc.blocks.len()
        {
            doc.blocks.remove(index);
            if doc.blocks.is_empty() {
                doc.active = None;
            }
        }
    }

    pub(super) fn text_rich_key(&mut self, id: u64, event: &KeyDownEvent,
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
            (state.value().to_string(), state.selected_range())
        };
        let cursor = selection.start;
        if key == "enter" && primary {
            let kind = self.text.rich.as_ref().map(|doc| doc.blocks[index].kind.clone())
                .unwrap_or(BlockKind::Paragraph);
            let next_kind = if matches!(kind, BlockKind::Bullet { .. } | BlockKind::Ordered { .. } | BlockKind::Quote) {
                kind
            } else { BlockKind::Paragraph };
            self.text_rich_insert_after(index, next_kind, String::new(), InlineRanges::default(), true, window, cx);
            self.text_sync_rich_source(window, cx);
            cx.notify();
            return true;
        }
        if key == "enter" && plain {
            let kind = match self.text.rich.as_ref().map(|doc| doc.blocks[index].kind.clone()) {
                Some(BlockKind::Code { .. }) => return false,
                Some(kind) => kind,
                None => return false,
            };
            if value.is_empty() && !matches!(kind, BlockKind::Paragraph) {
                if let Some(doc) = self.text.rich.as_mut() {
                    doc.blocks[index].kind = BlockKind::Paragraph;
                }
                self.text_sync_rich_source(window, cx);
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
            let (left, right, left_ranges, right_ranges) = {
                let Some(doc) = self.text.rich.as_ref() else { return false; };
                let block = &doc.blocks[index];
                let ranges = block.styles.ranges(cx);
                let left = value[..selection.start].to_owned();
                let right = value[selection.end..].to_owned();
                let (left_ranges, right_ranges) = split_ranges(&ranges, selection.start, selection.end);
                (left, right, left_ranges, right_ranges)
            };
            if let Some(doc) = self.text.rich.as_mut() {
                let block = &mut doc.blocks[index];
                block.editor.update(cx, |state, cx| state.replace_all(left, window, cx));
                block.reset_inline(&left_ranges, palette, cx);
            }
            self.text_rich_insert_after(index, next_kind, right, right_ranges, true, window, cx);
            self.text_sync_rich_source(window, cx);
            cx.notify();
            return true;
        }
        if key == "backspace" && plain && selection.is_empty() && cursor == 0 && index > 0 {
            let prev = index - 1;
            if value.is_empty() {
                let prev_len = self.text.rich.as_ref()
                    .and_then(|doc| doc.blocks.get(prev))
                    .map(|block| block.editor.read(cx).value().len()).unwrap_or(0);
                self.text_rich_remove(index);
                self.text_rich_focus_index(prev, prev_len, window, cx);
            } else {
                let (prev_value, prev_ranges, prev_kind) = {
                    let Some(doc) = self.text.rich.as_ref() else { return false; };
                    let block = &doc.blocks[prev];
                    (block.editor.read(cx).value().to_string(), block.styles.ranges(cx), block.kind.clone())
                };
                if matches!(prev_kind, BlockKind::Code { .. }) { return false; }
                let current_ranges = self.text.rich.as_ref().map(|doc| doc.blocks[index].styles.ranges(cx))
                    .unwrap_or_default();
                let ranges = append_ranges(&prev_ranges, &current_ranges, prev_value.len());
                let joined = format!("{prev_value}{value}");
                let palette = self.palette;
                let offset = prev_value.len();
                if let Some(doc) = self.text.rich.as_mut() {
                    let block = &mut doc.blocks[prev];
                    block.editor.update(cx, |state, cx| state.replace_all(joined, window, cx));
                    block.reset_inline(&ranges, palette, cx);
                }
                self.text_rich_remove(index);
                self.text_rich_focus_index(prev, offset, window, cx);
            }
            self.text_sync_rich_source(window, cx);
            cx.notify();
            return true;
        }
        if key == "delete" && plain && selection.is_empty() && cursor == value.len()
            && self.text.rich.as_ref().is_some_and(|doc| index + 1 < doc.blocks.len())
        {
            let next = index + 1;
            let (next_value, next_kind, next_ranges, current_ranges) = {
                let Some(doc) = self.text.rich.as_ref() else { return false; };
                (doc.blocks[next].editor.read(cx).value().to_string(), doc.blocks[next].kind.clone(),
                 doc.blocks[next].styles.ranges(cx), doc.blocks[index].styles.ranges(cx))
            };
            if value.is_empty() {
                self.text_rich_remove(index);
                self.text_rich_focus_index(index, 0, window, cx);
            } else {
                if matches!(next_kind, BlockKind::Code { .. }) { return false; }
                let ranges = append_ranges(&current_ranges, &next_ranges, value.len());
                let joined = format!("{value}{next_value}");
                let palette = self.palette;
                let offset = value.len();
                if let Some(doc) = self.text.rich.as_mut() {
                    let block = &mut doc.blocks[index];
                    block.editor.update(cx, |state, cx| state.replace_all(joined, window, cx));
                    block.reset_inline(&ranges, palette, cx);
                }
                self.text_rich_remove(next);
                self.text_rich_focus_index(index, offset, window, cx);
            }
            self.text_sync_rich_source(window, cx);
            cx.notify();
            return true;
        }
        if plain && key == "up" && !value[..cursor].contains('\n') && index > 0 {
            let prev_len = self.text.rich.as_ref().and_then(|doc| doc.blocks.get(index - 1))
                .map(|block| block.editor.read(cx).value().len()).unwrap_or(0);
            self.text_rich_focus_index(index - 1, prev_len, window, cx);
            return true;
        }
        if plain && key == "down" && !value[cursor..].contains('\n')
            && self.text.rich.as_ref().is_some_and(|doc| index + 1 < doc.blocks.len())
        {
            self.text_rich_focus_index(index + 1, 0, window, cx);
            return true;
        }
        if plain && key == "left" && selection.is_empty() && cursor == 0 && index > 0 {
            let prev_len = self.text.rich.as_ref().and_then(|doc| doc.blocks.get(index - 1))
                .map(|block| block.editor.read(cx).value().len()).unwrap_or(0);
            self.text_rich_focus_index(index - 1, prev_len, window, cx);
            return true;
        }
        if plain && key == "right" && selection.is_empty() && cursor == value.len()
            && self.text.rich.as_ref().is_some_and(|doc| index + 1 < doc.blocks.len())
        {
            self.text_rich_focus_index(index + 1, 0, window, cx);
            return true;
        }
        false
    }
}

impl CreationPanel {
    pub(super) fn text_rich_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.text_ensure_rich(window, cx);
        let p = self.palette;
        let font = self.text.font_size;
        let mut changed = false;
        if let Some(doc) = self.text.rich.as_mut() {
            for block in &mut doc.blocks {
                let text = block.editor.read(cx).value().to_string();
                let wrap = block.editor.read(cx).display_map().wrap_row_count().max(1);
                let rows = if matches!(block.kind, BlockKind::Code { .. }) {
                    text.split('\n').count().max(wrap).max(1)
                } else {
                    wrap.max(1)
                };
                if rows != block.rows {
                    block.rows = rows;
                    changed = true;
                }
            }
        }
        let entries: Vec<_> = self.text.rich.as_ref().map(|doc| doc.blocks.iter()
            .map(|block| (block.id, block.kind.clone(), block.editor.clone(), block.rows))
            .collect()).unwrap_or_default();
        let mut rows = Vec::new();
        for (id, kind, editor, row_count) in entries {
            let (size, line_height, weight, ink, mono) = block_typography(&kind, font, p);
            let height = line_height * row_count as f32;
            let editor_box = div().w_full().h(px(height)).overflow_hidden()
                .text_size(px(size)).line_height(px(line_height)).font_weight(weight)
                .when(mono, |d| d.font_family(style::CodeFont::family(cx)))
                .text_color(rgb(ink))
                .child(Editor::new(&editor));
            let mut row = div().id(("text-rich-row", id))
                .relative().w_full().min_w_0()
                .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if this.text_rich_key(id, event, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }));
            row = match &kind {
                BlockKind::Heading(_) => row.pt(px(8.)).pb(px(2.)).child(editor_box),
                BlockKind::Quote => row.flex().gap_2().pl(px(4.)).pr(px(4.))
                    .child(div().w(px(3.)).flex_none().rounded(px(2.)).bg(rgb(p.selection_ink())))
                    .child(div().flex_1().min_w_0().child(editor_box)),
                BlockKind::Bullet { indent } => row.flex().items_start().gap_2()
                    .pl(px(8. + *indent as f32 * 18.))
                    .child(div().flex_none().min_w(px(12.)).text_size(px(size)).line_height(px(line_height))
                        .text_color(rgb(p.colors().muted)).child("•"))
                    .child(div().flex_1().min_w_0().child(editor_box)),
                BlockKind::Ordered { indent, number } => row.flex().items_start().gap_2()
                    .pl(px(8. + *indent as f32 * 18.))
                    .child(div().flex_none().min_w(px(24.)).text_right().text_size(px(size))
                        .line_height(px(line_height)).text_color(rgb(p.colors().muted))
                        .child(format!("{number}.")))
                    .child(div().flex_1().min_w_0().child(editor_box)),
                BlockKind::Code { .. } => row.py(px(6.)).child(
                    div().w_full().rounded(px(10.)).bg(rgb(p.colors().surface)).px_3().py_2()
                        .child(editor_box)),
                BlockKind::Paragraph => row.child(editor_box),
            };
            rows.push(row.into_any_element());
        }
        if changed { cx.notify(); }
        let scroll = div().id(ElementId::from(format!("creation-text-rich-scroll-{}", self.text.loaded)))
            .w_full().flex_1().min_h_0()
            .smooth_y(window, cx, None)
            .child(div().w_full().max_w(px(READING_COLUMN)).self_center().flex().flex_col()
                .pb(px(80.)).children(rows));
        div().w_full().flex_1().min_h_0().flex().flex_col().child(scroll)
    }
}

fn block_typography(kind: &BlockKind, font: TextSize, palette: NativePalette)
    -> (f32, f32, FontWeight, u32, bool) {
    let base = font.px();
    let line = font.line_height();
    match kind {
        BlockKind::Heading(level) => {
            let scale = match level { 1 => 1.85, 2 => 1.58, 3 => 1.36, 4 => 1.20, 5 => 1.10, _ => 1.04 };
            let size = (base * scale).round();
            let line = (size * 1.38).round();
            (size, line, FontWeight::SEMIBOLD, palette.colors().text, false)
        }
        BlockKind::Quote => (base, line, FontWeight::NORMAL, palette.colors().muted, false),
        BlockKind::Code { .. } => {
            let size = (base - 1.).max(16.);
            (size, (size * 1.55).round(), FontWeight::NORMAL, palette.colors().text, true)
        }
        _ => (base, line, FontWeight::NORMAL, palette.colors().text, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_markdown_roundtrips_common_styles_and_colors() {
        let source = "普通 **加粗** 和 *斜体*、~~删除~~、`代码`、<u>下划线</u>、<span style=\"color: #ff8a16\">**橙色**</span> 与 \\*星号\\*";
        let parsed = parse_inline(source);
        assert_eq!(parsed.text, "普通 加粗 和 斜体、删除、代码、下划线、橙色 与 *星号*");
        let serialized = serialize_inline(&parsed.text, &parsed.ranges);
        let reparsed = parse_inline(&serialized);
        assert_eq!(reparsed.text, parsed.text);
        assert_eq!(reparsed.ranges, parsed.ranges, "{serialized}");
        let plain = parse_inline("普通文字");
        assert_eq!(serialize_inline(&plain.text, &plain.ranges), "普通文字");
    }

    #[test]
    fn document_lines_keep_blocks_blanks_and_fences() {
        let source = "# 标题\n\n- 第一项\n2. 第二项\n> 引用\n```rust\nfn main() {}\n```\n末尾";
        let blocks = parse_document(source);
        assert!(matches!(blocks[0].kind, BlockKind::Heading(1)));
        assert_eq!(blocks[0].inline.text, "标题");
        assert!(matches!(blocks[1].kind, BlockKind::Paragraph));
        assert_eq!(blocks[1].inline.text, "");
        assert!(matches!(blocks[2].kind, BlockKind::Bullet { indent: 0 }));
        assert!(matches!(blocks[3].kind, BlockKind::Ordered { indent: 0, number: 2 }));
        assert!(matches!(blocks[4].kind, BlockKind::Quote));
        assert!(matches!(&blocks[5].kind, BlockKind::Code { lang } if lang == "rust"));
        assert_eq!(blocks[5].inline.text, "fn main() {}");
        assert_eq!(blocks[6].inline.text, "末尾");
        assert_eq!(parse_document("").len(), 1);
    }

    #[test]
    fn code_format_wraps_toggles_and_switches_blocks() {
        let (text, range) = format_code_markdown("hello world", 6..11, FormatAction::Bold);
        assert_eq!((text.as_str(), range.clone()), ("hello **world**", 8..13));
        let (text, range) = format_code_markdown(&text, range, FormatAction::Bold);
        assert_eq!((text.as_str(), range), ("hello world", 6..11));
        let placeholder = crate::i18n::tr("文字");
        let (text, range) = format_code_markdown("abc", 0..0, FormatAction::Italic);
        assert_eq!(text, format!("*{placeholder}*abc"));
        assert_eq!(range, 1..1 + placeholder.len());
        let (text, range) = format_code_markdown("标题", 0..0, FormatAction::Heading(1));
        assert_eq!((text.as_str(), range.clone()), ("# 标题", 2..2));
        let (text, range) = format_code_markdown(&text, range, FormatAction::Heading(1));
        assert_eq!((text.as_str(), range), ("标题", 0..0));
        let (text, _) = format_code_markdown("正文", 0..0, FormatAction::Bullet);
        assert_eq!(text, "- 正文");
        let (text, _) = format_code_markdown(&text, 2..2, FormatAction::Ordered);
        assert_eq!(text, "1. 正文");
        let (text, range) = format_code_markdown("**粗体**", 0..10, FormatAction::Clear);
        assert_eq!((text.as_str(), range), ("粗体", 0..6));
        let (text, range) = format_code_markdown("颜色", 0..6, FormatAction::Color(Some(0xff8a16)));
        assert_eq!(text, "<span style=\"color: #ff8a16\">颜色</span>");
        assert_eq!(range, 29..35);
        let (text, range) = format_code_markdown(&text, range, FormatAction::Color(Some(0xff8a16)));
        assert_eq!((text.as_str(), range), ("颜色", 0..6));
    }

    #[test]
    fn style_ranges_toggle_add_and_split() {
        assert!(range_covered(&[0..4, 4..8], &(1..7)));
        assert!(!range_covered(&[0..2, 4..8], &(1..7)));
        assert_eq!(add_range(&[0..2, 5..8], 2..5), vec![0..8]);
        assert_eq!(subtract_range(&[0..8], &(2..5)), vec![0..2, 5..8]);
        assert_eq!(toggle_range(&[], 1..3), vec![1..3]);
        assert_eq!(toggle_range(&[0..5], 1..3), vec![0..1, 3..5]);
        let ranges = InlineRanges { bold: vec![0..6], colors: BTreeMap::from([(0xff8a16, vec![0..6])]), ..Default::default() };
        let (left, right) = split_ranges(&ranges, 2, 4);
        assert_eq!(left.bold, vec![0..2]);
        assert_eq!(right.bold, vec![0..2]);
        let joined = append_ranges(&left, &right, 2);
        assert_eq!(joined.bold, vec![0..4]);
    }

    #[cfg(all(target_os = "linux", feature = "creation"))]
    #[test]
    fn rendered_mode_builds_editable_blocks_and_roundtrips_through_code_mode() {
        use crate::creation::CreationPanel;
        use gpui::{AnyWindowHandle, Render, WindowBounds, WindowOptions, bounds, size};

        struct Host(Entity<CreationPanel>);
        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.0.update(cx, |panel, cx| panel.text_page(window, cx))
            }
        }
        let content = "# 标题\n\n**加粗** *斜体* <span style=\"color: #ff8a16\">颜色</span>\n- 项目\n```rust\nfn main() {}\n```";
        gpui_platform::headless().run(|cx| {
            gpui_base::init(cx);
            let panel = cx.new(|_| {
                let mut p = CreationPanel::new(Default::default());
                p.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
                p.enabled = true;
                p.settings = json!({"installed": true, "enabled": true});
                p.data = json!({
                    "assetTree": [
                        {"id":"group:text","parent":"","group":true},
                        {"id":"text","name":"素材","parent":"group:text"}
                    ],
                    "assetDirectories": {"text":"assets/文本/素材"},
                    "project": {"id":"p","revision":1,"name":"工程","assets":[
                        {"id":"doc","name":"笔记.md","kind":"text","path":"assets/文本/素材/笔记.md",
                            "folder":"assets/文本/素材","textFormat":"markdown","tags":[]}
                    ]}
                });
                p.page = CreationPage::Text;
                p.text.project = "p".into();
                p.form["assetIds"] = json!({"doc": true});
                p.text.selected = "doc".into();
                p.text.loaded = "doc".into();
                p.text.docs.insert("doc".into(), Document {
                    format: "markdown".into(), content: content.into(), hash: "h".into(),
                    line_ending: "lf".into(), updated_at: 1,
                });
                p.text.editor_pending = Some(("doc".into(), content.into()));
                p.text.mode = Mode::Render;
                p
            });
            let win = cx.open_window(WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds(Default::default(), size(px(1200.), px(820.))))),
                ..Default::default()
            }, |_, cx| cx.new(|_| Host(panel.clone()))).unwrap();
            let handle = AnyWindowHandle::from(win);
            let draw = |cx: &mut App| {
                handle.update(cx, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                }).unwrap();
            };
            draw(cx);
            let doc = panel.read(cx).text.rich.as_ref().expect("rich document");
            assert_eq!(doc.blocks.len(), 5);
            assert!(matches!(doc.blocks[0].kind, BlockKind::Heading(1)));
            assert_eq!(doc.blocks[0].editor.read(cx).value().as_ref(), "标题");
            assert!(matches!(doc.blocks[3].kind, BlockKind::Bullet { indent: 0 }));
            assert_eq!(doc.blocks[3].editor.read(cx).value().as_ref(), "项目");
            assert!(matches!(&doc.blocks[4].kind, BlockKind::Code { lang } if lang == "rust"));
            assert_eq!(doc.blocks[4].editor.read(cx).value().as_ref(), "fn main() {}");
            let editor = doc.blocks[2].editor.clone();
            handle.update(cx, |_, window, cx| {
                editor.update(cx, |state, cx| state.set_selected_range(0..6, cx));
                let focus = editor.focus_handle(cx);
                window.focus(&focus, cx);
                panel.update(cx, |p, cx| {
                    p.text_apply_format(FormatAction::Underline, window, cx);
                });
            }).unwrap();
            let synced = panel.read(cx).text.editor.as_ref().unwrap().read(cx).value().to_string();
            assert!(synced.contains("<u>**加粗**</u>"), "{synced}");
            assert!(synced.contains("<span style=\"color: #ff8a16\">颜色</span>"), "{synced}");
            handle.update(cx, |_, window, cx| {
                panel.update(cx, |p, cx| p.text_set_mode(Mode::Code, window, cx));
            }).unwrap();
            assert!(panel.read(cx).text.rich.is_none());
            assert_eq!(panel.read(cx).text.editor.as_ref().unwrap().read(cx).value().as_ref(), synced);
            handle.update(cx, |_, window, cx| {
                panel.update(cx, |p, cx| p.text_set_mode(Mode::Render, window, cx));
                window.refresh();
                window.draw(cx).clear(cx);
            }).unwrap();
            assert_eq!(panel.read(cx).text.rich.as_ref().unwrap().blocks.len(), 5);
            let block2_id = panel.read(cx).text.rich.as_ref().unwrap().blocks[2].id;
            handle.update(cx, |_, window, cx| {
                panel.update(cx, |p, cx| {
                    let editor = p.text.rich.as_ref().unwrap().blocks[2].editor.clone();
                    editor.update(cx, |state, cx| state.set_selected_range(6..6, cx));
                    let enter = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("enter").unwrap(),
                        is_held: false, prefer_character_input: false,
                    };
                    assert!(p.text_rich_key(block2_id, &enter, window, cx));
                    assert_eq!(p.text.rich.as_ref().unwrap().blocks.len(), 6);
                    assert_eq!(p.text.rich.as_ref().unwrap().blocks[2].editor.read(cx).value().as_ref(), "加粗");
                    let next = p.text.rich.as_ref().unwrap().blocks[3].id;
                    let backspace = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("backspace").unwrap(),
                        is_held: false, prefer_character_input: false,
                    };
                    assert!(p.text_rich_key(next, &backspace, window, cx));
                    assert_eq!(p.text.rich.as_ref().unwrap().blocks.len(), 5);
                });
            }).unwrap();
            cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
    }
}

use super::*;

pub(super) fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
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
    pub(super) fn new(editor: &Entity<EditorState>, ranges: &InlineRanges, palette: NativePalette,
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

    pub(super) fn ranges(&self, cx: &App) -> InlineRanges {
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

    pub(super) fn toggle(&self, action: FormatAction, range: Range<usize>,
        palette: NativePalette, cx: &mut Context<CreationPanel>) {
        let style = glyph_style(action, palette);
        let collection = self.collection(action).expect("inline style");
        let next = toggle_range(&collection.get_ranges(cx), range);
        collection.set(next.into_iter().map(|range| TextDecoration::new(range, style.clone())).collect(), cx);
    }

    pub(super) fn set_color(&mut self, color: Option<u32>, range: Range<usize>, editor: &Entity<EditorState>,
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

    pub(super) fn subtract(&self, range: Option<&Range<usize>>, cx: &mut Context<CreationPanel>) {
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

impl RichBlock {
    pub(super) fn reset_inline(&mut self, ranges: &InlineRanges, palette: NativePalette, cx: &mut Context<CreationPanel>) {
        self.styles.dispose(cx);
        self.styles = InlineStyles::new(&self.editor, ranges, palette, cx);
    }
}

pub(super) fn split_ranges(ranges: &InlineRanges, start: usize, end: usize) -> (InlineRanges, InlineRanges) {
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

pub(super) fn append_ranges(left: &InlineRanges, right: &InlineRanges, shift: usize) -> InlineRanges {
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

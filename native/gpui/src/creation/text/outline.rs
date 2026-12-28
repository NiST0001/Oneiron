//! Cache per-line facts in rendered blocks. Fold them in document order for both editors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WritingStats {
    pub(super) chars: usize,
    pub(super) lines: usize,
    pub(super) paragraphs: usize,
    pub(super) minutes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OutlineItem {
    pub(super) title: String,
    pub(super) level: u8,
    pub(super) offset: usize,
    pub(super) line: usize,
    end: usize,
    pub(super) words: usize,
}

pub(super) fn writing_stats_label(stats: &WritingStats) -> String {
    crate::tr_format!("{} 字 · {} 行 · {} 段 · 约 {} 分钟", "{} chars · {} lines · {} paragraphs · ~{} min",
        stats.chars, stats.lines, stats.paragraphs, stats.minutes)
}

fn markdown_heading(line: &str) -> Option<(u8, String)> {
    let body = line.trim();
    let hashes = body.bytes().take_while(|b| *b == b'#').count();
    if hashes == 0 || hashes > 6 { return None; }
    let rest = &body[hashes..];
    if !rest.is_empty() && !rest.chars().next().is_some_and(char::is_whitespace) { return None; }
    let title = rest.trim().trim_end_matches('#').trim_end();
    (!title.is_empty()).then(|| (hashes as u8, title.to_owned()))
}

const CHAPTER_NUMERALS: &str = "零〇一二三四五六七八九十百千万两０１２３４５６７８９0123456789";
const CHAPTER_UNITS: &str = "卷部集篇章幕回节";
const CHAPTER_SPECIAL: [&str; 8] = ["序章", "序幕", "楔子", "引子", "尾声", "后记", "番外", "终章"];

pub(super) fn chapter_heading(line: &str) -> Option<(u8, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 48 { return None; }
    if trimmed.chars().any(|c| matches!(c, '，' | '。' | '；' | '！' | '？' | ',' | ';' | '!' | '?')) { return None; }
    let suspicious = |tail: &str| tail.starts_with('的') || tail.starts_with('是');
    if let Some(rest) = trimmed.strip_prefix('第') {
        let digits = rest.char_indices().find(|(_, c)| !CHAPTER_NUMERALS.contains(*c))
            .map_or(rest.len(), |(i, _)| i);
        if digits > 0 {
            let after = &rest[digits..];
            if let Some(unit) = after.chars().next() && CHAPTER_UNITS.contains(unit) {
                let tail = &after[unit.len_utf8()..];
                if !suspicious(tail) {
                    let level = if matches!(unit, '卷' | '部') { 1 } else { 2 };
                    return Some((level, trimmed.to_owned()));
                }
            }
        }
    }
    if let Some(word) = CHAPTER_SPECIAL.iter().find(|word| trimmed.starts_with(*word))
        && !suspicious(&trimmed[word.len()..]) { return Some((1, trimmed.to_owned())); }
    let lower = trimmed.to_ascii_lowercase();
    for (prefix, level) in [("chapter", 2), ("prologue", 1), ("epilogue", 1), ("interlude", 1)] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let boundary = rest.chars().next().is_none_or(|c| c.is_whitespace() || matches!(c, ':' | '：'));
            if boundary { return Some((level, trimmed.to_owned())); }
        }
    }
    None
}

#[derive(Clone)]
pub(super) struct Line {
    bytes: usize,
    chars: usize,
    fence: Option<char>,
    heading: Option<(u8, String)>,
}

pub(super) fn lines(text: &str) -> impl Iterator<Item = Line> + '_ {
    text.split('\n').map(|line| {
        let trimmed = line.trim_start();
        let fence = if trimmed.starts_with("```") { Some('`') }
            else if trimmed.starts_with("~~~") { Some('~') } else { None };
        Line {
            bytes: line.len(),
            chars: line.chars().filter(|ch| !ch.is_whitespace()).count(),
            fence,
            heading: markdown_heading(line).or_else(|| chapter_heading(line)),
        }
    })
}

pub(super) fn summarize(lines: impl Iterator<Item = Line>) -> (WritingStats, Vec<OutlineItem>) {
    let mut stats = WritingStats::default();
    let mut outline: Vec<OutlineItem> = Vec::new();
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut offset = 0;
    let mut fence = None;
    let mut trailing_blank = false;
    for line in lines {
        let before = stats.chars;
        stats.chars += line.chars;
        stats.lines += 1;
        stats.paragraphs += usize::from(line.chars > 0);
        trailing_blank = line.bytes == 0;
        if fence.is_some() {
            if line.fence == fence { fence = None; }
        } else if line.fence.is_some() {
            fence = line.fence;
        } else if let Some((level, title)) = line.heading {
            // The heading counts towards its parents, but not its own section.
            while let Some(&(index, start)) = open.last() {
                if outline[index].level < level { break; }
                outline[index].end = stats.lines - 1;
                outline[index].words = before - start;
                open.pop();
            }
            open.push((outline.len(), stats.chars));
            outline.push(OutlineItem { title, level, offset, line: stats.lines - 1, end: 0, words: 0 });
        }
        offset += line.bytes + 1;
    }
    for (index, start) in open {
        outline[index].words = stats.chars - start;
        outline[index].end = stats.lines;
    }
    stats.lines -= usize::from(trailing_blank);
    stats.minutes = stats.chars.div_ceil(300);
    (stats, outline)
}

// Ordinary typing changes one line. Keep the section tree and its folded ranges;
// only the containing sections' counts and subsequent byte offsets move.
pub(super) fn update_lines(cache: &mut [Line], stats: &mut WritingStats, outline: &mut [OutlineItem],
    edits: &[(gpui_base::input::InputEdit, gpui_base::input::Rope)]) -> bool {
    use gpui_base::input::RopeExt;
    let [(edit, after)] = edits else { return false; };
    let row = edit.start_position.row;
    if row != edit.old_end_position.row || row != edit.new_end_position.row || cache.len() != after.lines_len() {
        return false;
    }
    let last = row + 1 == cache.len();
    let old = &mut cache[row];
    let new = lines(&after.slice_line(row).to_string()).next().unwrap();
    if new.heading != old.heading || new.fence != old.fence { return false; }
    stats.chars = stats.chars - old.chars + new.chars;
    stats.paragraphs = stats.paragraphs - usize::from(old.chars > 0) + usize::from(new.chars > 0);
    if last { stats.lines = row + usize::from(new.bytes > 0); }
    stats.minutes = stats.chars.div_ceil(300);
    for h in outline {
        if h.line > row { h.offset = h.offset - old.bytes + new.bytes; }
        else if h.line < row && row < h.end { h.words = h.words - old.chars + new.chars; }
    }
    *old = new;
    true
}

#[cfg(test)]
fn single_line_edit(before: &str, after: &str, row: usize) -> (gpui_base::input::InputEdit, gpui_base::input::Rope) {
    use gpui_base::input::{InputEdit, Rope, RopeExt};
    let (old, new) = (Rope::from(before), Rope::from(after));
    let start_byte = old.line_start_offset(row);
    let old_end_byte = old.line_end_offset(row);
    let new_end_byte = new.line_end_offset(row);
    (InputEdit { start_byte, old_end_byte, new_end_byte, start_position: old.offset_to_point(start_byte),
        old_end_position: old.offset_to_point(old_end_byte), new_end_position: new.offset_to_point(new_end_byte) }, new)
}

#[test]
fn line_updates_keep_parent_counts_and_following_offsets() {
    let before = "# 总览\n## 章节\n内容\n## 下一章\n";
    let mut cache: Vec<_> = lines(before).collect();
    let (mut stats, mut outline) = summarize(lines(before));
    let mut old = before.to_owned();
    for (row, value) in [(2, "a🐟b c"), (2, ""), (4, "末尾"), (4, "")] {
        let mut parts: Vec<_> = old.split('\n').collect();
        parts[row] = value;
        let new = parts.join("\n");
        assert!(update_lines(&mut cache, &mut stats, &mut outline, &[single_line_edit(&old, &new, row)]));
        assert_eq!((stats.clone(), outline.clone()), summarize(lines(&new)));
        old = new;
    }
    let heading = old.replace("\n\n", "\n# 新章\n");
    assert!(!update_lines(&mut cache, &mut stats, &mut outline, &[single_line_edit(&old, &heading, 2)]));
}

#[test]
#[ignore = "synthetic CPU comparison of full and incremental writing statistics"]
fn writing_stats_cost() {
    use std::{hint::black_box, time::Instant};
    let a = "# 开始\n".to_owned() + &"## 小节\n普通正文示例与计数。\n".repeat(5000);
    let b = a.replacen("普通正文", "修改的正文", 1);
    let edits = [single_line_edit(&a, &b, 2), single_line_edit(&b, &a, 2)];
    let mut cache: Vec<_> = lines(&a).collect();
    let (mut stats, mut outline) = summarize(lines(&a));
    let start = Instant::now();
    for i in 0..100 { black_box(summarize(lines([&b, &a][i % 2]))); }
    let full = start.elapsed();
    let start = Instant::now();
    for i in 0..100 {
        assert!(update_lines(&mut cache, &mut stats, &mut outline, std::slice::from_ref(&edits[i % 2])));
        black_box((&stats, &outline));
    }
    eprintln!("100 edits: full={full:?} incremental={:?}", start.elapsed());
    assert_eq!((stats, outline), summarize(lines(&a)));
}

pub(super) fn fold_ranges(outline: &[OutlineItem]) -> Vec<gpui_base::input::FoldRange> {
    outline.iter().filter(|h| h.end > h.line + 1)
        .map(|h| gpui_base::input::FoldRange::new(h.line, h.end)).collect()
}

pub(super) fn active_outline(outline: &[OutlineItem], cursor: usize) -> Option<usize> {
    if outline.is_empty() { return None; }
    Some(outline.iter().rposition(|item| item.offset <= cursor).unwrap_or(0))
}

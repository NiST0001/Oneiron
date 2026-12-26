use super::*;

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
    pub(super) source: String,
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
            && ch.is_ascii_punctuation()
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

pub(super) fn color_open(source: &str) -> Option<(usize, u32)> {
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

pub(super) fn find_matching_close(source: &str, open: &str, close: &str) -> Option<usize> {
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
    let lines: Vec<_> = source.split('\n').collect();
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let start = index;
        let line = lines[index];
        index += 1;
        if let Some((fence, len, lang)) = fence_open(line) {
            while index < lines.len() && !fence_closes(lines[index], fence, len) {
                index += 1;
            }
            let text = lines[start + 1..index].join("\n");
            if index < lines.len() { index += 1; }
            blocks.push(ParsedBlock {
                source: lines[start..index].join("\n"),
                kind: BlockKind::Code { lang },
                inline: ParsedInline { text, ranges: InlineRanges::default() },
            });
        } else {
            let (prefix, kind) = code_block_prefix(line);
            let body = &line[prefix..];
            let content = if matches!(kind, BlockKind::Heading(_)) { body.trim() } else { body };
            blocks.push(ParsedBlock { source: line.into(), kind, inline: parse_inline(content) });
        }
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

pub(super) fn code_block_prefix(line: &str) -> (usize, BlockKind) {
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
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let escape_slash = ch == '\\' && chars.peek().is_none_or(|next| next.is_ascii_punctuation());
        if escape_slash || matches!(ch, '*' | '_' | '`' | '~' | '<' | '>') {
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

pub(super) fn backticks(text: &str, minimum: usize) -> String {
    let longest = text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    "`".repeat((longest + 1).max(minimum))
}

fn code_span(text: &str) -> String {
    let ticks = backticks(text, 1);
    if text.starts_with('`') || text.ends_with('`') || text.starts_with(' ') || text.ends_with(' ') {
        format!("{ticks} {text} {ticks}")
    } else {
        format!("{ticks}{text}{ticks}")
    }
}

fn protect_paragraph(markup: &str) -> String {
    let (_, kind) = code_block_prefix(markup);
    if kind == BlockKind::Paragraph { return markup.to_owned(); }
    let body = markup.trim_start_matches(' ');
    let marker = markup.len() - body.len() + body.bytes().take_while(u8::is_ascii_digit).count();
    format!("{}\\{}", &markup[..marker], &markup[marker..])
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

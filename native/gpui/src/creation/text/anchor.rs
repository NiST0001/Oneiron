use super::*;

pub(in crate::creation) fn capture(
    source: &str,
    cursor: usize,
    asset_id: &str,
    updated_at: u64,
) -> Option<Value> {
    let prefix = source.get(..cursor)?;
    let start = prefix.rfind('\n').map_or(0, |i| i + 1);
    let mut lines = source[start..].lines();
    let text = lines.next()?;
    if text.trim().is_empty() {
        return None;
    }
    Some(json!({
        "assetId": asset_id,
        "line": prefix.bytes().filter(|&b| b == b'\n').count() + 1,
        "text": text,
        "before": source[..start].lines().next_back().unwrap_or_default(),
        "after": lines.next().unwrap_or_default(),
        "updatedAt": updated_at,
    }))
}

pub(in crate::creation) fn resolve(source: &str, link: &Value) -> Option<(usize, bool)> {
    let text = link["text"].as_str()?;
    let before = link["before"].as_str().unwrap_or_default();
    let after = link["after"].as_str().unwrap_or_default();
    let original = link["line"].as_u64()? as usize;
    let mut lines = source.lines().peekable();
    let mut previous = "";
    let mut number = 0usize;
    let mut best = None;
    let mut tied = false;
    while let Some(line) = lines.next() {
        number += 1;
        let left = !before.trim().is_empty() && previous == before;
        let right = !after.trim().is_empty() && lines.peek() == Some(&after);
        previous = line;
        let exact = line == text;
        if line.trim().is_empty() || !(exact || left || right) {
            continue;
        }
        // Exact text outranks a rewrite. Distance only picks a preview for tied candidates.
        let score = (exact, u8::from(left) + u8::from(right));
        let distance = number.abs_diff(original);
        if let Some((top, nearest, _)) = best {
            if score < top {
                continue;
            }
            tied = score == top;
            if tied && distance >= nearest {
                continue;
            }
        }
        let offset = line.as_ptr() as usize - source.as_ptr() as usize;
        best = Some((score, distance, offset));
    }
    best.map(|((exact, _), _, offset)| (offset, !exact || tied))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_original_line_at_utf8_cursor_and_skips_blank_lines() {
        let source = "前\r\n  雨 🌧  \r\n后\r\n";
        let link = capture(source, source.find('🌧').unwrap(), "doc", 9).unwrap();
        assert_eq!(link, json!({"assetId":"doc", "line":2, "text":"  雨 🌧  ",
            "before":"前", "after":"后", "updatedAt":9}));
        assert_eq!(resolve(source, &link), Some(("前\r\n".len(), false)));
        assert!(capture(source, source.len(), "doc", 9).is_none());
        assert!(capture(" \t\n后", 1, "doc", 9).is_none());
    }

    #[test]
    fn follows_text_and_flags_rewrites_or_ambiguous_repetitions() {
        let link = capture("前\n雨\n后", "前\n".len(), "doc", 1).unwrap();
        assert_eq!(resolve("序\n前\n雨\n后", &link), Some(("序\n前\n".len(), false)));
        assert_eq!(resolve("雨\n前\n后", &link), Some((0, false)));
        assert_eq!(resolve("序\n前\n雪\n后", &link), Some(("序\n前\n".len(), true)));
        assert_eq!(resolve("雨\n前\n雨\n后", &link), Some(("雨\n前\n".len(), false)));
        assert_eq!(resolve("甲\n雨\n乙\n雨", &link), Some(("甲\n".len(), true)));
        assert_eq!(resolve("甲\n乙", &link), None);
    }
}

//! Shared Markdown code boundaries for the editor, chapter index and script breakdown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Fence {
    marker: char,
    len: usize,
    bare: bool,
}

impl Fence {
    pub(super) fn parse(line: &str) -> Option<(Self, &str)> {
        let trimmed = line.trim_start_matches(' ');
        if line.len() - trimmed.len() > 3 { return None; }
        let marker = trimmed.chars().next()?;
        if marker != '`' && marker != '~' { return None; }
        let len = trimmed.chars().take_while(|ch| *ch == marker).count();
        if len < 3 { return None; }
        let info = trimmed[len..].trim();
        if marker == '`' && info.contains('`') { return None; }
        Some((Self { marker, len, bare: info.is_empty() }, info))
    }

    pub(super) fn mark(line: &str) -> Option<Self> {
        Self::parse(line).map(|(mark, _)| mark)
    }

    pub(super) fn closes(self, candidate: Option<Self>) -> bool {
        candidate.is_some_and(|end| end.bare && end.marker == self.marker && end.len >= self.len)
    }
}

// Include both delimiter lines. Cached lines can be reused across block edits.
pub(super) fn in_code(open: &mut Option<Fence>, candidate: Option<Fence>) -> bool {
    if let Some(start) = *open {
        if start.closes(candidate) { *open = None; }
        true
    } else {
        *open = candidate;
        candidate.is_some()
    }
}

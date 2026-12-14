//! Pure Markdown structure owner: fenced code blocks and ATX headings (`INV-SINGLE-OWNER`).

/// Classification of one line relative to fenced-code state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FenceLine<'a> {
    /// Ordinary text outside any fence.
    Text,
    /// Opening fence carrying its trimmed info string (for example `yaml`).
    Open(&'a str),
    /// Content between an opening and its closing fence.
    Inside,
    /// Closing fence.
    Close,
}

/// Line-by-line state machine for backtick and tilde fences (length >= 3, up to 3 spaces of indent).
#[derive(Debug, Default)]
pub struct FenceTracker {
    open: Option<(char, usize)>,
}

/// Split a line into its up-to-3-space-indented body, or `None` when indented as code.
fn indented_body(line: &str) -> Option<&str> {
    let text = line.trim_end_matches(['\r', '\n']);
    let body = text.trim_start_matches(' ');
    (text.len() - body.len() <= 3).then_some(body)
}

impl FenceTracker {
    /// Advance by one line and classify it.
    pub fn step<'a>(&mut self, line: &'a str) -> FenceLine<'a> {
        let fence = indented_body(line).and_then(|body| {
            let ch = body.chars().next().filter(|c| matches!(c, '`' | '~'))?;
            let len = body.chars().take_while(|&c| c == ch).count();
            (len >= 3).then_some((ch, len, body[len..].trim()))
        });
        match (self.open, fence) {
            (None, Some((ch, len, info))) if ch != '`' || !info.contains('`') => {
                self.open = Some((ch, len));
                FenceLine::Open(info)
            }
            (Some((open_ch, open_len)), Some((ch, len, "")))
                if ch == open_ch && len >= open_len =>
            {
                self.open = None;
                FenceLine::Close
            }
            (Some(_), _) => FenceLine::Inside,
            (None, _) => FenceLine::Text,
        }
    }
}

/// ATX heading level (`1..=6`) and trimmed text of `line`, or `None` when it is not a heading
/// (including lines indented four or more spaces, which are indented code).
pub fn parse_atx_heading(line: &str) -> Option<(usize, &str)> {
    let body = indented_body(line)?;
    let level = body.bytes().take_while(|&b| b == b'#').count();
    let rest = body.get(level..)?;
    ((1..=6).contains(&level) && rest.chars().next().is_none_or(char::is_whitespace))
        .then(|| (level, rest.trim()))
}

use crate::contracts::guard::effect::guard_enum;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

guard_enum!(
    /// Taxonomy of invisible, bidirectional, tag, or invalid-UTF-8 sequences rejected fail-closed.
    HiddenUnicodeKind,
    "hidden unicode kind",
    {
        BidiControl => "bidi_control",
        ZeroWidth => "zero_width",
        TagCharacter => "tag_character",
        InvalidUtf8InTextClaim => "invalid_utf8_in_text_claim",
    }
);

/// Single hidden-Unicode or invalid-UTF-8 hit located by 1-based line and UTF-8 byte offset.
pub(super) struct HiddenUnicodeHit {
    pub(super) kind: HiddenUnicodeKind,
    pub(super) line: usize,
    pub(super) byte_offset: usize,
    pub(super) message: String,
}

fn classify_hidden_unicode(ch: char, byte_offset: usize) -> Option<HiddenUnicodeKind> {
    match ch {
        '\u{E0000}'..='\u{E007F}' => Some(HiddenUnicodeKind::TagCharacter),
        '\u{061C}'
        | '\u{200E}'
        | '\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2066}'..='\u{2069}' => Some(HiddenUnicodeKind::BidiControl),
        '\u{00AD}' | '\u{200B}'..='\u{200D}' | '\u{2060}' => Some(HiddenUnicodeKind::ZeroWidth),
        // Allow a leading UTF-8 BOM at byte 0; reject mid-file BOMs fail-closed.
        '\u{FEFF}' if byte_offset > 0 => Some(HiddenUnicodeKind::ZeroWidth),
        _ => None,
    }
}

/// Validate UTF-8 and scan text for hidden Unicode characters, stopping after `max_hits`.
pub(super) fn scan_hidden_unicode(
    bytes: &[u8],
    max_hits: usize,
) -> (Option<&str>, Vec<HiddenUnicodeHit>) {
    let text = match std::str::from_utf8(bytes) {
        Ok(valid) => valid,
        Err(err) => {
            let offset = err.valid_up_to();
            let line = bytes[..offset].iter().filter(|b| **b == b'\n').count() + 1;
            return (
                None,
                vec![HiddenUnicodeHit {
                    kind: HiddenUnicodeKind::InvalidUtf8InTextClaim,
                    line,
                    byte_offset: offset,
                    message: format!("invalid UTF-8 bytes in diff entry at byte offset {offset}"),
                }],
            );
        }
    };
    let mut hits = Vec::new();
    let mut line = 1usize;
    for (byte_offset, ch) in text.char_indices() {
        if ch == '\n' {
            line += 1;
            continue;
        }
        if let Some(kind) = classify_hidden_unicode(ch, byte_offset) {
            hits.push(HiddenUnicodeHit {
                kind,
                line,
                byte_offset,
                message: format!("hidden Unicode U+{:04X} ({kind})", ch as u32),
            });
            if hits.len() >= max_hits {
                break;
            }
        }
    }
    (Some(text), hits)
}

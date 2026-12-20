//! The canonical AST string-literal decoder, driven only by a profile's compiled string-literal declarations.

use super::syntax::text;
use crate::languages::types::{CompiledSyntaxGrammar, StringLiteralSpec, StringRole};
use tree_sitter::Node as Syntax;

/// The constant text of the string-literal `node`. Regular, raw, raw-tagged, escaped, empty, and UTF-8 byte
/// literals decode, as do declared concatenations of such fragments; non-literals, interpolated literals, byte
/// literals that are not UTF-8, and concatenations mixing byte and text fragments are `None`.
pub(crate) fn decode_string_literal(
    grammar: &CompiledSyntaxGrammar,
    node: Syntax<'_>,
    source: &str,
) -> Option<String> {
    let spec = grammar.string_literals()?;
    let (mut out, mut bytes) = (Vec::new(), None);
    match grammar.string_role(node.kind_id())? {
        StringRole::Literal => decode_fragment(grammar, spec, node, source, &mut bytes, &mut out)?,
        StringRole::Concat => {
            let mut cursor = node.walk();
            for part in node
                .named_children(&mut cursor)
                .filter(|part| !part.is_extra())
            {
                if grammar.string_role(part.kind_id()) != Some(StringRole::Literal) {
                    return None;
                }
                decode_fragment(grammar, spec, part, source, &mut bytes, &mut out)?;
            }
        }
        _ => return None,
    }
    String::from_utf8(out).ok()
}

/// Appends the decoded bytes of the literal fragment `node` to `out`; all fragments of one literal must agree on
/// `bytes` (whether they are byte literals).
fn decode_fragment(
    grammar: &CompiledSyntaxGrammar,
    spec: &StringLiteralSpec,
    node: Syntax<'_>,
    source: &str,
    bytes: &mut Option<bool>,
    out: &mut Vec<u8>,
) -> Option<()> {
    let prefix = text(node, source)
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    let tagged = grammar.raw_tag().is_some_and(|tag| {
        node.parent()
            .filter(|call| call.kind_id() == tag.call)
            .and_then(|call| call.child_by_field_id(tag.callee))
            .filter(|member| member.kind_id() == tag.member)
            .is_some_and(|member| {
                tag.parts.iter().all(|&(field, want)| {
                    member
                        .child_by_field_id(field)
                        .is_some_and(|part| text(part, source) == want)
                })
            })
    });
    let raw = tagged || prefix.chars().any(|c| spec.raw_prefixes.contains(c));
    let is_bytes = prefix.chars().any(|c| spec.byte_prefixes.contains(c));
    if *bytes.get_or_insert(is_bytes) != is_bytes {
        return None;
    }
    // The body spans the content and escape parts, so an escape split across parts decodes as one.
    let mut body: Option<std::ops::Range<usize>> = None;
    let mut child = node.child(0);
    while let Some(part) = child {
        match grammar.string_role(part.kind_id()) {
            Some(StringRole::Interpolation) => return None,
            Some(StringRole::Content | StringRole::Escape) => {
                let start = body.map_or(part.start_byte(), |span| span.start);
                body = Some(start..part.end_byte());
            }
            _ => {}
        }
        child = part.next_sibling();
    }
    let body_range = if spec.content.is_empty() {
        let count = node.child_count();
        let start = node
            .child(0)
            .filter(|c| !c.is_named())
            .map_or(node.start_byte(), |c| c.end_byte());
        let end = count
            .checked_sub(1)
            .and_then(|i| node.child(i))
            .filter(|c| !c.is_named() && c.start_byte() >= start)
            .map_or(node.end_byte(), |c| c.start_byte());
        start..end
    } else {
        body.unwrap_or_default()
    };
    let body = source.get(body_range)?;
    if raw {
        out.extend_from_slice(body.as_bytes());
        return Some(());
    }
    unescape_into(body, spec, is_bytes, out)
}

/// Appends `text` with standard, bell, octal, and UTF-16 surrogate-pair escapes (each when declared), hex and
/// Unicode escapes, and line continuations decoded; unknown escapes are their character when declared and stay
/// verbatim otherwise. A `\xNN` or octal code is one byte in a byte literal and one character otherwise; a byte
/// literal has no Unicode escapes.
fn unescape_into(
    text: &str,
    spec: &StringLiteralSpec,
    bytes: bool,
    out: &mut Vec<u8>,
) -> Option<()> {
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            push_char(out, ch);
            continue;
        }
        let escape = chars.as_str();
        let decoded = match chars.next()? {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'a' if spec.bell_escape => '\u{7}',
            // A line continuation: an escaped LF or CRLF line break.
            '\n' | '\r' if escape.starts_with('\n') || escape.starts_with("\r\n") => {
                let rest = escape.trim_start_matches('\r').strip_prefix('\n')?;
                chars = if spec.continuation_skips_indent {
                    rest.trim_start_matches([' ', '\t', '\n', '\r']).chars()
                } else {
                    rest.chars()
                };
                continue;
            }
            '0'..='7' if spec.octal_escapes => {
                let digits = escape.bytes().take(3);
                let len = digits.take_while(|b| (b'0'..=b'7').contains(b)).count();
                push_code(out, u32::from_str_radix(&escape[..len], 8).ok()?, bytes)?;
                chars = escape[len..].chars();
                continue;
            }
            '0' => '\0',
            'x' => {
                push_code(out, hex_digits(&mut chars, 2)?, bytes)?;
                continue;
            }
            'u' if !bytes && spec.utf16_surrogates => utf16_escape(&mut chars)?,
            'u' if !bytes => char::from_u32(hex_digits(&mut chars, 4)?)?,
            'U' if !bytes => char::from_u32(hex_digits(&mut chars, 8)?)?,
            quote @ ('\\' | '\'' | '"' | '`') => quote,
            other if spec.identity_unknown_escapes => other,
            other => {
                out.push(b'\\');
                other
            }
        };
        push_char(out, decoded);
    }
    Some(())
}

fn push_char(out: &mut Vec<u8>, ch: char) {
    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
}

/// Appends `code` as one byte in a byte literal and as one character otherwise.
fn push_code(out: &mut Vec<u8>, code: u32, bytes: bool) -> Option<()> {
    if bytes {
        out.push(u8::try_from(code).ok()?);
    } else {
        push_char(out, char::from_u32(code)?);
    }
    Some(())
}

/// A `\u` escape after its `u`, joining a high surrogate with the `\u` low surrogate that must follow it.
fn utf16_escape(chars: &mut std::str::Chars<'_>) -> Option<char> {
    let unit = hex_digits(chars, 4)?;
    if !(0xD800..0xDC00).contains(&unit) {
        return char::from_u32(unit);
    }
    let mut rest = chars.as_str().strip_prefix("\\u")?.chars();
    let low = hex_digits(&mut rest, 4)?
        .checked_sub(0xDC00)
        .filter(|low| *low < 0x400)?;
    *chars = rest;
    char::from_u32(0x10000 + ((unit - 0xD800) << 10) + low)
}

/// Reads a `{hex}` group or exactly `width` hex digits from `chars`.
fn hex_digits(chars: &mut std::str::Chars<'_>, width: usize) -> Option<u32> {
    let rest = chars.as_str();
    let (digits, consumed) = match rest.strip_prefix('{') {
        Some(braced) => {
            let end = braced.find('}')?;
            (&braced[..end], end + 2)
        }
        None => (rest.get(..width)?, width),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    *chars = rest[consumed..].chars();
    Some(value)
}

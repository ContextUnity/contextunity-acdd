//! Markdown text escaping and code-span primitives.

fn longest_backticks(value: &str) -> usize {
    let (mut longest, mut current) = (0, 0);
    for ch in value.chars() {
        current = if ch == '`' { current + 1 } else { 0 };
        longest = longest.max(current);
    }
    longest
}

pub(super) fn inline_code(value: &str) -> String {
    let delim = "`".repeat(longest_backticks(value) + 1);
    if value.starts_with(['`', ' ']) || value.ends_with(['`', ' ']) {
        format!("{delim} {value} {delim}")
    } else {
        format!("{delim}{value}{delim}")
    }
}

pub(super) fn append_fenced_block(out: &mut String, lang: &str, code: &str, depth: usize) {
    let fence = "`".repeat(longest_backticks(code).max(2) + 1);
    indent(out, depth);
    out.push_str(&format!("{fence}{lang}\n{code}"));
    if !code.ends_with('\n') {
        out.push('\n');
    }
    indent(out, depth);
    out.push_str(&format!("{fence}\n"));
}

pub(super) fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

pub(super) fn escape_label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('*', "\\*")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

pub(super) fn escape_text(value: &str) -> String {
    value.replace(['\n', '\r'], " ")
}

/// Deterministically spotlights untrusted/external tool output in Markdown without altering JSON
/// schemas or mutating the inner payload beyond fence-safe wrapping.
pub(super) fn spotlight_untrusted(source_label: &str, text: &str) -> String {
    let label = escape_text(source_label).replace("-->", "--\\>");
    if text.ends_with('\n') {
        format!("<!-- untrusted-provenance: {label} -->\n{text}<!-- /untrusted-provenance -->\n")
    } else {
        format!("<!-- untrusted-provenance: {label} -->\n{text}\n<!-- /untrusted-provenance -->")
    }
}

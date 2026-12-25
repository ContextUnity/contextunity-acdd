use std::path::{Path, PathBuf};

pub(super) fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read_dir({}): {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Strip Rust `//` line comments and `/* ... */` block comments while preserving code tokens.
fn strip_rust_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut block_depth = 0usize;
    let mut in_string = false;

    while i < bytes.len() {
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
                continue;
            }
            if bytes[i] == b'\n' {
                out.push('\n');
            }
            i += 1;
            continue;
        }

        if in_string {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
        }
        out.push(bytes[i] as char);
        i += 1;
    }

    out
}

fn skip_literal(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes[i] == b'\'' {
        if i + 3 < bytes.len() && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
            return Some(i + 4);
        }
        if i + 2 < bytes.len() && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
            return Some(i + 3);
        }
    }
    if bytes[i] == b'"' {
        let mut j = i + 1;
        while j < bytes.len() {
            if bytes[j] == b'\\' && j + 1 < bytes.len() {
                j += 2;
            } else if bytes[j] == b'"' {
                return Some(j + 1);
            } else {
                j += 1;
            }
        }
        return Some(bytes.len());
    }
    if bytes[i] == b'r' {
        let hashes = bytes[i + 1..].iter().take_while(|b| **b == b'#').count();
        let q = i + 1 + hashes;
        if q < bytes.len() && bytes[q] == b'"' {
            let mut j = q + 1;
            while j < bytes.len() {
                if bytes[j] == b'"'
                    && j + hashes < bytes.len()
                    && bytes[j + 1..=j + hashes].iter().all(|b| *b == b'#')
                {
                    return Some(j + 1 + hashes);
                }
                j += 1;
            }
            return Some(bytes.len());
        }
    }
    None
}

pub(super) fn scan_balanced_end(
    bytes: &[u8],
    start: usize,
    open: u8,
    close: u8,
    allow_semi: bool,
) -> usize {
    let (mut depth, mut seen_open, mut pos) = (0usize, false, start);
    while pos < bytes.len() {
        if let Some(next) = skip_literal(bytes, pos) {
            pos = next;
        } else if bytes[pos] == open {
            seen_open = true;
            depth += 1;
            pos += 1;
        } else if bytes[pos] == close && depth > 0 {
            depth -= 1;
            pos += 1;
            if depth == 0 {
                break;
            }
        } else if allow_semi && bytes[pos] == b';' && depth == 0 && !seen_open {
            pos += 1;
            break;
        } else {
            pos += 1;
        }
    }
    pos
}

fn strip_cfg_test_items(code: &str) -> String {
    let (bytes, mut out, mut i) = (code.as_bytes(), String::with_capacity(code.len()), 0usize);
    while i < bytes.len() {
        if let Some(next) = skip_literal(bytes, i) {
            out.push_str(&code[i..next]);
            i = next;
            continue;
        }
        if bytes[i..].starts_with(b"#[") {
            let j = scan_balanced_end(bytes, i, b'[', b']', false);
            let compact: String = code[i..j].chars().filter(|c| !c.is_whitespace()).collect();
            let is_test = compact
                .strip_prefix("#[cfg(")
                .and_then(|s| s.strip_suffix(")]"))
                .is_some_and(|inner| {
                    inner
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                        .any(|t| t == "test")
                });
            if is_test {
                i = scan_balanced_end(bytes, j, b'{', b'}', true);
                continue;
            }
            out.push_str(&code[i..j]);
            i = j;
            continue;
        }
        let ch = code[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn contains_brace_std_import(code: &str, mod_name: &str) -> bool {
    for line in code.lines() {
        let trimmed = line.trim();
        if trimmed.contains("std::{") {
            let after = trimmed.split("std::{").nth(1).unwrap_or("");
            let inside = after.split('}').next().unwrap_or("");
            for part in inside.split(',') {
                let item = part.trim().split("::").next().unwrap_or("").trim();
                if item == mod_name {
                    return true;
                }
            }
        }
    }
    false
}

#[path = "state_boundaries/crate_and_bridge.rs"]
mod crate_and_bridge;
#[path = "state_boundaries/host_isolation_fences.rs"]
mod host_isolation_fences;
#[path = "state_boundaries/single_owner_fences.rs"]
mod single_owner_fences;

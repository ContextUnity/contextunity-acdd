//! Markdown relative-link rewriting and validation for spec archive commits.

use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::resolve_relative_path;
use std::fs;
use std::path::Path;

pub(super) struct RewrittenDoc {
    pub(super) relpath: String,
    pub(super) original: String,
    pub(super) updated: String,
}

pub(super) struct PreparedArchiveRewrites {
    pub(super) archive_markdown: String,
    pub(super) updated_docs: Vec<RewrittenDoc>,
}

pub(super) fn prepare_archive_link_rewrites(
    worktree: &Path,
    norm_spec: &str,
    norm_archive: &str,
    archive_markdown: &str,
) -> Result<PreparedArchiveRewrites, AcddError> {
    let spec_dir = norm_spec.rfind('/').map_or("", |i| &norm_spec[..i]);
    let archive_dir = norm_archive.rfind('/').map_or("", |i| &norm_archive[..i]);
    let mut errors = Vec::new();
    let links = ArchiveLinks {
        worktree,
        norm_spec,
        norm_archive,
    };

    let archive_markdown = process_markdown_links(archive_markdown, |line_no, path_part| {
        let new_path = if spec_dir == archive_dir {
            path_part.to_owned()
        } else if let Some(res) = resolve_relative_path(spec_dir, path_part) {
            relative_path_between(
                archive_dir,
                if res == norm_spec { norm_archive } else { &res },
            )
        } else {
            path_part.to_owned()
        };
        links.check(
            norm_archive,
            line_no,
            archive_dir,
            &new_path,
            true,
            &mut errors,
        );
        (new_path != path_part).then_some(new_path)
    });

    let candidate_docs =
        collect_archive_candidate_docs(worktree, spec_dir, norm_spec, norm_archive);

    let mut updated_docs = Vec::new();
    for doc_rel in candidate_docs {
        let Ok(original) =
            acdd_core::fs::confined_io::read_confined_utf8(worktree, Path::new(&doc_rel))
        else {
            continue;
        };
        let doc_dir = doc_rel.rfind('/').map_or("", |i| &doc_rel[..i]);
        let updated = process_markdown_links(&original, |line_no, path_part| {
            let rewritten = resolve_relative_path(doc_dir, path_part)
                .filter(|r| r == norm_spec)
                .map(|_| relative_path_between(doc_dir, norm_archive));
            let effective = rewritten.as_deref().unwrap_or(path_part);
            links.check(&doc_rel, line_no, doc_dir, effective, false, &mut errors);
            rewritten
        });
        if updated != original {
            updated_docs.push(RewrittenDoc {
                relpath: doc_rel,
                original,
                updated,
            });
        }
    }

    if !errors.is_empty() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "post-archive docs check failed with broken relative links: {}",
                errors.join("; ")
            ),
        ));
    }
    Ok(PreparedArchiveRewrites {
        archive_markdown,
        updated_docs,
    })
}

fn collect_archive_candidate_docs(
    worktree: &Path,
    spec_dir: &str,
    norm_spec: &str,
    norm_archive: &str,
) -> Vec<String> {
    let mut candidate_docs = Vec::new();
    if fs::symlink_metadata(worktree.join("ROADMAP.md")).is_ok_and(|m| m.is_file()) {
        candidate_docs.push("ROADMAP.md".to_owned());
    }
    let spec_dir_abs = if spec_dir.is_empty() {
        worktree.to_path_buf()
    } else {
        worktree.join(spec_dir)
    };
    if let Ok(entries) = fs::read_dir(&spec_dir_abs) {
        let mut siblings: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|ft| ft.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .map(|n| {
                if spec_dir.is_empty() {
                    n
                } else {
                    format!("{spec_dir}/{n}")
                }
            })
            .filter(|rel| rel != norm_spec && rel != norm_archive)
            .collect();
        siblings.sort();
        candidate_docs.extend(siblings);
    }
    candidate_docs
}

fn relative_path_between(from_dir: &str, to_path: &str) -> String {
    let from_parts: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to_parts: Vec<&str> = to_path.split('/').filter(|s| !s.is_empty()).collect();
    let common = from_parts
        .iter()
        .zip(to_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = vec![".."; from_parts.len() - common];
    out.extend_from_slice(&to_parts[common..]);
    if out.is_empty() {
        ".".to_owned()
    } else {
        out.join("/")
    }
}

/// Workspace and the spec -> archive move that relative doc links are checked against.
struct ArchiveLinks<'a> {
    worktree: &'a Path,
    norm_spec: &'a str,
    norm_archive: &'a str,
}

impl ArchiveLinks<'_> {
    fn check(
        &self,
        doc_relpath: &str,
        line_no: usize,
        doc_dir: &str,
        path_part: &str,
        is_archive: bool,
        errors: &mut Vec<String>,
    ) {
        match resolve_relative_path(doc_dir, path_part) {
            None => errors.push(format!(
                "{doc_relpath}:{line_no}: link escapes workspace '{path_part}'"
            )),
            Some(r) if r == self.norm_spec => errors.push(format!(
                "{doc_relpath}:{line_no}: dangling link '{path_part}'"
            )),
            Some(r)
                if r != self.norm_archive
                    && (!is_archive || acdd_core::fs::workspace_paths::is_doc_path(&r))
                    && !checked_child(self.worktree, Path::new(&r)).is_ok_and(|p| p.exists()) =>
            {
                errors.push(format!(
                    "{doc_relpath}:{line_no}: missing target '{path_part}'"
                ));
            }
            _ => {}
        }
    }
}

fn rewrite_link_target(
    inner: &str,
    on_link: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let trimmed = inner.trim();
    let (url_part, tail) = trimmed
        .find(char::is_whitespace)
        .map_or((trimmed, ""), |w| (&trimmed[..w], &trimmed[w..]));
    let (wrap, raw) = url_part
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .map_or((false, url_part), |u| (true, u));
    let (pq, frag) = raw.find('#').map_or((raw, ""), |p| (&raw[..p], &raw[p..]));
    let (path, query) = pq.find('?').map_or((pq, ""), |p| (&pq[..p], &pq[p..]));
    let is_ext = trimmed.starts_with('#')
        || trimmed.starts_with('/')
        || trimmed.split_once(':').is_some_and(|(s, _)| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        });
    if path.is_empty() || is_ext {
        return None;
    }
    let rep = on_link(path)?;
    let (open, close) = if wrap { ("<", ">") } else { ("", "") };
    Some(format!("{open}{rep}{query}{frag}{close}{tail}"))
}

fn process_markdown_links(
    text: &str,
    mut on_link: impl FnMut(usize, &str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fences = acdd_core::markdown::FenceTracker::default();
    for (idx, line) in text.split_inclusive('\n').enumerate() {
        if fences.step(line) != acdd_core::markdown::FenceLine::Text {
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let (mut i, mut in_code) = (0usize, false);
        while i < bytes.len() {
            if bytes[i] == b'`' {
                in_code = !in_code;
                out.push('`');
                i += 1;
                continue;
            }
            if !in_code && bytes[i] == b']' && bytes.get(i + 1) == Some(&b'(') {
                if let Some(close) = bytes[i + 2..].iter().position(|&b| b == b')') {
                    let inner = &line[i + 2..i + 2 + close];
                    let rewritten = rewrite_link_target(inner, |path| on_link(idx + 1, path));
                    out.push_str("](");
                    out.push_str(rewritten.as_deref().unwrap_or(inner));
                    out.push(')');
                    i += close + 3;
                    continue;
                }
            }
            let clen = line[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&line[i..i + clen]);
            i += clen;
        }
    }
    out
}

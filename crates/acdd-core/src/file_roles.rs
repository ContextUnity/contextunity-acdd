//! Canonical workspace file-role classifier (`INV-FILE-ROLE-SINGLE-OWNER`).
//!
//! One case policy (ASCII lowercase), built-in path conventions, and configured inputs decide
//! whether a path is production, test, bench, archive, generated, or documentation.

use crate::contracts::facts::FileRole;
use crate::path_policy::{glob_matches, normalize_rel_path};

/// Directory name of archived collections; consumers match it through `has_archive_segment`.
const ARCHIVE_DIR: &str = "archive";

const DOC_EXTENSIONS: &[&str] = &["md", "mdx", "markdown", "rst", "adoc"];
const GENERATED_SUFFIXES: &[&str] = &[
    "_pb2.py",
    "_pb2_grpc.py",
    "_pb2.pyi",
    "_pb2_grpc.pyi",
    ".g.ts",
    ".pb.go",
    ".pb.rs",
    ".g.dart",
    ".designer.cs",
    ".min.js",
    ".min.css",
];
const TEST_FILE_SUFFIXES: &[&str] = &["_test.go", "_test.py", "_spec.rb"];
/// Language conventions where a leading `test_` marks a test file; Rust uses `tests.rs`/`tests/`, so `src/test_*.rs` is production.
const TEST_PREFIX_EXCLUDED_EXTENSIONS: &[&str] = &["rs"];
/// Number of leading lines scanned for a generated-code marker.
const GENERATED_HEADER_LINES: usize = 10;
const GENERATED_HEADER_MARKERS: &[&str] = &["@generated", "do not edit", "code generated"];

/// Pure byte-level line-length and whitespace-ratio summary for content-shape classification.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct ContentShapeStats {
    byte_len: usize,
    line_count: usize,
    whitespace_bytes: usize,
}

impl ContentShapeStats {
    fn from_bytes(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        let mut newlines = 0usize;
        let mut whitespace_bytes = 0usize;
        for &b in bytes {
            if b == b'\n' {
                newlines += 1;
            }
            if b.is_ascii_whitespace() {
                whitespace_bytes += 1;
            }
        }
        let trailing_newline = usize::from(bytes.ends_with(b"\n"));
        Self {
            byte_len: bytes.len(),
            line_count: newlines.saturating_sub(trailing_newline) + 1,
            whitespace_bytes,
        }
    }

    const fn mean_line_bytes(&self) -> usize {
        match self.byte_len.checked_div(self.line_count) {
            Some(mean) => mean,
            None => 0,
        }
    }

    fn whitespace_ratio(&self) -> f64 {
        if self.byte_len == 0 {
            0.0
        } else {
            self.whitespace_bytes as f64 / self.byte_len as f64
        }
    }

    fn is_minified(&self) -> bool {
        use crate::contracts::limits::ingestion;
        self.byte_len >= ingestion::MINIFIED_MIN_BYTES
            && self.mean_line_bytes() >= ingestion::MINIFIED_MEAN_LINE_BYTES
            && self.whitespace_ratio() <= ingestion::MINIFIED_MAX_WHITESPACE_RATIO
    }
}

/// Source-derived evidence that a file is generated, supplied by extraction (the classifier itself performs no I/O).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GeneratedEvidence {
    /// No generated marker was observed.
    #[default]
    Absent,
    /// A generated-code marker appears in a comment within the file header window.
    Header,
    /// The language profile reports a declaration-only file (compiled `.pyi`/`.d.ts` companion or ambient stub).
    DeclarationStub,
    /// Byte-level line density and whitespace ratio match a minified bundle.
    MinifiedShape,
}

impl GeneratedEvidence {
    /// Inspect header comment lines and byte-level content shape; header markers take precedence over shape.
    pub fn from_source(source: &str) -> Self {
        let found = source
            .lines()
            .take(GENERATED_HEADER_LINES)
            .map(str::trim_start)
            .filter(|line| is_comment_line(line))
            .any(|line| {
                let line = line.to_ascii_lowercase();
                GENERATED_HEADER_MARKERS.iter().any(|m| line.contains(m))
            });
        if found {
            Self::Header
        } else if ContentShapeStats::from_bytes(source.as_bytes()).is_minified() {
            Self::MinifiedShape
        } else {
            Self::Absent
        }
    }
}

/// Language-neutral comment-line prefixes; `#` excludes Rust attributes and shebangs.
fn is_comment_line(line: &str) -> bool {
    ["//", "/*", "*", "--", "<!--", ";"]
        .iter()
        .any(|prefix| line.starts_with(prefix))
        || (line.starts_with('#') && !line.starts_with("#[") && !line.starts_with("#!"))
}

/// Declared `file_roles:` pattern lists from `acdd.yaml`; `production` wins over the built-in test, bench, and generated conventions.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileRolePatterns {
    /// Paths that are production code even when a built-in convention says otherwise.
    pub production: Vec<String>,
    /// Extra test paths (merged with framework manifest `test_context_paths` at ingest).
    pub test: Vec<String>,
    /// Extra generated-file paths.
    pub generated: Vec<String>,
}

/// Configured inputs layered over the built-in path conventions.
#[derive(Debug, Clone)]
pub struct FileRoleConfig {
    /// Declared role patterns.
    pub patterns: FileRolePatterns,
    /// Documentation roots (`docs:` entries and spec collection paths, directories or globs); `archive` segments under them classify as archived.
    pub documentation_roots: Vec<String>,
}

impl FileRoleConfig {
    /// Inputs declared in `acdd.yaml`: `file_roles:` patterns and documentation roots (`docs:` entries, default
    /// `docs`, plus spec collection paths). Ingest layers framework `test_context_paths` over `patterns.test`.
    pub fn from_adapter(adapter: &crate::config::Adapter) -> Self {
        let mut documentation_roots = adapter.docs.clone();
        if documentation_roots.is_empty() {
            documentation_roots = Self::default().documentation_roots;
        }
        documentation_roots.extend(
            adapter
                .specs
                .values()
                .flat_map(|spec| spec.patterns())
                .map(str::to_owned),
        );
        Self {
            patterns: adapter.file_roles.clone(),
            documentation_roots,
        }
    }
}

impl Default for FileRoleConfig {
    fn default() -> Self {
        Self {
            patterns: FileRolePatterns::default(),
            documentation_roots: vec!["docs".to_owned()],
        }
    }
}

/// Single classifier for every file-role decision in the workspace.
#[derive(Debug, Clone, Default)]
pub struct FileRoleClassifier {
    config: FileRoleConfig,
}

/// Return `true` when `path` matches a directory, exact name, or `prefix*suffix` pattern.
fn matches_role_pattern(path: &str, raw_pattern: &str) -> bool {
    let Some(pat) = normalize_rel_path(raw_pattern.trim().trim_matches('/')) else {
        return false;
    };
    let pat = pat.to_ascii_lowercase();
    if let Some((prefix, suffix)) = pat.split_once('*') {
        let name = path.rsplit('/').next().unwrap_or(path);
        return [name, path].into_iter().any(|c| {
            c.len() >= prefix.len() + suffix.len() && c.starts_with(prefix) && c.ends_with(suffix)
        });
    }
    path == pat
        || path.starts_with(&format!("{pat}/"))
        || path.contains(&format!("/{pat}/"))
        || path.ends_with(&format!("/{pat}"))
}

/// Whether any directory segment of `rel` is `archive` (ASCII case-insensitive).
pub fn has_archive_segment(rel: &str) -> bool {
    rel.split(['/', '\\'])
        .any(|segment| segment.eq_ignore_ascii_case(ARCHIVE_DIR))
}

/// Whether `path` or one of its leading directories matches a documentation root (literal directory or glob).
fn under_doc_root(path: &str, roots: &[String]) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    roots.iter().any(|root| {
        let root = root.trim_end_matches('/').to_ascii_lowercase();
        (1..=segments.len()).any(|k| glob_matches(&root, &segments[..k].join("/")))
    })
}

impl FileRoleClassifier {
    /// Build a classifier from configured inputs.
    pub fn new(config: FileRoleConfig) -> Self {
        Self { config }
    }

    /// Classify a workspace-relative path; separators and case are normalized once here.
    pub fn classify(&self, rel: &str) -> FileRole {
        self.classify_with(rel, GeneratedEvidence::Absent)
    }

    /// Classify with extraction-supplied generated evidence; declared `production` patterns still win over it.
    pub fn classify_with(&self, rel: &str, evidence: GeneratedEvidence) -> FileRole {
        let lowered = rel.replace('\\', "/").to_ascii_lowercase();
        let path = normalize_rel_path(&lowered).unwrap_or(lowered);
        let path = path.as_str();
        let cfg = &self.config;
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let ext = file.rsplit_once('.').map_or("", |(_, e)| e);
        let matches_any =
            |patterns: &[String]| patterns.iter().any(|p| matches_role_pattern(path, p));
        let in_doc_root = under_doc_root(path, &cfg.documentation_roots);
        if in_doc_root && has_archive_segment(dir) {
            return FileRole::Archive;
        }
        if in_doc_root || DOC_EXTENSIONS.contains(&ext) {
            return FileRole::Documentation;
        }
        if matches_any(&cfg.patterns.production) {
            return FileRole::Production;
        }
        if evidence != GeneratedEvidence::Absent
            || matches_any(&cfg.patterns.generated)
            || path.starts_with("generated/")
            || path.contains("/generated/")
            || file.contains(".generated.")
            || file.contains(".gen.")
            || GENERATED_SUFFIXES.iter().any(|s| file.ends_with(s))
        {
            return FileRole::Generated;
        }
        let in_dir = |names: &[&str]| dir.split('/').any(|s| names.contains(&s));
        if in_dir(&["benches", "bench", "benchmarks"]) {
            return FileRole::Bench;
        }
        let test_file = matches!(file, "tests.rs" | "test.rs")
            || (file.starts_with("test_") && !TEST_PREFIX_EXCLUDED_EXTENSIONS.contains(&ext))
            || file == "conftest.py"
            || file.contains(".test.")
            || file.contains(".spec.")
            || TEST_FILE_SUFFIXES.iter().any(|s| file.ends_with(s));
        if in_dir(&["test", "tests", "__tests__"]) || test_file || matches_any(&cfg.patterns.test) {
            return FileRole::Test;
        }
        FileRole::Production
    }
}

/// Classify `rel` with the built-in conventions and default documentation roots.
pub fn classify_path(rel: &str) -> FileRole {
    static DEFAULT: std::sync::LazyLock<FileRoleClassifier> =
        std::sync::LazyLock::new(FileRoleClassifier::default);
    DEFAULT.classify(rel)
}

/// Inclusive inline test line spans per workspace-relative path.
pub type TestLineSpans = std::collections::BTreeMap<String, Vec<(usize, usize)>>;

/// Whether `line` is test code: the whole file is a test file or `line` falls inside an inclusive test span.
pub fn is_test_line(spans: &[(usize, usize)], file_is_test: bool, line: usize) -> bool {
    file_is_test
        || spans
            .iter()
            .any(|&(start, end)| line >= start && line <= end)
}

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn read_entries(path: &Path) -> Vec<String> {
    println!("cargo:rerun-if-changed={}", path.display());
    let meta = std::fs::symlink_metadata(path).expect("read vocabulary file metadata");
    assert!(
        !meta.file_type().is_symlink() && meta.file_type().is_file(),
        "vocabulary file must be a regular non-symlink file: {}",
        path.display()
    );
    let content = std::fs::read_to_string(path).expect("read vocabulary file");
    let mut entries = Vec::new();
    for line in content.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        assert!(
            !line.trim().is_empty() && line == line.trim(),
            "malformed vocabulary entry in {}: {:?}",
            path.display(),
            line
        );
        entries.push(line.to_owned());
    }
    assert!(
        !entries.is_empty(),
        "vocabulary file must not be empty: {}",
        path.display()
    );
    for pair in entries.windows(2) {
        assert!(
            pair[0] < pair[1],
            "vocabulary file {} must be strictly sorted and deduplicated: {:?} >= {:?}",
            path.display(),
            pair[0],
            pair[1]
        );
    }
    entries
}

fn emit_list(out: &mut String, cfg: &str, name: &str, entries: &[String]) {
    out.push_str(&format!(
        "#[cfg(feature = {cfg:?})]\npub const {name}: &[&str] = &[\n"
    ));
    for entry in entries {
        out.push_str(&format!("    {entry:?},\n"));
    }
    out.push_str("];\n");
}

fn emit_members(out: &mut String, cfg: &str, name: &str, entries: &[String], path: &Path) {
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in entries {
        let Some((receiver, member)) = entry.split_once('\t') else {
            panic!("invalid member row in {}: {:?}", path.display(), entry);
        };
        assert!(
            !receiver.is_empty() && !member.is_empty() && !member.contains('\t'),
            "invalid member row in {}: {:?}",
            path.display(),
            entry
        );
        grouped
            .entry(receiver.to_owned())
            .or_default()
            .push(member.to_owned());
    }
    out.push_str(&format!(
        "#[cfg(feature = {cfg:?})]\npub const {name}: &[(&str, &[&str])] = &[\n"
    ));
    for (receiver, mut members) in grouped {
        members.sort();
        members.dedup();
        out.push_str(&format!("    ({receiver:?}, &["));
        for member in members {
            out.push_str(&format!("{member:?}, "));
        }
        out.push_str("]),\n");
    }
    out.push_str("];\n");
}

fn emit_triples(out: &mut String, cfg: &str, name: &str, entries: &[String], path: &Path) {
    out.push_str(&format!(
        "#[cfg(feature = {cfg:?})]\npub const {name}: &[(&str, &str, &str)] = &[\n"
    ));
    let mut seen = BTreeSet::new();
    for entry in entries {
        let mut parts = entry.split('\t');
        let (Some(a), Some(b), Some(c), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            panic!("invalid triple row in {}: {:?}", path.display(), entry);
        };
        assert!(
            !a.is_empty() && !b.is_empty() && !c.is_empty(),
            "empty triple field in {}: {:?}",
            path.display(),
            entry
        );
        assert!(
            seen.insert((a, b)),
            "duplicate lookup key ({a:?}, {b:?}) in {}",
            path.display()
        );
        out.push_str(&format!("    ({a:?}, {b:?}, {c:?}),\n"));
    }
    out.push_str("];\n");
}

pub fn generate_vocabularies_to(directory: &Path, out_dir: &Path) -> Vec<PathBuf> {
    let root_meta = std::fs::symlink_metadata(directory).expect("read vocabularies root metadata");
    assert!(
        !root_meta.file_type().is_symlink(),
        "vocabularies root must not be a symlink"
    );
    assert!(
        root_meta.file_type().is_dir(),
        "vocabularies root must be a directory"
    );
    println!("cargo:rerun-if-changed={}", directory.display());

    let mut source = String::new();
    let mut files = Vec::new();
    let lists = [
        ("lang-python", "PYTHON_STDLIB", "python_stdlib.txt"),
        ("lang-python", "PYTHON_BUILTINS", "python_builtins.txt"),
        (
            "lang-python",
            "PYTHON_BUILTIN_TYPES",
            "python_builtin_types.txt",
        ),
        (
            "lang-python",
            "PYTHON_BUILTIN_GENERICS",
            "python_builtin_generics.txt",
        ),
        ("lang-typescript", "TS_STDLIB", "typescript_stdlib.txt"),
        (
            "lang-typescript",
            "TS_DOM_GLOBALS",
            "typescript_dom_globals.txt",
        ),
        ("lang-typescript", "TS_BUILTINS", "typescript_builtins.txt"),
        (
            "lang-typescript",
            "TS_BUILTIN_TYPES",
            "typescript_builtin_types.txt",
        ),
        ("lang-go", "GO_STDLIB", "go_stdlib.txt"),
        ("lang-go", "GO_BUILTINS", "go_builtins.txt"),
        ("lang-rust", "RUST_STDLIB", "rust_stdlib.txt"),
        ("lang-rust", "RUST_BUILTINS", "rust_builtins.txt"),
        ("lang-bash", "BASH_BUILTINS", "bash_builtins.txt"),
    ];
    for (cfg, const_name, filename) in lists {
        let path = directory.join(filename);
        let entries = read_entries(&path);
        emit_list(&mut source, cfg, const_name, &entries);
        files.push(path);
    }
    for (cfg, const_name, filename) in [
        ("lang-python", "PYTHON_MEMBERS", "python_members.tsv"),
        ("lang-rust", "RUST_MEMBERS", "rust_members.tsv"),
        ("lang-typescript", "TS_MEMBERS", "typescript_members.tsv"),
        ("lang-html", "TEMPLATE_FILTERS", "template_filters.tsv"),
    ] {
        let path = directory.join(filename);
        let entries = read_entries(&path);
        emit_members(&mut source, cfg, const_name, &entries, &path);
        files.push(path);
    }
    for (cfg, const_name, filename) in [
        (
            "lang-python",
            "PYTHON_STDLIB_CLASSES",
            "python_stdlib_classes.tsv",
        ),
        (
            "lang-python",
            "PYTHON_STDLIB_FACTORIES",
            "python_stdlib_factories.tsv",
        ),
    ] {
        let path = directory.join(filename);
        let entries = read_entries(&path);
        emit_triples(&mut source, cfg, const_name, &entries, &path);
        files.push(path);
    }

    std::fs::write(out_dir.join("generated_vocabularies.rs"), source)
        .expect("write generated vocabularies");
    files
}

use super::*;
use acdd_code::reader::edit_pulse::RatchetKind;

/// Baseline-vs-live ratchets: growth past the configured limits (moves credited like the lint ratchet, inline tests
/// excluded), new public callables (including those of new files), and new files.
#[test]
fn live_edit_pulse_ratchets_compare_live_facts_with_the_git_baseline() {
    let nested = "    if v > 0 { if v > 1 { if v > 2 { return 3; } } }\n";
    let deeper = "    if v > 0 { if v > 1 { if v > 2 { if v > 3 { return 4; } } } }\n";
    let callable = |head: &str, body: &str| format!("{head}(v: i32) -> i32 {{\n{body}    v\n}}\n");
    // Whole-file `git mv` renames keep their origin's baseline: unchanged reports nothing, grown ratchets in place.
    let kept: String = (1..=5)
        .map(|i| format!("pub fn kept_{i}() {{}}\n"))
        .collect();
    let renamed = |name: &str, body: &str| format!("{kept}{}", callable(name, body));
    let ws = Workspace::with_files(&[
        ("src/same.rs", &renamed("fn same_hot", nested)),
        ("src/grown.rs", &renamed("fn grown_hot", nested)),
        (
            "src/lib.rs",
            "pub mod grow;\npub mod branchy;\npub mod api;\n",
        ),
        ("src/grow.rs", "pub fn g1() {}\npub fn g2() {}\n"),
        (
            "src/branchy.rs",
            &[
                "pub fn decide(v: i32) -> i32 { v }\n".to_owned(),
                callable("pub fn renamed_hot", nested),
                callable("fn steady", nested),
                callable("fn hot", nested),
            ]
            .concat(),
        ),
        ("src/api.rs", "pub fn known() {}\nfn private_one() {}\n"),
        (
            "src/split_from.rs",
            &(callable("pub fn split_hot", nested) + "fn promoted() {}\n"),
        ),
    ]);
    ws.seed_git().unwrap();
    // A staged A/D split Git pairs as no rename (trailing comments keep similarity low) moves `split_hot` unchanged
    // and moves private `promoted` while making it public.
    ws.run_git(&["rm", "-q", "src/split_from.rs"]).unwrap();
    let padding: String = (0..40).map(|i| format!("// padding {i}\n")).collect();
    ws.write(
        "src/split_to.rs",
        &(callable("pub fn split_hot", nested) + "pub fn promoted() {}\n" + &padding),
    );
    ws.run_git(&["add", "src/split_to.rs"]).unwrap();
    ws.run_git(&["mv", "src/same.rs", "src/same_to.rs"])
        .unwrap();
    ws.run_git(&["mv", "src/grown.rs", "src/grown_to.rs"])
        .unwrap();
    ws.write("src/grown_to.rs", &renamed("fn grown_hot", deeper));
    ws.write(
        "src/grow.rs",
        &(1..=12)
            .map(|i| format!("fn g{i}() {{}}\n"))
            .collect::<String>(),
    );
    ws.write(
        "src/branchy.rs",
        &[
            callable("pub fn decide", nested),
            callable("pub fn renamed_hot_v2", nested),
        ]
        .concat(),
    );
    // `steady` moves unchanged and `hot` moves and grows.
    ws.write(
        "src/fresh.rs",
        &[
            "pub fn fresh() {}\n".to_owned(),
            callable("fn steady", nested),
            callable("fn hot", deeper),
        ]
        .concat(),
    );
    let tests: String = (0..12)
        .map(|i| format!("    #[test]\n    fn t{i}() {{}}\n"))
        .collect();
    ws.write(
        "src/api.rs",
        // Derive-generated methods are not authored public surface; the inline test module adds no production lines.
        &format!("pub fn known() {{}}\nfn private_one() {{}}\nfn private_two() {{}}\npub fn added() {{}}\n#[derive(Clone, Debug, PartialEq)]\npub struct Added;\n#[cfg(test)]\nmod tests {{\n{tests}}}\n"),
    );
    let arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    max_file_prod_lines: 10\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity: 2\n",
    )])
    .unwrap();
    let policy = WorkspacePathPolicy::default();
    let paths: Vec<String> = [
        "src/grow.rs",
        "src/branchy.rs",
        "src/api.rs",
        "src/fresh.rs",
        "src/same_to.rs",
        "src/grown_to.rs",
        "src/split_to.rs",
    ]
    .map(String::from)
    .into();
    let ratchets = |baseline: Option<&str>| -> Vec<(String, String, String)> {
        let report = evaluate_edit_pulse(
            None,
            &EditPulseRequest {
                workspace_root: ws.root(),
                paths: &paths,
                architecture: Some(&arch),
                policy: &policy,
                git_baseline: baseline,
                adapter: None,
                link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
            },
        )
        .unwrap();
        let is_ratchet = |kind: &str| RatchetKind::parse(kind).is_some();
        let mut found: Vec<_> = (report.findings.into_iter())
            .filter(|f| is_ratchet(&f.kind))
            .map(|f| (f.kind, f.path, f.message))
            .collect();
        found.sort();
        found
    };
    let row = |kind: &str, path: &str, message: &str| (kind.into(), path.into(), message.into());
    // A renamed over-limit callable reports as new, a moved one against its origin's baseline score.
    assert_eq!(
        ratchets(Some("HEAD")),
        vec![
            row(
                "complexity_regression",
                "src/branchy.rs",
                "`decide` cognitive complexity 0 -> 6 (limit 2)"
            ),
            row(
                "complexity_regression",
                "src/branchy.rs",
                "`renamed_hot_v2` cognitive complexity 6 (limit 2, new)"
            ),
            row(
                "complexity_regression",
                "src/fresh.rs",
                "`hot` cognitive complexity 6 -> 10 (limit 2)"
            ),
            row(
                "complexity_regression",
                "src/grown_to.rs",
                "`grown_hot` cognitive complexity 6 -> 10 (limit 2)"
            ),
            row(
                "file_growth",
                "src/grow.rs",
                "production lines 2 -> 12 (limit 10)"
            ),
            row(
                "new_file",
                "src/fresh.rs",
                "new file absent at the baseline"
            ),
            row(
                "new_file",
                "src/split_to.rs",
                "new file absent at the baseline"
            ),
            row(
                "new_public_symbol",
                "src/api.rs",
                "new public callable `added`"
            ),
            row(
                "new_public_symbol",
                "src/branchy.rs",
                "new public callable `renamed_hot_v2`"
            ),
            row(
                "new_public_symbol",
                "src/fresh.rs",
                "new public callable `fresh`"
            ),
            row(
                "new_public_symbol",
                "src/split_to.rs",
                "new public callable `promoted`"
            ),
        ]
    );
    // Without a baseline, or with an unresolvable revision, there is nothing to ratchet against.
    assert_eq!(ratchets(None), Vec::new());
    assert_eq!(ratchets(Some("no-such-revision")), Vec::new());
}

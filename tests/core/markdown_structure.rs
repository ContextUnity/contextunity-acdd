//! `acdd_core::markdown` fence and heading structure matrix shared by spec parsing and link rewriting.

use acdd_core::markdown::{parse_atx_heading, FenceLine, FenceLine::*, FenceTracker};

fn classify(doc: &str) -> Vec<FenceLine<'_>> {
    let mut fences = FenceTracker::default();
    doc.split_inclusive('\n')
        .map(|line| fences.step(line))
        .collect()
}

#[test]
fn fence_tracker_matrix_covers_marker_length_indent_and_unclosed_fences() {
    for (doc, expected) in [
        (
            "```yaml\na\n```\nt\n",
            vec![Open("yaml"), Inside, Close, Text],
        ),
        ("~~~\n```\n~~~\n", vec![Open(""), Inside, Close]),
        ("````\n```\n````\n", vec![Open(""), Inside, Close]),
        ("   ```\nx\n   ```\n", vec![Open(""), Inside, Close]),
        ("    ```\n", vec![Text]),
        ("```\n# h\n", vec![Open(""), Inside]),
        ("``` a`b\n", vec![Text]),
        ("```\n``` x\n```\n", vec![Open(""), Inside, Close]),
        ("```\r\nx\r\n```\r\n", vec![Open(""), Inside, Close]),
    ] {
        assert_eq!(classify(doc), expected, "{doc:?}");
    }
}

#[test]
fn atx_heading_matrix_reports_level_and_text() {
    for (line, expected) in [
        ("## T\n", Some((2, "T"))),
        ("###### T", Some((6, "T"))),
        ("####### T", None),
        ("#nospace", None),
        ("   ### task: t1  ", Some((3, "task: t1"))),
        ("    ### task: example", None),
        ("#\n", Some((1, ""))),
        ("text # not", None),
    ] {
        assert_eq!(parse_atx_heading(line), expected, "{line:?}");
    }
}

#[test]
fn spec_item_headings_follow_shared_fence_and_heading_structure() {
    let task = |heading: &str, task_ref: &str| {
        format!("{heading}\n```yaml\ntask_ref: {task_ref}\nscope: [src/{task_ref}.rs]\n```\n")
    };
    for (body, expected) in [
        (task("### task: t1", "t1"), vec!["t1"]),
        (task("   ### task: t2", "t2"), vec!["t2"]),
        (task("    ### task: example", "example"), vec![]),
        (
            format!("~~~\n{}~~~\n", task("### task: fenced", "fenced")),
            vec![],
        ),
        (
            format!("````\n{}````\n", task("### task: fenced", "fenced")),
            vec![],
        ),
        (task("#### task: deep", "deep"), vec![]),
    ] {
        let raw = format!("---\nid: AC-001\ntitle: Fences\nstatus: planned\n---\n\n{body}");
        let doc = acdd_core::spec::parse_spec(&raw).unwrap_or_else(|err| panic!("{body:?}: {err}"));
        let refs: Vec<_> = doc.tasks.iter().map(|t| t.task_ref.as_str()).collect();
        assert_eq!(refs, expected, "{body:?}");
    }
}

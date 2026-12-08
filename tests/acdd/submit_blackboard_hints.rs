use super::support::init_git_repo_on_branch;
use crate::common::Workspace;
use std::path::Path;
use std::process::{Command, Output};

const REVIEW_WORKFLOW: &str = r#"version: 2
inherit: base
save: none
agents:
  reviewer:
    mode: subagent
contours:
  correctness:
    description: "Correctness checks"
    criteria: ["Verify correctness"]
  hygiene:
    description: "Hygiene checks"
    criteria: ["Verify hygiene"]
gates:
  - id: review
    agent: reviewer
    proof: review
    contours: [correctness, hygiene]
"#;

const CUSTOM_PROOF_WORKFLOW: &str = r#"version: 2
inherit: none
save: none
agents:
  reviewer:
    mode: subagent
proofs:
  demo:
    schema:
      type: object
      required: [answer]
      properties:
        answer:
          type: string
gates:
  - id: custom_gate
    agent: reviewer
    proof: demo
"#;

const NONE_PROOF_WORKFLOW: &str = r#"version: 2
inherit: none
save: none
agents:
  reviewer:
    mode: subagent
gates:
  - id: none_gate
    agent: reviewer
    proof: none
"#;

fn acdd_cmd(cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
    crate::common::isolate_acdd_env(&mut cmd)
        .current_dir(cwd)
        .args(args);
    cmd.output().expect("spawn acdd")
}

fn assert_cli_error_hints(
    cwd: &Path,
    label: &str,
    args: &[&str],
    expected_needles: &[&str],
    forbidden_needles: &[&str],
) -> String {
    let out = acdd_cmd(cwd, args);
    assert!(
        !out.status.success(),
        "case '{label}' unexpectedly succeeded:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for needle in expected_needles {
        assert!(
            combined.contains(needle),
            "case '{label}' missing '{needle}' in output:\n{combined}"
        );
    }
    for forbidden in forbidden_needles {
        assert!(
            !combined.contains(forbidden),
            "case '{label}' unexpectedly contained '{forbidden}' in output:\n{combined}"
        );
    }
    combined
}

#[test]
fn submit_and_blackboard_cli_errors_emit_actionable_hints() {
    let ws = Workspace::new();
    init_git_repo_on_branch(ws.root(), "dev");
    ws.write(".acdd/workflows/review_only.yaml", REVIEW_WORKFLOW);

    let start = acdd_cmd(
        ws.root(),
        &[
            "start",
            "--goal",
            "verify submit and blackboard diagnostics",
            "--workflow",
            ".acdd/workflows/review_only.yaml",
            "--in-place",
        ],
    );
    assert!(
        start.status.success(),
        "start failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&start.stdout),
        String::from_utf8_lossy(&start.stderr)
    );

    let claim = acdd_cmd(ws.root(), &["claim", "review", "--worker", "rev-1"]);
    assert!(
        claim.status.success(),
        "claim failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&claim.stdout),
        String::from_utf8_lossy(&claim.stderr)
    );

    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "invalid submit action",
            &[
                "submit", "review", "--action", "approve", "--worker", "rev-1",
            ],
            &[
                "invalid submit --action 'approve'",
                "hint: use --action pass or --action reject",
            ],
        ),
        (
            "malformed submit inline JSON",
            &[
                "submit",
                "review",
                "--action",
                "pass",
                "--worker",
                "rev-1",
                "--evidence",
                "{not-json",
            ],
            &[
                "invalid JSON payload for --evidence",
                "hint: pass valid JSON inline",
            ],
        ),
        (
            "empty @file path on submit evidence",
            &[
                "submit",
                "review",
                "--action",
                "pass",
                "--worker",
                "rev-1",
                "--evidence",
                "@",
            ],
            &[
                "empty @file path for --evidence",
                "hint: pass inline JSON or a workspace-relative @path",
            ],
        ),
        (
            "missing review contours in submit evidence",
            &[
                "submit",
                "review",
                "--action",
                "pass",
                "--worker",
                "rev-1",
                "--evidence",
                r#"{"decision":"pass","summary":"missing contours"}"#,
            ],
            &[
                "proof.review.contours is required",
                "hint: custom --evidence must match the proof schema for gate 'review'",
                "acdd show review",
            ],
        ),
        (
            "invalid rejection findings schema",
            &[
                "submit",
                "review",
                "--action",
                "reject",
                "--worker",
                "rev-1",
                "--findings",
                r#"{"summary":"missing items"}"#,
            ],
            &[
                "invalid rejection findings",
                "hint: --findings requires",
                "\"items\"",
            ],
        ),
        (
            "blackboard post missing topic",
            &["blackboard", "--action", "post", "--payload", "hello"],
            &[
                "--topic is required for blackboard --action post",
                "hint: pass --topic <draft, notes, findings, blockers, decisions, deferred>",
            ],
        ),
        (
            "blackboard post missing payload",
            &["blackboard", "--action", "post", "--topic", "notes"],
            &[
                "--payload is required for blackboard --action post",
                "hint: pass --payload \"<text>\" alongside --topic",
            ],
        ),
        (
            "blackboard post invalid topic",
            &[
                "blackboard",
                "--action",
                "post",
                "--topic",
                "bogus",
                "--payload",
                "hello",
            ],
            &[
                "invalid blackboard --topic 'bogus'",
                "hint: valid topics are draft, notes, findings, blockers, decisions, deferred",
            ],
        ),
        (
            "blackboard read invalid topic",
            &["blackboard", "--action", "read", "--topic", "bogus"],
            &[
                "invalid blackboard --topic 'bogus'",
                "hint: valid topics are draft, notes, findings, blockers, decisions, deferred",
            ],
        ),
        (
            "blackboard read invalid status",
            &["blackboard", "--action", "read", "--status", "bogus"],
            &[
                "invalid blackboard --status 'bogus'",
                "hint: valid statuses are open, acknowledged, resolved, carried_over",
            ],
        ),
        (
            "blackboard invalid action",
            &["blackboard", "--action", "delete"],
            &[
                "blackboard --action must be 'read', 'post', or 'wait', got 'delete'",
                "hint: use --action read",
            ],
        ),
    ];

    for (label, args, expected_needles) in cases {
        assert_cli_error_hints(ws.root(), label, args, expected_needles, &[]);
    }

    // Start two concurrent runs in a workspace path with spaces to verify --run,
    // shell-quoted --worktree propagation, and proof:none hints.
    let multi_ws = Workspace::new();
    let multi_root = multi_ws.root().join("workspace with spaces");
    std::fs::create_dir_all(&multi_root).expect("create spaced workspace root");
    init_git_repo_on_branch(&multi_root, "dev");
    multi_ws.write(
        "workspace with spaces/.acdd/workflows/custom_only.yaml",
        CUSTOM_PROOF_WORKFLOW,
    );
    multi_ws.write(
        "workspace with spaces/.acdd/workflows/none_only.yaml",
        NONE_PROOF_WORKFLOW,
    );
    for (run_name, workflow, gate) in [
        (
            "custom-run",
            ".acdd/workflows/custom_only.yaml",
            "custom_gate",
        ),
        ("none-run", ".acdd/workflows/none_only.yaml", "none_gate"),
    ] {
        let start = acdd_cmd(
            &multi_root,
            &[
                "start",
                "--goal",
                "verify multi-run evidence diagnostics",
                "--name",
                run_name,
                "--workflow",
                workflow,
                "--worktree",
            ],
        );
        assert!(
            start.status.success(),
            "start {run_name} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&start.stdout),
            String::from_utf8_lossy(&start.stderr)
        );
        let claim = acdd_cmd(
            &multi_root,
            &["claim", gate, "--run", run_name, "--worker", "rev-1"],
        );
        assert!(
            claim.status.success(),
            "claim {gate} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&claim.stdout),
            String::from_utf8_lossy(&claim.stderr)
        );
    }

    type MultiCase<'a> = (&'a str, &'a [&'a str], &'a [&'a str], &'a [&'a str]);
    let multi_cases: &[MultiCase<'_>] = &[
        (
            "custom evidence wrong field type",
            &[
                "submit",
                "custom_gate",
                "--run",
                "custom-run",
                "--action",
                "pass",
                "--worker",
                "rev-1",
                "--evidence",
                r#"{"answer":3}"#,
            ],
            &[
                "proof.demo.answer must be string",
                "hint: custom --evidence must match the proof schema for gate 'custom_gate'",
                "acdd show custom_gate --run custom-run",
            ],
            &[],
        ),
        (
            "custom evidence missing required field",
            &[
                "submit",
                "custom_gate",
                "--run",
                "custom-run",
                "--action",
                "pass",
                "--worker",
                "rev-1",
                "--evidence",
                r#"{}"#,
            ],
            &[
                "proof.demo.answer is required",
                "hint: custom --evidence must match the proof schema for gate 'custom_gate'",
                "acdd show custom_gate --run custom-run",
            ],
            &[],
        ),
        (
            "proof:none gate rejects --evidence with omit hint",
            &[
                "submit",
                "none_gate",
                "--run",
                "none-run",
                "--action",
                "pass",
                "--worker",
                "rev-1",
                "--evidence",
                r#"{}"#,
            ],
            &[
                "hint: gate 'none_gate' does not accept --evidence; omit --evidence",
                "acdd show none_gate --run none-run",
            ],
            &["resubmit corrected JSON"],
        ),
    ];
    for (label, args, expected_needles, forbidden_needles) in multi_cases {
        assert_cli_error_hints(
            &multi_root,
            label,
            args,
            expected_needles,
            forbidden_needles,
        );
    }

    // Verify the emitted inspection command works without RUN_SELECTOR_AMBIGUOUS
    // for both --run and shell-quoted --worktree selection (including spaces in path).
    let custom_wt = multi_root.join(".worktrees/custom-run");
    let custom_wt_str = custom_wt.display().to_string();
    let expected_wt_show = format!(
        "acdd --root '{}' show custom_gate",
        custom_wt_str.replace('\'', "'\\''")
    );
    let wt_output = assert_cli_error_hints(
        &multi_root,
        "custom evidence with --worktree selector",
        &[
            "submit",
            "custom_gate",
            "--worktree",
            &custom_wt_str,
            "--action",
            "pass",
            "--worker",
            "rev-1",
            "--evidence",
            r#"{"answer":3}"#,
        ],
        &[
            "proof.demo.answer must be string",
            "hint: custom --evidence must match the proof schema for gate 'custom_gate'",
            &expected_wt_show,
        ],
        &[],
    );
    let show_invocations: &[&[&str]] = &[
        &["show", "custom_gate", "--run", "custom-run"],
        #[cfg(not(unix))]
        &["--root", &custom_wt_str, "show", "custom_gate"],
    ];
    for show_args in show_invocations {
        let show_custom = acdd_cmd(&multi_root, show_args);
        assert!(
            show_custom.status.success(),
            "emitted show command {:?} failed:\nstdout: {}\nstderr: {}",
            show_args,
            String::from_utf8_lossy(&show_custom.stdout),
            String::from_utf8_lossy(&show_custom.stderr)
        );
        let show_out = String::from_utf8_lossy(&show_custom.stdout);
        assert!(
            show_out.contains("answer"),
            "expected proof schema field 'answer' in `acdd show` output:\n{show_out}"
        );
    }
    #[cfg(unix)]
    {
        let printed_cmd = wt_output
            .split('`')
            .find(|s| s.starts_with("acdd --root ") && s.ends_with(" show custom_gate"))
            .unwrap_or_else(|| panic!("missing backtick-quoted show command in:\n{wt_output}"));
        let bin_dir = Path::new(env!("CARGO_BIN_EXE_acdd"))
            .parent()
            .expect("acdd bin parent dir");
        let path_env = match std::env::var_os("PATH") {
            Some(existing) => std::env::join_paths(
                std::iter::once(bin_dir.to_path_buf()).chain(std::env::split_paths(&existing)),
            )
            .expect("join PATH"),
            None => bin_dir.as_os_str().to_os_string(),
        };
        let mut sh = Command::new("sh");
        crate::common::isolate_acdd_env(&mut sh)
            .current_dir(&multi_root)
            .env("PATH", path_env)
            .args(["-c", printed_cmd]);
        let show_sh = sh.output().expect("run printed show command via sh");
        assert!(
            show_sh.status.success(),
            "printed shell command `{printed_cmd}` failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&show_sh.stdout),
            String::from_utf8_lossy(&show_sh.stderr)
        );
        let show_out = String::from_utf8_lossy(&show_sh.stdout);
        assert!(
            show_out.contains("answer"),
            "expected proof schema field 'answer' from printed command:\n{show_out}"
        );
    }

    let pass_custom = acdd_cmd(
        &multi_root,
        &[
            "submit",
            "custom_gate",
            "--run",
            "custom-run",
            "--action",
            "pass",
            "--worker",
            "rev-1",
            "--evidence",
            r#"{"answer":"ok"}"#,
        ],
    );
    assert!(
        pass_custom.status.success(),
        "valid custom_gate submit failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&pass_custom.stdout),
        String::from_utf8_lossy(&pass_custom.stderr)
    );
}

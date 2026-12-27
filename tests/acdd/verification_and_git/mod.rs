mod budget_and_drift;
mod git_lifecycle;
mod quick_fix_reconcile;
mod review_signals;

pub(super) const GIT_E2E_PROFILE: &str = r#"version: 2
inherit: base
git:
  isolation: worktree
  worktrees: managed
save: commit
contours:
  claims:
    description: "Verify claims"
    criteria: ["Verify claims"]
agents:
  builder: {}
  independent_reviewer:
    reuse: never
commands:
  test_build:
    command: "printf 'test result: ok. 1 passed; 0 failed\nRunning target/debug/deps/seam\ntest seam_ok ... ok\n'"
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: command
          command: test_build
          save:
            readonly:
              immutable: true
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          independent_from: [build]
          contours: [claims]
          pass: deliver
          fail: build
          save: commit
        - id: deliver
          need: [build, review]
          save: none
  - id: handoff
    need: [tasks.deliver]
    save:
      handoff:
        commit_scope: true
        archive: true
        prune: true
"#;

pub(super) fn baseline_tree(repo: &std::path::Path) -> acdd_core::contracts::ids::TreeOid {
    acdd_core::contracts::ids::TreeOid::new(super::support::git_cmd(
        repo,
        &["rev-parse", "HEAD^{tree}"],
    ))
    .expect("tree oid")
}

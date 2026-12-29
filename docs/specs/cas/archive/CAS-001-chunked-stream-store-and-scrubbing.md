---
id: CAS-001-chunked-stream-store-and-scrubbing
title: 'Standalone crates/acdd-cas ([[bin]] acdd-cas): BLAKE3 + Zstd chunked stream store, pre-hash secret scrubbing, GateReceipt v1, and managed lease-dir'
spec: contract
status: completed
track: cas
binary: acdd-cas
release: v0.10
supersedes:
- AR-011-cas
depends_on:
- CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/fs/cow.rs
- crates/acdd-core/src/fs/mod.rs
- crates/acdd-cas/AGENTS.md
- crates/acdd-cas/src/
- crates/acdd-cas/tests/
- docs/reference/cli-acdd-cas.md
invariants:
- 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks pass deterministic boundary-safe secret scrubbing prior to BLAKE3 digest calculation (`scrubber_version` recorded in `acdd.gate_receipt.v1`), while `CasContentClass::Opaque` blobs (such as `DirtyOverlayFrame` and git bundles) bypass byte scrubbing and rely on sensitive-path exclusion at frame assembly; BLAKE3 hashes are always computed over uncompressed plaintext before Zstandard compression.'
- 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` enforces `0700` root permissions, `O_NOFOLLOW` temp writes under `tmp/<pid>-<rand>`, `fsync` of both file and parent directory after atomic `rename` to `0400` `blobs/b3/<ab>/<hash>.zst`, `acdd_core::fs::clone_or_copy_confined` (CoW reflink with confined `O_NOFOLLOW` copy fallback, OS `unsafe` strictly inside `crates/acdd-core/src/fs/`), and `put` grace-TTL touch updates so concurrent GC cannot race deduplication.'
- 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `acdd-cas gc --max-size` evicts expired unpinned blobs in deterministic oldest-unpinned-LRU order, never deletes blobs inside initial grace-TTL or active pin/lease sets, and `lease-dir` maintains `flock` (via `acdd-core::platform::lock`, zero `unsafe` in `crates/acdd-cas`) + heartbeat renewal outside `/tmp` while alive.'
acceptance_criteria:
- 'AC-1: GIVEN live command output and ACP session transcripts containing `API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, Bearer/JWT headers, and PEM blocks split across 64–256 KiB chunk edges, WHEN sealed as `CasContentClass::Stream` into `~/.acdd/cas/` and `acdd.gate_receipt.v1` (`raw` and `compact` chunk lists with `scrubber_version`), THEN zero raw secrets enter chunk payloads or BLAKE3 digests, `Opaque` binary payloads round-trip bit-identically, and tail-chunk materialization succeeds without reading full streams.'
- 'AC-2: GIVEN `put`, `cat`, `materialize` (via `acdd_core::fs::clone_or_copy_confined` or explicit read-only hardlink), `lease-dir` (with `flock`/heartbeat), `pin`, `gc --max-size`, and `shred`, WHEN concurrent writers and GC run, THEN deduplicated `put` refreshes grace-TTL, pinned and active-lease blobs survive GC, expired unpinned blobs evict in deterministic order, expired `lease-dir` trees reclaim cleanly, and `acdd lint --categories all` reports zero `unused_public_api` or `ARCH-CLAP-SINGLE-OWNER` findings.'
required_skills:
- acdd
- contract-planning
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-29T09:02:41.647Z
  target_base: dev
  target_base_commit: 2dabac4e82d0303948200b47f6efef99ea421801
  task_receipts:
    cas-cli-binary-wiring-and-library-exports:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:cas-cli-binary-wiring-and-library-exports.deliver
      gate_id: deliver
      worker_id: cas001-w4-deliver-cli-sonnet
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 5b8d95f4bf34a034053f7d37dc19ef0fc04126ea
      committed_oid: ef919e65e0431d828bee01f15be3839591abd88e
      accepted_at: 2026-12-29T05:01:59.187Z
      need_proofs:
        cas-cli-binary-wiring-and-library-exports.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 92/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=995e27d5d54d19482a20fa0c556d1f189aed1501;candidate=5b8d95f4bf34a034053f7d37dc19ef0fc04126ea;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-cas/src/cli/blob_stream.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-cas/src/cli/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-cas/src/cli/output.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-cas/src/cli/receipt_lease_gc.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (6 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (5 shared commits/callees)'
            execution_digest_salt: index_generation=5695cf540ba85c62a21ea404f72f7075d0827164f78371c28f6995eb2c4c3154;live_files_digest=707c958e903062209f973c5a4f5bac6b5de1ee84cd644882d68db2a79c1a0255
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-ATOMIC-CONFINED-STORE: All `acdd-cas` CLI invocations honor `O_NOFOLLOW`, bounded stdin/chunk/memory caps, `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-cas/src/cli/**`), `ARCH-V010-NO-PROCESS-EXIT-IN-CLI`, and zero `unused_public_api` or `over_wide_visibility`.'
          verified: []
        review_summary: 'feat(acdd-cas): wire acdd-cas CLI subcommands and library re-exports'
    cas-cli-concurrency-matrix-and-docs:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:cas-cli-concurrency-matrix-and-docs.deliver
      gate_id: deliver
      worker_id: cas001-w5-deliver-docs-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 82aac98574d9c170ac4847f2918591676f4fa001
      committed_oid: dbbd4e8ddebf8490787f75d41d82af012e3223d1
      accepted_at: 2026-12-29T05:42:08.368Z
      need_proofs:
        cas-cli-concurrency-matrix-and-docs.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 100/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=ec6eeccdb5f75569119f4c4b15387a4e1bc7e9b6;candidate=82aac98574d9c170ac4847f2918591676f4fa001;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/cli.rs'' (20 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/lease.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/cli.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/cli.rs'' (9 shared commits/callees)'
            execution_digest_salt: index_generation=7c9766a427a4923c2fca1b1455cf0ccba507e82359b0f0e2ef2aff7a926c72f3;live_files_digest=fef69c1b718cd352731ad440830322abbe877b9dee961e1827e564a8e9571c7d
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-ATOMIC-CONFINED-STORE: End-to-end concurrent `put`/`gc`/`pin`/`lease-dir` stress runs leave zero `/tmp` scratch leakage (`BEFORE == AFTER`), zero lost or corrupt blobs, and `docs/reference/cli-acdd-cas.md` + `crates/acdd-cas/AGENTS.md` stay synchronized with live CLI and library surfaces.'
          verified: []
        review_summary: 'test(acdd-cas): add CLI concurrency stress matrix and reference docs'
    cas-layout-atomic-blob-store-and-content-class:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:cas-layout-atomic-blob-store-and-content-class.deliver
      gate_id: deliver
      worker_id: cas001-w1-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 7b605d795e9b907c66aef90044d01099a10c2419
      committed_oid: a5b18d8f67d333538bd6b4644b6db4b10b443c08
      accepted_at: 2026-12-29T01:41:33.538Z
      need_proofs:
        cas-layout-atomic-blob-store-and-content-class.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 21/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=35418401a0261a365bf683263ab345948f64c615;candidate=7b605d795e9b907c66aef90044d01099a10c2419;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:57 — new public callable `open`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:63 — new public callable `put`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:142 — new public callable `cat`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:172 — new public callable `materialize`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:234 — new public callable `list_blobs`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:280 — new public callable `blob_metadata`'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix.rs'' relates to ''crates/acdd-cas/src/blob/mod.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/layout.rs'' relates to ''crates/acdd-cas/src/blob/mod.rs'' (10 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/fs/atomic.rs'' relates to ''crates/acdd-core/src/fs/cow.rs'' (5 shared commits/callees)'
            execution_digest_salt: index_generation=d2304da754d2b2f78c03f0479ec1cf12458dbad49b4baf5b2d57fafc116650b3;live_files_digest=bf73c2f1d8a9862b4d083b533e2d44c422c38b2817c9f8572725af61a3f8a3c2
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-ATOMIC-CONFINED-STORE: `clone_or_copy_confined` confines OS reflink `unsafe` strictly inside `crates/acdd-core/src/fs/cow.rs`; BLAKE3 digests (`CasDigest`) compute strictly over uncompressed plaintext prior to Zstd framing; `put` updates grace-TTL mtime on deduplicated hits; `materialize` preserves isolation via CoW reflink/copy (never sharing mutable `0400` hardlinks unless explicitly requested read-only); and `BlobStore` owns GC blob enumeration, mtime inspection, and physical removal.'
          verified: []
        review_summary: 'feat(acdd-cas,acdd-core): atomic BlobStore, CoW copy seam, and cross-process .cas.lock'
    cas-vault-core-contracts-layout-and-agents:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:cas-vault-core-contracts-layout-and-agents.deliver
      gate_id: deliver
      worker_id: cas001-w0-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 05f83054b6a16d300946ff678b155fbc6de58f6b
      committed_oid: dacd369f5013bff972175a7994786cf0ac7a54ff
      accepted_at: 2026-12-29T00:20:58.983Z
      need_proofs:
        cas-vault-core-contracts-layout-and-agents.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 20/25 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=13a323dd7fb07d82f91c26c0b16e3b9130a7eb98;candidate=05f83054b6a16d300946ff678b155fbc6de58f6b;max=25;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-cas/src/blob/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-cas/src/digest.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:15 — new public callable `from_bytes`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:20 — new public callable `parse_hex`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:34 — new public callable `parse_uri`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:42 — new public callable `to_uri`'
            - '[xray.cochange] untouched sibling ''tests/core/fs_confinement.rs'' relates to ''crates/acdd-cas/src/layout.rs'' (4 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/fs/confined_io.rs'' relates to ''crates/acdd-cas/src/layout.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/git_ops/worktree.rs'' relates to ''crates/acdd-cas/src/layout.rs'' (3 shared commits/callees)'
            execution_digest_salt: index_generation=e442c61d4c6375435284ad904dbfba4951677d6522ff7435941c22a676cb6bd2;live_files_digest=d3272696dade12b9960ba90c40d5838e2267276bc1d914d945d4ac847c332502
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` root confinement enforces `0700` permissions, `O_NOFOLLOW` temp staging and parent-dir sync strictly through public `acdd_core::fs::confined_{dirs,io}` seams (zero `libc`/`unsafe` in `crates/acdd-cas`), bounded metadata reads, and symlink-safe confined recursive removal without `fs::remove_dir_all` or stack-driven `read_dir` loops; `crates/acdd-cas/AGENTS.md` publishes the Content-Addressed Vault submodule ownership map in Wave 0.'
          verified: []
        review_summary: 'feat(acdd-cas): vault core contracts, 0700 confined layout, and AGENTS.md'
    chunked-stream-sealer-and-live-log-tail:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:chunked-stream-sealer-and-live-log-tail.deliver
      gate_id: deliver
      worker_id: cas001-w3-deliver-stream-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: c927dde5b18d06b62642d27d50364010a42b560d
      committed_oid: f4de8d779a9af4e66fc714a077f66a4aaa95220a
      accepted_at: 2026-12-29T04:15:20.382Z
      need_proofs:
        chunked-stream-sealer-and-live-log-tail.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 69/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=45711a28b75f3bd1e054081e9d48a0b15f767b9d;candidate=c927dde5b18d06b62642d27d50364010a42b560d;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:47 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:80 — new public callable `push`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:97 — new public callable `finish`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:150 — new public callable `open`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:164 — new public callable `read_available`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:189 — new public callable `offset`'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/stream.rs'' (9 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/blob/mod.rs'' relates to ''crates/acdd-cas/src/stream/mod.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/layout.rs'' relates to ''crates/acdd-cas/src/stream/mod.rs'' (8 shared commits/callees)'
            execution_digest_salt: index_generation=57de9c38312b884b00b88752a4aec5a39994264119b0ac258d842b6c14d41041;live_files_digest=ec7743b37bf57cc126e24181576fe591fe2e127fe9dff30a823ce66fb31a0b5c
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks scrub continuously before chunk cutoffs and BLAKE3 hashing, never persisting unredacted chunk digests.'
          verified: []
        review_summary: 'feat(acdd-cas): implement chunked StreamSealer and confined LiveLogTailer'
    gate-receipt-v1-manifest-reader-writer:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:gate-receipt-v1-manifest-reader-writer.deliver
      gate_id: deliver
      worker_id: cas001-w2-deliver-receipt-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 056af15a0eceb729882ab8b4848db65b2c4efaba
      committed_oid: 8a32fdecdf6aead5d54270bac5277807088eb843
      accepted_at: 2026-12-29T02:10:52.484Z
      need_proofs:
        gate-receipt-v1-manifest-reader-writer.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 27/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=1db391437ac555ccbf5676e4f43f1d0fda20a353;candidate=056af15a0eceb729882ab8b4848db65b2c4efaba;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:54 — new public callable `validate`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:65 — new public callable `to_json_bytes`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:74 — new public callable `from_json_bytes`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:83 — new public callable `referenced_digests`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:102 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:107 — new public callable `store_receipt`'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' (5 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/blob/mod.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (4 shared commits/callees)'
            execution_digest_salt: index_generation=62a9d5fdcee9de0a0b99671c25bc9ae4e97a9430df27a948a9fdf877f846ff5f;live_files_digest=46d519a22438728c83a92a7c716743ae494fa576ce0b6a2ac412c5cd6e177f1e
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Every `acdd.gate_receipt.v1` records `scrubber_version`, ordered chunk `cas://b3:*` digests, and separates `raw` operator logs from caller-supplied `compact` projections.'
          verified: []
        review_summary: 'feat(acdd-cas): GateReceiptV1 manifest schema, codec, and ReceiptStore'
    lease-dir-ttl-lifecycle-and-heartbeat:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:lease-dir-ttl-lifecycle-and-heartbeat.deliver
      gate_id: deliver
      worker_id: cas001-w2-deliver-lease-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 05bdaa0eca0c8ab855db12aa7f2484f146715441
      committed_oid: 15f3930a2318b89f14d199169774e94545d68609
      accepted_at: 2026-12-29T03:07:35.731Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: Active `lease-dir` handles maintain bounded `flock` (via `acdd_core::platform::lock`) and heartbeat timestamp updates so live processes never suffer premature TTL eviction.'
          verified: []
        review_summary: 'feat(acdd-cas): LeaseDir TTL lifecycle, heartbeat, and symlink-safe LeaseReaper'
    pin-registry-grace-ttl-gc-and-shred:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:pin-registry-grace-ttl-gc-and-shred.deliver
      gate_id: deliver
      worker_id: cas001-w3-deliver-pin-gc-sonnet
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 74c06c930b04ed23f2e8c6a6e906b85bf8f25850
      committed_oid: 285b97affb9cc39913c1e960cc7cd676de176964
      accepted_at: 2026-12-29T03:52:54.431Z
      need_proofs:
        pin-registry-grace-ttl-gc-and-shred.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 86/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=fe076ae051aee62bbcd1732de66bb4405fa549f5;candidate=74c06c930b04ed23f2e8c6a6e906b85bf8f25850;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/gc/mod.rs:60 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/gc/mod.rs:77 — new public callable `collect_garbage`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/gc/mod.rs:148 — new public callable `shred`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/pin/mod.rs:66 — new public callable `new`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/pin/mod.rs:71 — new public callable `pin`'
            - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/pin/mod.rs:97 — new public callable `unpin`'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' (12 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/blob/mod.rs'' relates to ''crates/acdd-cas/src/pin/mod.rs'' (11 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' (11 shared commits/callees)'
            execution_digest_salt: index_generation=365dd6c5d20d4ea5ae7768ea962a62c19ed3110063819a5d883b80fa77252af5;live_files_digest=852f7eb1da6043066d30f104e84215c5d9b13ab9922025062166282bcd918fc2
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `gc --max-size` never deletes blobs inside grace-TTL, active leases, or pinned manifests (transitively via `GateReceiptV1`), evicts strictly in oldest-unpinned-LRU order, and `shred` refuses pinned targets unless `ShredPolicy::Force`.'
          verified: []
        review_summary: 'feat(acdd-cas): implement PinRegistry, grace-TTL GcEngine, and ShredPolicy with lock-ordered concurrency'
    prehash-streaming-secret-scrubber:
      run_id: CAS-001-chunked-stre-20261228230118-1511779-1
      node_cursor: root:prehash-streaming-secret-scrubber.deliver
      gate_id: deliver
      worker_id: cas001-w2-deliver-scrubber-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 682c5c7ca270cdd6abab0d0c5da3180ff9586076
      committed_oid: 8cfc7aa41965eec2653bd81f78b6764970a5b107
      accepted_at: 2026-12-29T03:41:12.138Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Streaming scrubbing emits identical redacted byte streams regardless of input buffer split points and increments `scrubber_version` on pattern updates.'
          verified: []
        review_summary: 'feat(acdd-cas): implement O(1)-memory pre-hash streaming secret scrubber'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` root confinement enforces `0700` permissions, `O_NOFOLLOW` temp staging and parent-dir sync strictly through public `acdd_core::fs::confined_{dirs,io}` seams (zero `libc`/`unsafe` in `crates/acdd-cas`), bounded metadata reads, and symlink-safe confined recursive removal without `fs::remove_dir_all` or stack-driven `read_dir` loops; `crates/acdd-cas/AGENTS.md` publishes the Content-Addressed Vault submodule ownership map in Wave 0.'
      - 'INV-CAS-ATOMIC-CONFINED-STORE: `clone_or_copy_confined` confines OS reflink `unsafe` strictly inside `crates/acdd-core/src/fs/cow.rs`; BLAKE3 digests (`CasDigest`) compute strictly over uncompressed plaintext prior to Zstd framing; `put` updates grace-TTL mtime on deduplicated hits; `materialize` preserves isolation via CoW reflink/copy (never sharing mutable `0400` hardlinks unless explicitly requested read-only); and `BlobStore` owns GC blob enumeration, mtime inspection, and physical removal.'
      - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Streaming scrubbing emits identical redacted byte streams regardless of input buffer split points and increments `scrubber_version` on pattern updates.'
      - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks scrub continuously before chunk cutoffs and BLAKE3 hashing, never persisting unredacted chunk digests.'
      - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Every `acdd.gate_receipt.v1` records `scrubber_version`, ordered chunk `cas://b3:*` digests, and separates `raw` operator logs from caller-supplied `compact` projections.'
      - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: Active `lease-dir` handles maintain bounded `flock` (via `acdd_core::platform::lock`) and heartbeat timestamp updates so live processes never suffer premature TTL eviction.'
      - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `gc --max-size` never deletes blobs inside grace-TTL, active leases, or pinned manifests (transitively via `GateReceiptV1`), evicts strictly in oldest-unpinned-LRU order, and `shred` refuses pinned targets unless `ShredPolicy::Force`.'
      - 'INV-CAS-ATOMIC-CONFINED-STORE: All `acdd-cas` CLI invocations honor `O_NOFOLLOW`, bounded stdin/chunk/memory caps, `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-cas/src/cli/**`), `ARCH-V010-NO-PROCESS-EXIT-IN-CLI`, and zero `unused_public_api` or `over_wide_visibility`.'
      - 'INV-CAS-ATOMIC-CONFINED-STORE: End-to-end concurrent `put`/`gc`/`pin`/`lease-dir` stress runs leave zero `/tmp` scratch leakage (`BEFORE == AFTER`), zero lost or corrupt blobs, and `docs/reference/cli-acdd-cas.md` + `crates/acdd-cas/AGENTS.md` stay synchronized with live CLI and library surfaces.'
      verified: []
    decisions:
    - |-
      CAS-001 architectural blueprint decision (Content-Addressed Vault, ADR 0018/0019/0023):
      1. Spec sync (0f2b4b85f): (a) moved crates/acdd-cas/AGENTS.md submodule ownership map into Wave 0 Task 1 so Wave 1-3 builders and arch_review receive live ownership rules via paths.instructions; (b) sequenced pin-registry-grace-ttl-gc-and-shred into Wave 2 depending on receipt/ and lease/ to eliminate shadow GateReceiptV1 parsing and duplicate lease inspection while preserving 4 waves (Wave 0: 1, Wave 1: 3, Wave 2: 2, Wave 3: 1); (c) added error.rs, Wave 1/2 doc-only module stubs, and canonical crates/acdd-cas/tests/cas_matrix/{blob_layout,stream,receipt,lease,pin_gc,cli}.rs seams obeying ARCH-TEMPDIR-SINGLE-OWNER and single-binary test rules; (d) added Planned Public Seam Surface prose table for Wave 0-2 liveness roots prior to Wave 3 main.rs wiring.
      2. Layering & owners: OS CoW reflink unsafe strictly confined to crates/acdd-core/src/fs/cow.rs (13/15 dir entries, zero new deps); crates/acdd-cas keeps #![forbid(unsafe_code)], acyclic internal DAG (error/digest -> layout -> blob/scrub/lease -> stream/receipt -> pin -> gc), binary-only mod cli in src/main.rs (ExitCode, zero process::exit, ARCH-CLAP-SINGLE-OWNER) calling acdd_cas::* public re-exports, Clock-injected TTL/grace-TTL/heartbeat without sleeps, bounded Zstd decompression, confined symlink-safe tree cleanup (no raw fs::copy or fs::remove_dir_all), and bounded locks (acquire_exclusive_bounded / try_acquire_existing_shared).
      3. Audit ledger review (docs/specs/audit/AUD-001..005.md): 0 active findings owned by CAS-001; AUD-005-08 (planned, CORE-010 Windows parity) stays in CORE-010 backlog with non-Unix fallback in cow.rs; preventive alignment with AUD-001-03, AUD-003-05, AUD-003-07, AUD-004-01, AUD-005-02.
    - |-
      CAS-001 blueprint revision (resolving review finding #3797, synced spec commit 60c9caa26):
      1. BlobStore GC seam & PlannedSeam liveness roots: added BlobEntry and BlobStore::{list_blobs, blob_metadata, remove_blob} to cas-layout-atomic-blob-store-and-content-class (exported_interfaces, outgoing_seams, verification_seam) and expanded CAS-001's Planned Public Seam Surface table to cite every Wave 0-3 public callable awaiting a later-wave caller.
      2. TestClock harness (no Cargo.toml edit): Wave 0 cas-vault-core-contracts-layout-and-agents defines one shared deterministic TestClock (implementing acdd_core::platform::clock::Clock) in crates/acdd-cas/tests/cas_matrix.rs, reused across blob_layout.rs, receipt.rs, lease.rs, stream.rs, pin_gc.rs, and cli.rs, removing all uncompilable acdd_core::platform::clock::FakeClock references.
      3. Public acdd_core::fs boundary & ARCH-READ-DIR-WALK-SINGLE-OWNER: removed all 6 non-public symbols (private atomic.rs helpers, pub(crate) confined_dirs/confined_io/path_primitives helpers) from cross-crate cited_symbols; separated cow.rs intra-crate acdd-core::fs seams from public cross-crate acdd_core::fs::confined_{dirs,io} seams consumed by crates/acdd-cas/src/layout.rs (zero libc in acdd-cas); specified bounded-depth direct recursion in CasLayout::remove_confined_tree (zero fs::remove_dir_all, zero stack-driven while-pop read_dir loops per ARCH-READ-DIR-WALK-SINGLE-OWNER).
      4. Honest max_net_loc budgets & wave splits (9 tasks across 6 waves): split Wave 0 into Wave 0 cas-vault-core-contracts-layout-and-agents (460 LOC, single crate) -> Wave 1 cas-layout-atomic-blob-store-and-content-class (420 LOC, 4 paths, preserving CODE-002's cross-spec task_ref dependency and live cross-crate caller of clone_or_copy_confined); split CLI + docs into Wave 4 cas-cli-binary-wiring-and-library-exports (460 LOC, pure Rust) -> Wave 5 cas-cli-concurrency-matrix-and-docs (300 LOC, concurrency stress + docs/reference/cli-acdd-cas.md + AGENTS.md reconciliation).
      5. Polish: updated stale leases/<ulid>/ to leases/<id>/ and required sibling-target tests/cas_matrix/*.rs imports of cross-module pub items in Waves 0-3 to guarantee 0 arch.design_depth.over_wide_visibility findings prior to Wave 4 lib.rs re-exports.
    - 'Wave 0 rearchitect resolution for finding #3809 (cas-vault-core-contracts-layout-and-agents): (1) Fixed #2 [high] in crates/acdd-cas/src/layout.rs: removed chmod on nondirectories before unlink (ensure_writable_dir applies only to confined directories) so hard-linked 0400 inodes are preserved per ADR 0019; asserted in cas_matrix.rs. (2) Fixed #3 [medium] in layout.rs::sync_parent_dir: verifies opened descriptor metadata().is_dir() before sync_all(); regular-file rejection asserted in cas_matrix.rs. (3) Fixed #4 [medium] in cas_matrix.rs: added symlink rejection cases for ensure_shard_dir, open_temp_file, and sync_parent_dir, plus regular-file sync rejection and hard-link 0400 preservation. (4) Reconciled #1 [high] (fd-anchored confinement): crates/acdd-cas keeps #![forbid(unsafe_code)] with zero libc/rustix deps and Wave 0 excludes crates/acdd-core/** and Cargo.toml; layout.rs uses public acdd_core::fs::confined_{dirs,io} seams. True fd-anchored openat/unlinkat/fchmod primitives require an upstream acdd-core::fs task/scope decision. (5) Reconciled #5 [medium] (JsonSchema parity): protected crates/acdd-cas/Cargo.toml has no schemars dep and neither CasDigest nor ScrubberVersion derives JsonSchema (no contradicting object schema); defer schemars dep + manual impls to a manifest-authorized amendment when a schema consumer exists. Checks: rustfmt OK, cas_matrix 4/4, acdd lint 0 errors outside expected Wave 0 ScrubberVersion/CasLayout (#3807).'
    - 'rearchitect decision for finding #3819 (cas-layout-atomic-blob-store-and-content-class): (F1) MaterializeMode contract settled unambiguously: BlobStore::put compresses both CasContentClass::{Stream, Opaque} into Zstd frames under blobs/b3/<ab>/<hash>.zst; MaterializeMode::Isolated now calls BlobStore::cat (confined O_NOFOLLOW open, bounded <= MAX_BLOB_BYTES decode, BLAKE3 verification), stages verified plaintext in a 0600 tmp file, and publishes via clone_or_copy_confined (preserving a live production caller, returning isolated writable 0600 plaintext, round-tripping 0-byte payloads, and never publishing corrupt bytes). MaterializeMode::ReadOnlyHardlink explicitly documents and hardlinks the immutable 0400 .zst blob for framed read-only callers only. (F2) Confined blob lookup via BlobStore::confined_blob_path (acdd_core::fs::confined_io::checked_child) before blob_metadata, remove_blob, and ReadOnlyHardlink; ReadOnlyHardlink also validates destination parent ancestors via acdd_core::fs::confined_dirs::check_ancestors_no_symlinks; dedup put uses open_confined_regular_readonly instead of lstat+File::open. (F3) cow.rs try_clonefile applies 0600 mode after clonefile on macOS (cleaning dst on error), and Linux FICLONE cleans dst if sync_all fails. (F4) Added cas_matrix/blob_layout.rs assertions for Isolated plaintext + 0600 mode + 0-byte round-trip, corrupt materialize rejection, 256 MiB+1 put limit & streaming zip-bomb cat cap, symlinked shard dir rejection (blob_metadata/remove_blob/materialize), and ReadOnlyHardlink symlinked dst parent rejection.'
    - '{"approved_max_net_loc": 470, "reason": "Rearchitect #3822 added confined_blob_path symlink guards and Isolated plaintext decompression/staging (+37 LOC over 420 budget); 0 duplicates, 0 dead_tails"}'
    - 'rearchitect round 2 resolution for finding #3828: (1) ReadOnlyHardlink now rejects Component::ParentDir in dst and publishes only at checked_dst = parent.join(dst_name) after check_ancestors_no_symlinks(parent, dst_name); tested in cas_matrix/blob_layout.rs. (2) cow.rs clone_or_copy_confined now stages macOS clonefile, Linux FICLONE, and fallback copy in a confined sibling temp file (.cow-<pid>-<nonce>.tmp, 0600, O_NOFOLLOW), syncs it, publishes atomically via no-clobber fs::hard_link, and always unlinks the temp file. (3) blob/mod.rs put now uses no-clobber fs::hard_link + unlink instead of unconditional rename; on AlreadyExists it refreshes the winning inode via try_refresh_existing reading the clock at touch time (preventing concurrent grace-TTL mtime regression). (4) blob/mod.rs list_blobs now validates blobs/b3 via checked_child, skips malformed .zst filenames instead of failing with InvalidDigest, and requires digest.shard_prefix() == shard_name (tested in cas_matrix/blob_layout.rs). (5) Note on shard-sync mutation proof: sync_parent_dir(&shard) is called on both Stored and Deduplicated paths; pure black-box tests on a healthy writable FS cannot observe a missing dir fsync without syscall tracing/fault injection or a CasLayout mock seam (layout.rs is out of scope). Net prod LOC is 511 (cow.rs 151 + mod.rs 2 + blob/mod.rs 358).'
    - '{"approved_max_net_loc": 530, "reason": "Rearchitect #3829 added atomic sibling-temp staging in cow.rs, no-clobber hard_link dedup for concurrent put grace-TTL, and canonical shard verification in list_blobs (511 LOC < 2x 420); 0 duplicates, 0 dead_tails"}'
    - 'rearchitect round 3 resolution for finding #3835: (1) blob/mod.rs: added monotonic grace-TTL guard (now > existing_ms before set_mtime), Arc<Mutex<()>> op_lock (poison-recovered via unwrap_or_else) serializing refresh_existing_locked / link / remove_blob in-process, and bounded 4-attempt retry loop in put when a concurrent winner vanishes before refresh (no discarded false returning Deduplicated). (2) cow.rs: macOS try_clonefile now calls fs::File::open(dst).and_then(|f| f.sync_all()) after chmod 0600 (unlinking dst on error), and replaced unused mut method with #[cfg(target_os = "linux")] tuple binding + copy_and_sync helper for clean Apple Silicon strict Clippy. (3) blob/mod.rs list_blobs: added is_shard_name (exact 2 lowercase ASCII hex chars) filter before fs::read_dir(&sp), preserving symlink rejection before the filter. (4) cas_matrix/blob_layout.rs: added noncanonical blobs/b3/staging/nested directory assertion, monotonic grace-TTL clock-rewind assertion, and competing cold-put barrier test. Net prod LOC is 572 (cow.rs 163 + mod.rs 2 + blob/mod.rs 407).'
    - '{"approved_max_net_loc": 590, "reason": "Rearchitect #3836 added monotonic dedup refresh, op_lock removal-race retry loop, macOS clonefile sync_all + unused_mut fix, and pre-descent shard filtering (572 LOC < 2x 420); 0 duplicates, 0 dead_tails"}'
    - 'rearchitect round 4 resolution for finding #3840: (1) Replaced per-instance Arc<Mutex<()>> op_lock in crates/acdd-cas/src/blob/mod.rs with canonical cross-process acdd_core::platform::lock::acquire_exclusive_bounded on <cas_root>/.cas.lock (30s timeout, 5ms poll, O_NOFOLLOW 0600, explicit unlock on Drop) so all BlobStore handles and processes on a CAS root serialize put/refresh/removal. (2) Added pub fn BlobStore::remove_blob_if_older_than(&self, digest, max_mtime_unix_ms: u128) -> Result<bool, CasError> re-checking mtime under the same cross-process lock so GC cannot unlink a blob concurrently refreshed by put; remove_blob delegates to remove_blob_if_older_than(digest, u128::MAX) for unconditional shred removal with zero duplicate logic. (3) Extracted shared mtime_unix_ms(&fs::Metadata) helper used by to_entry, refresh_existing_locked, and remove_blob_if_older_than. (4) Added deterministic cross-handle Clock-barrier test in cas_matrix/blob_layout.rs covering put vs remove_blob_if_older_than across two separate BlobStore::open handles. Net prod LOC is 586 (cow.rs 163 + mod.rs 2 + blob/mod.rs 421) <= 590 approved in #3837.'
    - '{"approved_max_net_loc": 605, "reason": "Supervisor resolution of #3845: +15 LOC headroom for #3843 tmp-file cleanup on lock_store error in quick_fix"}'
    - '{"approved_max_net_loc": 500, "reason": "Verified +132 LOC (489/360 = 1.36x < 2x) strictly from #3867 secret-leak fixes (PEM in .env, streaming >2KiB JWT, escaped JSON, Bearer value-scheme) and mutation-killing tests; 0 duplicates, 0 dead_tails, 0 lint warnings"}'
    - 'Rearchitect resolution for #3870 (and #3858) in crates/acdd-cas/src/lease/mod.rs and tests/cas_matrix/lease.rs: (1) Atomic staged publication: LeaseDir::acquire builds work/, acquires bounded exclusive flock, and persists .lease.json inside leases/.staging-<id> (invisible to LeaseId::parse), then atomically renames to leases/<id> and syncs leases/ so the reaper never observes an incomplete lease; rollback cleans stage_rel pre-rename or rel_dir (while holding _lock) if parent sync fails. (2) Fail-closed lock/metadata error handling: active_lease_digests distinguishes Ok(Some(_)) (unlocked), Ok(None) (locked), NotFound (unlocked), and propagates all other I/O/symlink errors; read_metadata_lenient treats only NotFound and confirmed malformed/wrong-schema bytes as Ok(None) and propagates PermissionDenied/SymlinkRejected/SizeLimitExceeded/Io errors. (3) Shared MAX_METADATA_BYTES (1 MiB) bound: serialize_metadata_bounded validates before creating directories or mutating self.metadata via shared persist_metadata in renew_heartbeat and set_referenced_digests. (4) Strengthened lease matrix tests: directory symlink with external sentinel, active persisted/GC-visible set_referenced_digests change, oversize acquire/update rejection, Unix permission-error fail-closed checks, and concurrent acquire-vs-reap stress test. Note #3858 item 2 (symlink fallback string check) retained per #3870 confirmation. Net prod LOC is 354 (vs 320 budget); approved_max_net_loc: 360 recommended — no shadow logic or duplicate owners, all growth is atomic staging + fail-closed error handling + shared metadata bound.'
    - '{"approved_max_net_loc": 365, "reason": "Rearchitect #3873 (+34 LOC over 320 budget = 1.1x) added staged atomic lease creation, fail-closed lock/metadata error propagation, and 1 MiB serialize_metadata_bounded; 0 duplicates, 0 dead_tails, 0 lint errors"}'
    - 'Wave 2 rearchitect resolution for finding #3880 (prehash-streaming-secret-scrubber): Replaced bounded lookahead buffering with an O(1)-memory streaming state machine in crates/acdd-cas/src/scrub/mod.rs. (1) Fixed overlap-cap truncation across identifiers (IdentTracker: len+8-byte prefix+9-byte suffix), Bearer/KV horizontal whitespace, and opening-quote slice boundaries; enforced tail.len() <= MAX_OVERLAP_BYTES (2048 B) at append time. (2) Unified short and long JWT trailing-dot preservation via ValueKind::Jwt(trailing_dots). (3) Merged AtQuoted { quote, escaped, saw_ws } to carry PEM detection through leading horizontal whitespace in quoted values, and tracked transcript-escaped JSON backslash runs mod 4 (closing only when bs == 1, i.e., k % 4 == 1). (4) Extracted try_enter_pem and split step_after_secret_key/step_secret helpers: 0 duplicates, 0 cognitive complexity violations (acdd lint: 0 errors, 0 warnings). (5) Added non-JWT >64B eyJ case (kills overlap-cap=64 mutation), cap-adjacent 2047/2048/2049 split matrices, long JWT trailing-dot, leading-ws quoted PEM, and transcript-escaped nested quote/backslash tests. Note: net prod LOC is 622 raw lines (563 non-blank/non-comment) vs prior 489 raw / 500 approved_max_net_loc due to explicit streaming state machine phases.'
    - 'Rearchitect resolution for #3881 (round 2) in crates/acdd-cas/src/lease/mod.rs and tests/cas_matrix/lease.rs: (1) Shared bounded leases/.lifecycle.lock fence via lock_lifecycle(root) held across both LeaseDir::acquire (creation/flock/metadata/rename/sync) and LeaseReaper::reap_expired (entire sweep), eliminating concurrent-reaper recreation races and acquire-vs-reap races with zero retry/error aborts. (2) Abandoned .staging-<id> reclamation: for_each_lease_dir(include_staging) passes true in reap_expired (reclaiming unlocked .staging-<id> regardless of metadata TTL because the lifecycle fence guarantees no live acquire) and false in active_lease_digests (keeping staging entries hidden from GC). (3) Deduplicated check_leases_dir across reap_expired and for_each_lease_dir (fails closed on symlinked leases/). (4) Deterministic tests added in lease.rs: abandoned .staging-<id> hidden from GC and reaped, 20 rounds of 2 concurrent reapers over 5 expired leases with 0 errors, and holding leases/.lifecycle.lock externally deterministically blocks acquire before creating any dir. Net prod LOC is 382 (vs 365 approved in #3874); approved_max_net_loc: 390 recommended — minimal +28 LOC for shared lifecycle fence + staging reclamation + check_leases_dir dedup.'
    - '{"approved_max_net_loc": 395, "reason": "Rearchitect #3883 (382/320 = 1.19x < 2x) added shared leases/.lifecycle.lock fence and .staging-<id> reaping; 0 duplicates, 0 dead_tails, 0 lint errors"}'
    - '{"approved_max_net_loc": 635, "reason": "Rearchitect #3882 (622/360 = 1.73x < 2x) replaced lookahead parsing with O(1)-memory streaming state machine resolving all #3880 overlap-boundary/quoted-value defects; 0 duplicates, 0 dead_tails, 0 lint warnings"}'
    - 'Rearchitect resolution for #3893 (round 3, test-only; zero production changes in lease/mod.rs, 382 net prod LOC <= 395 approved in #3884): Replaced the unthrottled 40-acquire-vs-reap polling loop (which starved reap_expired past 5s) with deterministic lifecycle-fence checks holding leases/.lifecycle.lock externally while verifying BOTH acquire AND reap_expired block until fence release (0 entries created, expired lease survives while fenced, both succeed cleanly after drop). Tightened the concurrent-reaper test to 2 Barrier-synchronized rounds x 3 expired leases. Scoped lease test runtime dropped from 7.5-12.3s to 0.18s (2/2 passed).'
    - 'Wave 2 rearchitect resolution for finding #3892 (prehash-streaming-secret-scrubber, round 3): (1) [high] PEM BEGIN anywhere: step_ident now stops at ''-'' and checks try_enter_pem(rem) before consuming ''-'', catching JSON-escaped \n-----BEGIN and key-----BEGIN; removed !escaped guard in step_at_quoted so PEM blocks inside escaped quotes with raw newlines enter InPemBlock. (2) [high] Hyphen-prefixed secrets: split is_key_word_byte (alnum|''_'') from is_ident_byte (alnum|''_''|''-'') so at_word_start is true after ''-''; step_ident exits to Normal on ''-eyJ'' (waiting on partial prefix) so --api-key=, --password=, -API_KEY=, -Ddb_password=, -Bearer, and x-eyJ... JWTs are all redacted identically across splits. (3) [medium] Escaped newlines: step_normal consumes \n/\r/\t (skipping \\) with last_byte=''\\'' so bare keys (log\nTOKEN=...) start fresh identifiers; step_unquoted_secret stops cleanly at literal \n/\r/\t (skipping \\) so subsequent log lines remain intact. (4) [medium] Added matrix cases killing all 3 surviving #3892 mutants (fallback_redact=false via PASSWORD=Bearerhunter2, room->usize::MAX via eyJ+2100a, dots->0 via JWT with sentence dot at byte 2048) plus regressions for items 1-3. Exact prod LOC: 614 non-blank/non-comment (670 raw before #[cfg(test)]) vs 635 approved in #3886.'
    - '{"approved_max_net_loc": 680, "reason": "Rearchitect #3897 (670/360 = 1.86x < 2x) resolved all 4 #3892 items (PEM after ident/escaped quotes, hyphen-prefixed secrets, escaped \\n before bare keys, 3 mutation kills); 0 duplicates, 0 dead_tails, 0 lint warnings"}'
    - 'Wave 2 rearchitect resolution for finding #3903 (prehash-streaming-secret-scrubber, round 4): (1) [high] PEM BEGIN inside/after secret values: added try_enter_pem_mode(rem, emit_marker) + step_pem_in_secret(rem, i) and wired into step_unquoted_secret, step_jwt_secret, step_quoted_secret, step_escaped_secret (preserving chunk-boundary state on partial Wait); removed allow_bearer guard around try_enter_pem in step_at_unquoted (handles Bearer <PEM> and TOKEN=Bearer <PEM>); stopped try_jwt scan before PEM BEGIN markers. (2) [high] Fail-closed ambiguous escapes: removed literal \n/\r/\t termination from step_unquoted_secret so DB_PASSWORD=P4ss\nLEAKW0rd fully redacts to DB_PASSWORD=[REDACTED]; updated escaped_newline_before_bare_secret_key expectation accordingly. (3) [medium] Arbitrary backslash depth: in step_normal, ''\\'' now emits 1 byte with last_byte=''\\'' instead of 2 bytes so x\\nTOKEN=<v> and x\\n<JWT> break cleanly at any escape depth. (4) [medium] Added trailing ''\n'' to eyj_over_cap_kills_unbounded_append_mutation so room->usize::MAX fails at split=0; added regressions for all #3903 items including jwt_over_cap_followed_by_pem. Exact prod LOC: 647 non-blank/non-comment (703 raw before #[cfg(test)]) vs 680 approved in #3898.'
    - '{"approved_max_net_loc": 715, "reason": "Rearchitect #3905 (703/360 = 1.95x < 2x) resolved all 4 #3903 items (PEM inside/after secret values, fail-closed unquoted \\n, arbitrary backslash depth, 10/10 mutation kill); 0 duplicates, 0 dead_tails, 0 lint warnings"}'
    - '{"approved_max_net_loc":740,"decision":"reopen_build","reopened_gate":"prehash-streaming-secret-scrubber.build","prior_finding":3910,"reason":"O(1)-memory streaming state machine architecture is sound (0 duplicates, 0 dead_tails, 0 arch/syntax lint warnings). All 3 #3910 items are localized state-transition/test defects in crates/acdd-cas/src/scrub/mod.rs; reopening build directly (full build -> arch_review -> impl_review -> deliver) with +25 LOC headroom (715 -> 740, ~725-730 expected) for pure probe_pem_begin + InPemBlock resume context without speculative state rollback.","fixes":{"finding_1_eyj_2048_hang":"Extract pure PemProbe::{None,Wait,Match(usize,&''static [u8])} + probe_pem_begin(rem,eof) (returning None if rem[0]!=b''-'') and route try_enter_pem_mode through it. In try_jwt, replace nested if rem[len]==b''-'' + try_enter_pem_mode with match probe_pem_begin(&rem[len..],self.eof): Wait sets pem_wait=true and breaks, Match breaks, None increments len (lowers cx from 15 to ~13). Change over-cap check to if (len==rem.len() || pem_wait) && !self.eof: Wait if rem.len()<MAX_OVERLAP_BYTES, else compute trailing dots over &rem[..len], emit REDACTED, set InSecretValue(ValueKind::Jwt(dots)), and return Step::Advance(len) (>=3 bytes so tail drains and a BEGIN marker cut across byte 2048 is still recognized in step_jwt_secret).","finding_2_pem_in_secret_resume":"Change ScrubberState::InPemBlock(&''static [u8]) to InPemBlock { end: &''static [u8], resume: Option<ValueKind> }. Update try_enter_pem_mode(rem,emit_marker,resume) and step_pem(rem,end,resume) so END transitions to resume.map_or(Normal, InSecretValue). Keep try_enter_pem (step_normal, step_ident) passing resume=None. Pass Some(ValueKind) from all secret-value PEM entries with reset escape/dot counters: step_at_unquoted -> Some(Unquoted); step_at_quoted -> factor let kind = if escaped { EscapedQuoted{quote,bs:0} } else { Quoted{quote,escaped:false} } and pass Some(kind) (reusing kind for InSecretValue); step_pem_in_secret(rem,i,resume) -> step_unquoted_secret passes Unquoted, step_jwt_secret passes Jwt(0) (do not carry pre-PEM dots past END; use positive matches!(step, Step::Advance(n) if n==i) save check), step_quoted_secret passes Quoted{quote,escaped:false}, step_escaped_secret passes EscapedQuoted{quote,bs:0}.","finding_3_and_matrix_tests":"Keep existing test function names stable; fold into pattern_matrix_is_split_invariant_and_redacts_secrets across [0,1,7,2047,2048,2049,65536] splits: (a) over-cap 3-segment JWT with ''-'' as 2048th byte + 200 token bytes AND over-cap eyJ with BEGIN PRIVATE KEY cut across byte 2048; (b) trailing secret text after END in quoted (literal \\n), escaped-quoted (escaped \\\\n), step_at_quoted PEM-starting quoted & escaped-quoted, unquoted prefixed & PEM-starting one-line PEM, and over-cap JWT + one-line PEM + trailing token + sentence dot; (c) escaped-quoted prefixed PEM with raw newlines ({\\\"private_key\\\":\\\"pem: -----BEGIN PRIVATE KEY-----\\nMIIescraw\\n-----END PRIVATE KEY-----\\\"}) to kill removing step_pem_in_secret in step_escaped_secret."}}'
    - '{"approved_max_net_loc":430,"decision":"approve_seam_scope_and_budget","prior_finding":3914,"extended_scope":["crates/acdd-cas/src/lease/mod.rs"],"lock_order":"pins/.lock -> leases/.lifecycle.lock -> <root>/.cas.lock","reason":"Verified acyclic crate DAG (lease -> gc), zero active-task scope conflict (lease-dir-ttl-lifecycle-and-heartbeat is Completed), deadlock-free strict lock order (pins/.lock -> leases/.lifecycle.lock -> .cas.lock; no holder of .lifecycle.lock blocks on per-lease .lock since reap_expired uses Duration::ZERO and active_lease_digests uses try_acquire_existing_shared), and zero shadow logic (+50 LOC over 380 = 1.13x, ~415-420 expected).","requirements":{"lease_mod":"Add pub(crate) fn LeaseReaper::with_lifecycle_lock<T>(&self, f: impl FnOnce() -> Result<T, CasError>) -> Result<T, CasError> (NOT pub, preventing arch.design_depth.over_wide_visibility / unused_public_api and external lock-order misuse) calling create_lease_dir_0700(self.layout.root(), Path::new(\"leases\"))? + lock_lifecycle(self.layout.root())? + f(). Also acquire lock_lifecycle(self.layout.root())? in LeaseDir::persist_metadata after serialize_metadata_bounded(&next)? (1 line; acquire writes directly so no re-entrancy) to close the concurrent set_referenced_digests-vs-GC race.","pin_mod":"Add pub(crate) fn PinRegistry::with_reachable_digests_locked<T>(&self, receipts: &ReceiptStore, f: impl FnOnce(&BTreeSet<CasDigest>) -> Result<T, CasError>) -> Result<T, CasError> (acquires pins/.lock once and walks load_entries_locked directly — never call self.list()/self.reachable_digests() inside pins/.lock to avoid self-deadlock). Delegate pub fn reachable_digests to it for zero duplication.","gc_mod":"Document crate lock order pins/.lock -> leases/.lifecycle.lock -> <root>/.cas.lock on GcEngine. Wrap collect_garbage snapshot + eviction inside pins.with_reachable_digests_locked(&self.receipts, |pinned| self.leases.with_lifecycle_lock(|| { ... })) and read self.clock.unix_epoch_ms() inside the locked critical section. In the eviction loop, when remove_blob_if_older_than returns false and blob_metadata is None (e.g. concurrent Force shred), subtract candidate.compressed_len from report.bytes_after so quota stops accurately. Wrap shred(RespectPins) reachability check + remove_blob inside pins.with_reachable_digests_locked; keep shred(Force) non-nested (remove_blob then unpin).","tests":"Deterministically kill all 4 surviving #3914 mutants in cas_matrix/pin_gc.rs without sleeps (LRU mtime order, non-zero quota stop, grace-TTL re-check on removal, pin registry lock) plus pin/lease/concurrent-GC concurrency probes."}}'
    - '{"approved_max_net_loc":430,"decision":"delta_amend_blueprint_outgoing_seams","target_task":"pin-registry-grace-ttl-gc-and-shred","reason":"Verified in crates/acdd-state/src/context/slices.rs:214-256 and src/state_bridge/lint_domain/check.rs:55-68: extending pin-registry-grace-ttl-gc-and-shred scope to crates/acdd-cas/src/lease/mod.rs (#3920) brings the whole file into LintScope, while extract_deferred_public_seams reads only the current task''s outgoing_seams (ignoring completed W2 lease-dir-ttl-lifecycle-and-heartbeat''s still-pending W4 outgoing_seams). Adding fake production callers, narrowing LeaseDir/LeaseReapReport visibility, or adding lint exclusions are all forbidden. Delta-amending blueprint_synthesis.synthesize -> blueprint_synthesis.review is the sole clean ACDD-native fix and is verified non-destructive: reopen.rs:240-396 resets only blueprint_synthesis.{synthesize,review} without staling tasks#0 or any completed/in-progress task, and activate_tasks_after_pre_barrier (task_unlock.rs:200) is idempotent on already-Ready tasks#0.","amendment":{"reopen_cursor":"blueprint_synthesis.synthesize","preserve_all_other_slices":true,"append_to_task":"pin-registry-grace-ttl-gc-and-shred","append_outgoing_seams":[{"target_task":"cas-cli-binary-wiring-and-library-exports","contract_type":"seam_dependency","contract_ref":"acdd_cas::lease::LeaseDir","specification":"Pre-existing Wave 2 public handle in extended-scope crates/acdd-cas/src/lease/mod.rs; re-exported and wired to CLI in Wave 4."},{"target_task":"cas-cli-binary-wiring-and-library-exports","contract_type":"shared_type","contract_ref":"acdd_cas::lease::LeaseReapReport","specification":"Pre-existing Wave 2 reclamation telemetry in extended-scope crates/acdd-cas/src/lease/mod.rs; re-exported and wired to CLI in Wave 4."}]},"coordination_note":"While root:blueprint_synthesis is reopened (until review passes), claim.rs:168 (pre_task_barrier_error) blocks new acdd claim calls on task gates (active claims remain intact). Coordinator should run acdd reopen blueprint_synthesis.synthesize, execute the minimal delta synthesize + independent review promptly, and then resume acdd verify pin-registry-grace-ttl-gc-and-shred.build.","reconcile_followup":"Log acdd-state improvement in reconcile: extract_deferred_public_seams (crates/acdd-state/src/context/slices.rs:214) should also include uncompleted outgoing_seams from any task whose admitted scope overlaps the current task''s extended_scope."}'
    - '{"decision":"align_stream_methods_to_planned_seam_surface","target_task":"chunked-stream-sealer-and-live-log-tail","prior_blocker":3942,"reopen_blueprint":false,"reason":"Verified in crates/acdd-index/src/db/traversal/liveness/roots.rs:174-216 (seed_planned_seams): dead_tails.phantom_tested seeds RootReason::PlannedSeam strictly from backticked symbols in status:planned spec sections (docs/specs/cas/CAS-001-chunked-stream-store-and-scrubbing.md:64), NOT from blueprint_synthesis outgoing_seams — so delta-amending blueprint_synthesis would NOT resolve #3942. CAS-001 line 64 already declares the exact planned stream surface: StreamMode, SealedStream, StreamSealer::new, StreamSealer::push, StreamSealer::finish, LiveLogTailer::open, LiveLogTailer::read_available, materialize_tail_chunks. The 2 phantom_tested errors occurred solely because stream/mod.rs diverged from those names (splitting StreamSealer::with_live_log out of StreamSealer::new, naming read_new instead of read_available, and write instead of push). Additionally, LiveLogTailer::read_new calls unbounded file.read_to_end without the explicit max_bytes cap required by blueprint exported_interfaces[3] and mechanism_rules[4].","builder_instructions":["1. Fold StreamSealer::with_live_log into StreamSealer::new(blobs: &''a BlobStore, mode: StreamMode, live_log: Option<(&Path, &Path)>) -> Result<Self, CasError> (matching CAS-001 line 64 StreamSealer::new and blueprint ''construct with BlobStore + optional confined live.log sink + StreamMode'').","2. Rename StreamSealer::write -> StreamSealer::push (matching CAS-001 line 64 StreamSealer::push and blueprint ''push incremental bytes'').","3. Rename LiveLogTailer::read_new -> LiveLogTailer::read_available(&mut self, max_bytes: usize) -> Result<Vec<u8>, CasError>, enforcing the explicit byte cap via file.take(max_bytes as u64).read_to_end(&mut out) (returning Ok(Vec::new()) when max_bytes == 0 or len <= self.offset, and advancing self.offset by out.len() as u64) — resolving both phantom_tested and the unbounded-read contract gap.","4. Update crates/acdd-cas/tests/cas_matrix/stream.rs to use the aligned API (keeping existing test function names stable) and assert max_bytes capping on read_available, then re-run acdd verify and acdd submit --action pass."]}'
    - '{"approved_max_net_loc": 900, "reason": "Verified green (1.93x of 460, 0 lint errors/warnings, 0 duplicates, 0 dead_tails, 0 unused_public_api, fmt/clippy clean, 3/3 CLI matrix); 9 clap subcommands + typed Serialize DTOs with zero duplicate/shadow logic (per #3961)."}'
    - '{"approved_max_net_loc":945,"decision":"approve_w4_crate_lint_closure_and_resolve_3966","prior_findings":[3971,3966],"extended_scope":["crates/acdd-cas/src/receipt/mod.rs"],"reason":"All 3 crate-wide acdd lint crates/acdd-cas errors in #3971 resolve cleanly without weakening CAS-001 exported_interfaces or adding fake callers: (1) re-export ScrubberVersion, CURRENT_SCRUBBER_VERSION, and LiveLogTailer in lib.rs with genuine CLI consumers (SealStreamOutput typed ScrubberVersion, PutOutput scrubber_version on put --class stream, and real tail-live subcommand); (2) extend W4 scope to receipt/mod.rs (W2 receipt task is Completed, stream -> receipt is acyclic) to delete duplicate read_tail_chunks and call crate::stream::materialize_tail_chunks (-14 LOC); (3) resolve #3966 by keeping CLI lease-dir TTL-only (acquire + reap) while in-process flock+heartbeat renewal stays on library LeaseDir. Budget raised 900 -> 945 (+45 headroom, ~910-925 expected net prod LOC).","requirements":{"item_1_exports_and_cli_consumers":["Re-export ScrubberVersion, CURRENT_SCRUBBER_VERSION, and LiveLogTailer in crates/acdd-cas/src/lib.rs matching W4 exported_interfaces.","Use acdd_cas::ScrubberVersion directly as the field type on SealStreamOutput in cli/output.rs (already serializes as a JSON string).","Add #[serde(skip_serializing_if = \"Option::is_none\")] scrubber_version: Option<&''static str> to PutOutput and set Some(CURRENT_SCRUBBER_VERSION) on put --class stream (None on opaque); assert in cas_matrix/cli.rs.","Add real CLI subcommand `tail-live <RELATIVE_PATH> [--max-bytes <N>]` (default 262144, capped at MAX_CLI_BLOB_BYTES) using LiveLogTailer::open(root, &args.path)? and tailer.read_available(max_bytes)?, writing raw bytes in text mode and typed LiveTailOutput { path, offset, bytes_read, content_utf8 } in --format json mode; test normal read, --max-bytes cap, JSON envelope, and symlink rejection in cas_matrix/cli.rs."],"item_2_receipt_dedup":"In extended-scope crates/acdd-cas/src/receipt/mod.rs, delete read_tail_chunks and call crate::stream::materialize_tail_chunks(&self.blobs, ...) from tail_verify_output and tail_transcript.","item_3_lease_renew_3966":"Binding resolution for #3966: CLI `acdd-cas lease-dir` stays TTL-only (`acquire --ttl-ms <N>` and `reap`) because OS advisory flocks are process-bound and release when a short-lived CLI exits; long-lived flock+heartbeat renewal belongs strictly to the in-process Rust library API `acdd_cas::LeaseDir::{acquire, renew_heartbeat, set_referenced_digests}` (do NOT add LeaseDir::reopen). Document this distinction in Wave 5 docs/reference/cli-acdd-cas.md.","item_4_polish":["In cas_matrix/cli.rs (line ~214), assert the post-64 KiB secret suffix (persecretvalue123456) is absent from the tail so the scrubber-reset mutation is killed by the CLI matrix.","In cli/receipt_lease_gc.rs:86, remove the unreleased alias = \"max-size-bytes\" on --max-size (INV-NO-DEAD-CODE-SHIMS)."],"verification":"Confirm `acdd lint crates/acdd-cas --categories all` reports 0 errors and 0 warnings crate-wide, net prod LOC <= 945, cargo fmt/clippy clean, and cas_matrix passes."}}'
    - '{"decision":"no_arch_change_needed","prior_finding":3974,"action":"add_single_test_assertion","reason":"Production code in crates/acdd-cas is clean (0 crate lint errors/warnings, 0 duplicates/dead_tails, 934/945 net prod LOC). The sole #3974 blocker is a surviving mutation on SealStreamOutput.scrubber_version because no CLI test asserts the reported value.","remediation":"In crates/acdd-cas/tests/cas_matrix/cli.rs::cli_blob_stream_receipt_lease_pin_gc_shred_matrix, immediately after line 213 (assert_eq!(sealed[\"mode\"], \"raw\");), add: assert_eq!(sealed[\"scrubber_version\"], \"1\");. No production code changes and no new test function."}'
    deferred_findings:
    - '{"source":"impl_review round 5","items":["pin-registry-grace-ttl-gc-and-shred target and CAS-001 Planned Public Seam Surface name only remove_blob; GC eviction must call remove_blob_if_older_than with the listed mtime, or #3840 item 2 returns. Spec and the crates/acdd-cas/AGENTS.md src/blob row need the method name (both outside this task scope).","ADR 0019 section 1, CAS-001 and ROADMAP call acdd-cas lock-free, but put, refresh and removal now take <root>/.cas.lock. Reconcile the wording at docs closeout; an ADR wording change needs owner approval.","The 4-attempt retry in put is now reachable only when something removes blobs without taking .cas.lock. Harmless; candidate for simplification."]}'
    - 'Non-blocking scrubber observations from impl_review (prehash-streaming-secret-scrubber), all reproduced: (1) `API_KEY= value` (unspaced `=`, then space) is deliberately treated as empty and leaves the value raw; confirm this trade-off against INI-style `password= x`. (2) `key := "x"`, `key => "x"`, triple-quoted values and `Bearer "x"` leak the value. (3) Prose such as `the bearer of news` is redacted to `the bearer [REDACTED] news`. Also: dead_tails.unused_public_api reports StreamScrubber and CURRENT_SCRUBBER_VERSION until the Wave 3 sealer consumes them; the same rule already fires on BlobStore types, and both are in the spec''s Planned Public Seam Surface.'
    - 'Non-blocking lease observations from impl_review round 3 (from code reading, not reproduced): (1) reap_expired holds leases/.lifecycle.lock for the whole sweep, so deleting very large work trees for over 5 s would make a concurrent acquire or reaper return TimedOut; Wave 3/4 callers should treat that as retryable, or the sweep could release the fence between leases. (2) One expired lease whose work tree is deeper than 64 levels, or whose .lease.json exceeds 1 MiB, returns an error that aborts every sweep at that entry, so later siblings are not reclaimed.'
    - 'Non-blocking, from round 4 review of prehash-streaming-secret-scrubber (see #3903). Raw output also reproduced for forms outside the listed key patterns: a bare key right after an ANSI colour code (ESC[31mTOKEN=<v>, tracked as 31mTOKEN), proxy-Bearer <v>, x-apikey: <v>, and -Dpassword=<v>. Owner may decide whether to widen the patterns.'
    - 'Non-blocking notes on crates/acdd-cas/src/scrub/mod.rs (candidate 682c5c7c, nothing to fix in this task): (1) The "save state when Advance(n) == i" blocks in step_jwt_secret (608-610), step_quoted_secret (647-650) and step_escaped_secret (667-670) look redundant. The next byte is always ''-'', which resets dots/escaped/bs anyway. About 78000 fuzz inputs gave the same output with all three disabled, so about 10 lines could go in a later cleanup. (2) By code reading: a complete JWT under 2 KiB directly followed by a one-line PEM returns to ordinary text after END, so text glued after END is kept. This follows #3912 (step_normal passes resume=None). An over-cap JWT keeps suppressing.'
    - 'Non-blocking, by code reading only (pin-registry-grace-ttl-gc-and-shred): GC now holds leases/.lifecycle.lock for the whole sweep, and each eviction syncs a directory. lock_lifecycle waits at most 5 s (lease/mod.rs), so during a longer sweep LeaseDir::acquire, renew_heartbeat and set_referenced_digests return a lock timeout error. No data is lost, but Wave 4-5 callers should expect to retry; the Wave 5 concurrency matrix could cover a long sweep.'
    - 'Non-blocking cleanup across acdd-cas: is_symlink_error already gives a typed answer, but stream/mod.rs:235, blob/mod.rs:418, lease/mod.rs:378 and layout.rs:182 also test the error text for "symlink". The stream copy follows the existing pattern, so it was not part of the rejection. One later cleanup could remove all four string checks.'
    - 'blueprint_gap (not a rejection reason): the incoming seam says the CLI drives lease-dir acquisition, heartbeat renewal and reaping, but only acquire and reap exist. `lease-dir acquire` exits at once, which releases its flock, so the lease lives only for --ttl-ms (default 60 s) and no command can renew it. A caller with longer work loses the lease directory at the next reap. The task cannot fix this in scope: LeaseDir in lease/mod.rs has no way to reopen an existing lease by id. Coordinator decision needed: add a library reopen plus `lease-dir renew`, or state that CLI leases are TTL-only and callers must pass a sufficient --ttl-ms.'
    - 'Not a rejection reason; tail-live matches #3972. tail-live always starts at byte 0 and has no --offset flag, so it returns the first --max-bytes of the log, not the end, and a later call cannot continue from the offset it reports. Once a live log passes 256 KiB, the default call returns only its oldest bytes. If Wave 3 UI-001 is meant to follow logs through the CLI, add --offset (LiveLogTailer needs a start offset). Otherwise state the limit in the Wave 5 CLI docs.'
    - 'integration_review round 2, non-blocking scrubber residuals in crates/acdd-cas/src/scrub/mod.rs (malformed or unrealistic input, reproduced via CLI with synthetic values): (1) try_bearer_prefix (:503-528): API_KEY=Bearer followed by about 2 KiB or more of spaces and then a token redacts only "Bearer"; the token is stored raw. This was introduced by the round-2 polish; the previous AfterBearer path handled it. (2) API_KEY=Bearer "value": the quoted value after the scheme is stored raw; the pre-polish code ended at the quote as well. Fix direction for both: after a Bearer scheme in a KV value, stay in a redacting state across whitespace and into a quoted value. (3) Cleanup: ScrubberState::AfterBearer.fallback_redact is now only ever false, so the field and the branch at :404-406 are unreachable and can be deleted.'
    review_summary: 'CAS-001 handoff completed: all 9 tasks completed, integration_review rev 2 and run_tests rev 5 green on f4351d7aa66c49df1bf1bd2ad20ed5e4c2540dce (dc03dac3e), retro RETRO-043 validated with deferred #4018 scrubber residuals recorded, docs check passed.'
  metrics_summary:
    decisions_count: 30
    deferred_findings_count: 10
    failed_traces: 10
    passed_traces: 110
    task_receipts_count: 9
    tasks_cancelled: 0
    tasks_completed: 9
    tasks_total: 9
    total_claims: 128
    total_review_cycles: 14
    total_traces: 133
---

# CAS-001: Standalone `crates/acdd-cas` (`[[bin]] acdd-cas`): BLAKE3 + Zstd chunked stream store, pre-hash secret scrubbing, `GateReceipt v1`, and managed `lease-dir`

`CAS-001` implements the lock-free content-addressed artifact and stream plane specified in [ADR 0019](../../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) on top of the `CORE-001` crate scaffold (`crates/acdd-cas/Cargo.toml` with frozen `blake3`/`zstd`/`clap` deps, `install.sh`, and `acdd cas` delegation already wired in Wave 0). It also lands `acdd_core::fs::clone_or_copy_confined` alongside its first real production consumer (`materialize`) so `dead_tails.unused_public_api` stays at `0`, while keeping `crates/acdd-core/src/fs/` disjoint from all other Wave 1 specs.

## Quantified Baseline and Target

| Capability | Measured Baseline (`v0.9.5`) | `CAS-001` Target |
|---|---|---|
| Command/transcript log storage | Unbounded raw files in `.acdd/` and `/tmp/contextunity-*` | **BLAKE3 + Zstd `64–256 KiB` chunks** under `~/.acdd/cas/` (`0700` dir, `0400` blobs) with `scrubber_version` tracking |
| Secret exposure & binary safety | Ad-hoc log redaction after write; no `Stream` vs `Opaque` split | **`0` raw secrets** across chunk-boundary pattern matrix (`Stream`), bit-exact `Opaque` bundles |
| Ephemeral runner scratch cleanup | Unmanaged `/tmp` trees leaked on `SIGKILL` | **`leases/<id>/` with `flock` + heartbeat** and deterministic TTL reclamation |
| Remote/mobile receipt inspection | Multi-megabyte full-log fetches | **Compact `acdd.gate_receipt.v1` JSON** + $O(1)$ tail-chunk materialization |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-cas` depends strictly on `acdd-core`, `blake3`, `zstd`, `clap`, `serde`, and `serde_json` (zero SQLite, Tree-sitter, `libc`, `regex`, `ulid`, `rand`, or async runtime); manifests and `install.sh` are owned by `CORE-001`; `CasError` converts into `AcddError` and `main.rs` returns `std::process::ExitCode` with zero `std::process::exit()`. |
| [ADR 0019](../../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | Pre-hash scrubbing on `CasContentClass::Stream`, BLAKE3 over scrubbed plaintext prior to Zstd, `O_NOFOLLOW` + parent-dir `fsync` + `0400` atomic rename, `acdd_core::fs::clone_or_copy_confined`, `acdd.gate_receipt.v1`, grace-TTL GC, and `lease-dir`. |
| [ADR 0023](../../../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) | `crates/acdd-cas` implements the **Content-Addressed Vault** metaphor and co-evolves its explicit submodule ownership map in `crates/acdd-cas/AGENTS.md` in Wave 0 so all downstream builders and `arch_review` receive live ownership rules via `paths.instructions`. |

## Planned Public Seam Surface

Wave 0–3 domain modules expose narrow public facades consumed by Wave 4 `[[bin]] acdd-cas` (`crates/acdd-cas/src/cli/`) and Wave 2–3 sibling crates (`GW-001`, `CODE-002`, `STATE-004`, `UI-001`):

- **Vault Core & Confined Layout (`crates/acdd-cas/src/{error,digest,layout}.rs`)**: `CasError`, `CasDigest::from_bytes`, `CasDigest::parse_hex`, `CasDigest::parse_uri`, `CasDigest::to_uri`, `CasDigest::as_hex`, `CasDigest::shard_prefix`, `CasContentClass`, `ScrubberVersion::new`, `ScrubberVersion::as_str`, `CasLayout::open`, `CasLayout::root`, `CasLayout::blob_path`, `CasLayout::ensure_shard_dir`, `CasLayout::open_temp_file`, `CasLayout::sync_parent_dir`, `CasLayout::read_confined_bounded`, `CasLayout::remove_confined_tree`.
- **CoW & Atomic Blob Store (`crates/acdd-core/src/fs/cow.rs`, `crates/acdd-cas/src/blob/`)**: `acdd_core::fs::clone_or_copy_confined`, `CopyMethod`, `BlobEntry`, `MaterializeMode`, `PutOutcome`, `BlobStore::open`, `BlobStore::put`, `BlobStore::cat`, `BlobStore::materialize`, `BlobStore::list_blobs`, `BlobStore::blob_metadata`, `BlobStore::remove_blob`.
- **Pre-Hash Scrubber (`crates/acdd-cas/src/scrub/`)**: `CURRENT_SCRUBBER_VERSION`, `StreamScrubber::new`, `StreamScrubber::version`, `StreamScrubber::scrub_chunk`, `StreamScrubber::finish`.
- **Chunked Streams & Live Tail (`crates/acdd-cas/src/stream/`)**: `StreamMode`, `SealedStream`, `StreamSealer::new`, `StreamSealer::push`, `StreamSealer::finish`, `LiveLogTailer::open`, `LiveLogTailer::read_available`, `materialize_tail_chunks`.
- **GateReceipt v1 (`crates/acdd-cas/src/receipt/`)**: `GATE_RECEIPT_V1_SCHEMA`, `TranscriptStreams`, `TranscriptTrack`, `GateReceiptV1`, `GateReceiptV1::validate`, `GateReceiptV1::referenced_digests`, `ReceiptStore::new`, `ReceiptStore::store_receipt`, `ReceiptStore::load_receipt`, `ReceiptStore::tail_verify_output`, `ReceiptStore::tail_transcript`.
- **Managed Lease Dirs (`crates/acdd-cas/src/lease/`)**: `LeaseId::parse`, `LeaseId::as_str`, `LeaseMetadata`, `LeaseDir::acquire`, `LeaseDir::lease_id`, `LeaseDir::path`, `LeaseDir::work_dir`, `LeaseDir::renew_heartbeat`, `LeaseDir::set_referenced_digests`, `LeaseReapReport`, `LeaseReaper::reap_expired`, `LeaseReaper::active_lease_digests`.
- **Pins, GC & Shred (`crates/acdd-cas/src/{pin,gc}/`)**: `PinKind`, `PinEntry`, `PinRegistry::new`, `PinRegistry::pin`, `PinRegistry::unpin`, `PinRegistry::list`, `PinRegistry::reachable_digests`, `GcPolicy`, `GcReport`, `ShredPolicy`, `GcEngine::new`, `GcEngine::collect_garbage`, `GcEngine::shred`.

## Tasks in this milestone

### task: cas-vault-core-contracts-layout-and-agents

```yaml
task_ref: cas-vault-core-contracts-layout-and-agents
target: 'Establish Wave 0 Content-Addressed Vault foundation in crates/acdd-cas: typed CasError -> AcddError, validated CasDigest/CasContentClass/ScrubberVersion, confined 0700 CasLayout routing all O_NOFOLLOW staging/reads/dirs through public acdd_core::fs::confined_{dirs,io} seams (zero libc in acdd-cas, bounded-depth recursive remove_confined_tree obeying ARCH-READ-DIR-WALK-SINGLE-OWNER and ARCH-V010-NO-UNCONFINED-FS-COPY-OR-REMOVE), Wave 0 crates/acdd-cas/AGENTS.md with explicit submodule ownership map, doc-only Wave 1-3 module stubs in lib.rs, and canonical tests/cas_matrix.rs harness with shared deterministic TestClock'
scope:
- crates/acdd-cas/AGENTS.md
- crates/acdd-cas/src/lib.rs
- crates/acdd-cas/src/error.rs
- crates/acdd-cas/src/digest.rs
- crates/acdd-cas/src/layout.rs
- crates/acdd-cas/src/blob/mod.rs
- crates/acdd-cas/src/scrub/mod.rs
- crates/acdd-cas/src/stream/mod.rs
- crates/acdd-cas/src/receipt/mod.rs
- crates/acdd-cas/src/lease/mod.rs
- crates/acdd-cas/src/pin/mod.rs
- crates/acdd-cas/src/gc/mod.rs
- crates/acdd-cas/tests/cas_matrix.rs
- crates/acdd-cas/tests/cas_matrix/blob_layout.rs
- crates/acdd-cas/tests/cas_matrix/stream.rs
- crates/acdd-cas/tests/cas_matrix/receipt.rs
- crates/acdd-cas/tests/cas_matrix/lease.rs
- crates/acdd-cas/tests/cas_matrix/pin_gc.rs
- crates/acdd-cas/tests/cas_matrix/cli.rs
tags:
- default
invariants:
- 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` root confinement enforces `0700` permissions, `O_NOFOLLOW` temp staging and parent-dir sync strictly through public `acdd_core::fs::confined_{dirs,io}` seams (zero `libc`/`unsafe` in `crates/acdd-cas`), bounded metadata reads, and symlink-safe confined recursive removal without `fs::remove_dir_all` or stack-driven `read_dir` loops; `crates/acdd-cas/AGENTS.md` publishes the Content-Addressed Vault submodule ownership map in Wave 0.'
acceptance_criteria:
- 'AC-1: `CasDigest`, `ScrubberVersion`, `CasError -> AcddError`, `CasLayout` (`0700` bootstrap, shard validation, `O_NOFOLLOW` staging/symlink rejection, bounded reads, symlink-safe `remove_confined_tree`), and shared `TestClock` pass in `crates/acdd-cas/tests/cas_matrix.rs` with zero `unused_public_api` or `over_wide_visibility` findings; `crates/acdd-cas/AGENTS.md` documents the full submodule ownership map.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: vault-contracts-error-digest-and-agents
  title: Implement CasError -> AcddError, CasDigest/CasContentClass/ScrubberVersion, doc-only module stubs in lib.rs, and Wave 0 crates/acdd-cas/AGENTS.md submodule ownership map
  status: completed
  evidence: Implemented error.rs, digest.rs, lib.rs re-exports, doc-only module stubs, and Wave 0 crates/acdd-cas/AGENTS.md ownership map.
- subtask_ref: confined-cas-layout-and-test-clock-harness
  title: Implement 0700 confined CasLayout over public acdd_core::fs::confined_{dirs,io} seams plus canonical tests/cas_matrix.rs with shared TestClock and layout isolation tests
  status: completed
  evidence: Implemented 0700 confined CasLayout over public acdd_core::fs::confined_{dirs,io} seams and canonical tests/cas_matrix.rs with shared TestClock; cargo clippy, cas_matrix (4/4), and commitment_integrity (15/15) pass.
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:cas-vault-core-contracts-layout-and-agents.deliver
  gate_id: deliver
  worker_id: cas001-w0-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 05f83054b6a16d300946ff678b155fbc6de58f6b
  committed_oid: dacd369f5013bff972175a7994786cf0ac7a54ff
  accepted_at: 2026-12-29T00:20:58.983Z
  need_proofs:
    cas-vault-core-contracts-layout-and-agents.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 20/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=13a323dd7fb07d82f91c26c0b16e3b9130a7eb98;candidate=05f83054b6a16d300946ff678b155fbc6de58f6b;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-cas/src/blob/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-cas/src/digest.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:15 — new public callable `from_bytes`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:20 — new public callable `parse_hex`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:34 — new public callable `parse_uri`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/digest.rs:42 — new public callable `to_uri`'
        - '[xray.cochange] untouched sibling ''tests/core/fs_confinement.rs'' relates to ''crates/acdd-cas/src/layout.rs'' (4 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/fs/confined_io.rs'' relates to ''crates/acdd-cas/src/layout.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/git_ops/worktree.rs'' relates to ''crates/acdd-cas/src/layout.rs'' (3 shared commits/callees)'
        execution_digest_salt: index_generation=e442c61d4c6375435284ad904dbfba4951677d6522ff7435941c22a676cb6bd2;live_files_digest=d3272696dade12b9960ba90c40d5838e2267276bc1d914d945d4ac847c332502
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` root confinement enforces `0700` permissions, `O_NOFOLLOW` temp staging and parent-dir sync strictly through public `acdd_core::fs::confined_{dirs,io}` seams (zero `libc`/`unsafe` in `crates/acdd-cas`), bounded metadata reads, and symlink-safe confined recursive removal without `fs::remove_dir_all` or stack-driven `read_dir` loops; `crates/acdd-cas/AGENTS.md` publishes the Content-Addressed Vault submodule ownership map in Wave 0.'
      verified: []
    review_summary: 'feat(acdd-cas): vault core contracts, 0700 confined layout, and AGENTS.md'
```

### task: cas-layout-atomic-blob-store-and-content-class

```yaml
task_ref: cas-layout-atomic-blob-store-and-content-class
target: Implement acdd_core::fs::clone_or_copy_confined (Linux FICLONE, macOS clonefile, O_NOFOLLOW fallback returning CopyMethod) in crates/acdd-core/src/fs/cow.rs and atomic plaintext-BLAKE3 + Zstd BlobStore (open, put with Clock-driven dedup grace-TTL mtime touch, bounded-decode BLAKE3-verified cat, materialize via Isolated CoW/copy or ReadOnlyHardlink, plus GC-facing list_blobs/blob_metadata/remove_blob) in crates/acdd-cas/src/blob/
scope:
- crates/acdd-core/src/fs/cow.rs
- crates/acdd-core/src/fs/mod.rs
- crates/acdd-cas/src/blob/
- crates/acdd-cas/tests/cas_matrix/blob_layout.rs
depends_on:
- cas-vault-core-contracts-layout-and-agents
tags:
- default
invariants:
- 'INV-CAS-ATOMIC-CONFINED-STORE: `clone_or_copy_confined` confines OS reflink `unsafe` strictly inside `crates/acdd-core/src/fs/cow.rs`; BLAKE3 digests (`CasDigest`) compute strictly over uncompressed plaintext prior to Zstd framing; `put` updates grace-TTL mtime on deduplicated hits; `materialize` preserves isolation via CoW reflink/copy (never sharing mutable `0400` hardlinks unless explicitly requested read-only); and `BlobStore` owns GC blob enumeration, mtime inspection, and physical removal.'
acceptance_criteria:
- 'AC-1: `clone_or_copy_confined`, `BlobStore::{put, cat, materialize, list_blobs, blob_metadata, remove_blob}` pass symlink-rejection (`O_NOFOLLOW`), `0700`/`0400` mode checks, cross-version deterministic plaintext BLAKE3 identity, `Opaque` binary round-trips, zip-bomb cap, and deduplicated grace-TTL refresh checks via shared `TestClock` in `crates/acdd-cas/tests/cas_matrix/blob_layout.rs` with zero `unused_public_api` or `over_wide_visibility` findings.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: cow-reflink-and-cas-root-layout
  title: Implement acdd_core::fs::clone_or_copy_confined in crates/acdd-core/src/fs/cow.rs, CasDigest, confined ~/.acdd/cas bootstrap (0700), shard path validation, and O_NOFOLLOW temp staging
  status: completed
  evidence: Implemented acdd_core::fs::clone_or_copy_confined in crates/acdd-core/src/fs/cow.rs; reused Wave 0 CasDigest and CasLayout
- subtask_ref: cow-reflink-confined-core
  title: Implement acdd_core::fs::clone_or_copy_confined and CopyMethod in crates/acdd-core/src/fs/{cow.rs,mod.rs} with Linux FICLONE, macOS clonefile, and O_NOFOLLOW copy fallback
  status: completed
  evidence: Implemented CopyMethod and clone_or_copy_confined (Linux FICLONE, macOS clonefile, O_NOFOLLOW fallback) in crates/acdd-core/src/fs/{cow.rs,mod.rs}
- subtask_ref: atomic-blob-put-cat-and-materialize
  title: Implement plaintext-BLAKE3 + Zstd blob put/cat/materialize with parent-dir fsync, CasContentClass::Stream|Opaque, and deduplication grace-TTL touch (declaring module stubs cleanly in lib.rs)
  status: completed
  evidence: Implemented BlobStore put/cat/materialize with Zstd, plaintext BLAKE3 verification, 0400 mode, parent-dir fsync, and Clock grace-TTL touch in crates/acdd-cas/src/blob/mod.rs
- subtask_ref: atomic-blob-store-and-gc-ops
  title: Implement plaintext-BLAKE3 + Zstd BlobStore put/cat/materialize/list_blobs/blob_metadata/remove_blob with parent-dir fsync, 0400 mode, dedup grace-TTL touch, and blob_layout isolation matrix
  status: completed
  evidence: Implemented BlobStore list_blobs/blob_metadata/remove_blob and cas_matrix/blob_layout.rs tests (7/7 passing)
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:cas-layout-atomic-blob-store-and-content-class.deliver
  gate_id: deliver
  worker_id: cas001-w1-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 7b605d795e9b907c66aef90044d01099a10c2419
  committed_oid: a5b18d8f67d333538bd6b4644b6db4b10b443c08
  accepted_at: 2026-12-29T01:41:33.538Z
  need_proofs:
    cas-layout-atomic-blob-store-and-content-class.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 21/25 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=35418401a0261a365bf683263ab345948f64c615;candidate=7b605d795e9b907c66aef90044d01099a10c2419;max=25;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:57 — new public callable `open`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:63 — new public callable `put`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:142 — new public callable `cat`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:172 — new public callable `materialize`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:234 — new public callable `list_blobs`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/blob/mod.rs:280 — new public callable `blob_metadata`'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix.rs'' relates to ''crates/acdd-cas/src/blob/mod.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/layout.rs'' relates to ''crates/acdd-cas/src/blob/mod.rs'' (10 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/fs/atomic.rs'' relates to ''crates/acdd-core/src/fs/cow.rs'' (5 shared commits/callees)'
        execution_digest_salt: index_generation=d2304da754d2b2f78c03f0479ec1cf12458dbad49b4baf5b2d57fafc116650b3;live_files_digest=bf73c2f1d8a9862b4d083b533e2d44c422c38b2817c9f8572725af61a3f8a3c2
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-ATOMIC-CONFINED-STORE: `clone_or_copy_confined` confines OS reflink `unsafe` strictly inside `crates/acdd-core/src/fs/cow.rs`; BLAKE3 digests (`CasDigest`) compute strictly over uncompressed plaintext prior to Zstd framing; `put` updates grace-TTL mtime on deduplicated hits; `materialize` preserves isolation via CoW reflink/copy (never sharing mutable `0400` hardlinks unless explicitly requested read-only); and `BlobStore` owns GC blob enumeration, mtime inspection, and physical removal.'
      verified: []
    review_summary: 'feat(acdd-cas,acdd-core): atomic BlobStore, CoW copy seam, and cross-process .cas.lock'
```

### task: prehash-streaming-secret-scrubber

```yaml
task_ref: prehash-streaming-secret-scrubber
target: Implement deterministic byte-level streaming pre-hash secret scrubber (zero regex crate dependency) with bounded sliding overlap window and stateful multi-line PEM suppression for chunk-boundary secrets (API_KEY, *_SECRET, *_TOKEN, *_PASSWORD, Bearer, JWT, PEM blocks) reusing ScrubberVersion in crates/acdd-cas/src/scrub/
scope:
- crates/acdd-cas/src/scrub/
depends_on:
- cas-layout-atomic-blob-store-and-content-class
tags:
- default
invariants:
- 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Streaming scrubbing emits identical redacted byte streams regardless of input buffer split points and increments `scrubber_version` on pattern updates.'
acceptance_criteria:
- 'AC-1: Pure in-memory pattern-matrix tests spanning `API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, Bearer/JWT headers, and multi-line PEM blocks split across arbitrary byte offsets produce zero raw secrets.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: boundary-safe-overlap-redactor
  title: Build sliding-window streaming secret redactor handling secrets split across buffer and chunk boundaries
  status: completed
  evidence: Implemented StreamScrubber in crates/acdd-cas/src/scrub/mod.rs with closed ScrubberState::{Normal, InPemBlock, InSecretValue}, bounded 2048-byte MAX_OVERLAP_BYTES sliding lookahead, zero-regex pure-Rust byte scanner, and fail-closed EOF handling for unclosed PEM and EOF-terminated secrets.
- subtask_ref: scrubber-version-and-pattern-matrix
  title: Expose ScrubberVersion metadata and verify zero-leakage across pattern-boundary matrices
  status: completed
  evidence: Exported CURRENT_SCRUBBER_VERSION and StreamScrubber::version(&ScrubberVersion). Added in-memory pattern-matrix tests across 0, 1, 7, and 65536 byte splits covering API_KEY, *_SECRET, *_TOKEN, *_PASSWORD, JSON keys, Bearer, JWT, RSA/EC/OPENSSH/generic PEM, unclosed PEM, empty/benign values, non-UTF-8 bytes, and multi-chunk PEM.
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:prehash-streaming-secret-scrubber.deliver
  gate_id: deliver
  worker_id: cas001-w2-deliver-scrubber-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 682c5c7ca270cdd6abab0d0c5da3180ff9586076
  committed_oid: 8cfc7aa41965eec2653bd81f78b6764970a5b107
  accepted_at: 2026-12-29T03:41:12.138Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Streaming scrubbing emits identical redacted byte streams regardless of input buffer split points and increments `scrubber_version` on pattern updates.'
      verified: []
    review_summary: 'feat(acdd-cas): implement O(1)-memory pre-hash streaming secret scrubber'
```

### task: chunked-stream-sealer-and-live-log-tail

```yaml
task_ref: chunked-stream-sealer-and-live-log-tail
target: Implement live.log hot-tail writer/tailer and 64-256 KiB deterministic chunk sealer calling pre-hash scrubbing continuously before BLAKE3+Zstd blob storage plus O(1) trailing-chunk stream materialization
scope:
- crates/acdd-cas/src/stream/
- crates/acdd-cas/tests/cas_matrix/stream.rs
depends_on:
- prehash-streaming-secret-scrubber
tags:
- default
invariants:
- 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks scrub continuously before chunk cutoffs and BLAKE3 hashing, never persisting unredacted chunk digests.'
acceptance_criteria:
- 'AC-1: Sealing multi-megabyte streams produces deterministic `64–256 KiB` scrubbed Zstd chunks, hot `live.log` tailing works concurrently, and tail-chunk extraction reads only trailing chunks in `crates/acdd-cas/tests/cas_matrix/stream.rs`.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: deterministic-chunk-boundary-sealer
  title: Implement 64-256 KiB deterministic chunk boundary sealer piping through scrub/ into blob/ storage
  status: completed
  evidence: 'Deliver-time check of candidate: StreamSealer in crates/acdd-cas/src/stream/mod.rs scrubs before cutting 64-256 KiB chunks into BlobStore; cargo test -p acdd-cas --test cas_matrix stream: 2 passed, 0 failed (incl. chunk_sealer_size_bounds_determinism_and_prehash_scrub_matrix).'
- subtask_ref: live-log-hot-tail-and-range-reader
  title: Implement live.log concurrent tailer and O(1) trailing-chunk stream materializer
  status: completed
  evidence: 'Deliver-time check of candidate: LiveLogTailer and materialize_tail_chunks in crates/acdd-cas/src/stream/mod.rs; cargo test -p acdd-cas --test cas_matrix stream: 2 passed, 0 failed (incl. live_log_incremental_tailing_confinement_and_o1_tail_chunks).'
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:chunked-stream-sealer-and-live-log-tail.deliver
  gate_id: deliver
  worker_id: cas001-w3-deliver-stream-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: c927dde5b18d06b62642d27d50364010a42b560d
  committed_oid: f4de8d779a9af4e66fc714a077f66a4aaa95220a
  accepted_at: 2026-12-29T04:15:20.382Z
  need_proofs:
    chunked-stream-sealer-and-live-log-tail.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 69/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=45711a28b75f3bd1e054081e9d48a0b15f767b9d;candidate=c927dde5b18d06b62642d27d50364010a42b560d;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:47 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:80 — new public callable `push`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:97 — new public callable `finish`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:150 — new public callable `open`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:164 — new public callable `read_available`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/stream/mod.rs:189 — new public callable `offset`'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/stream.rs'' (9 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/blob/mod.rs'' relates to ''crates/acdd-cas/src/stream/mod.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/layout.rs'' relates to ''crates/acdd-cas/src/stream/mod.rs'' (8 shared commits/callees)'
        execution_digest_salt: index_generation=57de9c38312b884b00b88752a4aec5a39994264119b0ac258d842b6c14d41041;live_files_digest=ec7743b37bf57cc126e24181576fe591fe2e127fe9dff30a823ce66fb31a0b5c
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks scrub continuously before chunk cutoffs and BLAKE3 hashing, never persisting unredacted chunk digests.'
      verified: []
    review_summary: 'feat(acdd-cas): implement chunked StreamSealer and confined LiveLogTailer'
```

### task: gate-receipt-v1-manifest-reader-writer

```yaml
task_ref: gate-receipt-v1-manifest-reader-writer
target: Implement acdd.gate_receipt.v1 JSON manifest schema (deny_unknown_fields), CAS-backed serialization, scrubber_version tracking, referenced_digests projection, and raw/compact transcript + task_diff + verify_output + sandbox_egress_audit tail readers
scope:
- crates/acdd-cas/src/receipt/
- crates/acdd-cas/tests/cas_matrix/receipt.rs
depends_on:
- cas-layout-atomic-blob-store-and-content-class
tags:
- default
invariants:
- 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Every `acdd.gate_receipt.v1` records `scrubber_version`, ordered chunk `cas://b3:*` digests, and separates `raw` operator logs from caller-supplied `compact` projections.'
acceptance_criteria:
- 'AC-1: `GateReceiptV1` round-trips cleanly via CAS manifests, rejects unknown schema versions and unknown fields fail-closed, and resolves tail chunks for `verify_output` and `session_transcript_chunks` in `crates/acdd-cas/tests/cas_matrix/receipt.rs`.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: gate-receipt-v1-schema-and-codec
  title: Define GateReceiptV1 struct (scrubber_version, task_diff, raw/compact chunks, verify_output, sandbox_egress_audit) and strict JSON validation
  status: completed
  evidence: Defined GATE_RECEIPT_V1_SCHEMA, MAX_RECEIPT_BYTES, TranscriptStreams, TranscriptTrack, and GateReceiptV1 with deny_unknown_fields, schema_version validation, bounded JSON codec, and deterministic deduplicated referenced_digests() in crates/acdd-cas/src/receipt/mod.rs; schema_validation_and_dedup_matrix passes.
- subtask_ref: receipt-cas-store-and-tail-query
  title: Implement CAS manifest store/load and selective tail-chunk resolution for remote UI and audit consumers
  status: completed
  evidence: Implemented ReceiptStore (store_receipt, load_receipt, tail_verify_output, tail_transcript) over BlobStore with shared read_tail_chunks helper in crates/acdd-cas/src/receipt/mod.rs; receipt_store_round_trip_rejects_bad_manifests_and_tails_selectively passes in crates/acdd-cas/tests/cas_matrix/receipt.rs.
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:gate-receipt-v1-manifest-reader-writer.deliver
  gate_id: deliver
  worker_id: cas001-w2-deliver-receipt-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 056af15a0eceb729882ab8b4848db65b2c4efaba
  committed_oid: 8a32fdecdf6aead5d54270bac5277807088eb843
  accepted_at: 2026-12-29T02:10:52.484Z
  need_proofs:
    gate-receipt-v1-manifest-reader-writer.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 27/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=1db391437ac555ccbf5676e4f43f1d0fda20a353;candidate=056af15a0eceb729882ab8b4848db65b2c4efaba;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:54 — new public callable `validate`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:65 — new public callable `to_json_bytes`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:74 — new public callable `from_json_bytes`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:83 — new public callable `referenced_digests`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:102 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/receipt/mod.rs:107 — new public callable `store_receipt`'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/blob/mod.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (4 shared commits/callees)'
        execution_digest_salt: index_generation=62a9d5fdcee9de0a0b99671c25bc9ae4e97a9430df27a948a9fdf877f846ff5f;live_files_digest=46d519a22438728c83a92a7c716743ae494fa576ce0b6a2ac412c5cd6e177f1e
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Every `acdd.gate_receipt.v1` records `scrubber_version`, ordered chunk `cas://b3:*` digests, and separates `raw` operator logs from caller-supplied `compact` projections.'
      verified: []
    review_summary: 'feat(acdd-cas): GateReceiptV1 manifest schema, codec, and ReceiptStore'
```

### task: lease-dir-ttl-lifecycle-and-heartbeat

```yaml
task_ref: lease-dir-ttl-lifecycle-and-heartbeat
target: Implement TTL-governed ephemeral lease-dir directories under ~/.acdd/cas/leases/<id>/ (std timestamp + BLAKE3 IDs, zero ulid/rand crate dependency) with bounded advisory flock (via acdd_core::platform::lock, zero unsafe in acdd-cas) + Clock-driven heartbeat renewal, active-lease digest reporting, and symlink-safe orphan reclamation via CasLayout::remove_confined_tree
scope:
- crates/acdd-cas/src/lease/
- crates/acdd-cas/tests/cas_matrix/lease.rs
depends_on:
- cas-layout-atomic-blob-store-and-content-class
tags:
- default
invariants:
- 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: Active `lease-dir` handles maintain bounded `flock` (via `acdd_core::platform::lock`) and heartbeat timestamp updates so live processes never suffer premature TTL eviction.'
acceptance_criteria:
- 'AC-2: Live leased directories survive expired nominal TTLs while held under `flock`/heartbeat, active lease digest references stay visible to GC, and dead/expired `lease-dir` trees outside `/tmp` reclaim cleanly via shared `TestClock` in `crates/acdd-cas/tests/cas_matrix/lease.rs`.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: lease-dir-create-flock-and-heartbeat
  title: Implement leases/<ulid>/ creation (0700), advisory flock acquisition via acdd-core, and periodic lease heartbeat renewal
  status: completed
  evidence: Implemented LeaseId, LeaseMetadata, and LeaseDir in crates/acdd-cas/src/lease/mod.rs (0700 leases/<id>/, bounded flock via acdd_core::platform::lock, monotonic Clock heartbeat, atomic O_NOFOLLOW metadata replace, rollback cleanup). Verified by cas_matrix::lease tests and strict clippy.
- subtask_ref: lease-dir-reaper-and-cleanup
  title: Implement safe non-blocking lease inspection and expired orphan lease-dir tree reclamation
  status: completed
  evidence: Implemented LeaseReapReport and LeaseReaper (reap_expired with non-blocking flock probe + CasLayout::remove_confined_tree, active_lease_digests via try_acquire_existing_shared, symlink skip under leases/, lenient corrupt metadata handling failing closed on SymlinkRejected). Verified by cas_matrix::lease tests and strict clippy.
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:lease-dir-ttl-lifecycle-and-heartbeat.deliver
  gate_id: deliver
  worker_id: cas001-w2-deliver-lease-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 05bdaa0eca0c8ab855db12aa7f2484f146715441
  committed_oid: 15f3930a2318b89f14d199169774e94545d68609
  accepted_at: 2026-12-29T03:07:35.731Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: Active `lease-dir` handles maintain bounded `flock` (via `acdd_core::platform::lock`) and heartbeat timestamp updates so live processes never suffer premature TTL eviction.'
      verified: []
    review_summary: 'feat(acdd-cas): LeaseDir TTL lifecycle, heartbeat, and symlink-safe LeaseReaper'
```

### task: pin-registry-grace-ttl-gc-and-shred

```yaml
task_ref: pin-registry-grace-ttl-gc-and-shred
target: Implement concurrent-safe pin registry (acdd_core::platform::lock bounded lock + atomic rename) reusing crate::receipt::GateReceiptV1 for transitive chunk reachability, initial grace-TTL + active-lease protection reusing crate::lease and BlobStore::{list_blobs,blob_metadata,remove_blob}, deterministic gc --max-size eviction, and emergency shred in crates/acdd-cas
scope:
- crates/acdd-cas/src/pin/
- crates/acdd-cas/src/gc/
- crates/acdd-cas/tests/cas_matrix/pin_gc.rs
extended_scope:
- path: crates/acdd-cas/src/lease/mod.rs
  reason: 'Supervisor decision on #3914: add pub(crate) LeaseReaper::with_lifecycle_lock and persist_metadata lifecycle fence to close lease-vs-GC race under pins/.lock -> leases/.lifecycle.lock -> .cas.lock lock order'
depends_on:
- cas-layout-atomic-blob-store-and-content-class
- gate-receipt-v1-manifest-reader-writer
- lease-dir-ttl-lifecycle-and-heartbeat
tags:
- default
invariants:
- 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `gc --max-size` never deletes blobs inside grace-TTL, active leases, or pinned manifests (transitively via `GateReceiptV1`), evicts strictly in oldest-unpinned-LRU order, and `shred` refuses pinned targets unless `ShredPolicy::Force`.'
acceptance_criteria:
- 'AC-2: Concurrent `put` + `gc` races preserve newly referenced blobs via grace-TTL touch, `pin` protects receipt manifests transitively, active leases protect referenced blobs, `gc --max-size` meets target quotas deterministically, and `shred` removes target blobs physically via shared `TestClock` in `crates/acdd-cas/tests/cas_matrix/pin_gc.rs`.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: locked-pin-registry-and-manifest-reachability
  title: Implement flock-serialized pin registry and transitive GateReceiptV1 chunk reachability walk
  status: completed
  evidence: Implemented PinKind, PinEntry, PinRegistry with bounded pins/.lock, atomic O_NOFOLLOW rename + parent fsync, corrupt/wrong-schema fail-closed load, and transitive GateReceiptV1 reachability via ReceiptStore::load_receipt in crates/acdd-cas/src/pin/mod.rs; 0 lint/duplicates/dead_tails errors
- subtask_ref: grace-ttl-deterministic-gc-and-shred
  title: Implement grace-TTL protection, deterministic LRU gc --max-size eviction, and emergency blob shred
  status: completed
  evidence: Implemented ShredPolicy, ShredOutcome, GcPolicy, GcReport, GcEngine with grace-TTL cutoff, active lease & extra_protected sets, deterministic (mtime, digest) LRU eviction using BlobStore::remove_blob_if_older_than (#3844), and shred RespectPins vs Force in crates/acdd-cas/src/gc/mod.rs; 4/4 cas_matrix pin_gc tests pass
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:pin-registry-grace-ttl-gc-and-shred.deliver
  gate_id: deliver
  worker_id: cas001-w3-deliver-pin-gc-sonnet
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 74c06c930b04ed23f2e8c6a6e906b85bf8f25850
  committed_oid: 285b97affb9cc39913c1e960cc7cd676de176964
  accepted_at: 2026-12-29T03:52:54.431Z
  need_proofs:
    pin-registry-grace-ttl-gc-and-shred.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 86/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=fe076ae051aee62bbcd1732de66bb4405fa549f5;candidate=74c06c930b04ed23f2e8c6a6e906b85bf8f25850;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/gc/mod.rs:60 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/gc/mod.rs:77 — new public callable `collect_garbage`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/gc/mod.rs:148 — new public callable `shred`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/pin/mod.rs:66 — new public callable `new`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/pin/mod.rs:71 — new public callable `pin`'
        - '[edit_pulse.new_public_symbol] crates/acdd-cas/src/pin/mod.rs:97 — new public callable `unpin`'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/src/blob/mod.rs'' relates to ''crates/acdd-cas/src/pin/mod.rs'' (11 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' (11 shared commits/callees)'
        execution_digest_salt: index_generation=365dd6c5d20d4ea5ae7768ea962a62c19ed3110063819a5d883b80fa77252af5;live_files_digest=852f7eb1da6043066d30f104e84215c5d9b13ab9922025062166282bcd918fc2
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `gc --max-size` never deletes blobs inside grace-TTL, active leases, or pinned manifests (transitively via `GateReceiptV1`), evicts strictly in oldest-unpinned-LRU order, and `shred` refuses pinned targets unless `ShredPolicy::Force`.'
      verified: []
    review_summary: 'feat(acdd-cas): implement PinRegistry, grace-TTL GcEngine, and ShredPolicy with lock-ordered concurrency'
```

### task: cas-cli-binary-wiring-and-library-exports

```yaml
task_ref: cas-cli-binary-wiring-and-library-exports
target: Wire standalone acdd-cas [[bin]] CLI subcommands (put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, shred; Class 3 BinaryManifestBundle describe-manifest defers to Wave 3 STATE-004 per spec) under crates/acdd-cas/src/cli/ (owned by mod cli in src/main.rs, obeying ARCH-CLAP-SINGLE-OWNER and returning std::process::ExitCode with zero std::process::exit() and typed CasError -> AcddError), finalize crates/acdd-cas/src/lib.rs pub use library exports (exercising every pub item with zero unused_public_api or over_wide_visibility), and verify CLI subcommands and symlink rejection in crates/acdd-cas/tests/cas_matrix/cli.rs
scope:
- crates/acdd-cas/src/lib.rs
- crates/acdd-cas/src/cli/
- crates/acdd-cas/src/main.rs
- crates/acdd-cas/tests/cas_matrix/cli.rs
extended_scope:
- path: crates/acdd-cas/src/receipt/mod.rs
  reason: 'Supervisor decision on #3971: delete duplicate read_tail_chunks in receipt/mod.rs and delegate to crate::stream::materialize_tail_chunks (clears crate-wide duplicates.reuse_hint)'
depends_on:
- chunked-stream-sealer-and-live-log-tail
- gate-receipt-v1-manifest-reader-writer
- lease-dir-ttl-lifecycle-and-heartbeat
- pin-registry-grace-ttl-gc-and-shred
tags:
- default
invariants:
- 'INV-CAS-ATOMIC-CONFINED-STORE: All `acdd-cas` CLI invocations honor `O_NOFOLLOW`, bounded stdin/chunk/memory caps, `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-cas/src/cli/**`), `ARCH-V010-NO-PROCESS-EXIT-IN-CLI`, and zero `unused_public_api` or `over_wide_visibility`.'
acceptance_criteria:
- 'AC-2: All 9 `acdd-cas` CLI subcommands, typed JSON/text outputs, `ExitCode` mappings, symlink rejection, and `acdd lint --categories all` pass in `crates/acdd-cas/tests/cas_matrix/cli.rs`.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: acdd-cas-binary-cli-wiring
  title: Implement crates/acdd-cas/src/{cli/,main.rs} exposing put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, and shred with std::process::ExitCode and finalize lib.rs exports
  status: completed
  evidence: Wired put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, shred in crates/acdd-cas/src/cli/{mod,output,blob_stream,receipt_lease_gc}.rs with ExitCode in main.rs and finalized lib.rs re-exports; 0 lint violations, 0 clippy warnings.
- subtask_ref: cli-subcommand-and-confinement-matrix
  title: Add CLI subcommand, ExitCode, JSON envelope, and symlink-rejection tests in crates/acdd-cas/tests/cas_matrix/cli.rs
  status: completed
  evidence: Added CLI matrix in crates/acdd-cas/tests/cas_matrix/cli.rs covering all 9 subcommands, --version, JSON/text envelopes, ExitCodes (0/2/3), bounded input cap, split secret redaction, and symlink rejection; 3/3 passed in 0.06s.
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:cas-cli-binary-wiring-and-library-exports.deliver
  gate_id: deliver
  worker_id: cas001-w4-deliver-cli-sonnet
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 5b8d95f4bf34a034053f7d37dc19ef0fc04126ea
  committed_oid: ef919e65e0431d828bee01f15be3839591abd88e
  accepted_at: 2026-12-29T05:01:59.187Z
  need_proofs:
    cas-cli-binary-wiring-and-library-exports.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 92/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=995e27d5d54d19482a20fa0c556d1f189aed1501;candidate=5b8d95f4bf34a034053f7d37dc19ef0fc04126ea;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-cas/src/cli/blob_stream.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-cas/src/cli/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-cas/src/cli/output.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-cas/src/cli/receipt_lease_gc.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (6 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (5 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/receipt.rs'' relates to ''crates/acdd-cas/src/receipt/mod.rs'' (5 shared commits/callees)'
        execution_digest_salt: index_generation=5695cf540ba85c62a21ea404f72f7075d0827164f78371c28f6995eb2c4c3154;live_files_digest=707c958e903062209f973c5a4f5bac6b5de1ee84cd644882d68db2a79c1a0255
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-ATOMIC-CONFINED-STORE: All `acdd-cas` CLI invocations honor `O_NOFOLLOW`, bounded stdin/chunk/memory caps, `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-cas/src/cli/**`), `ARCH-V010-NO-PROCESS-EXIT-IN-CLI`, and zero `unused_public_api` or `over_wide_visibility`.'
      verified: []
    review_summary: 'feat(acdd-cas): wire acdd-cas CLI subcommands and library re-exports'
```

### task: cas-cli-concurrency-matrix-and-docs

```yaml
task_ref: cas-cli-concurrency-matrix-and-docs
target: Add multi-thread/multi-process concurrent put/gc/pin/lease stress and /tmp zero-leakage integration matrices in crates/acdd-cas/tests/cas_matrix/{mod,cli}.rs, reconcile crates/acdd-cas/AGENTS.md with finalized CLI and library exports under ADR 0019 + ADR 0023, and author complete operator reference documentation in docs/reference/cli-acdd-cas.md
scope:
- crates/acdd-cas/tests/cas_matrix.rs
- crates/acdd-cas/tests/cas_matrix/cli.rs
- crates/acdd-cas/AGENTS.md
- docs/reference/cli-acdd-cas.md
depends_on:
- cas-cli-binary-wiring-and-library-exports
tags:
- default
invariants:
- 'INV-CAS-ATOMIC-CONFINED-STORE: End-to-end concurrent `put`/`gc`/`pin`/`lease-dir` stress runs leave zero `/tmp` scratch leakage (`BEFORE == AFTER`), zero lost or corrupt blobs, and `docs/reference/cli-acdd-cas.md` + `crates/acdd-cas/AGENTS.md` stay synchronized with live CLI and library surfaces.'
acceptance_criteria:
- 'AC-2: Concurrent `put`/`gc` stress tests, chunk-boundary CLI secret scrubbing, `lease-dir` heartbeat tests, `acdd lint --categories all`, and `acdd docs check` pass with zero findings.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: acdd-cas-binary-cli-wiring
  title: Implement crates/acdd-cas/src/{cli/,main.rs} exposing put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, and shred with std::process::ExitCode and finalize lib.rs exports
  status: completed
  evidence: Verified existing acdd-cas CLI wiring and lib.rs exports via cli_blob_stream_receipt_lease_pin_gc_shred_matrix (23/23 cas_matrix passed)
- subtask_ref: cas-concurrency-stress-and-leak-matrix
  title: Add multi-thread/multi-process put/gc/pin/lease stress and /tmp BEFORE==AFTER assertions in crates/acdd-cas/tests/cas_matrix/
  status: completed
  evidence: Added concurrent_put_pin_gc_and_lease_heartbeat_stress_zero_tmp_leak in crates/acdd-cas/tests/cas_matrix/cli.rs (23/23 passed, zero /tmp leak)
- subtask_ref: cas-agents-reconcile-and-reference-doc
  title: Finalize crates/acdd-cas/AGENTS.md under ADR 0019 + ADR 0023 and author docs/reference/cli-acdd-cas.md covering all commands, GateReceipt v1, exit codes, and invariants
  status: completed
  evidence: Reconciled crates/acdd-cas/AGENTS.md with ADR 0019 + ADR 0023 ownership map and authored docs/reference/cli-acdd-cas.md (acdd docs check clean)
- subtask_ref: cas-concurrency-matrix-and-reference-doc
  title: Add crates/acdd-cas/tests/cas_matrix.rs, rewrite crates/acdd-cas/AGENTS.md under ADR 0019 + ADR 0023, and document all commands and invariants in docs/reference/cli-acdd-cas.md
  status: completed
  evidence: Completed cas_matrix concurrency test, AGENTS.md router, and docs/reference/cli-acdd-cas.md reference; fmt/clippy/docs check green
receipt:
  run_id: CAS-001-chunked-stre-20261228230118-1511779-1
  node_cursor: root:cas-cli-concurrency-matrix-and-docs.deliver
  gate_id: deliver
  worker_id: cas001-w5-deliver-docs-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 82aac98574d9c170ac4847f2918591676f4fa001
  committed_oid: dbbd4e8ddebf8490787f75d41d82af012e3223d1
  accepted_at: 2026-12-29T05:42:08.368Z
  need_proofs:
    cas-cli-concurrency-matrix-and-docs.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 100/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=ec6eeccdb5f75569119f4c4b15387a4e1bc7e9b6;candidate=82aac98574d9c170ac4847f2918591676f4fa001;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/pin_gc.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/cli.rs'' (20 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/lease.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/cli.rs'' (12 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-cas/tests/cas_matrix/blob_layout.rs'' relates to ''crates/acdd-cas/tests/cas_matrix/cli.rs'' (9 shared commits/callees)'
        execution_digest_salt: index_generation=7c9766a427a4923c2fca1b1455cf0ccba507e82359b0f0e2ef2aff7a926c72f3;live_files_digest=fef69c1b718cd352731ad440830322abbe877b9dee961e1827e564a8e9571c7d
  rollup:
    verified_invariants:
      applicable:
      - 'INV-CAS-ATOMIC-CONFINED-STORE: End-to-end concurrent `put`/`gc`/`pin`/`lease-dir` stress runs leave zero `/tmp` scratch leakage (`BEFORE == AFTER`), zero lost or corrupt blobs, and `docs/reference/cli-acdd-cas.md` + `crates/acdd-cas/AGENTS.md` stay synchronized with live CLI and library surfaces.'
      verified: []
    review_summary: 'test(acdd-cas): add CLI concurrency stress matrix and reference docs'
```

## Negative boundaries

- No SQLite, `tree-sitter`, HTTP, `unsafe`, or async runtime dependencies inside `crates/acdd-cas` (reflink `unsafe` is strictly confined inside `crates/acdd-core/src/fs/cow.rs`).
- No raw secret bytes entering `Stream` chunk payloads or BLAKE3 digests, and no byte-level scrubbing mutating `Opaque` binary blobs.
- No unmanaged `/tmp` directories created by `lease-dir` or blob staging.
- No silent deletion of active pinned blobs, live-heartbeat `lease-dir` trees, or blobs within their initial grace-TTL window.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers `clone_or_copy_confined`, `CasDigest`, `CasContentClass::Stream | Opaque`, plaintext-BLAKE3 + Zstd, `scrubber_version`, `64–256 KiB` chunking, `acdd.gate_receipt.v1`, `flock`-heartbeat `lease-dir`, concurrent pin registry, grace-TTL GC, `shred`, `cli/` + `main.rs`, `AGENTS.md`, and reference docs across 9 tasks.
- **Correctness**: Closes every P1/P2 gap from the DAG audit (`Opaque` vs `Stream`, Zstd non-determinism, `put`/GC touch race, directory `fsync`, `0700`/`0400` permissions, `materialize` reflink/copy safety, `ARCH-CLAP-SINGLE-OWNER` `cli/**`, `unused_public_api`).
- **Coherence**: Builds cleanly on `CORE-001` scaffolding in strictly disjoint waves with zero `protected_paths`, `Cargo.lock`, or Wave 1 overlap.

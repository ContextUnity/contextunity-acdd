//! Lazy idle-expiring `acdd-code stdio-serve` dispatch with crash recovery and handshake checks.

use super::{
    code_child::{CodeChild, CodeChildSlot, ExchangeError},
    types::Server,
};
use acdd_core::{
    errors::{AcddError, ErrorCode},
    ports::code_client::{CodeRequest, CodeResponse, EffectiveAdapterWire, FreshnessEvidenceView},
};
use anyhow::Result;

/// Freshness evidence and admission diagnostics returned alongside a `CodeResponse`.
#[derive(Default)]
pub(crate) struct CallAdmissionMeta {
    pub(crate) freshness: Option<FreshnessEvidenceView>,
    pub(crate) diagnostics: Vec<String>,
}

enum AttemptError {
    Transport(AcddError),
    Fatal(anyhow::Error),
}

impl Server {
    /// Sends one typed [`CodeRequest`] to the lazy idle-expiring `acdd-code stdio-serve` child.
    ///
    /// Spawns and handshakes on first indexed call; `state`-only calls never trigger a spawn.
    /// On idle expiry, root/db change, or child exit, the old child is killed and waited before
    /// spawning a fresh one. On an in-flight transport error (broken pipe / EOF), the dead child
    /// is evicted immediately and the current request fails so the next request spawns fresh.
    pub(crate) fn call_code(&self, req: &CodeRequest) -> Result<CodeResponse> {
        self.call_code_with_refresh(req).map(|(resp, _)| resp)
    }

    /// Sends one typed [`CodeRequest`] and also returns freshness evidence and diagnostics
    /// from the pre-call admission check.
    pub(crate) fn call_code_with_refresh(
        &self,
        req: &CodeRequest,
    ) -> Result<(CodeResponse, CallAdmissionMeta)> {
        let (refresh_req, adapter_digest) = self.build_refresh_request(req)?;
        let mut slot = self
            .code_child
            .lock()
            .map_err(|_| anyhow::anyhow!("acdd-code child lock poisoned"))?;
        slot.evict_stale(&self.root, &self.db, self.code_child_idle_timeout);
        if matches!(req, CodeRequest::Handshake { .. }) {
            let child =
                slot.ensure_child(&self.root, &self.db, self.extraction_cache_dir.as_deref())?;
            return Ok((
                CodeResponse::Handshake {
                    server: child.handshake(),
                },
                CallAdmissionMeta::default(),
            ));
        }
        match self.try_exchange_once(&mut slot, req, refresh_req.as_ref(), &adapter_digest) {
            Ok(res) => Ok(res),
            Err(AttemptError::Transport(err)) => {
                // Fail-current / recover-next: evict and reap the dead child outside the lock
                // without retrying the failed RPC inside the same request.
                let dead = slot.take_child();
                drop(slot);
                drop(dead);
                Err(err.into())
            }
            Err(AttemptError::Fatal(err)) => Err(err),
        }
    }

    fn build_refresh_request(&self, req: &CodeRequest) -> Result<(Option<CodeRequest>, String)> {
        if !crate::state_bridge::code_domain::command::request_needs_fresh_index(req) {
            return Ok((None, String::new()));
        }
        let adapter = self.adapter_for(&self.root)?;
        let adapter_digest = adapter.digest.clone();
        let obstructed_dotdir = matches!(
            req,
            CodeRequest::Read {
                selector: None,
                mode: acdd_core::ports::code_client::CodeReadMode::Lines,
                ..
            }
        ) && !self.db.exists()
            && self.root.join(acdd_core::config::ACDD_DIR).is_file();
        let skip_for_read = (matches!(req, CodeRequest::Read { .. })
            && !adapter.modules.is_enabled("code")
            && !adapter.modules.is_enabled("docs"))
            || obstructed_dotdir;
        if skip_for_read {
            return Ok((None, adapter_digest));
        }
        self.ensure_current_binary_before_rebuild()?;
        let default_db = acdd_core::config::resolve_code_db_path(&self.root, None);
        let refresh = CodeRequest::RefreshWorktreeIndex {
            adapter: EffectiveAdapterWire::from_adapter(&adapter),
            explicit_db: self.db != default_db,
        };
        Ok((Some(refresh), adapter_digest))
    }

    fn try_exchange_once(
        &self,
        slot: &mut CodeChildSlot,
        req: &CodeRequest,
        refresh_req: Option<&CodeRequest>,
        adapter_digest: &str,
    ) -> std::result::Result<(CodeResponse, CallAdmissionMeta), AttemptError> {
        let child = slot
            .ensure_child(&self.root, &self.db, self.extraction_cache_dir.as_deref())
            .map_err(AttemptError::Fatal)?;
        let meta = match refresh_req {
            Some(refresh) => match self.refresh_child(child, refresh, adapter_digest) {
                Ok(meta) => meta,
                Err(AttemptError::Fatal(err)) => {
                    if err.chain().any(|c| c.downcast_ref::<AcddError>().is_some()) {
                        drop(slot.take_child());
                    }
                    return Err(AttemptError::Fatal(err));
                }
                Err(err) => return Err(err),
            },
            None => CallAdmissionMeta::default(),
        };
        match child.exchange(req) {
            Ok(resp) => Ok((resp, meta)),
            Err(ExchangeError::Transport(err)) => Err(AttemptError::Transport(err)),
            Err(ExchangeError::Protocol(err)) => Err(AttemptError::Fatal(err.into())),
        }
    }

    fn refresh_child(
        &self,
        child: &mut CodeChild,
        refresh: &CodeRequest,
        adapter_digest: &str,
    ) -> std::result::Result<CallAdmissionMeta, AttemptError> {
        if let Some(cached) = child.recent_freshness(&self.db, adapter_digest) {
            return Ok(CallAdmissionMeta {
                freshness: Some(cached),
                diagnostics: Vec::new(),
            });
        }
        match child.exchange(refresh) {
            Ok(CodeResponse::RefreshWorktreeIndex {
                freshness,
                diagnostics,
                ..
            }) => {
                if let Some(ref f) = freshness {
                    if f.status != "overlay_composed" && f.refresh != "overlay" {
                        child.record_freshness(&self.db, adapter_digest, f.clone());
                    }
                }
                Ok(CallAdmissionMeta {
                    freshness,
                    diagnostics,
                })
            }
            Ok(CodeResponse::Error { code, message }) => {
                let err_code = code.parse::<ErrorCode>().unwrap_or(ErrorCode::StorageError);
                Err(AttemptError::Fatal(
                    AcddError::new(err_code, message).into(),
                ))
            }
            Ok(other) => Err(AttemptError::Fatal(anyhow::anyhow!(
                "unexpected refresh_worktree_index response: {other:?}"
            ))),
            Err(ExchangeError::Transport(err)) => Err(AttemptError::Transport(err)),
            Err(ExchangeError::Protocol(err)) => Err(AttemptError::Fatal(err.into())),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use acdd_core::ports::code_client::{CodeHandshake, CodeResponse};
    use std::io::BufReader;
    use std::process::{Command, Stdio};

    #[test]
    fn transport_error_fails_current_request_and_evicts_dead_child_without_retry() {
        let root = std::path::PathBuf::from(".");
        let db = root.join(".acdd/code-map.sqlite");
        let server = Server::new(root.clone(), db.clone());
        let handshake = CodeHandshake::current().expect("handshake");
        let handshake_line = serde_json::to_string(&CodeResponse::Handshake { server: handshake })
            .expect("serialize handshake");
        // Fake stdio-serve child: stays alive (`is_alive() == true`) waiting for one request line,
        // then exits immediately without writing a response frame (EOF -> `ExchangeError::Transport`).
        let mut child = Command::new("sh")
            .args([
                "-c",
                "read _hs; printf '%s\\n' \"$1\"; read _req; exit 1",
                "sh",
                &handshake_line,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn fake stdio-serve");
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        acdd_core::ports::code_client::write_ndjson_frame(
            &mut stdin,
            &CodeRequest::Handshake { client: handshake },
            acdd_core::ports::code_client::MAX_CODE_RPC_FRAME_BYTES,
        )
        .unwrap();
        let _ = acdd_core::ports::code_client::read_ndjson_frame::<_, CodeResponse>(
            &mut stdout,
            acdd_core::ports::code_client::MAX_CODE_RPC_FRAME_BYTES,
        )
        .unwrap()
        .expect("handshake frame");
        let injected = CodeChild::from_parts_for_test(child, stdin, stdout, root, db, handshake);
        {
            let mut slot = server.code_child.lock().unwrap();
            slot.set_child_for_test(injected);
        }
        assert!(server.code_child_pid().is_some());

        // Current request must fail (no in-request retry!) and evict the dead child from the slot.
        let req = CodeRequest::PreEditShields {
            paths: vec!["src/lib.rs".into()],
            protected: Vec::new(),
        };
        let err = server
            .call_code(&req)
            .expect_err("in-flight EOF must fail current request without retrying");
        assert!(
            err.to_string().contains("EOF") || err.to_string().contains("STORAGE_ERROR"),
            "{err:#}"
        );
        assert_eq!(
            server.code_child_pid(),
            None,
            "failed transport must evict dead child so next request recovers fresh"
        );
    }
}

//! Subprocess [`CodeProviderClient`] talking to sibling/PATH `[[bin]] acdd-code`.

#[cfg(any(test, feature = "test-support"))]
use acdd_core::errors::{AcddError, ErrorCode};
#[cfg(any(test, feature = "test-support"))]
use acdd_core::ports::code_client::{
    read_ndjson_frame, write_ndjson_frame, CodeHandshake, CodeProviderClient, CodeRequest,
    CodeResponse, MAX_CODE_RPC_FRAME_BYTES,
};
#[cfg(any(test, feature = "test-support"))]
use std::ffi::OsStr;
#[cfg(any(test, feature = "test-support"))]
use std::io::{BufReader, Read};
#[cfg(any(test, feature = "test-support"))]
use std::path::{Path, PathBuf};
#[cfg(any(test, feature = "test-support"))]
use std::process::{Child, Command, Stdio};
#[cfg(any(test, feature = "test-support"))]
use std::sync::{mpsc, Mutex};
#[cfg(any(test, feature = "test-support"))]
use std::thread::JoinHandle;
#[cfg(any(test, feature = "test-support"))]
use std::time::{Duration, Instant};

/// Canonical executable basename for the standalone code-provider binary.
#[cfg(all(windows, any(test, feature = "test-support")))]
const CODE_PROVIDER_BIN: &str = "acdd-code.exe";
/// Canonical executable basename for the standalone code-provider binary.
#[cfg(all(not(windows), any(test, feature = "test-support")))]
const CODE_PROVIDER_BIN: &str = "acdd-code";

#[cfg(any(test, feature = "test-support"))]
const MAX_STDERR_BYTES: u64 = 4096;

/// Formats an `execution_digest_salt` binding index/live digests and optional `(base_tree_oid, overlay_generation)`.
#[must_use]
pub(crate) fn execution_digest_salt(
    index_generation: &str,
    live_files_digest: &str,
    base_tree_oid: Option<&str>,
    overlay_generation: Option<&str>,
) -> String {
    let mut salt =
        format!("index_generation={index_generation};live_files_digest={live_files_digest}");
    if let Some(base) = base_tree_oid {
        salt.push_str(";base_tree_oid=");
        salt.push_str(base);
    }
    if let Some(overlay) = overlay_generation {
        salt.push_str(";overlay_generation=");
        salt.push_str(overlay);
    }
    salt
}

/// Discovers `acdd-code` next to the running `acdd` binary first, then on `PATH`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn discover_code_provider_binary() -> Result<PathBuf, AcddError> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    resolve_binary_in(exe_dir.as_deref(), std::env::var_os("PATH").as_deref())
}

#[cfg(any(test, feature = "test-support"))]
fn resolve_binary_in(
    exe_dir: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Result<PathBuf, AcddError> {
    if let Some(dir) = exe_dir {
        let sibling = dir.join(CODE_PROVIDER_BIN);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(paths) = path_var {
        for dir in std::env::split_paths(paths) {
            let candidate = dir.join(CODE_PROVIDER_BIN);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(AcddError::new(
        ErrorCode::SiblingBinaryMissing,
        format!(
            "sibling binary '{CODE_PROVIDER_BIN}' not found next to executable or on PATH; install acdd-code alongside acdd"
        ),
    ))
}

#[cfg(any(test, feature = "test-support"))]
fn map_provider_error(code: &str, message: &str) -> AcddError {
    let err_code = match code {
        "CODE_PROVIDER_VERSION_SKEW" => ErrorCode::CodeProviderVersionSkew,
        "SIBLING_BINARY_MISSING" => ErrorCode::SiblingBinaryMissing,
        "AMBIGUOUS_SELECTOR" => ErrorCode::AmbiguousSelector,
        "WORKFLOW_SCHEMA_INVALID" => ErrorCode::WorkflowSchemaInvalid,
        _ => ErrorCode::StorageError,
    };
    AcddError::new(err_code, message.to_owned())
}

#[cfg(any(test, feature = "test-support"))]
fn reap_and_stderr(child: &mut Child, stderr_h: Option<JoinHandle<String>>) -> String {
    drop(child.kill());
    drop(child.wait());
    let s = stderr_h.and_then(|h| h.join().ok()).unwrap_or_default();
    if s.trim().is_empty() {
        String::new()
    } else {
        format!("; stderr: {}", s.trim())
    }
}

/// Isolated oneshot subprocess adapter implementing [`CodeProviderClient`].
#[cfg(any(test, feature = "test-support"))]
pub struct SubprocessCodeProvider {
    root: PathBuf,
    db: PathBuf,
    explicit_binary: Option<PathBuf>,
    timeout: Duration,
    verified_handshake: Mutex<Option<CodeHandshake>>,
}

#[cfg(any(test, feature = "test-support"))]
impl SubprocessCodeProvider {
    /// Creates a provider discovering `acdd-code` next to `current_exe()` or on `PATH`.
    #[must_use]
    pub fn new(root: PathBuf, db: PathBuf) -> Self {
        Self {
            root,
            db,
            explicit_binary: None,
            timeout: Duration::from_secs(30),
            verified_handshake: Mutex::new(None),
        }
    }

    /// Creates a provider bound to an explicit `acdd-code` binary path.
    #[must_use]
    pub fn with_binary(root: PathBuf, db: PathBuf, binary: PathBuf) -> Self {
        Self {
            root,
            db,
            explicit_binary: Some(binary),
            timeout: Duration::from_secs(30),
            verified_handshake: Mutex::new(None),
        }
    }

    #[cfg(test)]
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn resolve_binary(&self) -> Result<PathBuf, AcddError> {
        match &self.explicit_binary {
            Some(path) if path.is_file() => Ok(path.clone()),
            Some(path) => Err(AcddError::new(
                ErrorCode::SiblingBinaryMissing,
                format!(
                    "configured code provider binary '{}' does not exist",
                    path.display()
                ),
            )),
            None => discover_code_provider_binary(),
        }
    }

    /// Validates the remote `acdd-code` protocol and `ENGINE_SCHEMA_VERSION` handshake once per instance.
    pub fn verify_handshake(&self) -> Result<CodeHandshake, AcddError> {
        if let Ok(guard) = self.verified_handshake.lock() {
            if let Some(hs) = *guard {
                return Ok(hs);
            }
        }
        let expected = CodeHandshake::current()?;
        let binary = self.resolve_binary()?;
        let resp = self.run_oneshot(
            &binary,
            "stdio-oneshot",
            &CodeRequest::Handshake { client: expected },
        )?;
        match resp {
            CodeResponse::Handshake { server } => {
                server.check_compatibility(&expected)?;
                if let Ok(mut guard) = self.verified_handshake.lock() {
                    *guard = Some(server);
                }
                Ok(server)
            }
            CodeResponse::Error { code, message } => Err(map_provider_error(&code, &message)),
            other => Err(AcddError::new(
                ErrorCode::CodeProviderVersionSkew,
                format!("unexpected handshake response from acdd-code: {other:?}"),
            )),
        }
    }

    fn run_oneshot(
        &self,
        binary: &Path,
        subcommand: &str,
        request: &CodeRequest,
    ) -> Result<CodeResponse, AcddError> {
        let mut cmd = Command::new(binary);
        cmd.arg("--root")
            .arg(&self.root)
            .arg("--db")
            .arg(&self.db)
            .arg(subcommand)
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, _) in std::env::vars_os() {
            if key.to_str().is_some_and(|k| k.starts_with("ACDD_")) {
                cmd.env_remove(key);
            }
        }
        let mut child = cmd.spawn().map_err(|err| {
            AcddError::new(
                ErrorCode::SiblingBinaryMissing,
                format!("failed to spawn '{}': {err}", binary.display()),
            )
        })?;
        // Drain stderr concurrently (capped in memory, remaining discarded) to prevent pipe deadlock.
        let stderr_handle = child.stderr.take().map(|mut err_pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Err(err) = (&mut err_pipe).take(MAX_STDERR_BYTES).read_to_end(&mut buf) {
                    return format!("(failed reading stderr: {err})");
                }
                drop(std::io::copy(&mut err_pipe, &mut std::io::sink()));
                String::from_utf8_lossy(&buf).into_owned()
            })
        });
        let deadline = Instant::now() + self.timeout;
        let write_err = child.stdin.take().and_then(|mut stdin| {
            write_ndjson_frame(&mut stdin, request, MAX_CODE_RPC_FRAME_BYTES).err()
        });
        let Some(stdout) = child.stdout.take() else {
            let s = reap_and_stderr(&mut child, stderr_handle);
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("acdd-code stdout pipe missing{s}"),
            ));
        };
        let (frame_tx, frame_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = read_ndjson_frame::<_, CodeResponse>(
                &mut BufReader::new(stdout),
                MAX_CODE_RPC_FRAME_BYTES,
            );
            drop(frame_tx.send(res));
        });
        let mut frame_res = None;
        let status = loop {
            if frame_res.is_none() {
                if let Ok(res) = frame_rx.try_recv() {
                    frame_res = Some(res);
                }
            }
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) => {}
                Err(err) => {
                    let suffix = reap_and_stderr(&mut child, stderr_handle);
                    return Err(AcddError::new(
                        ErrorCode::StorageError,
                        format!("wait acdd-code: {err}{suffix}"),
                    ));
                }
            }
            let now = Instant::now();
            if now >= deadline {
                break None;
            }
            std::thread::sleep(
                deadline
                    .saturating_duration_since(now)
                    .min(Duration::from_millis(5)),
            );
        };
        let Some(status) = status else {
            let s = reap_and_stderr(&mut child, stderr_handle);
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "acdd-code timed out after {}ms{s}",
                    self.timeout.as_millis()
                ),
            ));
        };
        let stderr_suffix = stderr_handle
            .and_then(|h| h.join().ok())
            .filter(|s| !s.trim().is_empty())
            .map_or_else(String::new, |s| format!("; stderr: {}", s.trim()));
        if let Some(err) = write_err {
            return Err(AcddError::new(
                err.code,
                format!("{}{stderr_suffix}", err.message),
            ));
        }
        let frame_res = frame_res.unwrap_or_else(|| {
            frame_rx
                .recv_timeout(Duration::from_millis(50))
                .unwrap_or(Ok(None))
        });
        let frame = frame_res
            .map_err(|err| AcddError::new(err.code, format!("{}{stderr_suffix}", err.message)))?;
        match frame {
            Some(resp) => Ok(resp),
            None => Err(AcddError::new(
                ErrorCode::StorageError,
                format!("acdd-code exited ({status}) with empty response{stderr_suffix}"),
            )),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl CodeProviderClient for SubprocessCodeProvider {
    fn call(&self, request: &CodeRequest) -> Result<CodeResponse, AcddError> {
        if matches!(request, CodeRequest::Handshake { .. }) {
            let server = self.verify_handshake()?;
            return Ok(CodeResponse::Handshake { server });
        }
        self.verify_handshake()?;
        let binary = self.resolve_binary()?;
        let subcommand = if matches!(request, CodeRequest::HookProbe { .. }) {
            "hook-probe"
        } else {
            "stdio-oneshot"
        };
        match self.run_oneshot(&binary, subcommand, request)? {
            CodeResponse::Error { code, message } => Err(map_provider_error(&code, &message)),
            ok => Ok(ok),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_salt_discovery_and_error_mapping_matrix() {
        let s1 = execution_digest_salt("g1", "d1", Some("abc123"), Some("ov-1"));
        let s2 = execution_digest_salt("g1", "d1", Some("abc123"), Some("ov-2"));
        let s3 = execution_digest_salt("g1", "d1", Some("def456"), Some("ov-1"));
        assert_ne!(
            s1, s2,
            "overlay_generation must change execution_digest_salt"
        );
        assert_ne!(s1, s3, "base_tree_oid must change execution_digest_salt");
        assert_eq!(
            execution_digest_salt("g1", "d1", None, None),
            "index_generation=g1;live_files_digest=d1"
        );

        let missing = resolve_binary_in(None, Some(OsStr::new(""))).unwrap_err();
        assert_eq!(missing.code, ErrorCode::SiblingBinaryMissing);

        let provider = SubprocessCodeProvider::with_binary(
            PathBuf::from("."),
            PathBuf::from(".acdd/code-map.sqlite"),
            PathBuf::from("/nonexistent/acdd-code-missing"),
        );
        assert_eq!(
            provider.verify_handshake().unwrap_err().code,
            ErrorCode::SiblingBinaryMissing
        );

        let cases = [
            (
                "CODE_PROVIDER_VERSION_SKEW",
                ErrorCode::CodeProviderVersionSkew,
            ),
            ("SIBLING_BINARY_MISSING", ErrorCode::SiblingBinaryMissing),
            ("AMBIGUOUS_SELECTOR", ErrorCode::AmbiguousSelector),
            ("WORKFLOW_SCHEMA_INVALID", ErrorCode::WorkflowSchemaInvalid),
            ("OTHER", ErrorCode::StorageError),
        ];
        for (raw, expected) in cases {
            assert_eq!(map_provider_error(raw, "msg").code, expected);
        }

        let services = crate::state_bridge::WorkspaceServices::with_providers(
            PathBuf::from("."),
            PathBuf::from("."),
            None,
            Some(PathBuf::from(".acdd/code-map.sqlite")),
            std::sync::Arc::new(acdd_core::config::Adapter::default()),
            std::sync::Arc::new(acdd_code::lint_contract::ArchitectureConfig::default()),
            std::sync::Arc::new(
                acdd_core::ports::CompositeDomainProvider::with_module_flags(
                    Vec::new(),
                    std::collections::BTreeMap::new(),
                )
                .expect("empty composite provider"),
            ),
        );
        let svc_provider = services.code_provider();
        assert_eq!(svc_provider.root, PathBuf::from("."));
        assert_eq!(svc_provider.db, PathBuf::from("./.acdd/code-map.sqlite"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("target/acdd-prov-{}", std::process::id()));
            drop(std::fs::remove_dir_all(&d));
            std::fs::create_dir_all(&d).expect("mkdir");
            let hs = CodeHandshake::current().expect("handshake");
            let ok = format!("{{\"kind\":\"handshake\",\"server\":{{\"protocol_version\":{},\"engine_schema_version\":{}}}}}", hs.protocol_version, hs.engine_schema_version);
            let bad = ok.replace(
                &hs.engine_schema_version.to_string(),
                &(hs.engine_schema_version + 1).to_string(),
            );
            let cases = [
                ("skew", format!("read _; printf '%s\\n' '{bad}'"), "CodeProviderVersionSkew"),
                ("err", format!("read l; case \"$l\" in *handshake*) printf '%s\\n' '{ok}';; *) printf '%s\\n' '{{\"kind\":\"error\",\"code\":\"AMBIGUOUS_SELECTOR\",\"message\":\"boom\"}}';; esac"), "AmbiguousSelector"),
                ("over", format!("read _; printf '%{}s\\n' '' | tr ' ' x", MAX_CODE_RPC_FRAME_BYTES + 16), "WorkflowSchemaInvalid"),
                ("hang", "sleep 5".to_owned(), "timed out"),
                ("linger", format!("read _; printf '%s\\n' '{ok}'; sleep 5"), "timed out"),
                ("flood", format!("read _; head -c 200000 /dev/zero | tr '\\0' e >&2; printf '%s\\n' '{ok}'"), ""),
                ("early", "echo early-boom >&2; exit 1".to_owned(), "early-boom"),
            ];
            for (n, body, want) in cases {
                let b = d.join(n);
                std::fs::write(&b, format!("#!/bin/sh\n{body}\n")).expect("write");
                std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755))
                    .expect("chmod");
                let ms = if n == "hang" || n == "linger" {
                    150
                } else {
                    2000
                };
                let p = SubprocessCodeProvider::with_binary(d.to_path_buf(), d.join("db"), b)
                    .with_timeout(Duration::from_millis(ms));
                let r = if n == "err" {
                    p.call(&CodeRequest::Overview { path: None }).map(|_| ())
                } else {
                    p.verify_handshake().map(|_| ())
                };
                assert!(
                    want.is_empty() && r.is_ok() || format!("{:?}", r.unwrap_err()).contains(want),
                    "{n}"
                );
            }
            drop(std::fs::remove_dir_all(&d));
        }
    }
}

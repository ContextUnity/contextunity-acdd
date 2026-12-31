//! Symbolic `SecretRef` parser and zeroizing resolver.

use crate::exec::spawn::{spawn_with_secrets, StdioMode};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use zeroize::Zeroizing;

pub const MAX_SECRET_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRef {
    Keyring { service: String, account: String },
    SystemdCred { name: String },
    Gopass { path: String },
    File { path: PathBuf },
}

fn gerr(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::GuardIsolationUnavailable, msg)
}

fn bad_ref() -> AcddError {
    AcddError::new(
        ErrorCode::WorkflowSchemaInvalid,
        "invalid SecretRef URI: expected keyring://, systemd-cred://, gopass://, or file://",
    )
}

fn bad_chars(s: &str) -> bool {
    s.is_empty() || s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn has_parent(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::ParentDir))
}

fn bad_gopass_segments(path: &str) -> bool {
    path.split('/')
        .any(|s| s.is_empty() || s == "." || s == "..")
}

fn kr_entry(svc: &str, acct: &str) -> Result<keyring::Entry, AcddError> {
    keyring::Entry::new(svc, acct).map_err(|_| gerr(format!("keyring unavailable: {svc}/{acct}")))
}

impl FromStr for SecretRef {
    type Err = AcddError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let (scheme, rest) = raw.split_once("://").ok_or_else(bad_ref)?;
        let parsed = match scheme {
            "keyring" => {
                let (s, a) = rest.split_once('/').ok_or_else(bad_ref)?;
                Self::Keyring {
                    service: s.into(),
                    account: a.into(),
                }
            }
            "systemd-cred" => Self::SystemdCred { name: rest.into() },
            "gopass" => Self::Gopass { path: rest.into() },
            "file" => Self::File {
                path: PathBuf::from(rest),
            },
            _ => return Err(bad_ref()),
        };
        parsed.validate_syntax()?;
        Ok(parsed)
    }
}

impl Serialize for SecretRef {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let uri = match self {
            Self::Keyring { service, account } => format!("keyring://{service}/{account}"),
            Self::SystemdCred { name } => format!("systemd-cred://{name}"),
            Self::Gopass { path } => format!("gopass://{path}"),
            Self::File { path } => format!("file://{}", path.display()),
        };
        s.serialize_str(&uri)
    }
}

impl<'de> Deserialize<'de> for SecretRef {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(|e: AcddError| de::Error::custom(e.message))
    }
}

impl SecretRef {
    fn validate_syntax(&self) -> Result<(), AcddError> {
        let ok = match self {
            Self::Keyring {
                service: s,
                account: a,
            } => {
                !bad_chars(s)
                    && !bad_chars(a)
                    && !s.contains("..")
                    && !a.contains("..")
                    && !a.contains('/')
            }
            Self::SystemdCred { name: n } => {
                !bad_chars(n)
                    && !n.contains(['/', '\\'])
                    && !n.starts_with('.')
                    && !n.contains("..")
            }
            Self::Gopass { path: p } => {
                !bad_chars(p)
                    && !p.starts_with('/')
                    && !p.contains('\\')
                    && !has_parent(Path::new(p))
                    && !bad_gopass_segments(p)
            }
            Self::File { path: p } => {
                !bad_chars(p.to_str().unwrap_or("")) && p.is_absolute() && !has_parent(p)
            }
        };
        if ok {
            Ok(())
        } else {
            Err(bad_ref())
        }
    }

    pub fn validate(&self, gopass_prefix: Option<&str>) -> Result<(), AcddError> {
        self.validate_syntax()?;
        let Self::Gopass { path } = self else {
            return Ok(());
        };
        let pfx = gopass_prefix
            .map(|p| p.trim_end_matches('/'))
            .filter(|p| !p.is_empty() && !has_parent(Path::new(p)) && !bad_gopass_segments(p))
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "gopass:// requires prefix",
                )
            })?;
        let suffix = path.strip_prefix(pfx).and_then(|r| r.strip_prefix('/'));
        if !suffix.is_some_and(|r| !r.is_empty() && !bad_gopass_segments(r)) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("gopass:// escapes '{pfx}'"),
            ));
        }
        Ok(())
    }
}

pub fn read_bounded_secret<R: Read>(r: R, cap: usize) -> Result<Zeroizing<String>, AcddError> {
    let mut buf = Zeroizing::new(Vec::new());
    let limit = u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1);
    r.take(limit)
        .read_to_end(&mut buf)
        .map_err(|e| gerr(format!("secret read: {e}")))?;
    if buf.len() > cap {
        return Err(gerr(format!("secret exceeds {cap} byte cap")));
    }
    let raw = std::mem::take(&mut *buf);
    let mut text = Zeroizing::new(String::from_utf8(raw).map_err(|e| {
        drop(Zeroizing::new(e.into_bytes()));
        gerr("secret not UTF-8")
    })?);
    while text.ends_with(['\n', '\r']) {
        text.pop();
    }
    Ok(text)
}

fn read_confined_file(path: &Path) -> Result<Zeroizing<String>, AcddError> {
    let p = path.display();
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let f = opts
        .open(path)
        .map_err(|_| gerr(format!("open failed: {p}")))?;
    let meta = f
        .metadata()
        .map_err(|_| gerr(format!("stat failed: {p}")))?;
    if !meta.is_file() {
        return Err(gerr(format!("not a regular file: {p}")));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(gerr(format!("secret perms too broad: {p}")));
        }
    }
    read_bounded_secret(f, MAX_SECRET_BYTES)
}

#[derive(Debug, Clone)]
pub struct SecretBroker {
    gopass_prefix: Option<String>,
    credentials_dir: Option<PathBuf>,
}

impl SecretBroker {
    pub fn from_env(gopass_prefix: Option<String>) -> Self {
        Self::new(
            gopass_prefix,
            std::env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from),
        )
    }

    pub fn new(gopass_prefix: Option<String>, credentials_dir: Option<PathBuf>) -> Self {
        Self {
            gopass_prefix,
            credentials_dir,
        }
    }

    pub fn resolve(&self, secret_ref: &SecretRef) -> Result<Zeroizing<String>, AcddError> {
        secret_ref.validate(self.gopass_prefix.as_deref())?;
        match secret_ref {
            SecretRef::Keyring { service, account } => kr_entry(service, account)?
                .get_password()
                .map(Zeroizing::new)
                .map_err(|_| gerr(format!("keyring lookup failed: {service}/{account}"))),
            SecretRef::SystemdCred { name } => {
                let dir = self.credentials_dir.as_ref().filter(|d| d.is_absolute());
                let dir = dir
                    .ok_or_else(|| gerr("systemd-cred:// needs absolute CREDENTIALS_DIRECTORY"))?;
                read_confined_file(&dir.join(name))
            }
            SecretRef::Gopass { path } => {
                let args = vec!["show".into(), "-o".into(), path.clone()];
                let mut child =
                    spawn_with_secrets("gopass", &args, &BTreeMap::new(), StdioMode::Piped)?;
                drop(child.stdin.take());
                let out = child
                    .stdout
                    .take()
                    .ok_or_else(|| gerr("gopass stdout missing"))?;
                let val = match read_bounded_secret(out, MAX_SECRET_BYTES) {
                    Ok(v) => v,
                    Err(e) => {
                        drop(child.kill());
                        drop(child.wait());
                        return Err(e);
                    }
                };
                let st = child
                    .wait()
                    .map_err(|e| gerr(format!("gopass wait: {e}")))?;
                if !st.success() {
                    return Err(gerr(format!("gopass exited: {st}")));
                }
                Ok(val)
            }
            SecretRef::File { path } => read_confined_file(path),
        }
    }

    pub fn resolve_map(
        &self,
        refs: &BTreeMap<String, SecretRef>,
    ) -> Result<BTreeMap<String, Zeroizing<String>>, AcddError> {
        refs.iter()
            .map(|(k, v)| Ok((k.clone(), self.resolve(v)?)))
            .collect()
    }
}

pub(crate) fn set_keyring_secret(
    s: &str,
    a: &str,
    val: Zeroizing<String>,
) -> Result<(), AcddError> {
    kr_entry(s, a)?
        .set_password(val.as_str())
        .map_err(|_| gerr(format!("keyring set: {s}/{a}")))
}

pub(crate) fn delete_keyring_secret(s: &str, a: &str) -> Result<(), AcddError> {
    kr_entry(s, a)?
        .delete_credential()
        .map_err(|_| gerr(format!("keyring del: {s}/{a}")))
}

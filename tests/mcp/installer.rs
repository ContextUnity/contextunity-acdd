use crate::common::Workspace;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::{
        fd::FromRawFd,
        unix::{
            fs::{symlink, PermissionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[path = "installer/install_and_downloads.rs"]
mod install_and_downloads;
#[path = "installer/reload_and_update.rs"]
mod reload_and_update;

pub(super) const TARGETS: [(&str, &str, &str); 4] = [
    ("Linux", "x86_64", "x86_64-unknown-linux-gnu"),
    ("Linux", "aarch64", "aarch64-unknown-linux-gnu"),
    ("Darwin", "x86_64", "x86_64-apple-darwin"),
    ("Darwin", "arm64", "aarch64-apple-darwin"),
];

#[derive(Clone, Copy, Debug)]
pub(super) enum ReleaseIntegrity {
    Verified,
    MissingSiblingCode,
    Mismatch,
    MissingAssetEntry,
    Truncated,
    HttpFailure,
    Large,
    Stall,
}

fn reusable_listener(address: std::net::SocketAddrV4) -> TcpListener {
    // SAFETY: the descriptor is immediately owned by TcpListener and all pointers
    // refer to initialized values of the sizes supplied to libc.
    unsafe {
        #[cfg(target_os = "linux")]
        let socket_type = libc::SOCK_STREAM | libc::SOCK_CLOEXEC;
        #[cfg(not(target_os = "linux"))]
        let socket_type = libc::SOCK_STREAM;
        let fd = libc::socket(libc::AF_INET, socket_type, 0);
        assert!(fd >= 0, "socket: {}", std::io::Error::last_os_error());
        let listener = TcpListener::from_raw_fd(fd);
        assert_eq!(
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC),
            0,
            "close-on-exec: {}",
            std::io::Error::last_os_error()
        );
        let enabled: libc::c_int = 1;
        assert_eq!(
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_REUSEADDR,
                (&enabled as *const libc::c_int).cast(),
                libc::socklen_t::try_from(std::mem::size_of_val(&enabled)).unwrap()
            ),
            0,
            "setsockopt: {}",
            std::io::Error::last_os_error()
        );
        let mut addr: libc::sockaddr_in = std::mem::zeroed();
        addr.sin_family = libc::sa_family_t::try_from(libc::AF_INET).unwrap();
        addr.sin_port = address.port().to_be();
        addr.sin_addr.s_addr = u32::from_ne_bytes(address.ip().octets());
        #[cfg(target_os = "macos")]
        {
            addr.sin_len = u8::try_from(std::mem::size_of_val(&addr)).unwrap();
        }
        assert_eq!(
            libc::bind(
                fd,
                (&addr as *const libc::sockaddr_in).cast(),
                libc::socklen_t::try_from(std::mem::size_of_val(&addr)).unwrap()
            ),
            0,
            "bind {address}: {}",
            std::io::Error::last_os_error()
        );
        assert_eq!(
            libc::listen(fd, 16),
            0,
            "listen: {}",
            std::io::Error::last_os_error()
        );
        listener
    }
}

pub(super) struct ReleaseFixture {
    pub(super) archive: Vec<u8>,
    pub(super) archive_missing_code: Vec<u8>,
    pub(super) binary: Vec<u8>,
    pub(super) sibling_code: Vec<u8>,
    pub(super) binary_digest: Vec<u8>,
}

pub(super) fn release_fixture() -> &'static ReleaseFixture {
    static RELEASE: OnceLock<ReleaseFixture> = OnceLock::new();
    RELEASE.get_or_init(|| {
        let workspace = Workspace::new();
        let binary = workspace.path("acdd");
        fs::copy(env!("CARGO_BIN_EXE_acdd"), &binary).unwrap();
        setup_output(Command::new("strip").arg(&binary));
        let sibling_code_src = Path::new(env!("CARGO_BIN_EXE_acdd"))
            .parent()
            .expect("acdd bin parent")
            .join(format!("acdd-code{}", std::env::consts::EXE_SUFFIX));
        let sibling_code = workspace.path("acdd-code");
        if sibling_code_src.is_file() {
            fs::copy(&sibling_code_src, &sibling_code).unwrap();
            setup_output(Command::new("strip").arg(&sibling_code));
        } else {
            fs::copy(&binary, &sibling_code).unwrap();
        }
        let archive = workspace.path("release.tar.gz");
        setup_output(
            Command::new("tar")
                .env("GZIP", "-1")
                .args(["-hczf"])
                .arg(&archive)
                .arg("-C")
                .arg(workspace.root())
                .args(["acdd", "acdd-code"])
                .arg("-C")
                .arg(env!("CARGO_MANIFEST_DIR"))
                .arg("skills"),
        );
        let archive_missing_code = workspace.path("release-missing-code.tar.gz");
        setup_output(
            Command::new("tar")
                .env("GZIP", "-1")
                .args(["-hczf"])
                .arg(&archive_missing_code)
                .arg("-C")
                .arg(workspace.root())
                .arg("acdd")
                .arg("-C")
                .arg(env!("CARGO_MANIFEST_DIR"))
                .arg("skills"),
        );
        let binary = fs::read(binary).unwrap();
        let sibling_code = fs::read(sibling_code).unwrap();
        let binary_digest = Sha256::digest(&binary).to_vec();
        ReleaseFixture {
            archive: fs::read(archive).unwrap(),
            archive_missing_code: fs::read(archive_missing_code).unwrap(),
            binary,
            sibling_code,
            binary_digest,
        }
    })
}

fn setup_output(command: &mut Command) -> Output {
    let output = command.output().expect("run fixture setup command");
    if !output.status.success() {
        panic!(
            "fixture setup failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    output
}

pub(super) struct InstallerHarness {
    pub(super) workspace: Workspace,
    pub(super) home: PathBuf,
    pub(super) project: PathBuf,
    pub(super) tools: PathBuf,
    pub(super) origin: String,
    pub(super) requests: Arc<Mutex<Vec<String>>>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) release_stall: Arc<AtomicBool>,
    pub(super) archive: Arc<Vec<u8>>,
    pub(super) integrity: Arc<Mutex<ReleaseIntegrity>>,
    server: Option<JoinHandle<()>>,
}

impl InstallerHarness {
    pub(super) fn new(integrity: ReleaseIntegrity) -> Self {
        let release = release_fixture();
        let workspace = Workspace::new();
        let home = workspace.path("home with \"quotes\" and space");
        let project = workspace.path("project");
        let tools = workspace.path("tools");
        for directory in [&home, &project, &tools, &workspace.path("tmp")] {
            fs::create_dir_all(directory).unwrap();
        }
        static TOOL_PATHS: OnceLock<Vec<(&str, PathBuf)>> = OnceLock::new();
        for (tool, source) in TOOL_PATHS.get_or_init(|| {
            [
                "awk",
                "basename",
                "cat",
                "chmod",
                "cmp",
                "cp",
                "cut",
                "dirname",
                "expr",
                "find",
                "grep",
                "gzip",
                "head",
                "id",
                "ln",
                "mkdir",
                "mktemp",
                "mv",
                "od",
                "pwd",
                "readlink",
                "rm",
                "rmdir",
                "sed",
                "sh",
                "sort",
                "tail",
                "tar",
                "tr",
                "uname",
                "wc",
                "curl",
                "sha256sum",
                "shasum",
            ]
            .into_iter()
            .filter_map(|tool| {
                let output = Command::new("sh")
                    .args(["-c", "command -v \"$1\"", "sh", tool])
                    .output()
                    .unwrap();
                if output.status.success() {
                    let source = String::from_utf8(output.stdout).unwrap();
                    Some((tool, PathBuf::from(source.trim())))
                } else {
                    None
                }
            })
            .collect()
        }) {
            symlink(source, tools.join(tool)).unwrap();
        }
        for tool in [
            "bash", "cargo", "rustc", "cc", "gcc", "clang", "python", "python3", "node", "nodejs",
            "perl", "ruby", "jq",
        ] {
            let path = tools.join(tool);
            fs::write(
                &path,
                "#!/bin/sh\nprintf '%s\\n' \"$0\" >> \"$ACDD_FORBIDDEN_LOG\"\nexit 97\n",
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let archive = if matches!(integrity, ReleaseIntegrity::Large) {
            static LARGE_ARCHIVE: OnceLock<Vec<u8>> = OnceLock::new();
            LARGE_ARCHIVE
                .get_or_init(|| {
                    let file = workspace.path("payload");
                    let mut state = 0x1234_5678_u32;
                    let payload: Vec<u8> = (0..8 * 1024 * 1024)
                        .map(|_| {
                            state ^= state << 13;
                            state ^= state >> 17;
                            state ^= state << 5;
                            state.to_le_bytes()[0]
                        })
                        .collect();
                    fs::write(file, payload).unwrap();
                    let path = workspace.path("large.tar");
                    setup_output(
                        Command::new("tar")
                            .arg("-cf")
                            .arg(&path)
                            .arg("-C")
                            .arg(workspace.root())
                            .arg("payload"),
                    );
                    fs::read(path).unwrap()
                })
                .clone()
        } else if matches!(integrity, ReleaseIntegrity::MissingSiblingCode) {
            release.archive_missing_code.clone()
        } else {
            release.archive.clone()
        };
        let archive = Arc::new(archive);
        let server_archive = Arc::clone(&archive);
        let listener = reusable_listener("127.0.0.1:0".parse().unwrap());
        let origin = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&requests);
        let finished = Arc::clone(&stop);
        let release_stall = Arc::new(AtomicBool::new(false));
        let stall = Arc::clone(&release_stall);
        let integrity = Arc::new(Mutex::new(integrity));
        let server_integrity = Arc::clone(&integrity);
        let actual_checksum = format!("{:x}", Sha256::digest(&*archive));
        let server = thread::spawn(move || {
            while !finished.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("release HTTP origin: {error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let mut first_line = String::new();
                {
                    let mut reader = BufReader::new(&mut stream);
                    reader.read_line(&mut first_line).unwrap();
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                            break;
                        }
                    }
                }
                let path = first_line.split_whitespace().nth(1).unwrap_or_default();
                let integrity = *server_integrity.lock().unwrap();
                let checksum = if matches!(integrity, ReleaseIntegrity::Mismatch) {
                    "0".repeat(64)
                } else {
                    actual_checksum.clone()
                };
                let checksums = if matches!(integrity, ReleaseIntegrity::MissingAssetEntry) {
                    format!("{checksum}  unrelated.tar.gz\n")
                } else {
                    TARGETS
                        .iter()
                        .map(|(_, _, target)| {
                            format!("{checksum}  contextunity-acdd-{target}.tar.gz\n")
                        })
                        .collect::<String>()
                };
                observed.lock().unwrap().push(path.to_owned());
                let name = path.rsplit('/').next().unwrap_or_default();
                let asset = TARGETS
                    .iter()
                    .any(|(_, _, target)| name == format!("contextunity-acdd-{target}.tar.gz"));
                let body: &[u8] = if name == "SHA256SUMS" {
                    checksums.as_bytes()
                } else if asset {
                    &server_archive
                } else {
                    b"unknown release asset"
                };
                let status = if (name == "SHA256SUMS" || asset)
                    && !(asset && matches!(integrity, ReleaseIntegrity::HttpFailure))
                {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let declared = body.len()
                    + usize::from(asset && matches!(integrity, ReleaseIntegrity::Truncated));
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    declared
                );
                let delivered = body;
                if asset && matches!(integrity, ReleaseIntegrity::Stall) {
                    stream.write_all(header.as_bytes()).unwrap();
                    stream.flush().unwrap();
                    while !stall.load(Ordering::Acquire) && !finished.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(5));
                    }
                    if stall.load(Ordering::Acquire) {
                        stream
                            .write_all(delivered)
                            .expect("complete stalled archive response");
                        stream.flush().expect("flush stalled archive response");
                    }
                    continue;
                }
                let write_result = stream
                    .write_all(header.as_bytes())
                    .and_then(|()| stream.write_all(delivered))
                    .and_then(|()| stream.flush());
                if let Err(error) = write_result {
                    if status == "404 Not Found"
                        && matches!(
                            error.kind(),
                            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
                        )
                    {
                        eprintln!(
                            "release HTTP origin: client closed 404 connection for {path} before full write: {error}"
                        );
                    } else {
                        panic!("release HTTP origin failed writing {status} for {path}: declared={declared} attempted={} error={error}", delivered.len());
                    }
                }
            }
        });
        Self {
            workspace,
            home,
            project,
            tools,
            origin,
            requests,
            stop,
            release_stall,
            archive,
            integrity,
            server: Some(server),
        }
    }

    pub(super) fn run(&self, platform: Option<(&str, &str)>) -> Output {
        if let Some((os, arch)) = platform {
            let uname = self.tools.join("uname");
            fs::remove_file(&uname).unwrap();
            fs::write(&uname, format!("#!/bin/sh\ncase \"$1\" in -s) echo '{os}';; -m) echo '{arch}';; *) exit 1;; esac\n")).unwrap();
            fs::set_permissions(uname, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let child = self.spawn();
        self.wait(child)
    }

    pub(super) fn spawn(&self) -> Child {
        Command::new("/bin/sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh"))
            .current_dir(&self.project)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", &self.tools)
            .env("TMPDIR", self.workspace.path("tmp"))
            .env("ACDD_RELEASE_BASE_URL", &self.origin)
            .env("ACDD_FORBIDDEN_LOG", self.workspace.path("forbidden.log"))
            .env("LC_ALL", "C")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::from(
                fs::File::create(self.workspace.path("installer.stdout")).unwrap(),
            ))
            .stderr(Stdio::from(
                fs::File::create(self.workspace.path("installer.stderr")).unwrap(),
            ))
            .spawn()
            .expect("execute real POSIX installer")
    }

    pub(super) fn wait(&self, child: Child) -> Output {
        self.wait_for(child, Duration::from_secs(30))
            .unwrap_or_else(|output| {
                panic!(
                    "installer deadline exceeded; requests={:?}; output={output:?}",
                    self.requests.lock().unwrap()
                )
            })
    }

    pub(super) fn wait_for(&self, child: Child, timeout: Duration) -> Result<Output, Output> {
        let mut child = ChildGuard(Some(child));
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child
                .0
                .as_mut()
                .unwrap()
                .try_wait()
                .expect("poll installer")
            {
                kill_group(child.0.as_ref().unwrap()).expect("kill installer descendants");
                child.0.take();
                return Ok(self.output(status));
            }
            if Instant::now() >= deadline {
                kill_group(child.0.as_ref().unwrap())
                    .expect("kill timed-out installer process group");
                let status = child
                    .0
                    .as_mut()
                    .unwrap()
                    .wait()
                    .expect("reap timed-out installer");
                child.0.take();
                return Err(self.output(status));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn output(&self, status: std::process::ExitStatus) -> Output {
        let read = |name| {
            let mut bytes = Vec::new();
            fs::File::open(self.workspace.path(name))
                .unwrap()
                .take(1024 * 1024)
                .read_to_end(&mut bytes)
                .unwrap();
            bytes
        };
        Output {
            status,
            stdout: read("installer.stdout"),
            stderr: read("installer.stderr"),
        }
    }

    pub(super) fn installed_binary(&self) -> PathBuf {
        self.home.join(".local/bin/acdd")
    }

    pub(super) fn config(&self) -> Value {
        serde_json::from_slice(&fs::read(self.project.join(".mcp.json")).unwrap()).unwrap()
    }

    pub(super) fn seed_binary(&self, bytes: &[u8]) {
        let path = self.installed_binary();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub(super) fn try_teardown(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(server) = self.server.take() {
            server.join().map_err(|error| {
                error
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| error.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_else(|| "non-string panic".to_owned())
            })?;
        }
        Ok(())
    }
}

impl Drop for InstallerHarness {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(server) = self.server.take() {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "already unwinding from a test failure; the origin thread result adds no signal"
                )]
                let _ = server.join();
            }
        } else {
            self.try_teardown()
                .unwrap_or_else(|error| panic!("release HTTP origin thread failed: {error}"));
        }
    }
}

pub(super) fn request_archive(installer: &InstallerHarness) -> TcpStream {
    let address = installer.origin.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(stream, "GET /contextunity-acdd-x86_64-unknown-linux-gnu.tar.gz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    stream.flush().unwrap();
    stream
}

pub(super) fn kill_group(child: &Child) -> std::io::Result<()> {
    // SAFETY: spawn creates a process group whose ID is this child's PID.
    let result = unsafe { libc::kill(-crate::common::child_pid(child), libc::SIGKILL) };
    if result != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error);
        }
    }
    Ok(())
}

pub(super) struct ChildGuard(pub(super) Option<Child>);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let killed = kill_group(&child);
            crate::common::kill_and_reap(&mut child);
            if let Err(error) = killed {
                if !std::thread::panicking() {
                    panic!("could not kill fixture process group: {error}");
                }
            }
        }
    }
}

pub(super) struct CommandCleanup(pub(super) Child);
impl Drop for CommandCleanup {
    fn drop(&mut self) {
        crate::common::kill_and_reap(&mut self.0);
    }
}

pub(super) fn wait_for_fixture_pid(path: &Path) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(pid) = fs::read_to_string(path)
            .ok()
            .and_then(|contents| contents.trim().parse::<i32>().ok())
            .filter(|pid| *pid > 0)
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "fixture PID was not ready: {}",
            path.display()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn fixture_stopped(pid: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // SAFETY: signal zero only probes this test's fixture PID.
        let gone = unsafe { libc::kill(pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone || Instant::now() >= deadline {
            return gone;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn assert_installation_preserved_and_cleaned(
    installer: &InstallerHarness,
    skill: &Path,
    config: &Path,
    expected_config: &[u8],
    context: &str,
) {
    assert_eq!(
        fs::read(installer.installed_binary()).unwrap(),
        b"existing binary",
        "{context}"
    );
    assert_eq!(fs::read(skill).unwrap(), b"existing skill", "{context}");
    assert_eq!(fs::read(config).unwrap(), expected_config, "{context}");
    assert_eq!(
        fs::read_dir(installer.workspace.path("tmp"))
            .unwrap()
            .count(),
        0,
        "{context}"
    );
    assert_eq!(
        fs::read_dir(installer.installed_binary().parent().unwrap())
            .unwrap()
            .count(),
        1,
        "{context}"
    );
    assert_eq!(
        fs::read_dir(&installer.project).unwrap().count(),
        1,
        "{context}"
    );
}

#[cfg(target_os = "linux")]
pub(super) fn stop_and_wait_proc(pid: u32) {
    // SAFETY: pid belongs to a live child owned by the calling test's cleanup guard.
    assert_eq!(
        unsafe { libc::kill(libc::pid_t::try_from(pid).unwrap(), libc::SIGSTOP) },
        0
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        if status
            .lines()
            .any(|line| line.starts_with("State:") && line.contains("T (stopped)"))
        {
            break;
        }
        assert!(Instant::now() < deadline, "owned child {pid} did not stop");
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
pub(super) fn assert_no_pending_sighup_and_resume(pid: u32, message: &str) {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let pending = status
        .lines()
        .filter_map(|line| {
            let (field, value) = line.split_once(':')?;
            matches!(field, "SigPnd" | "ShdPnd")
                .then(|| u64::from_str_radix(value.trim(), 16).unwrap())
        })
        .fold(0, |mask, pending| mask | pending);
    assert_eq!(pending & (1 << (libc::SIGHUP - 1)), 0, "{message}");
    // SAFETY: the owned child is still stopped and will be reaped by its cleanup owner.
    assert_eq!(
        unsafe { libc::kill(libc::pid_t::try_from(pid).unwrap(), libc::SIGCONT) },
        0
    );
}

pub(super) fn wait_nonserver_command_exit(
    nonserver: &mut CommandCleanup,
    mut command_output: impl Read,
) {
    let mut remaining_output = Vec::new();
    command_output.read_to_end(&mut remaining_output).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = nonserver.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "non-server command did not terminate"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert!(
        status.success(),
        "non-server command did not finish normally"
    );
}

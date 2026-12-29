//! Architecture-checked classic seccomp-BPF filter denying escape and network syscalls.

pub(super) const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
pub(super) const AUDIT_ARCH_AARCH64: u32 = 0xc000_00b7;

const BPF_LD: u16 = 0x00;
const BPF_W: u16 = 0x00;
const BPF_ABS: u16 = 0x20;
const BPF_ALU: u16 = 0x04;
const BPF_AND: u16 = 0x50;
const BPF_JMP: u16 = 0x05;
const BPF_JEQ: u16 = 0x10;
const BPF_JSET: u16 = 0x40;
const BPF_K: u16 = 0x00;
const BPF_RET: u16 = 0x06;

const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const EPERM_VAL: u32 = 1;
const X32_SYSCALL_BIT: u32 = 0x4000_0000;

const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;
const OFFSET_ARG0: u32 = 16;
const OFFSET_ARG1: u32 = 24;

const AF_UNIX: u32 = 1;
const SOCK_STREAM: u32 = 1;
const SOCK_SEQPACKET: u32 = 5;
const SOCK_NONBLOCK: u32 = 0x800;
const SOCK_CLOEXEC: u32 = 0x80000;
const SOCK_TYPE_MASK: u32 = !(SOCK_NONBLOCK | SOCK_CLOEXEC);

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SockFilter {
    pub code: u16,
    pub jt: u8,
    pub jf: u8,
    pub k: u32,
}

const fn stmt(code: u16, k: u32) -> SockFilter {
    SockFilter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}

const fn jump(code: u16, k: u32, jt: u8, jf: u8) -> SockFilter {
    SockFilter { code, jt, jf, k }
}

/// Build a pure classic BPF filter program for `AUDIT_ARCH_X86_64` or `AUDIT_ARCH_AARCH64`.
///
/// Unconditionally denies `socket()` for all address families (preventing `AF_UNIX`, `AF_VSOCK`,
/// `AF_INET*`, `AF_NETLINK`, `AF_PACKET`, and future families) and restricts `socketpair()` to
/// anonymous `AF_UNIX` + `SOCK_STREAM` (masking `SOCK_NONBLOCK | SOCK_CLOEXEC`) so `SOCK_DGRAM`
/// socketpairs cannot `sendto()`/`sendmsg()` host Unix sockets.
pub(super) fn build_seccomp_filter(arch: u32) -> Result<Vec<SockFilter>, &'static str> {
    let (socketpair_nr, denied_nrs): (u32, &[u32]) = match arch {
        AUDIT_ARCH_X86_64 => (
            53,
            &[
                101, 165, 166, 155, 161, 308, 272, 175, 313, 176, 246, 169, 167, 168, 321, 323,
                425, 298, 248, 249, 250, 41,
            ],
        ),
        AUDIT_ARCH_AARCH64 => (
            199,
            &[
                117, 40, 39, 41, 51, 268, 97, 105, 273, 106, 104, 142, 224, 225, 280, 282, 425,
                241, 217, 218, 219, 198,
            ],
        ),
        _ => return Err("unsupported AUDIT_ARCH for seccomp-BPF filter"),
    };
    let mut prog = Vec::with_capacity(denied_nrs.len() + 15);
    // Fail closed if seccomp_data.arch does not match expected architecture.
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARCH));
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, arch, 1, 0));
    prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS));
    // Load syscall number and reject x86_64 x32 ABI syscalls (bit 30 set).
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_NR));
    if arch == AUDIT_ARCH_X86_64 {
        prog.push(jump(BPF_JMP | BPF_JSET | BPF_K, X32_SYSCALL_BIT, 0, 1));
        prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS));
    }
    // Check denied privilege/escape syscalls, including all `socket()` address families.
    let total = denied_nrs.len();
    for (idx, &nr) in denied_nrs.iter().enumerate() {
        let jt = u8::try_from(total + 8 - idx).unwrap_or(u8::MAX);
        prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, nr, jt, 0));
    }
    // Allow socketpair() only for AF_UNIX + SOCK_STREAM or SOCK_SEQPACKET
    // (ignoring SOCK_NONBLOCK | SOCK_CLOEXEC). Both are connection-oriented and cannot
    // `sendto()`/`sendmsg()` host pathname sockets, unlike SOCK_DGRAM.
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, socketpair_nr, 1, 0));
    prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARG0));
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, AF_UNIX, 0, 5));
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARG1));
    prog.push(stmt(BPF_ALU | BPF_AND | BPF_K, SOCK_TYPE_MASK));
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, SOCK_STREAM, 1, 0));
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, SOCK_SEQPACKET, 0, 1));
    prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
    prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EPERM_VAL));
    Ok(prog)
}

#[cfg(target_os = "linux")]
pub(super) fn host_audit_arch() -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        AUDIT_ARCH_X86_64
    }
    #[cfg(target_arch = "aarch64")]
    {
        AUDIT_ARCH_AARCH64
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        0
    }
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

#[cfg(target_os = "linux")]
pub(super) fn apply_seccomp(prog: &[SockFilter]) -> Result<(), i32> {
    let fprog = SockFprog {
        len: u16::try_from(prog.len()).map_err(|_| libc::E2BIG)?,
        filter: prog.as_ptr(),
    };
    // SAFETY: fprog points to a valid pre-built classic BPF program living past prctl return;
    // NO_NEW_PRIVS is already set by apply_pre_exec.
    super::check_syscall(
        libc::c_long::from(unsafe {
            libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &fprog as *const SockFprog,
                0,
                0,
            )
        }),
        libc::EINVAL,
    )
}

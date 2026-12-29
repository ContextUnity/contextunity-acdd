//! Architecture-checked classic seccomp-BPF filter denying escape and network syscalls.

pub(super) const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
pub(super) const AUDIT_ARCH_AARCH64: u32 = 0xc000_00b7;

const BPF_LD: u16 = 0x00;
const BPF_W: u16 = 0x00;
const BPF_ABS: u16 = 0x20;
const BPF_JMP: u16 = 0x05;
const BPF_JEQ: u16 = 0x10;
const BPF_K: u16 = 0x00;
const BPF_RET: u16 = 0x06;

const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const EPERM_VAL: u32 = 1;

const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;
const OFFSET_ARG0: u32 = 16;

const AF_INET: u32 = 2;
const AF_INET6: u32 = 10;
const AF_NETLINK: u32 = 16;
const AF_PACKET: u32 = 17;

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
pub(super) fn build_seccomp_filter(arch: u32) -> Result<Vec<SockFilter>, &'static str> {
    let (socket_nr, denied_nrs): (u32, &[u32]) = match arch {
        AUDIT_ARCH_X86_64 => (
            41,
            &[
                101, 165, 166, 155, 161, 308, 272, 175, 313, 176, 246, 169, 167, 168, 321, 323,
                425, 298, 248, 249, 250,
            ],
        ),
        AUDIT_ARCH_AARCH64 => (
            198,
            &[
                117, 40, 39, 41, 51, 268, 97, 105, 273, 106, 104, 142, 224, 225, 280, 282, 425,
                241, 217, 218, 219,
            ],
        ),
        _ => return Err("unsupported AUDIT_ARCH for seccomp-BPF filter"),
    };
    let mut prog = Vec::with_capacity(denied_nrs.len() + 12);
    // Fail closed if seccomp_data.arch does not match expected architecture.
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARCH));
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, arch, 1, 0));
    prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS));
    // Check denied privilege/escape syscalls.
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_NR));
    let total = denied_nrs.len();
    for (idx, &nr) in denied_nrs.iter().enumerate() {
        let jt = u8::try_from(total + 7 - idx).unwrap_or(u8::MAX);
        prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, nr, jt, 0));
    }
    // Check socket() domain against IPv4/IPv6/Netlink/Packet (net: none).
    prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, socket_nr, 1, 0));
    prog.push(stmt(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
    prog.push(stmt(BPF_LD | BPF_W | BPF_ABS, OFFSET_ARG0));
    for (i, &dom) in [AF_INET, AF_INET6, AF_NETLINK, AF_PACKET]
        .iter()
        .enumerate()
    {
        let jt = u8::try_from(4 - i).unwrap_or(0);
        prog.push(jump(BPF_JMP | BPF_JEQ | BPF_K, dom, jt, 0));
    }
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

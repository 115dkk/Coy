//! The calls that the process may no longer make to the system. Each is refused with an error, as if the person had no right to it: a library that
//! tries one goes on without.
//!
//! It is a list of what is refused and not of what is allowed. The engine is made of libraries that each system brings in its own version (the C
//! library, Mesa, LLVM), and a list of what they call would be wrong on the next one. Calls that are newer than this list do not exist for the
//! process. A library knows what to do without them, since most kernels have none.
use libc::{c_int, c_long, sock_filter};

use super::failed;
use crate::Unfenced;

/// Programs, and other processes of the person's: their memory, their files, their end.
const OTHERS: &[c_long] = &[
    libc::SYS_execve,
    libc::SYS_execveat,
    libc::SYS_ptrace,
    libc::SYS_process_vm_readv,
    libc::SYS_process_vm_writev,
    libc::SYS_process_madvise,
    libc::SYS_process_mrelease,
    libc::SYS_kcmp,
    libc::SYS_pidfd_open,
    libc::SYS_pidfd_getfd,
    libc::SYS_pidfd_send_signal,
    // By the number of a thread alone, which may be anybody's. `tgkill` names the process too.
    libc::SYS_tkill,
    libc::SYS_move_pages,
    libc::SYS_migrate_pages,
    // To leave the group in which the core ends it.
    libc::SYS_setpgid,
    libc::SYS_setsid,
    // Memory, messages and keys that programs of one person share by a number or a name. No rule for files covers them.
    libc::SYS_shmget,
    libc::SYS_shmat,
    libc::SYS_shmctl,
    libc::SYS_semget,
    libc::SYS_semop,
    libc::SYS_semtimedop,
    libc::SYS_semctl,
    libc::SYS_msgget,
    libc::SYS_msgsnd,
    libc::SYS_msgrcv,
    libc::SYS_msgctl,
    libc::SYS_mq_open,
    libc::SYS_mq_unlink,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_keyctl,
];

/// What Landlock leaves open for every file of the person's: who may read it, whose it is, its times, and to hear when it changes. Its length is on
/// the list for the kernels before 6.2.
const FILES: &[c_long] = &[
    libc::SYS_fchmod,
    libc::SYS_fchmodat,
    libc::SYS_fchmodat2,
    libc::SYS_fchown,
    libc::SYS_fchownat,
    libc::SYS_utimensat,
    libc::SYS_truncate,
    libc::SYS_setxattr,
    libc::SYS_lsetxattr,
    libc::SYS_fsetxattr,
    libc::SYS_removexattr,
    libc::SYS_lremovexattr,
    libc::SYS_fremovexattr,
    libc::SYS_inotify_init1,
    libc::SYS_inotify_add_watch,
    libc::SYS_fanotify_init,
    libc::SYS_fanotify_mark,
    libc::SYS_name_to_handle_at,
    libc::SYS_open_by_handle_at,
    libc::SYS_mknodat,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_chmod,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_chown,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_lchown,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_utime,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_utimes,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_futimesat,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_inotify_init,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_mknod,
];

/// Other rights than it has, and parts of the kernel that a page has no use for and that have been a way into it.
const SYSTEM: &[c_long] = &[
    libc::SYS_unshare,
    libc::SYS_setns,
    libc::SYS_mount,
    libc::SYS_umount2,
    libc::SYS_pivot_root,
    libc::SYS_chroot,
    libc::SYS_open_tree,
    libc::SYS_move_mount,
    libc::SYS_fsopen,
    libc::SYS_fsconfig,
    libc::SYS_fsmount,
    libc::SYS_fspick,
    libc::SYS_mount_setattr,
    // It opens files and makes sockets, and no filter sees it.
    libc::SYS_io_uring_setup,
    libc::SYS_io_uring_enter,
    libc::SYS_io_uring_register,
    libc::SYS_bpf,
    libc::SYS_perf_event_open,
    libc::SYS_userfaultfd,
    libc::SYS_seccomp,
    libc::SYS_landlock_create_ruleset,
    libc::SYS_landlock_add_rule,
    libc::SYS_landlock_restrict_self,
    libc::SYS_personality,
    libc::SYS_syslog,
    libc::SYS_acct,
    libc::SYS_quotactl,
    libc::SYS_quotactl_fd,
    libc::SYS_swapon,
    libc::SYS_swapoff,
    libc::SYS_reboot,
    libc::SYS_kexec_load,
    libc::SYS_kexec_file_load,
    libc::SYS_init_module,
    libc::SYS_finit_module,
    libc::SYS_delete_module,
    libc::SYS_sethostname,
    libc::SYS_setdomainname,
    libc::SYS_settimeofday,
    libc::SYS_clock_settime,
    libc::SYS_clock_adjtime,
    libc::SYS_adjtimex,
    libc::SYS_vhangup,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_iopl,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_ioperm,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_modify_ldt,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_fork,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_vfork,
];

/// They take what counts from the memory of the process, where a filter cannot look. The C library asks for them first and has the older ones that
/// take numbers for a kernel without them.
const UNSEEN: &[c_long] = &[libc::SYS_clone3, libc::SYS_openat2];

/// The last call that this list was made with. The numbers are the same on every processor from 424 on.
const LAST: c_long = libc::SYS_mseal;

/// What a file or a stream is asked besides reading and writing: whether it waits, how much there is, whether the next program gets it, and whether
/// it is a terminal. Everything else that a call `ioctl` can do is for some driver.
const ASKED: &[u32] = &[
    libc::FIONBIO as u32,
    libc::FIONREAD as u32,
    libc::FIOCLEX as u32,
    libc::FIONCLEX as u32,
    libc::TCGETS as u32,
    libc::TCGETS2 as u32,
    libc::TIOCGWINSZ as u32,
];

/// Of the system's `fcntl.h`, which `libc` has in part.
const F_SETSIG: c_int = 10;
const F_SETOWN_EX: c_int = 15;

#[cfg(target_arch = "x86_64")]
const HERE: u32 = 0xc000_003e; // AUDIT_ARCH_X86_64
#[cfg(target_arch = "aarch64")]
const HERE: u32 = 0xc000_00b7; // AUDIT_ARCH_AARCH64

/// The parts of `struct seccomp_data` that the filter reads.
const NUMBER: u32 = 0;
const PROCESSOR: u32 = 4;
/// The lower half of an argument, on a processor that has it first. All that is looked at here is an `int` or a flag in that half.
const fn argument(at: u32) -> u32 {
    16 + 8 * at
}

const LOAD: u32 = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
const EQUAL: u32 = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
const OVER: u32 = libc::BPF_JMP | libc::BPF_JGT | libc::BPF_K;
const ANY_BIT: u32 = libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K;
const KEEP_BITS: u32 = libc::BPF_ALU | libc::BPF_AND | libc::BPF_K;
const ANSWER: u32 = libc::BPF_RET | libc::BPF_K;

const ALLOW: u32 = libc::SECCOMP_RET_ALLOW;
const fn refuse(error: c_int) -> u32 {
    libc::SECCOMP_RET_ERRNO | error as u32
}

/// The filter as it grows. Every piece of it ends with an answer or goes on behind itself, so no jump is longer than its piece.
struct Program(Vec<sock_filter>);

impl Program {
    fn step(&mut self, code: u32, k: u32, yes: u8, no: u8) {
        self.0.push(sock_filter { code: code as u16, jt: yes, jf: no, k });
    }

    fn answer(&mut self, answer: u32) {
        self.step(ANSWER, answer, 0, 0);
    }

    fn load(&mut self, from: u32) {
        self.step(LOAD, from, 0, 0);
    }

    fn refuse_all(&mut self, calls: &[c_long], error: c_int) {
        for &call in calls {
            self.step(EQUAL, call as u32, 0, 1);
            self.answer(refuse(error));
        }
    }

    /// What is decided by its arguments. `judge` ends with an answer whatever they are.
    fn judge(&mut self, call: c_long, judge: impl FnOnce(&mut Self)) {
        let mut part = Self(Vec::new());
        judge(&mut part);
        debug_assert!(part.0.last().is_some_and(|last| u32::from(last.code) == ANSWER));
        self.step(EQUAL, call as u32, 0, part.0.len().try_into().expect("a judgement is short"));
        self.0.append(&mut part.0);
    }

    /// Goes on if the argument is one of these, and refuses if not.
    fn one_of(&mut self, at: u32, bits: u32, wanted: &[u32], error: c_int) {
        self.load(argument(at));
        if bits != u32::MAX {
            self.step(KEEP_BITS, bits, 0, 0);
        }
        for (n, &value) in wanted.iter().enumerate() {
            // Over the others and the refusal.
            self.step(EQUAL, value, (wanted.len() - n) as u8, 0);
        }
        self.answer(refuse(error));
    }
}

/// `around`: the one program that this process becomes may be started, and start itself.
fn program(process: u32, around: bool, child: bool, scoped_kill: bool) -> Program {
    let mut all = Program(Vec::new());
    all.load(PROCESSOR);
    // The calls of 32-bit programs have other numbers, and a 64-bit one can make them too.
    all.step(EQUAL, HERE, 1, 0);
    all.answer(refuse(libc::ENOSYS));
    all.load(NUMBER);
    all.step(OVER, LAST as u32, 0, 1);
    all.answer(refuse(libc::ENOSYS));
    all.refuse_all(UNSEEN, libc::ENOSYS);
    let started = [libc::SYS_execve];
    all.refuse_all(&OTHERS.iter().copied().filter(|call| !(around && started.contains(call))).collect::<Vec<_>>(), libc::EPERM);
    all.refuse_all(FILES, libc::EPERM);
    if child {
        // Gecko installs its own second filter in each process. Process groups stay closed even to those it starts.
        let allowed = [
            libc::SYS_seccomp,
            #[cfg(target_arch = "x86_64")]
            libc::SYS_fork,
            #[cfg(target_arch = "x86_64")]
            libc::SYS_vfork,
        ];
        all.refuse_all(&SYSTEM.iter().copied().filter(|call| !allowed.contains(call)).collect::<Vec<_>>(), libc::EPERM);
        all.refuse_all(&[libc::SYS_bind, libc::SYS_listen], libc::EPERM);
    } else {
        all.refuse_all(SYSTEM, libc::EPERM);
    }

    // The internet, by the two protocols that it is made of. Nothing else, and that is the point: a socket with a name leads to the session's
    // bus, which starts programs for whoever asks, to the display and to every service of the person's.
    all.judge(libc::SYS_socket, |one| {
        one.one_of(0, u32::MAX, &[libc::AF_INET as u32, libc::AF_INET6 as u32], libc::EAFNOSUPPORT);
        if child {
            one.one_of(1, 0xf, &[libc::SOCK_STREAM as u32], libc::EPERM);
            one.one_of(2, u32::MAX, &[0, libc::IPPROTO_TCP as u32], libc::EPERM);
            one.answer(ALLOW);
            return;
        }
        // The bits above are flags.
        one.one_of(1, 0xf, &[libc::SOCK_STREAM as u32, libc::SOCK_DGRAM as u32], libc::EPERM);
        one.one_of(2, u32::MAX, &[0, libc::IPPROTO_TCP as u32, libc::IPPROTO_UDP as u32], libc::EPERM);
        one.answer(ALLOW);
    });
    // Two ends that know each other, with which Servo's threads speak. Not of the kind that can still be pointed at a name.
    all.judge(libc::SYS_socketpair, |one| {
        one.one_of(1, 0xf, &[libc::SOCK_STREAM as u32, libc::SOCK_SEQPACKET as u32], libc::EPERM);
        one.answer(ALLOW);
    });
    // Threads, and no process: one would go on when the engine has ended.
    if !around {
        all.judge(libc::SYS_clone, |one| {
            one.load(argument(0));
            one.step(ANY_BIT, libc::CLONE_THREAD as u32, 1, 0);
            one.answer(refuse(libc::EPERM));
            one.answer(ALLOW);
        });
    }
    // To itself, as when it panics.
    for call in [libc::SYS_kill, libc::SYS_tgkill, libc::SYS_rt_sigqueueinfo, libc::SYS_rt_tgsigqueueinfo] {
        // Gecko ends a hung page with kill. Landlock keeps it within this start alone.
        if call == libc::SYS_kill && scoped_kill {
            continue;
        }
        all.judge(call, |one| {
            one.one_of(0, u32::MAX, &[process], libc::EPERM);
            one.answer(ALLOW);
        });
    }
    // The other way to send one: a file can be told whom to tell that there is something to read, and with which signal.
    all.judge(libc::SYS_fcntl, |one| {
        one.load(argument(1));
        for asked in [libc::F_SETOWN, F_SETOWN_EX, F_SETSIG] {
            one.step(EQUAL, asked as u32, 0, 1);
            one.answer(refuse(libc::EPERM));
        }
        one.answer(ALLOW);
    });
    all.judge(libc::SYS_prlimit64, |one| {
        one.one_of(0, u32::MAX, &[0, process], libc::EPERM);
        one.answer(ALLOW);
    });
    all.judge(libc::SYS_ioctl, |one| {
        one.one_of(1, u32::MAX, ASKED, libc::ENOTTY);
        one.answer(ALLOW);
    });
    // Room for a file, at its end or in it. The other ways take parts out of it, and with them the length that a desktop counts on which has the
    // frames in its memory. Landlock does not see that.
    all.judge(libc::SYS_fallocate, |one| {
        one.one_of(1, u32::MAX, &[0, libc::FALLOC_FL_KEEP_SIZE as u32], libc::EOPNOTSUPP);
        one.answer(ALLOW);
    });
    // A file that is opened to be read can be emptied by that. Landlock sees it from its third version on.
    let emptied = (libc::O_TRUNC | libc::O_ACCMODE) as u32;
    let mut opens = vec![(libc::SYS_openat, 2)];
    #[cfg(target_arch = "x86_64")]
    opens.push((libc::SYS_open, 1));
    for (call, flags) in opens {
        all.judge(call, |one| {
            one.load(argument(flags));
            one.step(KEEP_BITS, emptied, 0, 0);
            one.step(EQUAL, (libc::O_TRUNC | libc::O_RDONLY) as u32, 0, 1);
            one.answer(refuse(libc::EPERM));
            one.answer(ALLOW);
        });
    }
    // The core has asked the system to end it with the core.
    all.judge(libc::SYS_prctl, |one| {
        one.load(argument(0));
        one.step(EQUAL, libc::PR_SET_PDEATHSIG as u32, 0, 1);
        one.answer(refuse(libc::EPERM));
        one.answer(ALLOW);
    });
    all.answer(ALLOW);
    all
}

pub fn is_there() -> Result<(), Unfenced> {
    let action = libc::SECCOMP_RET_ERRNO;
    // SAFETY: the call reads the one number that it is pointed to.
    let there = unsafe { libc::syscall(libc::SYS_seccomp, libc::SECCOMP_GET_ACTION_AVAIL, 0, &raw const action) };
    if there == 0 { Ok(()) } else { Err(failed("this kernel has no filter for system calls")) }
}

/// For every thread there is and those to come.
pub fn enter(around: bool, child: bool, scoped_kill: bool) -> Result<(), Unfenced> {
    let mut steps = program(std::process::id(), around, child, scoped_kill).0;
    let filter = libc::sock_fprog { len: steps.len().try_into().expect("the filter is shorter than the system's longest"), filter: steps.as_mut_ptr() };
    // SAFETY: the filter points to its steps, which live until the call has copied them. That the process takes no new rights from a program it
    // starts, which the call asks for, was set before with Landlock.
    let entered = unsafe { libc::syscall(libc::SYS_seccomp, libc::SECCOMP_SET_MODE_FILTER, libc::SECCOMP_FILTER_FLAG_TSYNC, &raw const filter) };
    match entered {
        0 => Ok(()),
        thread if thread > 0 => Err(Unfenced(format!("the filter for system calls does not reach the thread {thread}"))),
        _ => Err(failed("the system does not take the filter for system calls")),
    }
}

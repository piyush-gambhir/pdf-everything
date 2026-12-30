//! Limits on a worker process, set by the process itself before it sees a document.
//!
//! What a system cannot do is not passed over: [`lock`] says what holds, and [`Policy`] decides
//! whether that is enough to work. It is reported at the start and by the health checks.

use serde::{Deserialize, Serialize};

/// What must hold before a worker takes a document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    /// The filter of system calls and the limits on memory and processor time. The filter alone
    /// refuses to open files, connections and programs. Landlock, which refuses the same a second
    /// time, may be missing: older systems and gVisor have none.
    #[default]
    Required,
    /// For AWS Lambda, which refuses the filter: its place is taken by limits of zero on open
    /// files, new processes and written files, each checked after it is set. What they do not
    /// stop: signals to other processes of the same user, and reading their memory. On Lambda
    /// that is the function itself, in a virtual machine that serves one caller's account.
    Limits,
    /// Whatever the system has. For work on this program on other systems than Linux.
    Available,
}

/// How far the system enforces a rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hold {
    Enforced,
    /// Some of it: the kernel is older than the rules.
    Partly,
    #[default]
    Missing,
}

impl From<bool> for Hold {
    fn from(holds: bool) -> Self {
        if holds { Self::Enforced } else { Self::Missing }
    }
}

/// The protections around a worker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Protection {
    /// seccomp: only the calls that a process needs to compute.
    pub system_calls: Hold,
    /// Landlock: no files, no network, no signals to others.
    pub landlock: Hold,
    pub memory_limit: Hold,
    pub cpu_limit: Hold,
    /// Nothing can be opened, neither files nor connections, no process started and no file
    /// written. For root, who may start processes regardless, partly.
    pub nothing_new: Hold,
    /// It ends when the process that started it does.
    pub ends_with_parent: Hold,
}

impl Protection {
    pub fn meets(&self, policy: Policy) -> bool {
        let base = self.memory_limit == Hold::Enforced && self.cpu_limit == Hold::Enforced;
        match policy {
            Policy::Required => {
                base && self.system_calls == Hold::Enforced && self.nothing_new != Hold::Missing
            }
            Policy::Limits => base && self.nothing_new == Hold::Enforced,
            Policy::Available => true,
        }
    }
}

/// What a worker may use, and how it works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// In bytes, for all that it holds.
    pub memory: u64,
    /// Of processor time, in seconds. The pool measures the time that passes; this holds also
    /// when the pool cannot act.
    pub cpu_seconds: u64,
}

/// Whether a worker starts threads. They need a few more system calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threads {
    One,
    /// Address space that is reserved for their stacks and not used does not count as memory.
    Several {
        reserved: u64,
    },
}

#[cfg(target_os = "linux")]
pub use linux::{hide, limit, lock};

#[cfg(not(target_os = "linux"))]
pub fn hide() {}

#[cfg(not(target_os = "linux"))]
pub fn limit(_: Limits, _: Threads, _: Option<u32>) -> std::io::Result<Protection> {
    Ok(Protection::default())
}

#[cfg(not(target_os = "linux"))]
pub fn lock(protection: Protection, _: Threads) -> Protection {
    protection
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;

    use landlock::{ABI, Access, AccessFs, AccessNet, Ruleset, RulesetAttr, RulesetStatus, Scope};
    use rustix::process::{
        DumpableBehavior, Resource, Rlimit, Signal, geteuid, getppid, getrlimit,
        set_dumpable_behavior, set_parent_process_death_signal, setrlimit,
    };
    use rustix::thread::{CpuSet, sched_getcpu, sched_setaffinity};
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule, TargetArch,
    };

    use super::{Hold, Limits, Protection, Threads};

    /// Keeps other processes of the same user from reading the memory and the environment of this
    /// one, which hold tokens.
    pub fn hide() {
        // Kernels before 6.4 say how large a page is only in a file that is closed from here on.
        // What is asked now is remembered.
        let _ = rustix::param::page_size();
        if let Err(error) = set_dumpable_behavior(DumpableBehavior::NotDumpable) {
            eprintln!("pdf-everything: other processes may read this one ({error})");
        }
    }

    const NOTHING: Rlimit = Rlimit {
        current: Some(0),
        maximum: Some(0),
    };

    fn set(resource: Resource, most: u64) -> bool {
        let limit = Rlimit {
            current: Some(most),
            maximum: Some(most),
        };
        setrlimit(resource, limit).is_ok()
    }

    /// Caps memory and processor time, leaves no memory image behind, and ties the process to
    /// `parent`. The system takes a worker first when memory runs out.
    pub fn limit(
        limits: Limits,
        threads: Threads,
        parent: Option<u32>,
    ) -> std::io::Result<Protection> {
        let ends_with_parent = set_parent_process_death_signal(Some(Signal::KILL)).is_ok();
        let now = getppid().map(|parent| parent.as_raw_nonzero().get() as u32);
        if parent.is_some() && parent != now {
            return Err(std::io::Error::other("the parent process has ended"));
        }
        let reserved = match threads {
            Threads::One => 0,
            Threads::Several { reserved } => reserved,
        };
        let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
        let memory = set(Resource::Data, limits.memory.saturating_add(reserved));
        Ok(Protection {
            memory_limit: (memory && set(Resource::Core, 0)).into(),
            cpu_limit: set(Resource::Cpu, limits.cpu_seconds).into(),
            ends_with_parent: ends_with_parent.into(),
            ..Protection::default()
        })
    }

    /// Takes files, the network and other programs away. What is open stays open. In this order:
    /// Landlock opens a file for itself, and the filter allows no further limits.
    pub fn lock(mut protection: Protection, threads: Threads) -> Protection {
        protection.landlock = files().unwrap_or(Hold::Missing);
        protection.nothing_new = nothing_new();
        protection.system_calls = calls(threads).is_ok().into();
        // A library that asks how many processors there are, and starts a thread for each, breaks
        // when it cannot. The filter hides them. Without it there is only the one it runs on.
        if threads == Threads::One && protection.system_calls == Hold::Missing {
            let mut one = CpuSet::new();
            one.set(sched_getcpu());
            let _ = sched_setaffinity(None, &one);
        }
        protection
    }

    fn nothing_new() -> Hold {
        let set = [Resource::Nofile, Resource::Nproc, Resource::Fsize]
            .into_iter()
            .all(|resource| set(resource, 0) && getrlimit(resource) == NOTHING);
        // Does it hold? The system may take a limit and not apply it.
        let file =
            std::fs::File::open("/proc/self/exe").is_err() && std::fs::File::open("/").is_err();
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").is_err()
            && std::os::unix::net::UnixDatagram::unbound().is_err();
        if !(set && file && socket) {
            Hold::Missing
        } else if geteuid().is_root() {
            Hold::Partly
        } else {
            Hold::Enforced
        }
    }

    fn files() -> Result<Hold, landlock::RulesetError> {
        const NEWEST: ABI = ABI::V6;
        let status = Ruleset::default()
            .handle_access(AccessFs::from_all(NEWEST))?
            .handle_access(AccessNet::from_all(NEWEST))?
            .scope(Scope::from_all(NEWEST))?
            .create()?
            .restrict_self()?;
        Ok(match status.ruleset {
            RulesetStatus::FullyEnforced => Hold::Enforced,
            RulesetStatus::PartiallyEnforced => Hold::Partly,
            RulesetStatus::NotEnforced => Hold::Missing,
        })
    }

    /// The few calls that a process needs to compute, and to read and write what it has open.
    const ALLOWED: [i64; 24] = [
        libc::SYS_read,
        libc::SYS_readv,
        libc::SYS_write,
        libc::SYS_writev,
        libc::SYS_pread64,
        libc::SYS_lseek,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_futex,
        libc::SYS_getrandom,
        libc::SYS_clock_gettime,
        libc::SYS_sched_yield,
        libc::SYS_getpid,
        libc::SYS_gettid,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];
    const ALLOWED_WITH_THREADS: [i64; 5] = [
        libc::SYS_set_robust_list,
        libc::SYS_set_tid_address,
        libc::SYS_sched_getaffinity,
        libc::SYS_clock_nanosleep,
        libc::SYS_nanosleep,
    ];

    /// Allows a call when the bits `mask` of an argument have a value.
    fn when(argument: u8, mask: u64, value: u64) -> Result<SeccompRule, seccompiler::Error> {
        Ok(SeccompRule::new(vec![SeccompCondition::new(
            argument,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::MaskedEq(mask),
            value,
        )?])?)
    }

    fn calls(threads: Threads) -> Result<(), seccompiler::Error> {
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
            ALLOWED.iter().map(|call| (*call, Vec::new())).collect();
        // Memory, but none that holds a program.
        let program = libc::PROT_EXEC as u64;
        rules.insert(libc::SYS_mmap, vec![when(2, program, 0)?]);
        rules.insert(libc::SYS_mprotect, vec![when(2, program, 0)?]);
        if let Threads::Several { .. } = threads {
            rules.extend(ALLOWED_WITH_THREADS.iter().map(|call| (*call, Vec::new())));
            // `clone` starts threads and processes: only the former.
            let thread = libc::CLONE_THREAD as u64;
            rules.insert(libc::SYS_clone, vec![when(0, thread, thread)?]);
            // The name of a thread.
            rules.insert(
                libc::SYS_prctl,
                vec![when(0, u64::from(u32::MAX), libc::PR_SET_NAME as u64)?],
            );
        }
        let filter: BpfProgram = SeccompFilter::new(
            rules,
            SeccompAction::Errno(libc::EPERM as u32),
            SeccompAction::Allow,
            TargetArch::try_from(std::env::consts::ARCH)?,
        )?
        .try_into()?;
        seccompiler::apply_filter_all_threads(&filter)
    }

    #[cfg(test)]
    mod tests {
        use std::fs::File;
        use std::io::Read;

        use super::{Threads, calls};

        /// What holds for both kinds. On a thread of its own, with which the sandbox stays... but
        /// the filter is for all threads, so each test is a process of its own (`tests/sandbox.rs`).
        /// The limits alone, as on a system that refuses the filter. In a process of its own, and
        /// not as root, for whom one of them does not count.
        #[test]
        fn limits_alone_take_the_same_away() {
            use std::os::unix::process::CommandExt;
            if std::env::var_os("LIMITS_TEST").is_none() {
                let mut again = std::process::Command::new("/proc/self/exe");
                again
                    .args([
                        "--exact",
                        "sandbox::linux::tests::limits_alone_take_the_same_away",
                    ])
                    .args(["--nocapture", "--test-threads", "1"])
                    .env("LIMITS_TEST", "1");
                if super::geteuid().is_root() {
                    again.uid(1000).gid(1000);
                }
                let done = again.output().unwrap();
                let said = String::from_utf8_lossy(&done.stderr);
                assert!(done.status.success(), "{said}");
                return;
            }
            let mut file = File::open("/proc/self/exe").unwrap();
            assert_eq!(super::nothing_new(), super::Hold::Enforced);
            assert!(File::open("/proc/self/exe").is_err());
            assert!(std::fs::write("/tmp/limits", "x").is_err());
            assert!(std::net::TcpStream::connect("127.0.0.1:9").is_err());
            assert!(std::process::Command::new("/bin/true").spawn().is_err());
            assert!(std::thread::Builder::new().spawn(|| 1).is_err());
            assert!(file.read(&mut [0; 4]).is_ok());
            assert_eq!(vec![1_u8; 32 << 20].len(), 32 << 20);
        }

        #[test]
        fn takes_files_network_and_programs_away() {
            if std::env::var_os("SANDBOX_TEST").is_none() {
                for threads in ["one", "several"] {
                    let status = std::process::Command::new(std::env::current_exe().unwrap())
                        .args([
                            "--exact",
                            "sandbox::linux::tests::takes_files_network_and_programs_away",
                        ])
                        .args(["--nocapture", "--test-threads", "1"])
                        .env("SANDBOX_TEST", threads)
                        .output()
                        .unwrap();
                    assert!(
                        status.status.success(),
                        "{}",
                        String::from_utf8_lossy(&status.stderr)
                    );
                }
                return;
            }
            let several = std::env::var_os("SANDBOX_TEST").is_some_and(|kind| kind == "several");
            let mut file = File::open("/proc/self/exe").unwrap();
            calls(if several {
                Threads::Several { reserved: 0 }
            } else {
                Threads::One
            })
            .unwrap();
            assert!(File::open("/proc/self/exe").is_err());
            assert!(std::fs::write("/tmp/sandbox", "x").is_err());
            assert!(std::net::UdpSocket::bind("127.0.0.1:0").is_err());
            assert!(std::process::Command::new("/bin/true").spawn().is_err());
            assert!(file.read(&mut [0; 4]).is_ok());
            assert_eq!(vec![1_u8; 32 << 20].len(), 32 << 20);
            assert_eq!(
                std::thread::Builder::new().spawn(|| 1).is_ok(),
                several,
                "threads"
            );
        }
    }
}

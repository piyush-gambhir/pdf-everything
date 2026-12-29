//! Limits on a worker process, set by the process itself before it sees a file. What a system does
//! not support is left out: AWS Lambda and gVisor have no Landlock.

#[cfg(target_os = "linux")]
pub use linux::{enter, limit};

#[cfg(not(target_os = "linux"))]
pub fn limit(_memory: u64) {}

#[cfg(not(target_os = "linux"))]
pub fn enter() {}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;

    use landlock::{ABI, Access, AccessFs, AccessNet, Ruleset, RulesetAttr, Scope};
    use rlimit::Resource;
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule, TargetArch,
    };

    /// Caps the memory of the process, and offers it first to a system that runs out.
    pub fn limit(memory: u64) {
        let _ = Resource::DATA.set(memory, memory);
        let _ = Resource::CORE.set(0, 0);
        let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    }

    /// Takes files, the network and other programs away from the process. What is open stays open.
    pub fn enter() {
        if let Err(error) = files() {
            eprintln!("pdf-tools: no Landlock ({error})");
        }
        if let Err(error) = calls() {
            eprintln!("pdf-tools: no seccomp ({error})");
        }
    }

    fn files() -> Result<(), landlock::RulesetError> {
        const NEWEST: ABI = ABI::V6;
        Ruleset::default()
            .handle_access(AccessFs::from_all(NEWEST))?
            .handle_access(AccessNet::from_all(NEWEST))?
            .scope(Scope::from_all(NEWEST))?
            .create()?
            .restrict_self()?;
        Ok(())
    }

    /// Leaves the few calls that a process of one thread needs to compute, and to read and write
    /// what it has open. All others fail.
    fn calls() -> Result<(), seccompiler::Error> {
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = [
            libc::SYS_read,
            libc::SYS_readv,
            libc::SYS_write,
            libc::SYS_writev,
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
        ]
        .into_iter()
        .map(|call| (call, Vec::new()))
        .collect();
        // Memory, but none that holds a program.
        let no_program = |argument| -> Result<Vec<SeccompRule>, seccompiler::Error> {
            Ok(vec![SeccompRule::new(vec![SeccompCondition::new(
                argument,
                SeccompCmpArgLen::Dword,
                SeccompCmpOp::MaskedEq(libc::PROT_EXEC as u64),
                0,
            )?])?])
        };
        rules.insert(libc::SYS_mmap, no_program(2)?);
        rules.insert(libc::SYS_mprotect, no_program(2)?);
        let filter: BpfProgram = SeccompFilter::new(
            rules,
            SeccompAction::Errno(libc::EPERM as u32),
            SeccompAction::Allow,
            TargetArch::try_from(std::env::consts::ARCH)?,
        )?
        .try_into()?;
        seccompiler::apply_filter(&filter)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn takes_files_network_and_programs_away() {
            // On a thread of its own: the sandbox stays with it.
            std::thread::spawn(|| {
                let file = std::fs::File::open("/proc/self/exe").unwrap();
                super::calls().unwrap();
                assert!(std::fs::File::open("/proc/self/exe").is_err());
                assert!(std::fs::write("/tmp/sandbox", "x").is_err());
                assert!(std::net::UdpSocket::bind("127.0.0.1:0").is_err());
                assert!(std::process::Command::new("/bin/true").spawn().is_err());
                assert!(std::io::Read::read(&mut &file, &mut [0; 4]).is_ok());
                assert_eq!(vec![1_u8; 32 << 20].len(), 32 << 20);
            })
            .join()
            .unwrap();
        }
    }
}

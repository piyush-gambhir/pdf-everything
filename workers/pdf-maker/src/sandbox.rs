//! Limits on a worker process, set by the process itself before it sees a document. The engine has
//! no network code and reads no files here; this holds should a bug in it be used against it.
//! What a system does not support is left out: AWS Lambda and gVisor have no Landlock.

#[cfg(target_os = "linux")]
pub use linux::{enter, limit};

#[cfg(not(target_os = "linux"))]
pub fn limit(_memory: Option<u64>) {}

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

    /// Address space that is reserved and not used: the stacks of the engine's threads (64 MiB
    /// each, one for each processor up to four) and what the allocator keeps for itself.
    const RESERVED: u64 = 512 << 20;

    /// Caps the memory of the process, and offers it first to a system that runs out.
    pub fn limit(memory: Option<u64>) {
        if let Some(memory) = memory {
            let most = memory.saturating_add(RESERVED);
            let _ = Resource::DATA.set(most, most);
        }
        let _ = Resource::CORE.set(0, 0);
        let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    }

    /// Takes files, the network and other programs away from the process.
    pub fn enter() {
        if let Err(error) = files() {
            eprintln!("pdf-maker: no Landlock ({error})");
        }
        if let Err(error) = calls() {
            eprintln!("pdf-maker: no seccomp ({error})");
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

    fn calls() -> Result<(), seccompiler::Error> {
        let arch = TargetArch::try_from(std::env::consts::ARCH)?;
        #[allow(unused_mut, reason = "x86-64 adds to it")]
        let mut refused = vec![
            libc::SYS_openat,
            libc::SYS_openat2,
            libc::SYS_open_by_handle_at,
            libc::SYS_unlinkat,
            libc::SYS_renameat2,
            libc::SYS_linkat,
            libc::SYS_symlinkat,
            libc::SYS_mkdirat,
            libc::SYS_mknodat,
            libc::SYS_fchmodat,
            libc::SYS_fchownat,
            libc::SYS_truncate,
            libc::SYS_socket,
            libc::SYS_socketpair,
            libc::SYS_connect,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_accept,
            libc::SYS_accept4,
            libc::SYS_sendto,
            libc::SYS_sendmsg,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_kill,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_pidfd_getfd,
            libc::SYS_pidfd_open,
            libc::SYS_io_uring_setup,
            libc::SYS_io_uring_enter,
            libc::SYS_io_uring_register,
            libc::SYS_bpf,
            libc::SYS_perf_event_open,
            libc::SYS_userfaultfd,
            libc::SYS_keyctl,
            libc::SYS_add_key,
            libc::SYS_request_key,
            libc::SYS_unshare,
            libc::SYS_setns,
            libc::SYS_mount,
            libc::SYS_umount2,
            libc::SYS_pivot_root,
            libc::SYS_chroot,
        ];
        #[cfg(target_arch = "x86_64")]
        refused.extend([
            libc::SYS_open,
            libc::SYS_creat,
            libc::SYS_unlink,
            libc::SYS_rename,
            libc::SYS_fork,
            libc::SYS_vfork,
        ]);
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
            refused.into_iter().map(|call| (call, Vec::new())).collect();
        // `clone` starts threads, which the engine uses, and processes, which it does not.
        rules.insert(
            libc::SYS_clone,
            vec![SeccompRule::new(vec![SeccompCondition::new(
                0,
                SeccompCmpArgLen::Qword,
                SeccompCmpOp::MaskedEq(libc::CLONE_THREAD as u64),
                0,
            )?])?],
        );
        let filter = |rules, answer| -> Result<BpfProgram, seccompiler::Error> {
            Ok(SeccompFilter::new(
                rules,
                SeccompAction::Allow,
                SeccompAction::Errno(answer),
                arch,
            )?
            .try_into()?)
        };
        let refuse = filter(rules, libc::EPERM as u32)?;
        // The flags of `clone3` cannot be read by a filter; without it `clone` is used.
        let clone3 = filter(
            BTreeMap::from([(libc::SYS_clone3, Vec::new())]),
            libc::ENOSYS as u32,
        )?;
        seccompiler::apply_filter_all_threads(&refuse)?;
        seccompiler::apply_filter_all_threads(&clone3)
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
                assert!(std::net::UdpSocket::bind("127.0.0.1:0").is_err());
                assert!(std::process::Command::new("/bin/true").spawn().is_err());
                assert_eq!(std::thread::spawn(|| 1).join().unwrap(), 1);
                assert!(file.metadata().is_ok());
            })
            .join()
            .unwrap();
        }
    }
}

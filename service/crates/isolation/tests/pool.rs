//! Limits, cancellation and the end of processes, with a worker that does as it is told.
//!
//! This program is both the test and the worker, so it has no test harness.

use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use isolation::data::{Data, Spool};
use isolation::pool::{Budget, Fault, Growth, Place, Places, Pool, Portion, Program};
use isolation::sandbox::{Policy, Threads};
use isolation::worker::{Message, serve};

const WORKER: &str = "test-worker";

/// What a worker is told to be before it takes a job.
const MANNER: &str = "MANNER";

fn work((): (), job: Message) -> io::Result<Message> {
    let text = String::from_utf8_lossy(&job.head).into_owned();
    let (what, number) = text.split_once(' ').unwrap_or((&text, "0"));
    let number: usize = number.parse().unwrap();
    let files = match what {
        "echo" => job.files,
        "make" => vec![vec![7; number]],
        "sleep" => {
            std::thread::sleep(Duration::from_millis(number as u64));
            Vec::new()
        }
        // Busy, so that only processor time counts.
        "spin" => loop {
            std::hint::black_box(number);
        },
        "crash" => std::process::exit(3),
        "abort" => std::process::abort(),
        "panic" => panic!("the name of a customer"),
        // Not what the allocator is asked for at once, but what is used in the end.
        "fill" => {
            let mut all: Vec<Vec<u8>> = Vec::new();
            for _ in 0..number {
                all.push(vec![1; 1 << 20]);
                std::thread::sleep(Duration::from_millis(2));
            }
            Vec::new()
        }
        _ => unreachable!(),
    };
    Ok(Message {
        head: format!("{}", std::process::id()).into_bytes(),
        files,
    })
}

fn program(limits: Program) -> Arc<Pool> {
    Pool::new(limits, places(1), Spool::in_memory())
}

fn limits() -> Program {
    Program {
        path: std::env::current_exe().unwrap(),
        argument: WORKER,
        environment: Vec::new(),
        policy: Policy::Required,
        time: Duration::from_secs(20),
        threads: 1,
        output: 8 << 20,
    }
}

const MEMORY: u64 = 200 << 20;

/// Each job has its share, and nothing more.
fn places(total: usize) -> Places {
    let portion = Portion {
        share: MEMORY,
        most: MEMORY,
        keep: 0,
    };
    Places::new(total, portion, &Budget::new(total as u64 * MEMORY))
}

fn place() -> Place {
    places(1).enter().unwrap()
}

async fn run(pool: &Arc<Pool>, job: &str, files: &[Data]) -> Result<(u32, Vec<Data>), Fault> {
    let time = Duration::from_secs(20);
    let reply = pool
        .run(place(), job.as_bytes(), files, time, |_| ())
        .await?;
    let id = String::from_utf8(reply.head).unwrap().parse().unwrap();
    Ok((id, reply.files))
}

/// The children of this process that are left, also those that ended and were not waited for.
fn children() -> usize {
    let me = std::process::id().to_string();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("stat")).ok())
        .filter(|stat| {
            let after = stat.rsplit(')').next().unwrap();
            after.split_whitespace().nth(1) == Some(&me)
        })
        .count()
}

async fn eventually(what: &str, check: impl Fn() -> bool) {
    let began = Instant::now();
    while !check() {
        assert!(began.elapsed() < Duration::from_secs(5), "{what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn every_job_has_a_process_of_its_own() {
    let pool = program(limits());
    let mut seen = Vec::new();
    for size in [0, 10, 3_000_000] {
        let file: Data = vec![1; size].into();
        let (id, files) = run(&pool, "echo", &[file.clone(), file]).await.unwrap();
        assert_eq!(files.len(), 2);
        assert!(files[1].read().unwrap() == vec![1; size]);
        assert!(!seen.contains(&id));
        seen.push(id);
    }
    let protection = pool.protection().unwrap();
    assert!(protection.meets(Policy::Required), "{protection:?}");
    println!("  {}", serde_json::to_string(&protection).unwrap());
}

async fn says_why_there_is_no_result() {
    let pool = program(limits());
    let fault = |job: &'static str| {
        let pool = Arc::clone(&pool);
        async move { run(&pool, job, &[]).await.unwrap_err() }
    };
    assert_eq!(fault("make 300000000").await, Fault::OutOfMemory);
    assert_eq!(fault("panic").await, Fault::Ended);
    assert_eq!(fault("crash").await, Fault::Ended);
    assert!(!pool.crashed());
    assert_eq!(fault("abort").await, Fault::Ended);
    assert!(pool.crashed());
    assert_eq!(fault("make 9000000").await, Fault::TooLarge);
    assert!(run(&pool, "make 8000000", &[]).await.is_ok());

    let missing = program(Program {
        path: "/nowhere".into(),
        ..limits()
    });
    assert!(matches!(
        run(&missing, "echo", &[]).await,
        Err(Fault::Start(_))
    ));
}

/// The limit of the system counts address space, with some to spare for stacks. What is really used
/// has no such margin.
async fn memory_in_use_has_a_limit_too() {
    let pool = program(Program {
        environment: vec![(MANNER, "room to spare".into())],
        ..limits()
    });
    assert!(run(&pool, "fill 100", &[]).await.is_ok());
    let result = run(&pool, "fill 400", &[]).await;
    assert_eq!(result.unwrap_err(), Fault::OutOfMemory);
}

/// A job can have more than its share, but all together never have more than there is.
async fn a_job_can_have_what_others_leave() {
    let budget = Budget::new(1000 << 20);
    let portion = Portion {
        share: 200 << 20,
        most: 800 << 20,
        keep: 200 << 20,
    };
    let places = Places::new(5, portion, &budget);
    let pool = Pool::new(limits(), places.clone(), Spool::in_memory());
    let large = places.enter().unwrap();
    let time = Duration::from_secs(20);
    let make = |place: Place| pool.run(place, b"fill 500", &[], time, |_| ());
    assert_eq!(make(large.clone()).await.unwrap_err(), Fault::OutOfMemory);
    assert_eq!(large.grow(), Growth::More);
    // One more of its kind and one of another still have their share.
    assert_eq!(large.memory(), 600 << 20);
    make(large.clone()).await.unwrap();
    let other = places.enter().unwrap();
    assert_eq!(large.grow(), Growth::Crowded);
    assert_eq!(other.grow(), Growth::Crowded);
    drop(other);
    assert_eq!(large.grow(), Growth::More);
    assert_eq!(large.memory(), 800 << 20);
    assert_eq!(large.grow(), Growth::Never);
    // Only what is kept for another kind is left.
    let other = places.enter().unwrap();
    assert!(places.enter().is_none());
    drop((large, other));
    let all: Vec<_> = (0..5).map(|_| places.enter().unwrap()).collect();
    assert_eq!(all.len(), 5);
}

/// Ready is a cheap question while there is work: nothing is started for it.
async fn asking_whether_it_is_ready_does_not_compete_with_work() {
    let places = self::places(1);
    let pool = Pool::new(limits(), places.clone(), Spool::in_memory());
    pool.ready().await.unwrap();
    let before = children();
    let work = {
        let (pool, place) = (Arc::clone(&pool), places.enter().unwrap());
        tokio::spawn(async move {
            let time = Duration::from_secs(20);
            pool.run(place, b"sleep 500", &[], time, |_| ()).await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    for _ in 0..50 {
        pool.ready().await.unwrap();
    }
    assert_eq!(children(), before);
    work.await.unwrap().unwrap();
}

/// The time of a job includes the start of its process, and the process is gone before the place
/// is free.
async fn time_includes_the_start_and_the_end() {
    for (manner, job) in [("", "sleep 60000"), ("slow start", "echo")] {
        let pool = program(Program {
            environment: vec![(MANNER, manner.into())],
            time: Duration::from_millis(300),
            ..limits()
        });
        let places = self::places(1);
        let place = places.enter().unwrap();
        eventually("they end", || children() == 0).await;
        let began = Instant::now();
        let time = Duration::from_secs(20);
        let result = pool.run(place, job.as_bytes(), &[], time, |_| ()).await;
        assert_eq!(result.unwrap_err(), Fault::TimedOut);
        assert!(began.elapsed() < Duration::from_secs(2), "{manner}");
        assert!(places.enter().is_some());
        assert_eq!(children(), 0, "{manner}: the process is left");
    }
}

async fn a_place_is_free_when_the_process_is_gone() {
    let pool = program(limits());
    let places = self::places(1);
    let before = children();
    let job = pool.run(
        places.enter().unwrap(),
        b"sleep 60000",
        &[],
        Duration::from_secs(20),
        |_| (),
    );
    let waited = tokio::time::timeout(Duration::from_millis(300), job).await;
    assert!(waited.is_err());
    // Nobody waits for the job any more. Until its process is gone the place is taken.
    let taken = places.enter().is_none();
    assert!(taken || children() == before);
    eventually("the place stays taken", || places.enter().is_some()).await;
}

/// Also when the process that listens can do nothing about it.
async fn processor_time_has_a_limit_of_its_own() {
    let settings = isolation::worker::Settings {
        memory: MEMORY,
        most: MEMORY,
        cpu_seconds: 1,
        policy: Policy::Required,
        parent: std::process::id(),
    };
    let mut worker = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(WORKER)
        .env(
            isolation::worker::SETTINGS,
            serde_json::to_string(&settings).unwrap(),
        )
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    input
        .write_all(b"\x00\x00\x00\x00\x00\x00\x00\x04spin")
        .unwrap();
    let began = Instant::now();
    let status = worker.wait().unwrap();
    assert!(!status.success());
    assert!(began.elapsed() < Duration::from_secs(10));
}

async fn many_who_ask_start_one_worker() {
    let pool = program(Program {
        environment: vec![(MANNER, "slow start".into())],
        ..limits()
    });
    let before = children();
    let asked: Vec<_> = (0..50)
        .map(|_| {
            let pool = Arc::clone(&pool);
            tokio::spawn(async move { pool.prepare().await })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(children(), before + 1);
    for answer in asked {
        answer.await.unwrap().unwrap();
    }
    assert_eq!(children(), before + 1);
}

/// A worker that the system does not lock down takes no job.
async fn does_not_work_without_its_sandbox() {
    let pool = |policy| {
        program(Program {
            environment: vec![(MANNER, "unlocked".into())],
            policy,
            ..limits()
        })
    };
    let refused = pool(Policy::Required);
    let error = refused.prepare().await.unwrap_err().to_string();
    assert!(error.contains("cannot lock"), "{error}");
    assert!(refused.protection().is_err());
    let result = run(&refused, "echo", &[]).await;
    assert!(matches!(result, Err(Fault::Start(message)) if message.contains("cannot lock")));

    // On request it does, and says so.
    let reduced = pool(Policy::Available);
    assert!(run(&reduced, "echo", &[]).await.is_ok());
    assert!(!reduced.protection().unwrap().meets(Policy::Required));
}

/// The parent dies without a word: no worker stays behind.
async fn workers_end_with_their_parent() {
    let mut parent = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("parent")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    io::BufRead::read_line(
        &mut io::BufReader::new(parent.stdout.as_mut().unwrap()),
        &mut line,
    )
    .unwrap();
    let worker = line.trim().to_owned();
    let lives = || {
        std::fs::read_to_string(format!("/proc/{worker}/stat"))
            .is_ok_and(|stat| !stat.rsplit(')').next().unwrap().starts_with(" Z"))
    };
    assert!(lives());
    parent.kill().unwrap();
    parent.wait().unwrap();
    eventually("the worker lives on", || !lives()).await;
}

/// Starts a worker that is busy, says which it is, and waits to be killed.
async fn be_a_parent() {
    let pool = program(limits());
    tokio::spawn(async move { run(&pool, "sleep 60000", &[]).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let me = std::process::id().to_string();
    let worker = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("stat")).ok())
        .find(|stat| {
            let after = stat.rsplit(')').next().unwrap();
            after.split_whitespace().nth(1) == Some(&me)
        })
        .unwrap();
    println!("{}", worker.split(' ').next().unwrap());
    tokio::time::sleep(Duration::from_secs(60)).await;
}

fn be_a_worker() {
    let manner = std::env::var(MANNER).unwrap_or_default();
    let reserved = if manner == "room to spare" {
        1 << 30
    } else {
        0
    };
    let threads = Threads::Several { reserved };
    let open = |_: &_| {
        if manner == "slow start" {
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    };
    if manner == "unlocked" {
        isolation::worker::serve_unlocked(open, work).unwrap();
    } else {
        serve(threads, open, work).unwrap();
    }
}

fn block_on(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

macro_rules! tests {
    ($($name:ident),* $(,)?) => {
        $(
            println!("{}", stringify!($name));
            block_on(async {
                // Those of the test before.
                eventually("workers end", || children() == 0).await;
                $name().await;
            });
        )*
    };
}

fn main() {
    let argument = std::env::args().nth(1).unwrap_or_default();
    if argument == WORKER {
        return be_a_worker();
    }
    if argument == "parent" {
        return block_on(be_a_parent());
    }
    tests!(
        every_job_has_a_process_of_its_own,
        says_why_there_is_no_result,
        memory_in_use_has_a_limit_too,
        a_job_can_have_what_others_leave,
        asking_whether_it_is_ready_does_not_compete_with_work,
        time_includes_the_start_and_the_end,
        a_place_is_free_when_the_process_is_gone,
        processor_time_has_a_limit_of_its_own,
        many_who_ask_start_one_worker,
        does_not_work_without_its_sandbox,
        workers_end_with_their_parent,
    );
    println!("all passed");
}

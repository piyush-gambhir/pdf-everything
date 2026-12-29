//! Limits and cancellation, with the program as it is.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pdf_tools::error::Error;
use pdf_tools::operations::{Operation, Output, Paths};
use pdf_tools::pool::{Limits, Pool};
use serde_json::json;

const LIMITS: Limits = Limits {
    time: Duration::from_secs(30),
    memory: 512 << 20,
    output: 64 << 20,
};

fn pool(limits: Limits) -> Arc<Pool> {
    let paths = Paths {
        fonts: "/fonts".into(),
        pdfium: "/nowhere".into(),
    };
    Arc::new(Pool::new(
        env!("CARGO_BIN_EXE_pdf-tools").into(),
        paths,
        limits,
    ))
}

fn images() -> Operation {
    Operation::parse("images-to-pdf", &json!({}))
        .unwrap()
        .unwrap()
}

/// An SVG of so many pixels on each side.
fn picture(size: usize) -> bytes::Bytes {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='{size}' height='{size}'/>").into()
}

#[tokio::test]
async fn runs_operations_in_a_process() {
    let pool = pool(LIMITS);
    for _ in 0..3 {
        let output = pool.run(images(), vec![picture(20)]).await.unwrap();
        assert!(matches!(output, Output::Pdf(pdf) if pdf.starts_with(b"%PDF-")));
    }
    let refused = pool.run(images(), vec!["x".into()]).await;
    assert!(matches!(refused, Err(Error::BadRequest(_))));
}

#[tokio::test]
async fn ends_what_takes_too_long() {
    let pool = pool(Limits {
        time: Duration::from_millis(150),
        ..LIMITS
    });
    let began = Instant::now();
    let result = pool.run(images(), vec![picture(5000); 20]).await;
    assert!(matches!(result, Err(Error::TimedOut(_))), "{result:?}");
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn survives_what_needs_too_much() {
    let small = pool(Limits {
        memory: 48 << 20,
        ..LIMITS
    });
    // Two files that do not fit into the memory of a worker.
    let large = bytes::Bytes::from(vec![0; 40 << 20]);
    let result = small
        .run(Operation::Merge, vec![large.clone(), large])
        .await;
    assert!(matches!(result, Err(Error::Failed(_))), "{result:?}");
    assert!(small.run(images(), vec![picture(20)]).await.is_ok());

    let short = pool(Limits {
        output: 100,
        ..LIMITS
    });
    let result = short.run(images(), vec![picture(20)]).await;
    assert!(matches!(result, Err(Error::Failed(_))), "{result:?}");
}

#[tokio::test]
async fn stops_when_nobody_waits() {
    // Tells the workers of this test from those of the others.
    let memory = LIMITS.memory + 1;
    let pool = pool(Limits { memory, ..LIMITS });
    let job = pool.run(images(), vec![picture(5000); 40]);
    let waited = tokio::time::timeout(Duration::from_millis(100), job).await;
    assert!(waited.is_err());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mark = format!("PDF_WORKER_MEMORY={memory}\0");
    let left = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| std::fs::read(entry.path().join("environ")).ok())
        .filter(|environment| String::from_utf8_lossy(environment).contains(&mark))
        .count();
    assert_eq!(left, 0);
}

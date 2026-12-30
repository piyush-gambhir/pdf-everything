//! Listens, and keeps connections from being held for nothing: their number has a limit, and each
//! has to send its request and take its answer in time.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, HttpBody};
use axum::http::Request;
use bytes::Bytes;
use http_body::{Frame, SizeHint};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use lambda_http::tower::ServiceExt;
use rustix::net::sockopt::{set_socket_recv_buffer_size, set_socket_send_buffer_size};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::sync::watch::Receiver;
use tokio::time::{Instant, Sleep, sleep};

/// How long a client may take to send the head of a request, also of the next one.
const HEAD_TIME: Duration = Duration::from_secs(15);
/// The largest head, and what else is held of a request or an answer on its way.
const HELD: usize = 32 * 1024;
/// How long a client may send nothing of its request.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long a client may take for this much of its answer: at least 35 KB a second. The answer
/// takes memory of the system and room on the disk as long as it is not taken.
const PIECE_TIME: Duration = Duration::from_secs(30);
const PIECE: usize = 1 << 20;
/// What the system may keep of an answer. Linux doubles it for its own needs; without a limit it
/// keeps several megabytes for each connection.
const SEND_BUFFER: usize = 128 * 1024;
/// What it may keep of a request until it is read.
const RECEIVE_BUFFER: usize = 256 * 1024;
/// What one connection can hold in memory, all of this together.
pub const CONNECTION: u64 = 512 * 1024;
/// How long requests that run may go on after the service was told to end.
const LAST: Duration = Duration::from_secs(25);

/// A connection that breaks off when its client hardly takes what is sent to it.
struct Guarded {
    stream: TcpStream,
    /// Until when some must be taken, while the client keeps us waiting.
    limit: Option<Pin<Box<Sleep>>>,
    taken: usize,
    patience: Duration,
}

impl Guarded {
    fn new(stream: TcpStream, patience: Duration) -> Self {
        Self {
            stream,
            limit: None,
            taken: 0,
            patience,
        }
    }

    fn written(&mut self, count: usize) {
        self.taken += count;
        if self.taken >= PIECE {
            self.taken = 0;
            self.limit = None;
        }
    }

    fn waits(&mut self, context: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let patience = self.patience;
        let limit = self.limit.get_or_insert_with(|| {
            self.taken = 0;
            Box::pin(sleep(patience))
        });
        if limit.as_mut().poll(context).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
        }
        Poll::Pending
    }
}

impl AsyncRead for Guarded {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        to: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, to)
    }
}

impl AsyncWrite for Guarded {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        match Pin::new(&mut self.stream).poll_write(context, data) {
            Poll::Ready(Ok(count)) => {
                self.written(count);
                Poll::Ready(Ok(count))
            }
            Poll::Pending => self.waits(context),
            ready => ready,
        }
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        parts: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        match Pin::new(&mut self.stream).poll_write_vectored(context, parts) {
            Poll::Ready(Ok(count)) => {
                self.written(count);
                Poll::Ready(Ok(count))
            }
            Poll::Pending => self.waits(context),
            ready => ready,
        }
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

/// Lets this process have as many files and connections open as the system allows.
pub fn raise_file_limit() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let maximum = getrlimit(Resource::Nofile).maximum;
    let limit = Rlimit {
        current: maximum,
        maximum,
    };
    if let Err(error) = setrlimit(Resource::Nofile, limit) {
        eprintln!("pdf-everything: the limit of open files stays as it is: {error}");
    }
}

/// A body that breaks off when its client sends nothing for a while.
struct Timely {
    body: Incoming,
    limit: Option<Pin<Box<Sleep>>>,
}

impl HttpBody for Timely {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        if let Poll::Ready(frame) = Pin::new(&mut self.body).poll_frame(context) {
            self.limit = None;
            return Poll::Ready(frame.map(|frame| frame.map_err(io::Error::other)));
        }
        let limit = self.limit.get_or_insert_with(|| Box::pin(sleep(PATIENCE)));
        if limit.as_mut().poll(context).is_ready() {
            return Poll::Ready(Some(Err(io::ErrorKind::TimedOut.into())));
        }
        Poll::Pending
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Serves until `end` changes. `free` counts the connections of all ports together; more wait to be
/// accepted. At the end,
/// requests that run are finished first.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    free: Arc<Semaphore>,
    mut end: Receiver<bool>,
) {
    let graceful = GracefulShutdown::new();
    let mut server = hyper::server::conn::http1::Builder::new();
    server
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD_TIME)
        .max_buf_size(HELD);
    loop {
        let accepted = async {
            let permit = Arc::clone(&free).acquire_owned().await;
            (permit, listener.accept().await)
        };
        let (permit, accepted) = tokio::select! {
            accepted = accepted => accepted,
            _ = end.changed() => break,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Too many open files, say. It passes.
                eprintln!("pdf-everything: could not accept a connection: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let _ = set_socket_send_buffer_size(&stream, SEND_BUFFER);
        let _ = set_socket_recv_buffer_size(&stream, RECEIVE_BUFFER);
        let router = router.clone();
        let service = service_fn(move |request: Request<Incoming>| {
            let request = request.map(|body| Body::new(Timely { body, limit: None }));
            router.clone().oneshot(request)
        });
        let connection =
            server.serve_connection(TokioIo::new(Guarded::new(stream, PIECE_TIME)), service);
        let connection = graceful.watch(connection);
        tokio::spawn(async move {
            // A client that leaves is no fault of the service.
            let _ = connection.await;
            drop(permit);
        });
    }
    drop(listener);
    let _ = tokio::time::timeout_at(Instant::now() + LAST, graceful.shutdown()).await;
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    #[tokio::test]
    async fn breaks_off_when_nobody_reads() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let mut guarded = Guarded::new(stream, Duration::from_millis(200));
        let part = vec![0; 1 << 20];
        // A slow reader that goes on is served.
        let reader = tokio::spawn(async move {
            let mut part = vec![0; 256 * 1024];
            for _ in 0..40 {
                client.read_exact(&mut part).await.unwrap();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            client
        });
        for _ in 0..10 {
            guarded.write_all(&part).await.unwrap();
        }
        // One that stops is not.
        let _client = reader.await.unwrap();
        let result = async {
            loop {
                guarded.write_all(&part).await?;
            }
        };
        let result: io::Result<()> = tokio::time::timeout(Duration::from_secs(10), result)
            .await
            .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}

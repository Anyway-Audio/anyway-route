// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The TCP connection to one device, which ends at once.
//!
//! A TCP connection that is closed politely goes on in the system: what was written and has not
//! arrived is sent again for a minute and more, after the app has let go of it. A change the
//! phone has given up would then be made when the way is back, over what somebody has set since.
//! So this one is closed with SO_LINGER at zero (an abortive close: a reset, and nothing unsent
//! kept), which Linux, Android, macOS, iOS and Windows all have, for IPv4 and IPv6. It is set as
//! the connection is made, so that it holds however the connection ends: an app that is stopped,
//! too.
//!
//! What has arrived before is the engine's: it may still carry that out, and the phone sees it
//! when it reads the engine anew.

use std::io;
use std::net::SocketAddr;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use anyway_control_client::Limits;
use anyway_control_net::controller::{connect_stream, Client};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

/// The stream, until it is cut; its connection's task and every [`Link`] share it.
#[derive(Clone)]
struct Line {
    stream: Arc<Mutex<Option<TcpStream>>>,
    /// The bytes that came, all told.
    heard: Arc<AtomicU64>,
}

impl Line {
    fn new(stream: TcpStream) -> io::Result<Line> {
        stream.set_zero_linger()?;
        Ok(Line {
            stream: Arc::new(Mutex::new(Some(stream))),
            heard: Arc::default(),
        })
    }

    fn held(&self) -> MutexGuard<'_, Option<TcpStream>> {
        self.stream.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the connection now: once this returns, nothing written to it is sent any more.
    fn cut(&self) {
        drop(self.held().take());
    }

    fn poll<T>(
        &self,
        f: impl FnOnce(Pin<&mut TcpStream>) -> Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        match self.held().as_mut() {
            Some(stream) => f(Pin::new(stream)),
            None => Poll::Ready(Err(io::ErrorKind::NotConnected.into())),
        }
    }
}

impl AsyncRead for Line {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = self.poll(|s| s.poll_read(cx, buf));
        let came = buf.filled().len() - before;
        self.heard.fetch_add(came as u64, Ordering::Relaxed);
        read
    }
}

impl AsyncWrite for Line {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.poll(|s| s.poll_write(cx, buf))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll(|s| s.poll_flush(cx))
    }

    /// No polite end, which would leave what is unsent to the system: cut.
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.cut();
        Poll::Ready(Ok(()))
    }
}

/// A [`Client`] on a connection that ends at once.
#[derive(Clone)]
pub(crate) struct Link {
    client: Client,
    line: Line,
    /// How many questions the device has left without an answer.
    silences: Arc<AtomicU64>,
}

impl Link {
    /// Connects to the device at `at`.
    pub(crate) async fn to(at: SocketAddr, limits: Limits) -> io::Result<Link> {
        let stream = TcpStream::connect(at).await?;
        // Without it the connection still works, only slower.
        let _ = stream.set_nodelay(true);
        let line = Line::new(stream)?;
        Ok(Link {
            client: connect_stream(line.clone(), limits),
            line,
            silences: Arc::default(),
        })
    }

    /// How many bytes have come from the device.
    pub(crate) fn heard(&self) -> u64 {
        self.line.heard.load(Ordering::Relaxed)
    }

    /// How many questions the device has left without an answer ([`Link::silent`]).
    pub(crate) fn silences(&self) -> u64 {
        self.silences.load(Ordering::Relaxed)
    }

    /// The device has left a question without an answer.
    pub(crate) fn silent(&self) {
        self.silences.fetch_add(1, Ordering::Relaxed);
    }

    /// Ends the connection (in place of [`Client::close`]): what has not reached the device by
    /// now never does, and every call that waits ends.
    pub(crate) fn close(&self) {
        self.line.cut();
        self.client.close();
    }
}

impl Deref for Link {
    type Target = Client;

    fn deref(&self) -> &Client {
        &self.client
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::time::Duration;

    use tokio::io::AsyncWriteExt;

    use super::*;

    /// Writes to a device that reads nothing until its buffers and ours are full, ends the line
    /// by `end`, and gives how much was written, how much the device then reads, and how it saw
    /// the end.
    fn unread(at: &str, end: impl AsyncFnOnce(Line)) -> (usize, usize, io::Result<()>) {
        let device = std::net::TcpListener::bind(at).expect("bound on loopback");
        let at = device.local_addr().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (line, mut taken) = rt.block_on(async {
            let line = Line::new(TcpStream::connect(at).await.unwrap()).unwrap();
            (line, device.accept().unwrap().0)
        });
        let wrote = rt.block_on(async {
            let (mut to, piece, mut wrote) = (line.clone(), [7u8; 65_536], 0);
            let most = Duration::from_millis(500);
            while let Ok(n) = tokio::time::timeout(most, to.write(&piece)).await {
                wrote += n.unwrap();
            }
            wrote
        });
        rt.block_on(end(line));
        std::thread::sleep(Duration::from_millis(200));
        let (mut buf, mut read) = (vec![0u8; 65_536], 0);
        loop {
            match taken.read(&mut buf) {
                Ok(0) => return (wrote, read, Ok(())),
                Ok(n) => read += n,
                Err(e) => return (wrote, read, Err(e)),
            }
        }
    }

    fn nothing_unsent_arrives(end: impl AsyncFn(Line)) {
        for at in ["127.0.0.1:0", "[::1]:0"] {
            let (wrote, read, ended) = unread(at, &end);
            assert!(read < wrote, "{at}: {read} of {wrote} bytes arrived");
            let ended = ended.map_err(|e| e.kind());
            assert_eq!(ended, Err(io::ErrorKind::ConnectionReset), "{at}");
        }
    }

    #[test]
    fn what_is_unsent_when_the_line_is_cut_never_arrives() {
        nothing_unsent_arrives(async |line| line.cut());
    }

    #[test]
    fn what_is_unsent_when_the_line_is_shut_down_or_dropped_never_arrives() {
        nothing_unsent_arrives(async |mut line| line.shutdown().await.unwrap());
        nothing_unsent_arrives(async |line| drop(line));
    }
}

//! The two streams an MCP client talks through, kept apart from everything else in
//! this process.
//!
//! Tokio's own stdin reads on a thread that cannot be interrupted and that the
//! runtime waits for when it ends. A server that was told to leave would hang there.
//! So both streams get plain threads, which end with the process.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle, OwnedHandle};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::thread;

use glider_core::Stop;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

const PIECE: usize = 64 * 1024;

pub struct Streams {
    pub from: DuplexStream,
    pub to: DuplexStream,
    /// Done when everything written to `to` has left the process.
    pub written: oneshot::Receiver<()>,
}

/// Takes over stdin and stdout. From here on, whatever else prints lands in stderr.
pub fn take() -> io::Result<Streams> {
    let stdin = File::from(own(io::stdin().as_handle())?);
    let stdout = File::from(own(io::stdout().as_handle())?);
    set_apart()?;
    let (from, into) = tokio::io::duplex(PIECE);
    let (to, out) = tokio::io::duplex(PIECE);
    let (tell, written) = oneshot::channel();
    let tokio = Handle::current();
    let same = tokio.clone();
    thread::Builder::new().name("mcp in".into()).spawn(move || read_all(stdin, into, &tokio))?;
    thread::Builder::new().name("mcp out".into()).spawn(move || {
        write_all(stdout, out, &same);
        let _ = tell.send(());
    })?;
    Ok(Streams { from, to, written })
}

/// A copy of the handle that no program we start can inherit.
fn own(of: std::os::windows::io::BorrowedHandle<'_>) -> io::Result<OwnedHandle> {
    let copy = of.try_clone_to_owned()?;
    // SAFETY: the handle is valid as long as it is borrowed. If this fails, a program
    // started by a tool could keep the stream open; nothing worse.
    let _ = unsafe { SetHandleInformation(HANDLE(of.as_raw_handle()), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    Ok(copy)
}

/// A stray `println!`, or a program a tool starts, must neither write into the
/// protocol nor read the client's messages.
fn set_apart() -> io::Result<()> {
    // Kept open for the rest of the process on purpose.
    let nothing = File::open("NUL")?.into_raw_handle();
    // SAFETY: both are valid handles that stay open.
    unsafe {
        SetStdHandle(STD_INPUT_HANDLE, HANDLE(nothing))?;
        SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE).unwrap_or_default())?;
    }
    Ok(())
}

fn read_all(mut stdin: File, mut into: DuplexStream, tokio: &Handle) {
    let mut piece = vec![0; PIECE];
    // Dropping `into` at the end is what tells the other side that the client is gone.
    while let Ok(n @ 1..) = stdin.read(&mut piece) {
        if tokio.block_on(into.write_all(&piece[..n])).is_err() {
            return;
        }
    }
}

fn write_all(mut stdout: File, mut out: DuplexStream, tokio: &Handle) {
    let mut piece = vec![0; PIECE];
    while let Ok(n @ 1..) = tokio.block_on(out.read(&mut piece)) {
        if stdout.write_all(&piece[..n]).is_err() {
            return;
        }
    }
}

/// Tells at once when the client has closed its end. rmcp notices too, but first
/// waits up to five seconds for running calls, and the client is not that patient.
pub struct UntilClosed<R> {
    from: R,
    closed: Stop,
}

impl<R> UntilClosed<R> {
    pub fn new(from: R, closed: Stop) -> UntilClosed<R> {
        UntilClosed { from, closed }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for UntilClosed<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = into.filled().len();
        let read = Pin::new(&mut self.from).poll_read(cx, into);
        let ended = match &read {
            Poll::Ready(Ok(())) => into.filled().len() == before && into.remaining() > 0,
            Poll::Ready(Err(_)) => true,
            Poll::Pending => false,
        };
        if ended {
            self.closed.cancel();
        }
        read
    }
}

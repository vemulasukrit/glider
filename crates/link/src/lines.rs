//! One JSON value per line. Every program this crate talks to speaks like that.

use std::io;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::UnboundedReceiver;

/// The longest line we read. A sharp picture of a big screen is a few megabytes;
/// anything longer is a mistake and must not fill the memory of the PC.
pub const LONGEST: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Json(Value),
    /// Not JSON. Programs print warnings where they should not.
    Noise,
    /// Longer than allowed. It was thrown away while it came in.
    TooLong,
}

pub struct Lines<R> {
    from: BufReader<R>,
    /// The line so far. It lives here and not in `next`, so that nothing is lost
    /// when the caller stops waiting halfway.
    line: Vec<u8>,
    longest: usize,
    too_long: bool,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub fn new(from: R) -> Lines<R> {
        Lines::up_to(from, LONGEST)
    }

    pub fn up_to(from: R, longest: usize) -> Lines<R> {
        Lines { from: BufReader::with_capacity(64 * 1024, from), line: Vec::new(), longest, too_long: false }
    }

    /// The next line, or None at the end. The caller may stop waiting at any time
    /// and ask again later.
    pub async fn next(&mut self) -> io::Result<Option<Line>> {
        loop {
            let new = self.from.fill_buf().await?;
            if new.is_empty() {
                // The last line may lack its line break.
                return Ok(self.finish());
            }
            let end = new.iter().position(|b| *b == b'\n');
            let piece = &new[..end.unwrap_or(new.len())];
            if self.too_long || self.line.len() + piece.len() > self.longest {
                self.too_long = true;
                self.line = Vec::new();
            } else {
                self.line.extend_from_slice(piece);
            }
            let used = end.map_or(new.len(), |e| e + 1);
            self.from.consume(used);
            if end.is_some()
                && let Some(line) = self.finish()
            {
                return Ok(Some(line));
            }
        }
    }

    /// Turns what was collected into a line. None if it was empty.
    fn finish(&mut self) -> Option<Line> {
        let line = std::mem::take(&mut self.line);
        if std::mem::take(&mut self.too_long) {
            return Some(Line::TooLong);
        }
        // Some programs start with an invisible mark that says "this is UTF-8".
        let text = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&line).trim_ascii();
        if text.is_empty() {
            return None;
        }
        tell("<", text);
        Some(serde_json::from_slice(text).map_or(Line::Noise, Line::Json))
    }
}

/// With GLIDER_TELL=1 a developer sees what goes to a model's program and what comes back, and when.
fn tell(way: &str, line: &[u8]) {
    static ON: std::sync::LazyLock<Option<std::time::Instant>> = std::sync::LazyLock::new(|| std::env::var_os("GLIDER_TELL").map(|_| std::time::Instant::now()));
    if let Some(began) = *ON {
        let text = String::from_utf8_lossy(&line[..line.len().min(420)]);
        eprintln!("{:7.2} {way} {} bytes {}", began.elapsed().as_secs_f32(), line.len(), text.trim());
    }
}

/// One value as one line, ready to send. JSON never holds a bare line break.
pub fn line(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut out = serde_json::to_vec(value)?;
    out.push(b'\n');
    Ok(out)
}

/// Writes finished lines until nobody sends any more or nobody reads any more. With
/// this in a task of its own, a program that is slow to read holds up nothing else.
pub async fn write_all(mut to: impl AsyncWrite + Unpin, mut queue: UnboundedReceiver<Vec<u8>>) {
    while let Some(line) = queue.recv().await {
        tell(">", &line);
        if to.write_all(&line).await.is_err() || to.flush().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use tokio::io::AsyncWriteExt;

    use super::*;

    async fn all(bytes: &[u8], longest: usize) -> Vec<Line> {
        let mut lines = Lines::up_to(bytes, longest);
        let mut out = Vec::new();
        while let Some(l) = lines.next().await.unwrap() {
            out.push(l);
        }
        out
    }

    #[tokio::test]
    async fn noise_and_empty_lines_do_not_stop_the_reading() {
        let got = all(b"\xEF\xBB\xBF{\"a\":1}\r\n\r\nnpm warn old lockfile\n\n{\"b\":\n{\"b\":2}", 1000).await;
        assert_eq!(got, [Line::Json(json!({"a":1})), Line::Noise, Line::Noise, Line::Json(json!({"b":2}))]);
    }

    #[tokio::test]
    async fn a_huge_line_is_skipped_without_keeping_it() {
        let mut bytes = vec![b'x'; 300_000];
        bytes.extend_from_slice(b"\n{\"after\":true}\n");
        assert_eq!(all(&bytes, 100_000).await, [Line::TooLong, Line::Json(json!({"after":true}))]);
        // Exactly the limit is still fine.
        assert_eq!(all(b"12345\n", 5).await, [Line::Json(json!(12345))]);
        assert_eq!(all(b"123456\n", 5).await, [Line::TooLong]);
    }

    #[tokio::test]
    async fn broken_utf8_is_noise_and_not_an_error() {
        assert_eq!(all(b"\"\xFF\xFE\"\n1\n", 100).await, [Line::Noise, Line::Json(json!(1))]);
    }

    #[tokio::test]
    async fn giving_up_halfway_loses_nothing() {
        let (mut to, from) = tokio::io::duplex(64);
        let mut lines = Lines::new(from);
        to.write_all(b"{\"half\":").await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(20), lines.next()).await.is_err());
        to.write_all(b"1}\n").await.unwrap();
        assert_eq!(lines.next().await.unwrap(), Some(Line::Json(json!({"half":1}))));
        drop(to);
        assert_eq!(lines.next().await.unwrap(), None);
    }

    #[tokio::test]
    async fn text_with_line_breaks_stays_on_one_line() {
        let out = line(&json!({"say":"one\ntwo\r\n"})).unwrap();
        assert_eq!(out.iter().filter(|b| **b == b'\n').count(), 1);
        assert_eq!(all(&out, 1000).await, [Line::Json(json!({"say":"one\ntwo\r\n"}))]);
    }
}

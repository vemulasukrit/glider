//! Reads server-sent events: the format in which every service streams its answers.

/// One event larger than this is not an answer any more, and it would fill the memory.
const LARGEST: usize = 64 << 20;

/// Collects bytes and gives back the data of each complete event.
#[derive(Debug, Default)]
pub struct Events {
    /// The line that is still arriving.
    line: Vec<u8>,
    /// The data lines of the event that is still arriving.
    data: String,
    /// The last byte was a carriage return, so a line feed right after it belongs to it.
    after_return: bool,
}

impl Events {
    /// Takes the next bytes, however they were cut, and adds complete events to `out`.
    /// False if the event grew too large to be real.
    pub fn feed(&mut self, bytes: &[u8], out: &mut impl Extend<String>) -> bool {
        for &byte in bytes {
            let second_half = byte == b'\n' && self.after_return;
            self.after_return = byte == b'\r';
            match byte {
                b'\n' if second_half => {}
                b'\n' | b'\r' => self.end_line(out),
                _ => self.line.push(byte),
            }
        }
        self.line.len() + self.data.len() <= LARGEST
    }

    /// The stream is over. Some services forget the empty line after the last event.
    pub fn finish(&mut self, out: &mut impl Extend<String>) {
        if !self.line.is_empty() {
            self.end_line(out);
        }
        self.end_event(out);
    }

    fn end_line(&mut self, out: &mut impl Extend<String>) {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            return self.end_event(out);
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_start_matches('\u{feff}');
        // Other lines are comments and names. The data says what kind of event it is.
        if let Some(data) = text.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(data.strip_prefix(' ').unwrap_or(data));
        }
    }

    fn end_event(&mut self, out: &mut impl Extend<String>) {
        if !self.data.is_empty() {
            out.extend([std::mem::take(&mut self.data)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pieces: &[&[u8]]) -> Vec<String> {
        let (mut events, mut out) = (Events::default(), Vec::new());
        for piece in pieces {
            assert!(events.feed(piece, &mut out));
        }
        events.finish(&mut out);
        out
    }

    #[test]
    fn events_survive_any_cut() {
        let stream = "\u{feff}: hello\r\nevent: a\r\ndata: {\"x\":\"é\"}\r\n\r\ndata:two\ndata: lines\n\ndata: [DONE]"
            .as_bytes();
        let wanted = ["{\"x\":\"é\"}", "two\nlines", "[DONE]"];
        assert_eq!(read(&[stream]), wanted);
        for cut in 0..stream.len() {
            assert_eq!(read(&[&stream[..cut], &stream[cut..]]), wanted, "cut at {cut}");
        }
        let single: Vec<&[u8]> = stream.chunks(1).collect();
        assert_eq!(read(&single), wanted);
    }

    #[test]
    fn empty_events_and_comments_say_nothing() {
        assert!(read(&[b"\n\n: ping\n\nevent: ping\n\nid: 3\n\n"]).is_empty());
    }
}

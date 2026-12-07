//! A transport-agnostic parser for `text/event-stream`: bytes in, events out.
//!
//! It is fed whatever chunks the platform's HTTP client produces, so an event, a line or
//! a UTF-8 sequence may be split across chunks anywhere.

/// One dispatched event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    /// Bytes of the line still being received.
    line: Vec<u8>,
    id: Option<String>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one chunk and returns the events it completed.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for &byte in chunk {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            // Lines end in LF or CRLF. A bare CR as a line ending, which the format
            // also allows, is not handled: the server never sends it.
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let line = std::mem::take(&mut self.line);
            if line.is_empty() {
                if let Some(event) = self.dispatch() {
                    out.push(event);
                }
            } else {
                // Only whole lines are decoded, so a chunk boundary inside a UTF-8
                // sequence never reaches the decoder.
                self.field(&String::from_utf8_lossy(&line));
            }
        }
        out
    }

    fn field(&mut self, line: &str) {
        if line.starts_with(':') {
            return;
        }
        let (name, value) = match line.split_once(':') {
            Some((name, value)) => (name, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match name {
            "data" => self.data.push(value.to_owned()),
            "id" => self.id = Some(value.to_owned()),
            "event" => self.event = Some(value.to_owned()),
            _ => {}
        }
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let id = self.id.take();
        let event = self.event.take();
        let data = std::mem::take(&mut self.data);
        if data.is_empty() {
            return None;
        }
        Some(SseEvent {
            id,
            event,
            data: data.join("\n"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: Option<&str>, event: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            id: id.map(str::to_owned),
            event: event.map(str::to_owned),
            data: data.to_owned(),
        }
    }

    #[test]
    fn one_event_in_one_chunk() {
        let mut p = SseParser::new();
        assert_eq!(
            p.feed(b"id: 7\nevent: tick\ndata: hello\n\n"),
            vec![ev(Some("7"), Some("tick"), "hello")]
        );
    }

    #[test]
    fn nothing_is_dispatched_before_the_blank_line() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"data: a\n"), vec![]);
        assert_eq!(p.feed(b"\n"), vec![ev(None, None, "a")]);
    }

    #[test]
    fn an_event_split_at_every_byte_boundary_is_the_same_event() {
        let whole = "id: 1\ndata: caf\u{e9} \u{1f600}\n\n".as_bytes();
        for cut in 1..whole.len() {
            let mut p = SseParser::new();
            let mut got = p.feed(&whole[..cut]);
            got.extend(p.feed(&whole[cut..]));
            assert_eq!(
                got,
                vec![ev(Some("1"), None, "caf\u{e9} \u{1f600}")],
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn several_events_in_one_chunk() {
        let mut p = SseParser::new();
        assert_eq!(
            p.feed(b"data: a\n\ndata: b\n\ndata: c\n\n"),
            vec![ev(None, None, "a"), ev(None, None, "b"), ev(None, None, "c")]
        );
    }

    #[test]
    fn data_lines_join_with_a_newline() {
        let mut p = SseParser::new();
        assert_eq!(
            p.feed(b"data: one\ndata: two\n\n"),
            vec![ev(None, None, "one\ntwo")]
        );
    }

    #[test]
    fn crlf_line_endings() {
        let mut p = SseParser::new();
        assert_eq!(
            p.feed(b"id: 3\r\ndata: x\r\n\r\n"),
            vec![ev(Some("3"), None, "x")]
        );
    }

    #[test]
    fn crlf_split_between_the_two_bytes() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"data: x\r"), vec![]);
        assert_eq!(p.feed(b"\n\r"), vec![]);
        assert_eq!(p.feed(b"\n"), vec![ev(None, None, "x")]);
    }

    #[test]
    fn comments_and_unknown_fields_are_ignored() {
        let mut p = SseParser::new();
        assert_eq!(
            p.feed(b": keep-alive\nretry: 5\nfoo: bar\ndata: x\n\n"),
            vec![ev(None, None, "x")]
        );
    }

    #[test]
    fn only_one_space_after_the_colon_is_stripped() {
        let mut p = SseParser::new();
        assert_eq!(
            p.feed(b"data:  two spaces\ndata:none\n\n"),
            vec![ev(None, None, " two spaces\nnone")]
        );
    }

    #[test]
    fn a_blank_line_with_no_data_dispatches_nothing_and_resets() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"event: lonely\n\n"), vec![]);
        assert_eq!(p.feed(b"data: x\n\n"), vec![ev(None, None, "x")]);
    }

    #[test]
    fn a_field_with_no_colon_has_an_empty_value() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"data\n\n"), vec![ev(None, None, "")]);
    }
}

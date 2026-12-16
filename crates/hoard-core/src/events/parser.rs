//! The server-sent events parser (docs/design/dependencies.md, "Event-stream parsing"):
//! the HTML standard's parsing rules for the fields Hoard uses, which are `id` and `data`.
//! It takes bytes as they arrive, in chunks cut anywhere.

/// The longest line the parser holds, in bytes. A longer line is an error.
pub const MAX_LINE: usize = 1024 * 1024;
/// The most `data` a block may gather, in bytes, the joining newlines included. More is
/// an error.
pub const MAX_DATA: usize = 8 * 1024 * 1024;

/// Why the parser gave up on a connection's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// A line grew past [`MAX_LINE`].
    LineTooLong,
    /// A block's `data` grew past [`MAX_DATA`].
    DataTooLong,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::LineTooLong => write!(f, "a line of the stream passed {MAX_LINE} bytes"),
            ParseError::DataTooLong => write!(f, "an event's data passed {MAX_DATA} bytes"),
        }
    }
}

/// One dispatched event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The last event ID set so far, this event's own when its block has an `id` line.
    pub id: Option<String>,
    pub data: String,
}

/// Turns the bytes of an event stream into events.
#[derive(Debug, Default)]
pub struct SseParser {
    /// The bytes of the line being read.
    line: Vec<u8>,
    /// The last byte was a CR, so an LF that follows is part of the same line end.
    after_cr: bool,
    /// Whether the first line has ended, which is where a byte-order mark may be.
    started: bool,
    /// The block's `data` lines so far, joined with `\n`; `None` before the first.
    data: Option<String>,
    /// What the latest `id` line set; it becomes the last event ID at the next blank line.
    id_buffer: Option<String>,
    last_id: Option<String>,
    /// Why the parser gave up; it reads nothing after that.
    failed: Option<ParseError>,
}

impl SseParser {
    pub fn new() -> SseParser {
        SseParser::default()
    }

    /// A parser for a connection that resumes after `last_id`, which stays the last event
    /// ID until a block sets another.
    pub fn resuming(last_id: Option<&str>) -> SseParser {
        SseParser {
            id_buffer: last_id.map(str::to_owned),
            last_id: last_id.map(str::to_owned),
            ..SseParser::default()
        }
    }

    /// The last event ID: the `id` of the last block ended by a blank line, including a
    /// block that had no `data` and so dispatched nothing. An `id` line in a block not
    /// yet ended does not count, as its event has not been received.
    pub fn last_id(&self) -> Option<&str> {
        self.last_id.as_deref()
    }

    /// Reads `chunk` and returns the events it completes. A block not yet ended by a
    /// blank line waits for the next chunk, and is never dispatched if none comes.
    ///
    /// Past [`MAX_LINE`] or [`MAX_DATA`] it frees what it held and gives an error, and
    /// the events `chunk` completed before that are not returned: the connection is
    /// lost, and the next one resumes from the last ID the caller saw. A parser is
    /// finished after an error: every later `push` returns the same error, and the
    /// caller makes a new parser for the next connection.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, ParseError> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        let mut events = Vec::new();
        for &byte in chunk {
            match byte {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\n' | b'\r' => {
                    self.after_cr = byte == b'\r';
                    match self.end_line() {
                        Ok(Some(event)) => events.push(event),
                        Ok(None) => {}
                        Err(error) => return Err(self.give_up(error)),
                    }
                }
                _ => {
                    self.after_cr = false;
                    if self.line.len() >= MAX_LINE {
                        return Err(self.give_up(ParseError::LineTooLong));
                    }
                    self.line.push(byte);
                }
            }
        }
        Ok(events)
    }

    /// Frees what the parser holds.
    fn give_up(&mut self, error: ParseError) -> ParseError {
        self.line = Vec::new();
        self.data = None;
        self.id_buffer = None;
        self.failed = Some(error);
        error
    }

    fn end_line(&mut self) -> Result<Option<SseEvent>, ParseError> {
        let bytes = std::mem::take(&mut self.line);
        let mut bytes = bytes.as_slice();
        if !self.started {
            self.started = true;
            bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        }
        if bytes.is_empty() {
            return Ok(self.dispatch());
        }
        let line = String::from_utf8_lossy(bytes);
        if line.starts_with(':') {
            return Ok(None);
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (&*line, ""),
        };
        match field {
            "data" => match &mut self.data {
                Some(data) => {
                    if data.len() + 1 + value.len() > MAX_DATA {
                        return Err(ParseError::DataTooLong);
                    }
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            // An ID goes back in a header, so one with a byte outside printable ASCII
            // is ignored; the HTML standard takes any ID without NUL.
            "id" if value.bytes().all(|b| (0x20..=0x7E).contains(&b)) => {
                self.id_buffer = (!value.is_empty()).then(|| value.to_owned());
            }
            _ => {}
        }
        Ok(None)
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        self.last_id = self.id_buffer.clone();
        let data = self.data.take()?;
        Some(SseEvent {
            id: self.last_id.clone(),
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            id: id.map(str::to_owned),
            data: data.to_owned(),
        }
    }

    /// Feeds `input` whole, split in two at every byte boundary, and a byte at a time,
    /// and asserts that all give the same events. Returns them with the last ID.
    fn parse(input: &[u8]) -> (Vec<SseEvent>, Option<String>) {
        let mut whole = SseParser::new();
        let expected = whole.push(input).unwrap();
        let last = whole.last_id().map(str::to_owned);
        for at in 0..=input.len() {
            let mut parser = SseParser::new();
            let mut events = parser.push(&input[..at]).unwrap();
            events.extend(parser.push(&input[at..]).unwrap());
            assert_eq!(events, expected, "split at {at}");
            assert_eq!(parser.last_id(), last.as_deref(), "split at {at}");
        }
        let mut parser = SseParser::new();
        let events: Vec<_> = input
            .iter()
            .flat_map(|b| parser.push(&[*b]).unwrap())
            .collect();
        assert_eq!(events, expected, "one byte at a time");
        assert_eq!(parser.last_id(), last.as_deref());
        (expected, last)
    }

    #[test]
    fn an_event_has_its_id_and_data() {
        let (events, last) = parse(b"id: a-1\ndata: {\"x\":1}\n\nid: a-2\ndata: two\n\n");
        assert_eq!(
            events,
            [event(Some("a-1"), "{\"x\":1}"), event(Some("a-2"), "two")]
        );
        assert_eq!(last.as_deref(), Some("a-2"));
    }

    #[test]
    fn lines_end_at_lf_crlf_or_cr() {
        let want = [event(Some("1"), "a"), event(Some("2"), "b")];
        assert_eq!(parse(b"id:1\ndata:a\n\nid:2\ndata:b\n\n").0, want);
        assert_eq!(
            parse(b"id:1\r\ndata:a\r\n\r\nid:2\r\ndata:b\r\n\r\n").0,
            want
        );
        assert_eq!(parse(b"id:1\rdata:a\r\rid:2\rdata:b\r\r").0, want);
    }

    #[test]
    fn a_cr_at_the_end_of_a_chunk_waits_for_an_lf() {
        let mut parser = SseParser::new();
        assert!(parser.push(b"data: a\r").unwrap().is_empty());
        assert!(parser.push(b"\n").unwrap().is_empty());
        assert_eq!(parser.push(b"\r\n").unwrap(), [event(None, "a")]);
    }

    #[test]
    fn a_leading_bom_is_dropped() {
        assert_eq!(
            parse(b"\xEF\xBB\xBFid: 1\ndata: a\n\n").0,
            [event(Some("1"), "a")]
        );
    }

    #[test]
    fn comment_lines_give_nothing() {
        let (events, last) = parse(b": keep-alive\n\n: and again\n");
        assert!(events.is_empty());
        assert_eq!(last, None);
        assert_eq!(parse(b": hi\ndata: a\n: mid\n\n").0, [event(None, "a")]);
    }

    #[test]
    fn several_data_lines_join_with_a_newline() {
        assert_eq!(
            parse(b"data: a\ndata:\ndata: b\n\n").0,
            [event(None, "a\n\nb")]
        );
    }

    #[test]
    fn a_field_with_no_colon_has_an_empty_value() {
        assert_eq!(parse(b"data\n\n").0, [event(None, "")]);
        assert_eq!(parse(b"data\ndata\n\n").0, [event(None, "\n")]);
    }

    #[test]
    fn only_one_space_after_the_colon_is_removed() {
        assert_eq!(parse(b"data:x\n\n").0, [event(None, "x")]);
        assert_eq!(parse(b"data:  x\n\n").0, [event(None, " x")]);
        assert_eq!(parse(b"data:\n\n").0, [event(None, "")]);
    }

    #[test]
    fn event_and_retry_lines_are_ignored() {
        assert_eq!(
            parse(b"event: tick\nretry: 5000\nid: 9\ndata: a\n\n").0,
            [event(Some("9"), "a")]
        );
    }

    #[test]
    fn an_id_holding_nul_is_ignored() {
        let (events, last) = parse(b"id: 1\ndata: a\n\nid: 2\0x\ndata: b\n\n");
        assert_eq!(events, [event(Some("1"), "a"), event(Some("1"), "b")]);
        assert_eq!(last.as_deref(), Some("1"));
    }

    #[test]
    fn a_block_with_no_data_dispatches_nothing_but_keeps_its_id() {
        let (events, last) = parse(b"id: 5\n\n");
        assert!(events.is_empty());
        assert_eq!(last.as_deref(), Some("5"));
        assert_eq!(parse(b"id: 5\n\ndata: a\n\n").0, [event(Some("5"), "a")]);
    }

    /// A server opens a stream without `Last-Event-ID` with an event that has only an
    /// ID: the latest, from which a reconnect misses nothing.
    #[test]
    fn an_event_with_only_an_id_sets_the_last_id() {
        let (events, last) = parse(b"id: a-7\n\n: keep-alive\n\n");
        assert!(events.is_empty());
        assert_eq!(last.as_deref(), Some("a-7"));
        let (events, last) = parse(b"id: a-7\n\nid: a-8\ndata: x\n\n");
        assert_eq!(events, [event(Some("a-8"), "x")]);
        assert_eq!(last.as_deref(), Some("a-8"));
    }

    #[test]
    fn an_empty_id_clears_the_last_id() {
        let (events, last) = parse(b"id: 1\ndata: a\n\nid:\ndata: b\n\n");
        assert_eq!(events, [event(Some("1"), "a"), event(None, "b")]);
        assert_eq!(last, None);
    }

    #[test]
    fn a_resuming_parser_keeps_the_id_it_resumes_after() {
        let mut parser = SseParser::resuming(Some("7"));
        assert_eq!(parser.last_id(), Some("7"));
        assert_eq!(
            parser.push(b"data: a\n\n").unwrap(),
            [event(Some("7"), "a")]
        );
        assert_eq!(SseParser::resuming(None).last_id(), None);
    }

    #[test]
    fn a_final_block_not_ended_by_a_blank_line_is_not_dispatched() {
        let (events, last) = parse(b"id: 1\ndata: a\n\nid: 2\ndata: b\n");
        assert_eq!(events, [event(Some("1"), "a")]);
        assert_eq!(last.as_deref(), Some("1"));
    }

    #[test]
    fn utf8_split_across_chunks_is_whole_and_invalid_utf8_is_replaced() {
        assert_eq!(
            parse("data: h\u{e9}llo \u{1f600}\n\n".as_bytes()).0,
            [event(None, "h\u{e9}llo \u{1f600}")]
        );
        assert_eq!(parse(b"data: a\xFFb\n\n").0, [event(None, "a\u{FFFD}b")]);
    }

    #[test]
    fn an_id_with_a_byte_outside_printable_ascii_is_ignored() {
        for bad in [
            &b"id: 2\x01x\ndata: b\n\n"[..],
            b"id: 2\x7Fx\ndata: b\n\n",
            b"id: 2\tx\ndata: b\n\n",
            "id: 2\u{e9}\ndata: b\n\n".as_bytes(),
            b"id: 2\xFF\ndata: b\n\n",
        ] {
            let mut input = b"id: 1\ndata: a\n\n".to_vec();
            input.extend_from_slice(bad);
            let (events, last) = parse(&input);
            assert_eq!(events, [event(Some("1"), "a"), event(Some("1"), "b")]);
            assert_eq!(last.as_deref(), Some("1"));
        }
        // The ends of the range are fine.
        assert_eq!(parse(b"id: ~ \ndata: a\n\n").0, [event(Some("~ "), "a")]);
    }

    #[test]
    fn a_line_of_the_longest_length_is_read_and_a_longer_one_is_an_error() {
        let mut parser = SseParser::new();
        let mut line = b"data: ".to_vec();
        line.resize(MAX_LINE, b'x');
        assert!(parser.push(&line).unwrap().is_empty());
        assert_eq!(parser.push(b"\n\n").unwrap().len(), 1);

        let mut parser = SseParser::new();
        line.push(b'x');
        assert_eq!(parser.push(&line), Err(ParseError::LineTooLong));
        // What it held is freed.
        assert!(parser.line.is_empty());
        assert_eq!(parser.line.capacity(), 0);
    }

    #[test]
    fn a_line_too_long_is_an_error_across_chunks() {
        let mut parser = SseParser::new();
        let chunk = vec![b'x'; MAX_LINE / 4];
        for _ in 0..4 {
            assert_eq!(parser.push(&chunk), Ok(vec![]));
        }
        assert_eq!(parser.push(b"x"), Err(ParseError::LineTooLong));
    }

    /// A `data` line whose value is `n` bytes long.
    fn data_line(n: usize) -> Vec<u8> {
        let mut line = b"data: ".to_vec();
        line.resize(6 + n, b'y');
        line.push(b'\n');
        line
    }

    #[test]
    fn data_of_the_most_is_read_and_more_is_an_error() {
        // Nine lines joined by eight newlines: eight of the longest value a line holds,
        // and a first one that brings the total to exactly MAX_DATA.
        let full = MAX_LINE - 6;
        let first = MAX_DATA - 8 * (full + 1);
        let mut parser = SseParser::new();
        assert!(parser.push(&data_line(first)).unwrap().is_empty());
        for _ in 0..8 {
            assert!(parser.push(&data_line(full)).unwrap().is_empty());
        }
        let events = parser.push(b"\n").unwrap();
        assert_eq!(events[0].data.len(), MAX_DATA);

        // One byte more.
        let mut parser = SseParser::new();
        assert!(parser.push(&data_line(first + 1)).unwrap().is_empty());
        for _ in 0..7 {
            assert!(parser.push(&data_line(full)).unwrap().is_empty());
        }
        assert_eq!(parser.push(&data_line(full)), Err(ParseError::DataTooLong));
        // What it held is freed.
        assert!(parser.data.is_none());
        assert!(parser.line.is_empty());
    }

    #[test]
    fn a_parser_that_gave_up_gives_the_same_error_for_ever() {
        let mut parser = SseParser::new();
        let mut line = b"data: ".to_vec();
        line.resize(MAX_LINE + 1, b'x');
        assert_eq!(parser.push(&line), Err(ParseError::LineTooLong));
        assert_eq!(parser.push(b"data: a\n\n"), Err(ParseError::LineTooLong));
        assert_eq!(parser.push(b""), Err(ParseError::LineTooLong));
    }
}

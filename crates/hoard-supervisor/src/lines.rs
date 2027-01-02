//! What is kept of the server's standard error, for Copy details.

use std::collections::VecDeque;

/// How many of the server's last lines are kept for Copy Details.
pub const KEPT_LINES: usize = 50;

/// The most bytes of one line that are held: what is past them is dropped.
const MAX_LINE: usize = 4096;

/// Makes whole lines of the bytes read from standard error.
#[derive(Debug, Default)]
pub struct Splitter {
    /// The line being read, at most [`MAX_LINE`] bytes of it.
    line: Vec<u8>,
    /// Whether some of that line was dropped.
    cut: bool,
}

impl Splitter {
    /// Gives `whole` each line that `bytes` ends.
    pub fn push(&mut self, bytes: &[u8], mut whole: impl FnMut(String)) {
        for part in bytes.split_inclusive(|&byte| byte == b'\n') {
            let (text, ended) = match part.strip_suffix(b"\n") {
                Some(text) => (text, true),
                None => (part, false),
            };
            let room = MAX_LINE - self.line.len();
            self.cut |= text.len() > room;
            self.line.extend_from_slice(&text[..text.len().min(room)]);
            if ended {
                whole(self.take());
            }
        }
    }

    /// Gives `whole` the last line, if it ended with no newline.
    pub fn finish(&mut self, mut whole: impl FnMut(String)) {
        if !self.line.is_empty() {
            whole(self.take());
        }
    }

    /// The line held, with "…" after its last whole character if it was cut.
    fn take(&mut self) -> String {
        let cut = std::mem::take(&mut self.cut);
        // The last byte that begins a character, and how long that character is.
        if cut && let Some(start) = self.line.iter().rposition(|&byte| byte & 0xC0 != 0x80) {
            let length = match self.line[start] {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 1,
            };
            if start + length > self.line.len() {
                self.line.truncate(start);
            }
        }
        let mut line = String::from_utf8_lossy(&self.line).into_owned();
        self.line.clear();
        if cut {
            line.push('…');
        }
        line
    }
}

/// The last [`KEPT_LINES`] lines the server wrote to its standard error.
#[derive(Debug, Default)]
pub struct Lines(VecDeque<String>);

impl Lines {
    pub fn push(&mut self, line: String) {
        if self.0.len() == KEPT_LINES {
            self.0.pop_front();
        }
        self.0.push_back(line);
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines `chunks`, read one after another, make.
    fn split(chunks: &[&[u8]]) -> Vec<String> {
        let mut splitter = Splitter::default();
        let mut lines = Vec::new();
        for chunk in chunks {
            splitter.push(chunk, |line| lines.push(line));
            assert!(splitter.line.len() <= MAX_LINE);
        }
        splitter.finish(|line| lines.push(line));
        lines
    }

    #[test]
    fn lines_are_split_at_newlines_across_reads_and_the_last_needs_none() {
        assert_eq!(
            split(&[b"one\ntw", b"o\n\nthr", b"ee"]),
            ["one", "two", "", "three"]
        );
        assert_eq!(split(&[b"one\n"]), ["one"]);
        assert!(split(&[]).is_empty());
    }

    #[test]
    fn a_line_longer_than_the_most_is_cut_there() {
        let most = "a".repeat(MAX_LINE);
        let long = format!("{most}bbb\nnext\n");
        assert_eq!(
            split(&[long.as_bytes()]),
            [format!("{most}…"), "next".into()]
        );
        assert_eq!(split(&[most.as_bytes(), b"\n"]), [most.as_str()]);
        assert_eq!(split(&[most.as_bytes()]), [most]);
    }

    #[test]
    fn a_line_is_cut_on_a_character_boundary() {
        for (character, fits) in [("é", 1), ("€", 1), ("€", 2), ("𝄞", 3)] {
            // The character starts `fits` bytes before the cut, and does not fit.
            let before = "a".repeat(MAX_LINE - fits);
            let line = format!("{before}{character}z\n");
            assert_eq!(
                split(&[line.as_bytes()]),
                [format!("{before}…")],
                "{character} {fits}"
            );
        }
        // One that ends at the cut stays.
        let before = format!("{}€", "a".repeat(MAX_LINE - 3));
        let line = format!("{before}z\n");
        assert_eq!(split(&[line.as_bytes()]), [format!("{before}…")]);
    }

    #[test]
    fn output_with_no_newline_is_never_held_past_the_most() {
        let chunk = [b'a'; 1000];
        let chunks = vec![&chunk[..]; 100];
        assert_eq!(split(&chunks), [format!("{}…", "a".repeat(MAX_LINE))]);
    }

    #[test]
    fn bytes_that_are_not_utf8_are_replaced() {
        assert_eq!(split(&[b"a\xffb\n"]), ["a\u{fffd}b"]);
    }
}

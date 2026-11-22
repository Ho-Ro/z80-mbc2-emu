use std::collections::VecDeque;
use std::io::{Read, stdin, Write, stdout};
use std::thread;
use std::time::Duration;

use termios::*;

const STDIN_FD: i32 = 0;

/// Tenths of a second to wait for the remainder of an escape sequence after
/// ESC has been seen.  A terminal delivers all bytes of a key press in one
/// burst, so this delay only affects a genuine, lone ESC keypress (which is
/// passed through unchanged once the timeout expires).
const ESC_TIMEOUT_TENTHS: u8 = 1; // 100 ms

#[derive(Clone, Copy, PartialEq)]
enum EscState {
    Ground,
    Esc,  // saw ESC
    Csi,  // saw ESC [
    EscO, // saw ESC O (application cursor-key mode)
}

/// Pure VT100 -> WordStar key translator.
///
/// Raw terminal bytes go in with `feed`, CP/M (WordStar) control codes come
/// out in `out`.  Escape sequences are held until complete; the I/O layer
/// calls `flush_partial` if a lone ESC times out so no byte is ever lost.
struct KeyTranslator {
    state: EscState,
    params: Vec<u8>,
}

impl KeyTranslator {
    fn new() -> Self {
        KeyTranslator {
            state: EscState::Ground,
            params: Vec::new(),
        }
    }

    fn in_escape(&self) -> bool {
        self.state != EscState::Ground
    }

    /// Feed one raw byte; append any translated bytes to `out`.
    fn feed(&mut self, b: u8, out: &mut VecDeque<u8>) {
        match self.state {
            EscState::Ground => {
                if b == 0x1B {
                    self.state = EscState::Esc;
                } else {
                    out.push_back(b);
                }
            }
            EscState::Esc => match b {
                b'[' => {
                    self.state = EscState::Csi;
                    self.params.clear();
                }
                b'O' => self.state = EscState::EscO,
                0x1B => {
                    // ESC ESC is ZMC's exit code. Emit both immediately
                    // instead of holding the second as a new introducer.
                    out.push_back(0x1B);
                    out.push_back(0x1B);
                    self.state = EscState::Ground;
                }
                _ => {
                    // Not an introducer we handle: pass ESC and the byte on
                    // verbatim (some CP/M apps use ESC-prefixed commands).
                    out.push_back(0x1B);
                    out.push_back(b);
                    self.state = EscState::Ground;
                }
            },
            EscState::EscO => {
                self.emit_cursor(b, out);
                self.state = EscState::Ground;
            }
            EscState::Csi => {
                if (0x20..=0x3f).contains(&b) {
                    // Parameter / intermediate byte (digits, ';', etc.).
                    self.params.push(b);
                    if self.params.len() > 8 {
                        // Too long to be a known single-keystroke sequence.
                        self.flush_partial(out);
                    }
                } else if (0x40..=0x7e).contains(&b) {
                    self.emit_csi(b, out);
                    self.state = EscState::Ground;
                    self.params.clear();
                } else {
                    // Unexpected control byte: emit what we have, retry b.
                    self.flush_partial(out);
                    self.feed(b, out);
                }
            }
        }
    }

    /// Translate a completed CSI sequence (final byte + collected params).
    fn emit_csi(&self, final_byte: u8, out: &mut VecDeque<u8>) {
        let p = self.params.as_slice();
        match (p, final_byte) {
            ([], b'A') => out.push_back(0x05), // Cursor Up       ^E
            ([], b'B') => out.push_back(0x18), // Cursor Down     ^X
            ([], b'C') => out.push_back(0x04), // Cursor Right    ^D
            ([], b'D') => out.push_back(0x13), // Cursor Left     ^S
            ([], b'H') => {                     // Home            ^Q ^S
                out.push_back(0x11);
                out.push_back(0x13);
            }
            ([], b'F') => {                     // End             ^Q ^D
                out.push_back(0x11);
                out.push_back(0x04);
            }
            ([b'5'], b'~') => out.push_back(0x12), // Page Up      ^R
            ([b'6'], b'~') => out.push_back(0x03), // Page Down    ^C
            ([b'3'], b'~') => out.push_back(0x07), // Delete Right ^G
            ([b'2'], b'~') => out.push_back(0x16), // Insert       ^V
            _ => {
                // Unrecognised sequence: emit verbatim so nothing is lost.
                out.push_back(0x1B);
                out.push_back(b'[');
                for &x in p {
                    out.push_back(x);
                }
                out.push_back(final_byte);
            }
        }
    }

    /// Final byte of an `ESC O` sequence (application cursor-key mode).
    fn emit_cursor(&self, b: u8, out: &mut VecDeque<u8>) {
        match b {
            b'A' => out.push_back(0x05),
            b'B' => out.push_back(0x18),
            b'C' => out.push_back(0x04),
            b'D' => out.push_back(0x13),
            b'H' => {
                out.push_back(0x11);
                out.push_back(0x13);
            }
            b'F' => {
                out.push_back(0x11);
                out.push_back(0x04);
            }
            _ => {
                out.push_back(0x1B);
                out.push_back(b'O');
                out.push_back(b);
            }
        }
    }

    /// Emit the bytes of an incomplete escape sequence as literals.
    fn flush_partial(&mut self, out: &mut VecDeque<u8>) {
        match self.state {
            EscState::Esc => out.push_back(0x1B),
            EscState::Csi => {
                out.push_back(0x1B);
                out.push_back(b'[');
                for &x in &self.params {
                    out.push_back(x);
                }
            }
            EscState::EscO => {
                out.push_back(0x1B);
                out.push_back(b'O');
            }
            EscState::Ground => {}
        }
        self.state = EscState::Ground;
        self.params.clear();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum TermMode {
    Unset,
    Poll,
    Timed(u8),
    Block,
}

pub struct Console {
    initial_termios: Option<Termios>,
    term_mode: TermMode,
    pending: VecDeque<u8>,
    translator: KeyTranslator,
}

impl Console {
    pub fn new() -> Console {
        let initial_termios = Termios::from_fd(STDIN_FD).ok();

        let mut c = Console {
            initial_termios,
            term_mode: TermMode::Unset,
            pending: VecDeque::new(),
            translator: KeyTranslator::new(),
        };

        c.set_mode(TermMode::Poll);
        c
    }

    fn set_mode(&mut self, mode: TermMode) {
        if self.term_mode == mode {
            return;
        }
        if let Some(initial) = self.initial_termios {
            let mut new_term = initial.clone();
            new_term.c_iflag &= !(IXON | ICRNL);
            // &=!ISIG: disable SIGINT (^C), SIGTSTP (^Z), SIGQUIT (^\)
            new_term.c_lflag &= !(ISIG | ECHO | ICANON | IEXTEN);
            match mode {
                TermMode::Unset | TermMode::Poll => {
                    new_term.c_cc[VMIN] = 0;
                    new_term.c_cc[VTIME] = 0;
                }
                TermMode::Timed(t) => {
                    new_term.c_cc[VMIN] = 0;
                    new_term.c_cc[VTIME] = t;
                }
                TermMode::Block => {
                    new_term.c_cc[VMIN] = 1;
                    new_term.c_cc[VTIME] = 0;
                }
            }
            tcsetattr(STDIN_FD, TCSANOW, &new_term).unwrap();
        }
        self.term_mode = mode;
    }

    pub fn status(&mut self) -> bool {
        if !self.pending.is_empty() {
            return true;
        }

        self.set_mode(TermMode::Poll);
        let mut buf = [0u8; 1];

        loop {
            // Non-blocking read: all bytes of a key press are usually already
            // queued here by the terminal.
            let n = stdin().read(&mut buf).unwrap_or(0);
            if n == 1 {
                self.translator.feed(buf[0], &mut self.pending);
                if !self.pending.is_empty() {
                    return true;
                }
                continue;
            }

            // No byte immediately available.  If an escape sequence is in
            // progress, wait briefly for the rest of it.
            if self.translator.in_escape() {
                self.set_mode(TermMode::Timed(ESC_TIMEOUT_TENTHS));
                let m = stdin().read(&mut buf).unwrap_or(0);
                self.set_mode(TermMode::Poll);
                if m == 1 {
                    self.translator.feed(buf[0], &mut self.pending);
                    if !self.pending.is_empty() {
                        return true;
                    }
                    continue;
                }
                // Timeout: pass the partial sequence through as literals.
                self.translator.flush_partial(&mut self.pending);
                return !self.pending.is_empty();
            }

            // Nothing to do; avoid 100% CPU usage waiting for input.
            thread::sleep(Duration::from_nanos(100));
            return false;
        }
    }

    pub fn read(&mut self) -> u8 {
        if self.pending.is_empty() {
            // Keep the original blocking semantics: the ^_^_ exit detection
            // in the machine reads a second byte without checking status().
            self.set_mode(TermMode::Block);
            let mut buf = [0u8; 1];
            loop {
                let n = stdin().read(&mut buf).unwrap_or(0);
                if n == 1 {
                    self.translator.feed(buf[0], &mut self.pending);
                    if !self.pending.is_empty() {
                        break;
                    }
                }
            }
            self.set_mode(TermMode::Poll);
        }
        self.pending.pop_front().unwrap()
    }

    pub fn put(&mut self, ch: u8) {
        print!("{}", ch as char);
        stdout().flush().unwrap();
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        if let Some(initial) = self.initial_termios {
            tcsetattr(STDIN_FD, TCSANOW, &initial).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn translate(bytes: &[u8]) -> Vec<u8> {
        let mut t = KeyTranslator::new();
        let mut out = VecDeque::new();
        for &b in bytes {
            t.feed(b, &mut out);
        }
        t.flush_partial(&mut out);
        out.into_iter().collect()
    }

    #[test]
    fn cursor_keys() {
        assert_eq!(translate(&[0x1B, b'[', b'A']), vec![0x05]); // up
        assert_eq!(translate(&[0x1B, b'[', b'B']), vec![0x18]); // down
        assert_eq!(translate(&[0x1B, b'[', b'C']), vec![0x04]); // right
        assert_eq!(translate(&[0x1B, b'[', b'D']), vec![0x13]); // left
    }

    #[test]
    fn paging_and_edit_keys() {
        assert_eq!(translate(&[0x1B, b'[', b'5', b'~']), vec![0x12]); // pgup
        assert_eq!(translate(&[0x1B, b'[', b'6', b'~']), vec![0x03]); // pgdn
        assert_eq!(translate(&[0x1B, b'[', b'3', b'~']), vec![0x07]); // del
        assert_eq!(translate(&[0x1B, b'[', b'2', b'~']), vec![0x16]); // ins
    }

    #[test]
    fn home_end_are_two_byte_sequences() {
        assert_eq!(translate(&[0x1B, b'[', b'H']), vec![0x11, 0x13]); // ^Q^S
        assert_eq!(translate(&[0x1B, b'[', b'F']), vec![0x11, 0x04]); // ^Q^D
    }

    #[test]
    fn application_cursor_keys() {
        assert_eq!(translate(&[0x1B, b'O', b'A']), vec![0x05]);
        assert_eq!(translate(&[0x1B, b'O', b'D']), vec![0x13]);
        assert_eq!(translate(&[0x1B, b'O', b'H']), vec![0x11, 0x13]);
    }

    #[test]
    fn plain_bytes_and_backspace_pass_through() {
        assert_eq!(translate(b"ABC\r\n"), b"ABC\r\n".to_vec());
        assert_eq!(translate(&[0x08, 0x7F]), vec![0x08, 0x7F]);
    }

    #[test]
    fn lone_esc_passes_through() {
        assert_eq!(translate(&[0x1B]), vec![0x1B]);
    }

    #[test]
    fn double_esc_is_emitted_immediately_for_zmc_exit() {
        let mut t = KeyTranslator::new();
        let mut out = VecDeque::new();
        t.feed(0x1B, &mut out);
        t.feed(0x1B, &mut out);
        assert_eq!(out.into_iter().collect::<Vec<_>>(), vec![0x1B, 0x1B]);
        assert!(!t.in_escape());
    }

    #[test]
    fn esc_plus_plain_char_is_preserved() {
        // e.g. an app that uses ESC-prefixed commands
        assert_eq!(translate(&[0x1B, b'x']), vec![0x1B, b'x']);
    }

    #[test]
    fn unknown_csi_is_not_lost() {
        assert_eq!(
            translate(&[0x1B, b'[', b'1', b'5', b'~']),
            vec![0x1B, b'[', b'1', b'5', b'~']
        );
    }

    #[test]
    fn text_with_embedded_sequence() {
        let mut input = b"abc".to_vec();
        input.extend_from_slice(&[0x1B, b'[', b'A']);
        input.extend_from_slice(b"def");
        let mut expected = b"abc".to_vec();
        expected.push(0x05);
        expected.extend_from_slice(b"def");
        assert_eq!(translate(&input), expected);
    }
}

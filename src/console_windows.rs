use std::collections::VecDeque;
use std::io::{Write, stdout};
use std::time::Duration;

use crossterm::terminal;
use crossterm::event;
use crossterm::queue;
use crossterm::style;

pub struct Console {
    // One key event can produce two bytes (Home/End = ^Q ^S / ^Q ^D),
    // while the machine reads the console one byte at a time.
    pending: VecDeque<u8>,
}

impl Console {
    pub fn new() -> Console {
        terminal::enable_raw_mode().unwrap();

        Console {
            pending: VecDeque::new(),
        }
    }
}

impl Console {
    pub fn status(&mut self) -> bool {
        if !self.pending.is_empty() {
            return true;
        }
        loop {
            if event::poll(Duration::from_nanos(100)).unwrap() {
                let event = event::read().unwrap();
                append_event(event, &mut self.pending);
                if !self.pending.is_empty() {
                    return true;
                }
                // The event was not a valid key, ignore and retry.
            } else {
                return false;
            }
        }
    }

    pub fn read(&mut self) -> u8 {
        if self.pending.is_empty() {
            // Preserve the original blocking semantics: the ^_^_ exit
            // detection in the machine reads a second byte without checking
            // status() first.
            loop {
                let event = event::read().unwrap();
                append_event(event, &mut self.pending);
                if !self.pending.is_empty() {
                    break;
                }
            }
        }
        self.pending.pop_front().unwrap()
    }

    pub fn put(&mut self, ch: u8) {
        queue!(stdout(), style::Print(ch as char)).unwrap();
        stdout().flush().unwrap();
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        terminal::disable_raw_mode().unwrap();
    }
}

/// Map a crossterm key event to the WordStar control codes CP/M expects.
fn append_event(event: event::Event, out: &mut VecDeque<u8>) {
    if let event::Event::Key(k) = event {
        match k.code {
            event::KeyCode::Char(c) => {
                if k.modifiers == event::KeyModifiers::NONE ||
                        k.modifiers == event::KeyModifiers::SHIFT {
                    if ' ' <= c && c <= '~' {
                        // Valid ASCII, not control, char
                        out.push_back(c as u8);
                    }
                } else if k.modifiers == event::KeyModifiers::CONTROL {
                    if '`' <= c && c <= '~' {
                        // Valid control range
                        out.push_back(c as u8 - '`' as u8);
                    }
                }
            }
            event::KeyCode::Up => out.push_back(0x05),    // Cursor Up    ^E
            event::KeyCode::Down => out.push_back(0x18),  // Cursor Down  ^X
            event::KeyCode::Right => out.push_back(0x04), // Cursor Right ^D
            event::KeyCode::Left => out.push_back(0x13),  // Cursor Left  ^S
            event::KeyCode::PageUp => out.push_back(0x12),   // Page Up    ^R
            event::KeyCode::PageDown => out.push_back(0x03), // Page Down  ^C
            event::KeyCode::Home => {                       // Home       ^Q ^S
                out.push_back(0x11);
                out.push_back(0x13);
            }
            event::KeyCode::End => {                        // End        ^Q ^D
                out.push_back(0x11);
                out.push_back(0x04);
            }
            event::KeyCode::Delete => out.push_back(0x07),  // Delete Right ^G
            event::KeyCode::Insert => out.push_back(0x16),  // Insert toggle ^V
            event::KeyCode::Backspace => out.push_back(0x08), // Delete Left ^H
            event::KeyCode::Enter => out.push_back(13),
            event::KeyCode::Tab => out.push_back(9),
            event::KeyCode::Esc => out.push_back(27),
            _ => {} // BackTab, F(n), media keys, etc.
        }
    }
}

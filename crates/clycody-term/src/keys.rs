//! Encoding keys, pastes and mouse events the way terminals send them.

use clycody_layout::{Chord, Key};
use vt100::MouseProtocolMode;

/// Mouse button of a [`MouseEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    /// Left.
    Left,
    /// Middle.
    Middle,
    /// Right.
    Right,
    /// Wheel up.
    WheelUp,
    /// Wheel down.
    WheelDown,
}

/// A mouse event in screen cells (0-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    /// Button.
    pub button: MouseButton,
    /// Pressed (`true`) or released.
    pub press: bool,
    /// Moved with the button held.
    pub drag: bool,
    /// Column.
    pub col: u16,
    /// Row.
    pub row: u16,
}

/// xterm modifier parameter (1 + shift + 2·alt + 4·ctrl), or `None` for none.
fn modifier(chord: Chord) -> Option<u8> {
    let m = chord.mods;
    let n = u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    (n > 0).then_some(n + 1)
}

pub(crate) fn encode_key(chord: Chord, text: Option<char>, app_cursor: bool) -> Option<Vec<u8>> {
    let m = chord.mods;
    let csi = |code: &str, end: char| match modifier(chord) {
        Some(n) => format!("\x1b[1;{n}{end}").into_bytes(),
        None if app_cursor && code.is_empty() => format!("\x1bO{end}").into_bytes(),
        None => format!("\x1b[{code}{end}").into_bytes(),
    };
    let tilde = |n: u8| match modifier(chord) {
        Some(mods) => format!("\x1b[{n};{mods}~").into_bytes(),
        None => format!("\x1b[{n}~").into_bytes(),
    };
    let alt = |mut bytes: Vec<u8>| {
        if m.alt {
            bytes.insert(0, 0x1b);
        }
        bytes
    };
    Some(match chord.key {
        Key::Char(c) => {
            if let (Some(t), false, false) = (text, m.ctrl, m.alt) {
                return Some(t.to_string().into_bytes());
            }
            if m.ctrl {
                let byte = match c {
                    'a'..='z' => c as u8 - b'a' + 1,
                    '@' | ' ' | '2' | '`' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '/' | '7' => 0x1f,
                    '8' | '?' => 0x7f,
                    _ => return None,
                };
                alt(vec![byte])
            } else {
                let c = if m.shift {
                    c.to_uppercase().next().unwrap_or(c)
                } else {
                    c
                };
                alt(c.to_string().into_bytes())
            }
        }
        Key::Enter => alt(b"\r".to_vec()),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => alt(b"\t".to_vec()),
        Key::BackTab => b"\x1b[Z".to_vec(),
        Key::Esc => alt(b"\x1b".to_vec()),
        Key::Backspace if m.ctrl => alt(vec![0x08]),
        Key::Backspace => alt(vec![0x7f]),
        Key::Up => csi("", 'A'),
        Key::Down => csi("", 'B'),
        Key::Right => csi("", 'C'),
        Key::Left => csi("", 'D'),
        Key::Home => csi("", 'H'),
        Key::End => csi("", 'F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => {
            let end = b"PQRS"[usize::from(n - 1)] as char;
            match modifier(chord) {
                Some(mods) => format!("\x1b[1;{mods}{end}").into_bytes(),
                None => format!("\x1bO{end}").into_bytes(),
            }
        }
        Key::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
        Key::F(_) => return None,
    })
}

pub(crate) fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    // Terminals send Enter as CR; pasted newlines too.
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        // A paste must not be able to end the bracket early.
        let text = text.replace("\x1b[201~", "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

pub(crate) fn encode_mouse(ev: MouseEvent, mode: MouseProtocolMode, sgr: bool) -> Option<Vec<u8>> {
    use MouseProtocolMode as M;
    let wheel = matches!(ev.button, MouseButton::WheelUp | MouseButton::WheelDown);
    let wanted = match mode {
        M::None => false,
        M::Press => ev.press && !ev.drag,
        M::PressRelease => !ev.drag,
        M::ButtonMotion | M::AnyMotion => true,
    };
    if !wanted || (wheel && !ev.press) {
        return None;
    }
    let mut code: u16 = match ev.button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    if ev.drag {
        code += 32;
    }
    if sgr {
        let end = if ev.press { 'M' } else { 'm' };
        return Some(format!("\x1b[<{code};{};{}{end}", ev.col + 1, ev.row + 1).into_bytes());
    }
    // X10 encoding: release is button 3, positions offset by 32 and capped.
    if !ev.press {
        code = 3;
    }
    let pos = |n: u16| u8::try_from(n + 33).unwrap_or(255);
    Some(vec![
        0x1b,
        b'[',
        b'M',
        u8::try_from(code + 32).unwrap_or(255),
        pos(ev.col),
        pos(ev.row),
    ])
}

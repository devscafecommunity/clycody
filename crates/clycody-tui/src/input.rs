//! Backend-independent input events, translated from crossterm.

use clycody_layout::{Chord, Key, Mods};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

/// A key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput {
    /// Normalized chord, used for binding lookup.
    pub chord: Chord,
    /// Text to insert when the key is typed without Ctrl/Alt.
    pub text: Option<char>,
}

impl KeyInput {
    /// Key without modifiers.
    pub fn plain(key: Key) -> Self {
        Self::with(Mods::NONE, key)
    }

    /// Key with modifiers (text derived for unmodified/shifted chars).
    pub fn with(mods: Mods, key: Key) -> Self {
        let text = match key {
            Key::Char(c) if !mods.ctrl && !mods.alt => Some(c),
            _ => None,
        };
        Self {
            chord: Chord::new(mods, key),
            text,
        }
    }
}

/// Mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Primary.
    Left,
    /// Wheel click.
    Middle,
    /// Secondary.
    Right,
}

/// Kind of mouse event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    /// Button pressed.
    Down(Button),
    /// Button released.
    Up(Button),
    /// Moved with a button held.
    Drag(Button),
    /// Wheel up.
    ScrollUp,
    /// Wheel down.
    ScrollDown,
    /// Wheel tilted left.
    ScrollLeft,
    /// Wheel tilted right.
    ScrollRight,
}

/// A mouse event at a terminal cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseInput {
    /// Kind.
    pub kind: MouseKind,
    /// Column.
    pub col: u16,
    /// Row.
    pub row: u16,
    /// Modifiers held.
    pub mods: Mods,
}

/// Input delivered to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputEvent {
    /// Key press or repeat.
    Key(KeyInput),
    /// Mouse action.
    Mouse(MouseInput),
    /// Bracketed paste.
    Paste(String),
    /// Terminal resized to `(cols, rows)`.
    Resize(u16, u16),
}

fn mods(m: KeyModifiers) -> Mods {
    Mods {
        ctrl: m.contains(KeyModifiers::CONTROL),
        alt: m.contains(KeyModifiers::ALT),
        shift: m.contains(KeyModifiers::SHIFT),
    }
}

/// Translates a crossterm event. Returns `None` for events clycody ignores
/// (key releases, bare mouse motion, focus changes).
pub fn translate(ev: Event) -> Option<InputEvent> {
    match ev {
        Event::Key(k) => translate_key(k).map(InputEvent::Key),
        Event::Mouse(m) => translate_mouse(m).map(InputEvent::Mouse),
        Event::Paste(s) => Some(InputEvent::Paste(s)),
        Event::Resize(c, r) => Some(InputEvent::Resize(c, r)),
        _ => None,
    }
}

fn translate_key(k: KeyEvent) -> Option<KeyInput> {
    if k.kind == KeyEventKind::Release {
        return None;
    }
    let mut m = mods(k.modifiers);
    let key = match k.code {
        KeyCode::Char(c) if m.ctrl => match c {
            // Legacy terminals send Ctrl+\\ as 0x1c, which crossterm reports as Ctrl+4.
            '4' => Key::Char('\\'),
            '7' => Key::Char('/'),
            c => Key::Char(c),
        },
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Null => {
            m.ctrl = true;
            Key::Char(' ')
        }
        KeyCode::F(n) => Key::F(n),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => {
            m.shift = false;
            Key::BackTab
        }
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Insert => Key::Insert,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => return None,
    };
    Some(KeyInput::with(m, key))
}

fn button(b: MouseButton) -> Button {
    match b {
        MouseButton::Left => Button::Left,
        MouseButton::Middle => Button::Middle,
        MouseButton::Right => Button::Right,
    }
}

fn translate_mouse(m: MouseEvent) -> Option<MouseInput> {
    let kind = match m.kind {
        MouseEventKind::Down(b) => MouseKind::Down(button(b)),
        MouseEventKind::Up(b) => MouseKind::Up(button(b)),
        MouseEventKind::Drag(b) => MouseKind::Drag(button(b)),
        MouseEventKind::ScrollUp => MouseKind::ScrollUp,
        MouseEventKind::ScrollDown => MouseKind::ScrollDown,
        MouseEventKind::ScrollLeft => MouseKind::ScrollLeft,
        MouseEventKind::ScrollRight => MouseKind::ScrollRight,
        _ => return None,
    };
    Some(MouseInput {
        kind,
        col: m.column,
        row: m.row,
        mods: mods(m.modifiers),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventState, MouseEvent};

    fn key(code: KeyCode, m: KeyModifiers) -> Option<InputEvent> {
        translate(Event::Key(KeyEvent {
            code,
            modifiers: m,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }))
    }

    #[test]
    fn keys() {
        let Some(InputEvent::Key(k)) = key(KeyCode::Char('A'), KeyModifiers::SHIFT) else {
            panic!()
        };
        assert_eq!(k.text, Some('A'));
        assert_eq!(k.chord, Chord::parse("shift+a").unwrap());
        let Some(InputEvent::Key(k)) = key(KeyCode::Char('4'), KeyModifiers::CONTROL) else {
            panic!()
        };
        assert_eq!(k.chord, Chord::parse("ctrl+\\").unwrap());
        assert_eq!(k.text, None);
        let Some(InputEvent::Key(k)) = key(KeyCode::BackTab, KeyModifiers::SHIFT) else {
            panic!()
        };
        assert_eq!(k.chord.key, Key::BackTab);
        assert!(!k.chord.mods.shift);
        let Some(InputEvent::Key(k)) = key(KeyCode::Null, KeyModifiers::NONE) else {
            panic!()
        };
        assert_eq!(k.chord, Chord::parse("ctrl+space").unwrap());
        assert!(key(KeyCode::CapsLock, KeyModifiers::NONE).is_none());
        let release = Event::Key(KeyEvent {
            code: KeyCode::Char('a'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Release,
            state: KeyEventState::NONE,
        });
        assert!(translate(release).is_none());
        for code in [
            KeyCode::F(5),
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Insert,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Char('7'),
        ] {
            assert!(key(code, KeyModifiers::CONTROL).is_some());
        }
    }

    #[test]
    fn mouse_and_misc() {
        let ev = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 3,
            row: 4,
            modifiers: KeyModifiers::ALT,
        });
        let Some(InputEvent::Mouse(m)) = translate(ev) else {
            panic!()
        };
        assert_eq!(
            (m.kind, m.col, m.row, m.mods.alt),
            (MouseKind::Drag(Button::Left), 3, 4, true)
        );
        let moved = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert!(translate(moved).is_none());
        for (k, want) in [
            (
                MouseEventKind::Down(MouseButton::Middle),
                MouseKind::Down(Button::Middle),
            ),
            (
                MouseEventKind::Up(MouseButton::Right),
                MouseKind::Up(Button::Right),
            ),
            (MouseEventKind::ScrollUp, MouseKind::ScrollUp),
            (MouseEventKind::ScrollDown, MouseKind::ScrollDown),
            (MouseEventKind::ScrollLeft, MouseKind::ScrollLeft),
            (MouseEventKind::ScrollRight, MouseKind::ScrollRight),
        ] {
            let ev = Event::Mouse(MouseEvent {
                kind: k,
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE,
            });
            assert!(matches!(translate(ev), Some(InputEvent::Mouse(m)) if m.kind == want));
        }
        assert_eq!(
            translate(Event::Paste("x".into())),
            Some(InputEvent::Paste("x".into()))
        );
        assert_eq!(
            translate(Event::Resize(80, 24)),
            Some(InputEvent::Resize(80, 24))
        );
        assert!(translate(Event::FocusGained).is_none());
        assert_eq!(KeyInput::plain(Key::Enter).text, None);
    }
}

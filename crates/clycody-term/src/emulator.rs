//! Screen state of one terminal session.

use std::num::NonZeroU16;

use vt100::{Callbacks, MouseProtocolEncoding, MouseProtocolMode, Screen};

use crate::keys::{self, MouseEvent};
use clycody_layout::Chord;

/// A colour as the program asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// The terminal's default.
    #[default]
    Default,
    /// One of the 256 palette colours.
    Indexed(u8),
    /// True colour.
    Rgb(u8, u8, u8),
}

impl From<vt100::Color> for Color {
    fn from(c: vt100::Color) -> Self {
        match c {
            vt100::Color::Default => Self::Default,
            vt100::Color::Idx(i) => Self::Indexed(i),
            vt100::Color::Rgb(r, g, b) => Self::Rgb(r, g, b),
        }
    }
}

/// One cell of the visible grid.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cell {
    /// Text (one grapheme; empty for blank cells and the right half of wide ones).
    pub text: String,
    /// Foreground.
    pub fg: Color,
    /// Background.
    pub bg: Color,
    /// Bold.
    pub bold: bool,
    /// Dim.
    pub dim: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
    /// Foreground and background swapped.
    pub inverse: bool,
    /// The right half of a wide character.
    pub continuation: bool,
}

/// What the program asked of its terminal while output was processed.
#[derive(Debug, Default)]
struct Replies {
    /// Bytes to write back to the program (answers to queries).
    out: Vec<u8>,
    /// Window title set with OSC 0 / 2.
    title: Option<String>,
    /// The program rang the bell.
    bell: bool,
}

impl Callbacks for Replies {
    fn audible_bell(&mut self, _: &mut Screen) {
        self.bell = true;
    }

    fn set_window_title(&mut self, _: &mut Screen, title: &[u8]) {
        self.title = Some(String::from_utf8_lossy(title).into_owned());
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, c, first) {
            // Device status: "OK".
            (None, 'n', 5) => self.out.extend_from_slice(b"\x1b[0n"),
            // Cursor position report, 1-based.
            (None, 'n', 6) => {
                let (row, col) = screen.cursor_position();
                self.out
                    .extend_from_slice(format!("\x1b[{};{}R", row + 1, col + 1).as_bytes());
            }
            // Primary device attributes: a VT220 with ANSI colour.
            (None, 'c', 0) => self.out.extend_from_slice(b"\x1b[?62;22c"),
            // Secondary device attributes.
            (Some(b'>'), 'c', 0) => self.out.extend_from_slice(b"\x1b[>1;10;0c"),
            _ => {}
        }
    }
}

/// A terminal screen fed by a program's output.
pub struct Emulator {
    parser: vt100::Parser<Replies>,
}

impl std::fmt::Debug for Emulator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (rows, cols) = self.size();
        f.debug_struct("Emulator")
            .field("rows", &rows)
            .field("cols", &cols)
            .finish_non_exhaustive()
    }
}

fn nz(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n.max(1)).unwrap_or(NonZeroU16::MIN)
}

impl Emulator {
    /// A blank screen of `rows` x `cols` keeping `scrollback` lines of history.
    pub fn new(rows: u16, cols: u16, scrollback: usize) -> Self {
        Self {
            parser: vt100::Parser::new_with_callbacks(
                nz(rows),
                nz(cols),
                scrollback,
                Replies::default(),
            ),
        }
    }

    /// Feeds program output. Returns the bytes to write back to the program
    /// (answers to its queries), usually none.
    pub fn process(&mut self, bytes: &[u8]) -> Vec<u8> {
        // New output shows the live screen, as terminals do.
        self.parser.screen_mut().set_scrollback(0);
        self.parser.process(bytes);
        std::mem::take(&mut self.parser.callbacks_mut().out)
    }

    /// Rows and columns.
    pub fn size(&self) -> (u16, u16) {
        let (r, c) = self.parser.screen().size();
        (r.get(), c.get())
    }

    /// Changes the screen size (the program is told separately, through the PTY).
    pub fn resize(&mut self, rows: u16, cols: u16) {
        if self.size() != (rows.max(1), cols.max(1)) {
            self.parser.set_size(nz(rows), nz(cols));
        }
    }

    /// Cell at visible `(row, col)`, taking the scrollback position into account.
    pub fn cell(&self, row: u16, col: u16) -> Option<Cell> {
        let c = self.parser.screen().cell(row, col)?;
        Some(Cell {
            text: c.contents().to_string(),
            fg: c.fgcolor().into(),
            bg: c.bgcolor().into(),
            bold: c.bold(),
            dim: c.dim(),
            italic: c.italic(),
            underline: c.underline(),
            inverse: c.inverse(),
            continuation: c.is_wide_continuation(),
        })
    }

    /// Cursor `(row, col)`, or `None` when hidden or scrolled into history.
    pub fn cursor(&self) -> Option<(u16, u16)> {
        let s = self.parser.screen();
        (!s.hide_cursor() && s.scrollback() == 0).then(|| s.cursor_position())
    }

    /// Lines scrolled back into history (0: the live screen).
    pub fn scrollback(&self) -> usize {
        self.parser.screen().scrollback()
    }

    /// Scrolls history by `delta` lines (positive: further back).
    pub fn scroll(&mut self, delta: isize) {
        let s = self.parser.screen_mut();
        let to = s.scrollback().saturating_add_signed(delta);
        s.set_scrollback(to);
    }

    /// Back to the live screen.
    pub fn scroll_to_bottom(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    /// Visible text from `(row, col)` to `(row, col)` (inclusive start,
    /// exclusive end), lines joined with `\n`.
    pub fn text(&self, start: (u16, u16), end: (u16, u16)) -> String {
        self.parser
            .screen()
            .contents_between(start.0, start.1, end.0, end.1)
    }

    /// The whole visible screen as text (tests, debugging).
    pub fn contents(&self) -> String {
        self.parser.screen().contents()
    }

    /// Title the program set, if any.
    pub fn title(&self) -> Option<&str> {
        self.parser.callbacks().title.as_deref()
    }

    /// Whether the bell rang since the last call.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.parser.callbacks_mut().bell)
    }

    /// The program uses the alternate screen (a full-screen app such as an editor).
    pub fn alternate_screen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    /// Whether the program asked for mouse events.
    pub fn wants_mouse(&self) -> bool {
        self.parser.screen().mouse_protocol_mode() != MouseProtocolMode::None
    }

    /// Bytes for a key press, or `None` for keys a terminal can't send.
    pub fn encode_key(&self, chord: Chord, text: Option<char>) -> Option<Vec<u8>> {
        keys::encode_key(chord, text, self.parser.screen().application_cursor())
    }

    /// Bytes for pasted text (bracketed when the program asked for it).
    pub fn encode_paste(&self, text: &str) -> Vec<u8> {
        keys::encode_paste(text, self.parser.screen().bracketed_paste())
    }

    /// Bytes for a mouse event, if the program asked for that kind of event.
    pub fn encode_mouse(&self, ev: MouseEvent) -> Option<Vec<u8>> {
        let s = self.parser.screen();
        let mode = s.mouse_protocol_mode();
        let sgr = s.mouse_protocol_encoding() == MouseProtocolEncoding::Sgr;
        keys::encode_mouse(ev, mode, sgr)
    }
}

//! Quick actions: the column of icons on the right of the command center.
//! Left and Right go between it and the list.

use clycody_layout::{Action, Key, Rect};

use crate::app::App;
use crate::input::KeyInput;

/// A button: its icon in the theme (`icons.actions`), name and action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quick {
    /// Key of the icon.
    pub icon: &'static str,
    /// Shown while the button is chosen.
    pub label: &'static str,
    /// What it does.
    pub action: Action,
}

const fn quick(icon: &'static str, label: &'static str, action: Action) -> Quick {
    Quick {
        icon,
        label,
        action,
    }
}

/// The buttons, top to bottom.
pub const QUICK: &[Quick] = &[
    quick("search", "Search everywhere", Action::SearchWorkspace),
    quick("terminal", "New terminal", Action::TerminalNew),
    quick("agents", "Agents", Action::AgentsFocus),
    quick("tunnels", "Servers and tunnels", Action::TunnelsToggle),
    quick("databases", "Databases", Action::DatabasesToggle),
    quick("docker", "Docker", Action::DockerToggle),
];

/// Columns of the bar, with the line beside it.
pub const WIDTH: u16 = 6;
/// Rows from one button to the next.
const STEP: u16 = 2;
/// A narrower command center has no bar.
const MIN_WIDTH: u16 = 40;

/// Divides the inside of the command center into list and bar.
pub fn split(inner: Rect) -> (Rect, Rect) {
    let w = if inner.w < MIN_WIDTH { 0 } else { WIDTH };
    inner.take_left(inner.w - w)
}

/// The buttons that fit in `bar`, with their places. Each takes the blank row
/// below it too, which makes it easier to click.
pub fn buttons(bar: Rect) -> impl Iterator<Item = (usize, Rect)> {
    let fits = if bar.w == 0 { 0 } else { bar.h.div_ceil(STEP) };
    (0..QUICK.len().min(fits as usize)).map(move |i| {
        let y = bar.y + i as u16 * STEP;
        let h = STEP.min(bar.bottom() - y);
        (i, Rect::new(bar.x + 1, y, bar.w - 1, h))
    })
}

impl App {
    /// A key that belongs to the bar. Returns whether it was used.
    pub(crate) fn quick_key(&mut self, key: KeyInput) -> bool {
        if !self.in_center() || key.chord.mods.alt {
            return false;
        }
        let Some(p) = self.palette.as_mut() else {
            return false;
        };
        let n = buttons(p.bar).count();
        match (key.chord.key, p.quick) {
            (Key::Left | Key::Right, None) if n > 0 => p.quick = Some(0),
            (Key::Left | Key::Right | Key::Tab | Key::BackTab, _) => {
                let used = p.quick.take().is_some();
                return used || !matches!(key.chord.key, Key::Tab | Key::BackTab);
            }
            (Key::Up, Some(i)) => p.quick = Some((i + n.max(1) - 1) % n.max(1)),
            (Key::Down, Some(i)) => p.quick = Some((i + 1) % n.max(1)),
            (Key::Enter, Some(i)) => self.quick_run(i),
            // Typing searches, wherever the highlight is.
            (Key::Char(_) | Key::Backspace, _) => {
                p.quick = None;
                return false;
            }
            _ => return false,
        }
        true
    }

    /// Runs button `i`.
    pub(crate) fn quick_run(&mut self, i: usize) {
        if let Some(q) = QUICK.get(i) {
            self.close_palette();
            self.run(q.action);
        }
    }
}

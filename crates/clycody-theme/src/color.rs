//! Colour values in theme files.

use serde_json::{Map, Value};

/// A colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// The terminal's own default (foreground or background).
    Default,
    /// One of the terminal's 256 palette colours (0–15 follow its theme).
    Indexed(u8),
    /// True colour.
    Rgb(u8, u8, u8),
}

const NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "brightBlack",
    "brightRed",
    "brightGreen",
    "brightYellow",
    "brightBlue",
    "brightMagenta",
    "brightCyan",
    "brightWhite",
];

/// Parses `"#rrggbb"`, `"#rgb"`, a palette reference `"$name"`, `"default"`,
/// an ANSI colour name (`"red"`, `"brightBlue"`) or a number 0–255.
pub(crate) fn parse(v: &Value, palette: &Map<String, Value>) -> Result<Color, String> {
    parse_depth(v, palette, 0)
}

fn parse_depth(v: &Value, palette: &Map<String, Value>, depth: u8) -> Result<Color, String> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .map(Color::Indexed)
            .ok_or_else(|| format!("{n} is not a palette index (0 to 255)")),
        Value::String(s) => {
            if let Some(name) = s.strip_prefix('$') {
                let target = palette
                    .get(name)
                    .ok_or_else(|| format!("unknown palette colour ${name}"))?;
                if depth > 8 {
                    return Err(format!("palette colour ${name} refers to itself"));
                }
                return parse_depth(target, palette, depth + 1);
            }
            if s == "default" || s == "none" {
                return Ok(Color::Default);
            }
            if let Some(i) = NAMES.iter().position(|n| n == s) {
                return Ok(Color::Indexed(i as u8));
            }
            hex(s).ok_or_else(|| {
                format!("\"{s}\" is not a colour (use #rrggbb, $palette, default, red… or 0-255)")
            })
        }
        _ => Err("a colour must be a string or a number".into()),
    }
}

fn hex(s: &str) -> Option<Color> {
    let h = s.strip_prefix('#')?;
    let digit = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
    match h.len() {
        6 => Some(Color::Rgb(digit(0, 2)?, digit(2, 2)?, digit(4, 2)?)),
        3 => {
            let d = |i| digit(i, 1).map(|v| v * 17);
            Some(Color::Rgb(d(0)?, d(1)?, d(2)?))
        }
        _ => None,
    }
}

/// Nearest xterm 256-colour index (for terminals without true colour).
pub fn rgb_to_256(r: u8, g: u8, b: u8) -> u8 {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let near = |v: u8| -> usize {
        STEPS
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| (i32::from(**s) - i32::from(v)).abs())
            .map_or(0, |(i, _)| i)
    };
    let (ri, gi, bi) = (near(r), near(g), near(b));
    let cube = (STEPS[ri], STEPS[gi], STEPS[bi]);
    let dist = |c: (u8, u8, u8)| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(c.0, r) + d(c.1, g) + d(c.2, b)
    };
    // The 24 greys often fit better than the cube.
    let avg = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let gi_ = ((avg.saturating_sub(8)) / 10).min(23) as u8;
    let grey_v = 8 + gi_ * 10;
    if dist((grey_v, grey_v, grey_v)) < dist(cube) {
        232 + gi_
    } else {
        16 + 36 * ri as u8 + 6 * gi as u8 + bi as u8
    }
}

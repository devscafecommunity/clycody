use std::time::{Duration, Instant};

use clycody_layout::{Chord, Key, Mods};
use crossbeam_channel::unbounded;

use crate::{Color, Emulator, MouseButton, MouseEvent, PtyManager, SpawnSpec, TermEvent, TermId};

fn chord(s: &str) -> Chord {
    Chord::parse(s).unwrap()
}

#[test]
fn screen_colours_cursor_and_title() {
    let mut e = Emulator::new(5, 20, 100);
    let reply = e.process(b"\x1b]0;my title\x07hi \x1b[1;31mred\x1b[0m \x1b[38;2;1;2;3mrgb\x1b[6n");
    assert_eq!(e.title(), Some("my title"));
    assert_eq!(
        String::from_utf8(reply).unwrap(),
        "\x1b[1;11R",
        "cursor report, 1-based"
    );
    let r = e.cell(0, 3).unwrap();
    assert_eq!(
        (r.text.as_str(), r.fg, r.bold),
        ("r", Color::Indexed(1), true)
    );
    assert_eq!(e.cell(0, 7).unwrap().fg, Color::Rgb(1, 2, 3));
    assert_eq!(e.cell(0, 0).unwrap().fg, Color::Default);
    assert_eq!(e.cursor(), Some((0, 10)));
    // Device attributes are answered; hidden cursor is reported as none.
    assert_eq!(e.process(b"\x1b[c"), b"\x1b[?62;22c");
    e.process(b"\x1b[?25l");
    assert_eq!(e.cursor(), None);
    // Wide characters take two cells.
    e.process(b"\r\n\xe7\x8c\xab!");
    assert_eq!(e.cell(1, 0).unwrap().text, "猫");
    assert!(e.cell(1, 1).unwrap().continuation);
    assert_eq!(e.cell(1, 2).unwrap().text, "!");
    assert!(!e.take_bell());
    e.process(b"\x07");
    assert!(e.take_bell());
}

#[test]
fn scrollback_resize_and_text() {
    let mut e = Emulator::new(3, 10, 100);
    for i in 0..10 {
        e.process(format!("line {i}\r\n").as_bytes());
    }
    assert_eq!(e.text((0, 0), (0, 10)), "line 8");
    e.scroll(4);
    assert_eq!(e.scrollback(), 4);
    assert_eq!(e.text((0, 0), (0, 10)), "line 4");
    assert_eq!(e.cursor(), None, "no cursor in history");
    e.scroll(-100);
    assert_eq!(e.scrollback(), 0);
    e.scroll(3);
    e.process(b"x");
    assert_eq!(e.scrollback(), 0, "output returns to the live screen");
    assert_eq!(e.text((0, 0), (1, 6)), "line 8\nline 9");
    e.resize(6, 40);
    assert_eq!(e.size(), (6, 40));
    assert!(!e.alternate_screen());
    e.process(b"\x1b[?1049h");
    assert!(e.alternate_screen());
}

#[test]
fn keys_pastes_and_mouse_are_encoded() {
    let mut e = Emulator::new(5, 20, 0);
    let k = |e: &Emulator, c: &str, t: Option<char>| e.encode_key(chord(c), t).unwrap();
    assert_eq!(k(&e, "a", Some('A')), b"A", "typed text wins");
    assert_eq!(k(&e, "ctrl+c", None), [3]);
    assert_eq!(k(&e, "alt+x", None), b"\x1bx");
    assert_eq!(k(&e, "enter", None), b"\r");
    assert_eq!(k(&e, "backspace", None), [0x7f]);
    assert_eq!(k(&e, "up", None), b"\x1b[A");
    assert_eq!(k(&e, "ctrl+right", None), b"\x1b[1;5C");
    assert_eq!(k(&e, "shift+tab", None), b"\x1b[Z");
    assert_eq!(k(&e, "delete", None), b"\x1b[3~");
    assert_eq!(k(&e, "f1", None), b"\x1bOP");
    assert_eq!(k(&e, "f5", None), b"\x1b[15~");
    assert_eq!(k(&e, "ctrl+pageup", None), b"\x1b[5;5~");
    // Application cursor mode (vim, less).
    e.process(b"\x1b[?1h");
    assert_eq!(k(&e, "up", None), b"\x1bOA");
    assert_eq!(e.encode_key(Chord::new(Mods::NONE, Key::F(20)), None), None);

    assert_eq!(e.encode_paste("a\nb"), b"a\rb");
    e.process(b"\x1b[?2004h");
    assert_eq!(e.encode_paste("x\x1b[201~y"), b"\x1b[200~xy\x1b[201~");

    let click = MouseEvent {
        button: MouseButton::Left,
        press: true,
        drag: false,
        col: 4,
        row: 2,
    };
    assert!(!e.wants_mouse());
    assert_eq!(e.encode_mouse(click), None);
    e.process(b"\x1b[?1000h\x1b[?1006h");
    assert!(e.wants_mouse());
    assert_eq!(e.encode_mouse(click).unwrap(), b"\x1b[<0;5;3M");
    let release = MouseEvent {
        press: false,
        ..click
    };
    assert_eq!(e.encode_mouse(release).unwrap(), b"\x1b[<0;5;3m");
    let drag = MouseEvent {
        drag: true,
        ..click
    };
    assert_eq!(
        e.encode_mouse(drag),
        None,
        "press/release mode has no motion"
    );
    let wheel = MouseEvent {
        button: MouseButton::WheelDown,
        ..click
    };
    assert_eq!(e.encode_mouse(wheel).unwrap(), b"\x1b[<65;5;3M");
    e.process(b"\x1b[?1006l");
    assert_eq!(
        e.encode_mouse(click).unwrap(),
        [0x1b, b'[', b'M', 32, 37, 35]
    );
}

/// Collects events until `done` says so (or 10 s pass).
fn collect(
    rx: &crossbeam_channel::Receiver<TermEvent>,
    done: impl Fn(&[TermEvent]) -> bool,
) -> Vec<TermEvent> {
    let mut out = Vec::new();
    let end = Instant::now() + Duration::from_secs(10);
    while !done(&out) && Instant::now() < end {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(50)) {
            out.push(ev);
        }
    }
    out
}

fn output(evs: &[TermEvent]) -> String {
    evs.iter()
        .filter_map(|e| match e {
            TermEvent::Output { bytes, .. } => Some(String::from_utf8_lossy(bytes).into_owned()),
            _ => None,
        })
        .collect()
}

fn exited(evs: &[TermEvent]) -> Option<(Option<u32>, Option<String>)> {
    evs.iter().find_map(|e| match e {
        TermEvent::Exited { code, error, .. } => Some((*code, error.clone())),
        _ => None,
    })
}

fn spec(command: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        command: Some(command.into()),
        args: args.iter().map(ToString::to_string).collect(),
        cwd: std::env::temp_dir(),
        rows: 10,
        cols: 40,
    }
}

#[cfg(unix)]
#[test]
fn real_programs_run_on_a_pty() {
    let (tx, rx) = unbounded();
    let mut m = PtyManager::new(move |ev| {
        let _ = tx.send(ev);
    });
    // Output, environment, size and exit code.
    m.spawn(
        TermId(1),
        spec("sh", &["-c", "printf \"$TERM $(stty size)\"; exit 3"]),
    );
    let evs = collect(&rx, |e| exited(e).is_some());
    assert!(
        output(&evs).contains("xterm-256color 10 40"),
        "{:?}",
        output(&evs)
    );
    assert_eq!(exited(&evs), Some((Some(3), None)));
    m.kill(TermId(1)); // forgets the finished session
    assert!(m.is_empty());

    // Interactive: input is echoed by the terminal, resize is seen, kill ends it.
    m.spawn(TermId(2), spec("sh", &[]));
    m.write(TermId(2), b"echo ready-$((40+2))\r".to_vec());
    let evs = collect(&rx, |e| output(e).contains("ready-42"));
    assert!(output(&evs).contains("ready-42"));
    m.resize(TermId(2), 20, 100);
    m.write(TermId(2), b"stty size\r".to_vec());
    let evs = collect(&rx, |e| output(e).contains("20 100"));
    assert!(output(&evs).contains("20 100"), "{:?}", output(&evs));
    assert_eq!(m.len(), 1);
    m.kill(TermId(2));
    assert!(m.is_empty());
    let evs = collect(&rx, |e| exited(e).is_some());
    assert!(exited(&evs).is_some());

    // A program that does not exist.
    m.spawn(TermId(3), spec("clycody-no-such-program", &[]));
    let evs = collect(&rx, |e| exited(e).is_some());
    let (code, error) = exited(&evs).unwrap();
    assert!(error.is_some() || code != Some(0), "{code:?} {error:?}");
    assert!(crate::find_program("sh").is_some());
    assert!(crate::find_program("clycody-no-such-program").is_none());
}

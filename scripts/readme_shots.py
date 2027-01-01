"""Captures the README screenshots from the real clycody binary.

The binary runs in a pseudo-terminal; pyte keeps its screen, which is drawn as HTML inside a
window frame and photographed with headless Chromium, then trimmed and quantized with ImageMagick.

Needs: a release build (`cargo build --release`), Python with `pyte`, Chromium (the flatpak
`org.chromium.Chromium` by default; set CHROME=chromium for another), ImageMagick, and for the `lsp` shot
rust-analyzer on the stable toolchain.

Usage: python3 scripts/readme_shots.py docs/assets [hero settings agents markdown lsp themes]
"""
import fcntl, html, os, pty, select, struct, subprocess, sys, termios, time, unicodedata
import pyte

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target/release/clycody")
OUT = sys.argv[1]
TMP = os.environ.get("TMPDIR", "/tmp")
CHROME = os.environ.get("CHROME", "flatpak run org.chromium.Chromium").split() + ["--headless=new", "--no-sandbox", "--disable-gpu",
          "--hide-scrollbars", "--force-device-scale-factor=2"]

ANSI = ["000000", "cd0000", "00cd00", "cdcd00", "0000ee", "cd00cd", "00cdcd", "e5e5e5",
        "7f7f7f", "ff0000", "00ff00", "ffff00", "5c5cff", "ff00ff", "00ffff", "ffffff"]
NAMED = {"black": 0, "red": 1, "green": 2, "brown": 3, "blue": 4, "magenta": 5, "cyan": 6, "white": 7,
         "brightblack": 8, "brightred": 9, "brightgreen": 10, "brightbrown": 11, "brightblue": 12,
         "brightmagenta": 13, "brightcyan": 14, "brightwhite": 15}
CW, CH = 8.4, 17  # cell size in CSS px


def col(c, default):
    if c == "default":
        return default
    if c in NAMED:
        return ANSI[NAMED[c]]
    return c if len(c) == 6 else default


def run(args, steps, cols, rows, cwd=ROOT, env_extra=None, settle=1.5):
    screen = pyte.Screen(cols, rows)
    stream = pyte.ByteStream(screen)
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(cwd)
        cfg = os.path.join(TMP, "readme-shot-cfg")
        os.makedirs(cfg, exist_ok=True)
        env = dict(os.environ, TERM="xterm-256color", COLORTERM="truecolor", CLYCODY_NO_KITTY_KEYS="1",
                   XDG_CONFIG_HOME=cfg, SHELL="/bin/sh", ENV="/dev/null", GIT_PAGER="cat", PAGER="cat",
                   PS1="\\[\\e[1;32m\\]clycody\\[\\e[0m\\] \\$ ")
        env.update(env_extra or {})
        os.execve(BIN, [BIN, *args], env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

    def pump(s):
        end = time.time() + s
        while time.time() < end:
            r, _, _ = select.select([fd], [], [], 0.03)
            if r:
                try:
                    stream.feed(os.read(fd, 65536))
                except OSError:
                    return

    def wait_for(text, secs):
        end = time.time() + secs
        while time.time() < end:
            pump(0.25)
            if any(text in l for l in screen.display):
                return True
        return False

    pump(settle)
    for s in steps:
        if isinstance(s, tuple) and s[0] == "wait":
            ok = wait_for(s[1], s[2])
            print("  wait", repr(s[1]), ok, flush=True)
        elif isinstance(s, (int, float)):
            pump(s)
        else:
            os.write(fd, s if isinstance(s, bytes) else s.encode())
            pump(0.35)
    pump(0.6)
    grid = [[screen.buffer[y][x] for x in range(cols)] for y in range(rows)]
    os.write(fd, b"\x11")
    pump(0.3)
    os.write(fd, b"\x11")
    pump(0.3)
    try:
        os.kill(pid, 9)
        os.waitpid(pid, 0)
    except (ProcessLookupError, ChildProcessError):
        pass
    return grid


def grid_html(grid, fg0="f8f8f2", bg0="282a36"):
    out = []
    for row in grid:
        parts, x = [], 0
        while x < len(row):
            ch = row[x]
            data = ch.data or " "
            wide = unicodedata.east_asian_width(data[0]) in "WF" if data.strip() else False
            fg, bg = col(ch.fg, fg0), col(ch.bg, bg0)
            if ch.reverse:
                fg, bg = bg, fg
            st = f"color:#{fg};background:#{bg}"
            if ch.bold:
                st += ";font-weight:bold"
            if ch.italics:
                st += ";font-style:italic"
            if ch.underscore:
                st += ";text-decoration:underline"
            w = 2 if wide else 1
            parts.append(f'<span style="{st};width:{CW * w}px">{html.escape(data)}</span>')
            x += w
        out.append("<div>" + "".join(parts) + "</div>")
    return "".join(out)


def window(grid, title, bg="282a36"):
    return (f'<div class="win"><div class="bar"><i style="background:#ff5f57"></i><i style="background:#febc2e"></i>'
            f'<i style="background:#28c840"></i><span>{html.escape(title)}</span></div>'
            f'<div class="term" style="background:#{bg}">{grid_html(grid, bg0=bg)}</div></div>')


CSS = """<!doctype html><meta charset=utf-8><style>
body{margin:0;padding:24px;background:transparent;display:inline-block}
.win{border-radius:10px;overflow:hidden;box-shadow:0 12px 40px rgba(0,0,0,.45);background:#1e1f29;display:inline-block}
.bar{height:30px;display:flex;align-items:center;gap:8px;padding:0 12px;background:#1e1f29;font:13px sans-serif;color:#9aa0b4}
.bar i{width:12px;height:12px;border-radius:50%;display:inline-block}.bar span{margin-left:10px}
.term{padding:8px 10px;font:14px/17px 'MesloLGS Nerd Font Mono','DejaVu Sans Mono',monospace}
.term div{height:17px;white-space:pre;display:flex}
.term span{display:inline-block;height:17px;overflow:visible;text-align:left}
.grid{display:grid;grid-template-columns:repeat(3,max-content);gap:22px}
.cap{font:600 15px sans-serif;color:#c9cbd6;margin:0 0 6px 4px}
</style>"""


def shoot(name, body, w, h):
    page = os.path.join(TMP, f"readme-shot-{name}.html")
    open(page, "w").write(CSS + body)
    png = os.path.join(OUT, f"{name}.png")
    subprocess.run(CHROME + [f"--window-size={w},{h}", f"--screenshot={png}", f"--default-background-color=00000000",
                             "file://" + page], capture_output=True, timeout=120)
    # Trim the transparent margin and keep a small shadow border.
    subprocess.run(["magick", png, "-trim", "+repage", "-bordercolor", "none", "-border", "12",
                    "-resize", "1760x>", "-strip", "-colors", "256", "-define", "png:compression-level=9",
                    "PNG8:" + png], check=True)
    os.remove(page)
    print("wrote", png, os.path.getsize(png) // 1024, "KB", flush=True)


def size(cols, rows):
    return int(cols * CW + 20 + 48 + 10), int(rows * CH + 16 + 30 + 48 + 10)


ALT_T, ALT_A, ALT_V, ALT_UP, PGDN, F10, ENTER, CTRL_P, CTRL_J, TAB = (
    b"\x1bt", b"\x1ba", b"\x1bv", b"\x1b[1;3A", b"\x1b[6~", b"\x1b[21~", b"\r", b"\x10", b"\x0a", b"\t")
theme = lambda t: ["--set", f'appearance.theme="{t}"']
which = sys.argv[2:] or ["hero", "settings", "agents", "markdown", "lsp", "themes"]

if "hero" in which:
    c, r = 150, 42
    g = run(theme("dracula") + ["README.md"], [
        ALT_V, 0.5, CTRL_P, "sessions.rs", 0.6, ENTER, 0.5,
        ALT_T, ("wait", "$", 6), "git log --oneline --decorate=no -7\r", 1.0, "cargo --version\r", 1.5,
        ALT_UP, b"\x1b[6~", b"\x1b[6~", 0.5], c, r, env_extra={"CLYCODY_NO_LSP": "1"})
    w, h = size(c, r)
    shoot("hero", window(g, "cly README.md — clycody"), w, h)

if "settings" in which:
    c, r = 120, 34
    g = run(theme("prismarine"), [F10, 0.5, b"\x1b[B", 0.3], c, r, env_extra={"CLYCODY_NO_LSP": "1"})
    w, h = size(c, r)
    shoot("settings", window(g, "cly — settings (prismarine)", bg="0f1e24"), w, h)

if "agents" in which:
    # A wide window puts the agents beside the code; Git joins the code's group.
    c, r = 150, 34
    g = run(theme("cyberpunk") + ["crates/clycody-agent/src/driver.rs"],
            [b"\x02", 0.3, ALT_A, 0.5], c, r, env_extra={"CLYCODY_NO_LSP": "1"})
    w, h = size(c, r)
    shoot("agents", window(g, "cly — agents (cyberpunk)", bg="0d0221"), w, h)

if "markdown" in which:
    c, r = 120, 34
    g = run(theme("light") + ["docs/themes.md"], [ALT_V, 0.6, b"\x1b[1;3C", 0.3], c, r,
            env_extra={"CLYCODY_NO_LSP": "1"})
    w, h = size(c, r)
    shoot("markdown", window(g, "cly docs/themes.md — Markdown preview (light)", bg="ffffff"), w, h)

if "lsp" in which:
    proj = os.path.join(TMP, "readme-shot-lsp", "demo")
    os.makedirs(os.path.join(proj, "src"), exist_ok=True)
    open(os.path.join(proj, "Cargo.toml"), "w").write('[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n')
    open(os.path.join(proj, "src/main.rs"), "w").write(
        "/// A point on the screen.\nstruct Point {\n    x: i32,\n    y: i32,\n}\n\nfn distance(a: &Point, b: &Point) -> f64 {\n"
        "    let dx = (a.x - b.x) as f64;\n    let dy = (a.y - b.y) as f64;\n    (dx * dx + dy * dy).sqrt()\n}\n\n"
        "fn main() {\n    let origin = Point { x: 0, y: 0 };\n    let p = Point { x: 3, y: 4 };\n"
        "    let d: i32 = distance(&origin, &p);\n    println!(\"{d}\");\n    let unused = 42;\n}\n")
    c, r = 120, 30
    g = run(theme("nightsqueeze") + ["src/main.rs"], [("wait", "✖ 1", 90), 1.0, CTRL_J, 0.6, ALT_UP,
            b"\x1b[16;1H", 0.2], c, r, cwd=proj, env_extra={"RUSTUP_TOOLCHAIN": "stable"}, settle=2)
    w, h = size(c, r)
    shoot("lsp", window(g, "cly src/main.rs — rust-analyzer diagnostics (nightsqueeze)", bg="000000"), w, h)

if "themes" in which:
    picks = ["dark", "dracula", "cyberpunk", "flashbang", "hacking", "prismarine",
             "midnight", "nightsqueeze", "colorblind-deuteranopia"]
    bgs = {"dark": "101010", "dracula": "282a36", "cyberpunk": "0d0221", "flashbang": "ffffff", "hacking": "030603",
           "prismarine": "0f1e24", "midnight": "0b0e14", "nightsqueeze": "000000", "colorblind-deuteranopia": "16181d"}
    cards = []
    c, r = 72, 20
    for t in picks:
        g = run(theme(t) + ["crates/clycody-theme/src/color.rs"], [ALT_T, ("wait", "$", 6),
                "printf '\\e[31mred \\e[32mgreen \\e[33myellow \\e[34mblue \\e[35mmagenta\\e[0m\\n'\r", 0.6,
                ALT_UP, b"\x1b[6~", 0.4], c, r, env_extra={"CLYCODY_NO_LSP": "1"})
        cards.append(f'<div><p class="cap">{t}</p>{window(g, t, bg=bgs[t])}</div>')
    w, h = size(c, r)
    shoot("themes", '<div class="grid">' + "".join(cards) + "</div>", w * 3 + 60, (h + 30) * 3 + 60)

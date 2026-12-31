"""Drive the real clycody binary in a PTY and reconstruct the screen with pyte.

Usage: python pty_smoke.py [kitty]   (needs `pip install pyte`; CLYCODY_BIN overrides the binary)
Checks: palette open, typing, Ctrl+S writes the file, split, mouse click in the explorer,
config hot reload (valid, then broken), Ctrl+Q exit code 0, terminal restored, syntax colours emitted.
"""
import fcntl, os, pty, select, shutil, struct, sys, termios, time
import pyte

BIN = os.environ.get("CLYCODY_BIN", os.path.expanduser("~/proj/clycody/target/debug/clycody"))
COLS, ROWS = 100, 30
work = os.path.join(os.environ.get("TMPDIR", "/tmp"), "clycody-smoke")
shutil.rmtree(work, ignore_errors=True)
os.makedirs(f"{work}/src")
open(f"{work}/src/main.rs", "w").write('fn main() {\n    println!("hi");\n}\n')
open(f"{work}/notes.txt", "w").write("alpha beta\ngamma\n")

screen = pyte.Screen(COLS, ROWS)
stream = pyte.ByteStream(screen)
raw = bytearray()

pid, fd = pty.fork()
if pid == 0:
    os.chdir(work)
    env = dict(os.environ, TERM="xterm-256color", XDG_CONFIG_HOME=f"{work}/xdg")
    if len(sys.argv) < 2 or sys.argv[1] != "kitty":
        env["CLYCODY_NO_KITTY_KEYS"] = "1"
    os.execve(BIN, [BIN, "."], env)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))


def pump(secs):
    end = time.time() + secs
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try:
                data = os.read(fd, 65536)
            except OSError:
                return False
            if not data:
                return False
            raw.extend(data)
            stream.feed(data)
    return True


def send(b, wait=0.4):
    os.write(fd, b)
    pump(wait)


def snap(title):
    print(f"--- {title} ---")
    for line in screen.display:
        print(line.rstrip())


def click(col, row):  # 0-based cell -> SGR 1-based
    send(f"\x1b[<0;{col+1};{row+1}M".encode(), 0.05)
    send(f"\x1b[<0;{col+1};{row+1}m".encode(), 0.4)


t0 = time.time()
pump(3.0)
print(f"startup pumped {time.time()-t0:.1f}s")
snap("start")
send(b"\x10", 0.6)            # Ctrl+P
send(b"main", 0.4)
snap("palette")
send(b"\r", 0.6)              # Enter
send(b"// hi ", 0.4)
send(b"\x13", 0.5)            # Ctrl+S
send(b"\x1c", 0.5)            # Ctrl+\ (split)
click(3, 3)                   # explorer row: notes.txt (src expanded by reveal)
snap("after edit+save+split+click")


def write_config(text):  # atomic save, like most editors
    os.makedirs(f"{work}/xdg/clycody", exist_ok=True)
    open(f"{work}/xdg/clycody/tmp", "w").write(text)
    os.replace(f"{work}/xdg/clycody/tmp", f"{work}/xdg/clycody/config.toml")
    pump(1.0)
    return screen.display[-1]


def dock_width():  # column of the explorer's right border
    return screen.display[10].find("│") + 1


print("dock width before:", dock_width())
print("config reload:", "Settings reloaded" in write_config("[layout]\nleft_dock_width = 40\n"), "dock width:", dock_width())
print("broken config reported:", "User config:2:19: 1 is out of range (3 to 500)" in write_config("[layout]\nleft_dock_width = 1\n"), "dock width kept:", dock_width())
snap("after config reloads")
send(b"\x11", 1.0)            # Ctrl+Q
pump(1.0)
# Reap with a bounded wait: WNOHANG right after quit races the reader-thread join.
wpid, status = 0, -1
for _ in range(50):
    try:
        wpid, status = os.waitpid(pid, os.WNOHANG)
    except ChildProcessError:
        wpid, status = pid, 0
    if wpid == pid:
        break
    time.sleep(0.1)
print("saved main.rs:", repr(open(f"{work}/src/main.rs").read()))
print("exited:", wpid == pid, "status:", status)
print("left alt screen:", b"\x1b[?1049l" in raw, "mouse off:", b"\x1b[?1000l" in raw)
print("keyword colour (38;5;176):", b"38;5;176" in raw, "comment colour (38;5;65):", b"38;5;65" in raw)

#!/usr/bin/env python3
"""Checks the Linux popup in a headless Sway, with no display and no Anki.

Starts Sway on two virtual screens, a stub AnkiConnect with one due card and
a full-screen terminal, then runs the app and checks what a person would:

  - the popup is above the full-screen window, in the middle of the focused
    screen, and nowhere on the other one;
  - the focus stays in the terminal and typing goes on arriving there, before
    the popup, while it is open, and after its buttons were clicked;
  - the pointer moving over the popup stops the countdown;
  - Show, then Good gives Anki one answer, ease 3, and closes the popup;
  - the countdown closes the popup without an answer.

  scripts/test-sway/test_popup.py [--binary linux/target/debug/slipcard]
                                  [--shots DIR]

Needs sway, foot, grim and wtype (Fedora: dnf install sway foot grim wtype).
Nothing reaches the desktop it is started from: it has its own runtime
directory, home and settings. Exit status 0 when every check passed.
"""
import argparse
import http.server
import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WIDTH, HEIGHT = 1280, 800
CARD = 1700000000001
COUNTDOWN = 5


class StubAnki(http.server.BaseHTTPRequestHandler):
    """The few AnkiConnect actions the app uses; one review card is due."""

    answers = []

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        action = request["action"]
        if action == "findCards":
            result = [CARD]
        elif action == "cardsInfo":
            result = [{"cardId": CARD, "question": "word", "answer": "word<hr id=answer>meaning",
                       "queue": 2, "type": 2, "due": 1, "interval": 5}]
        elif action == "answerCards":
            StubAnki.answers += request["params"]["answers"]
            result = [True]
        else:
            result = None
        body = json.dumps({"result": result, "error": None}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def wait_for(what, probe, seconds=15):
    """Polls probe() until it is true; the value, or an error naming what."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = probe()
        if value:
            return value
        time.sleep(0.1)
    raise AssertionError(f"timed out waiting for {what}")


class Screen:
    """One screenshot as raw RGB."""

    def __init__(self, data):
        magic, size, _, self.pixels = data.split(b"\n", 3)
        assert magic == b"P6", magic
        self.width, self.height = map(int, size.split())

    def box_of_changes(self, other):
        """Left, top, right, bottom of what differs from other, or None."""
        assert (self.width, self.height) == (other.width, other.height)
        row = self.width * 3
        rows = [y for y in range(self.height)
                if self.pixels[y * row:(y + 1) * row] != other.pixels[y * row:(y + 1) * row]]
        if not rows:
            return None
        left, right = self.width, 0
        for y in rows:
            a, b = self.pixels[y * row:(y + 1) * row], other.pixels[y * row:(y + 1) * row]
            changed = [i // 3 for i in range(row) if a[i] != b[i]]
            left, right = min(left, changed[0]), max(right, changed[-1])
        return left, rows[0], right, rows[-1]


class Pointer:
    """A mouse for a Sway that has none, spoken straight over the Wayland
    socket (wlr-virtual-pointer). It lives as long as the session: a seat
    without a pointer gives the apps no pointer events at all."""

    BUTTON_LEFT = 0x110

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(10)
        self.socket.connect(str(path))
        self.send(1, 1, struct.pack("=I", 2))  # wl_display.get_registry -> 2
        self.sync(3)
        # manager -> 4, pointer -> 5, on the only seat there is
        name, version = self.globals["zwlr_virtual_pointer_manager_v1"]
        interface = b"zwlr_virtual_pointer_manager_v1\0"
        interface += b"\0" * (-len(interface) % 4)
        self.send(2, 0, struct.pack("=II", name, 32) + interface + struct.pack("=II", 1, 4))
        self.send(4, 0, struct.pack("=II", 0, 5))
        self.sync(6)

    def send(self, target, opcode, body=b""):
        self.socket.sendall(struct.pack("=II", target, (8 + len(body)) << 16 | opcode) + body)

    def sync(self, callback):
        """Waits until Sway has taken everything sent so far."""
        self.send(1, 0, struct.pack("=I", callback))
        self.globals = getattr(self, "globals", {})
        data = b""
        while True:
            chunk = self.socket.recv(65536)
            if not chunk:
                raise AssertionError("Sway closed the Wayland socket")
            data += chunk
            while len(data) >= 8:
                source, word = struct.unpack("=II", data[:8])
                size = word >> 16
                if len(data) < size:
                    break
                body, data = data[8:size], data[size:]
                if source == 1 and word & 0xFFFF == 0:
                    raise AssertionError(f"Wayland error: {body[12:]!r}")
                if source == 2 and word & 0xFFFF == 0:
                    name, length = struct.unpack("=II", body[:8])
                    self.globals[body[8:8 + length - 1].decode()] = (name, body[-4:])
                if source == callback:
                    return

    def move(self, x, y):
        """To a point of the whole layout, two screens side by side."""
        self.send(5, 1, struct.pack("=IIIII", 0, x, y, 2 * WIDTH, HEIGHT))
        self.send(5, 4)

    def click(self):
        for pressed in (1, 0):
            self.send(5, 2, struct.pack("=III", 0, self.BUTTON_LEFT, pressed))
            self.send(5, 4)


class Session:
    def __init__(self, tmp, binary, shots):
        self.tmp, self.binary, self.shots = tmp, binary, shots
        self.processes = []
        self.typed = tmp / "typed"
        run = tmp / "run"
        run.mkdir(mode=0o700)
        self.env = {
            "PATH": os.environ["PATH"], "HOME": str(tmp), "XDG_RUNTIME_DIR": str(run), "LANG": "C.UTF-8",
            "XDG_CURRENT_DESKTOP": "sway", "SLIPCARD_SETTINGS": str(tmp / "settings.json"),
            # No GPU and no input devices needed.
            "WLR_BACKENDS": "headless", "WLR_HEADLESS_OUTPUTS": "2", "WLR_LIBINPUT_NO_DEVICES": "1",
            "WLR_RENDERER": "pixman", "GSK_RENDERER": "cairo",
            # The tray needs a session bus; without one the app goes on.
            "DBUS_SESSION_BUS_ADDRESS": f"unix:path={run}/no-bus",
        }
        if "LD_LIBRARY_PATH" in os.environ:
            self.env["LD_LIBRARY_PATH"] = os.environ["LD_LIBRARY_PATH"]

    def spawn(self, name, *command):
        log = open(self.tmp / f"{name}.log", "wb")
        process = subprocess.Popen(command, env=self.env, stdin=subprocess.DEVNULL, stdout=log,
                                   stderr=subprocess.STDOUT, start_new_session=True)
        self.processes.append(process)
        return process

    def log(self, name):
        path = self.tmp / f"{name}.log"
        return path.read_text(errors="replace") if path.exists() else ""

    def output(self, *command):
        return subprocess.run(command, env=self.env, check=True, capture_output=True, timeout=15).stdout

    def sway(self, command):
        self.output("swaymsg", "--", command)

    def focused(self):
        def walk(node):
            if node.get("focused"):
                return node.get("app_id") or node.get("name")
            for child in node.get("nodes", []) + node.get("floating_nodes", []):
                found = walk(child)
                if found:
                    return found
            return None
        return walk(json.loads(self.output("swaymsg", "-r", "-t", "get_tree")))

    def screen(self, output, name=None):
        data = self.output("grim", "-t", "ppm", "-o", output, "-")
        if name and self.shots:
            self.output("grim", "-o", output, str(self.shots / f"{name}.png"))
        return Screen(data)

    def type(self, text):
        """Types a word and waits until the terminal below has it."""
        expected = self.typed.read_text() + text + " "
        # Each wtype is a new keyboard; the pause lets the terminal see it first.
        self.output("wtype", "-s", "300", text + " ", "-s", "100")
        wait_for(f"{text!r} in the terminal", lambda: self.typed.read_text() == expected)

    def point(self, output, x, y):
        rect = next(o["rect"] for o in json.loads(self.output("swaymsg", "-r", "-t", "get_outputs"))
                    if o["name"] == output)
        self.pointer.move(rect["x"] + x, rect["y"] + y)
        time.sleep(0.3)

    def click(self, output, x, y):
        self.point(output, x, y)
        self.pointer.click()

    def still_screen(self, output):
        """The screen once it stopped changing."""
        last = self.screen(output)

        def same():
            nonlocal last
            before, last = last, self.screen(output)
            return before.pixels == last.pixels and last
        return wait_for(f"a still {output}", same)

    def start(self):
        # sway may carry a file capability a container cannot grant; a copy
        # has none, and headless it is not needed.
        sway = self.tmp / "sway"
        shutil.copyfile(shutil.which("sway"), sway)
        sway.chmod(0o755)
        config = self.tmp / "sway.conf"
        config.write_text(f"output * resolution {WIDTH}x{HEIGHT}\nxwayland disable\nfocus_follows_mouse no\n"
                          "default_border none\n")
        self.spawn("sway", str(sway), "-c", str(config))
        run = Path(self.env["XDG_RUNTIME_DIR"])
        self.env["SWAYSOCK"] = str(wait_for("sway", lambda: next(run.glob("sway-ipc.*"), None)))
        self.env["WAYLAND_DISPLAY"] = wait_for(
            "the Wayland socket", lambda: next((p.name for p in run.glob("wayland-?")), None))
        self.pointer = Pointer(run / self.env["WAYLAND_DISPLAY"])
        self.pointer.move(5, 5)
        # The terminal on the second screen, full screen, writing each character
        # it gets (-icanon: without waiting for Enter).
        self.typed.touch()
        self.sway("focus output HEADLESS-2")
        self.spawn("foot", "foot", "-o", "cursor.blink=no", "sh", "-c", f"stty -icanon; exec cat > '{self.typed}'")
        wait_for("the terminal", lambda: self.focused() == "foot")
        self.sway("fullscreen enable")

    def stop(self):
        for process in reversed(self.processes):
            try:
                os.killpg(process.pid, signal.SIGTERM)
                process.wait(5)
            except ProcessLookupError:
                pass
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)


def check(session):
    session.start()
    session.type("before")
    empty = {o: session.still_screen(o) for o in ("HEADLESS-1", "HEADLESS-2")}
    session.spawn("app", str(session.binary), "--show-after", "1")

    def shown(times):
        return lambda: session.log("app").count(" shown") == times

    def popup_box():
        # Typed text is narrower than the popup.
        box = session.screen("HEADLESS-2").box_of_changes(empty["HEADLESS-2"])
        return box if box and box[2] - box[0] > 300 else None

    wait_for("the popup", shown(1))
    left, top, right, bottom = wait_for("the popup on the focused screen", popup_box)
    assert abs((left + right) / 2 - WIDTH / 2) <= 2 and abs((top + bottom) / 2 - HEIGHT / 2) <= 2, \
        f"the popup is not in the middle: {(left, top, right, bottom)}"
    print("ok   above the full-screen window, in the middle of the focused screen")
    assert session.screen("HEADLESS-1").box_of_changes(empty["HEADLESS-1"]) is None, "it changed the other screen"
    print("ok   nothing on the other screen")
    # Sway's tree does not list layer surfaces, so the typing is the real check.
    assert session.focused() == "foot", f"another window got the focus: {session.focused()}"
    session.type("during")
    print("ok   the focus and the typing stay in the window below")

    session.screen("HEADLESS-2", "popup")
    # The pointer cannot wait there for the popup: Sway tells a new surface
    # about it only with the next pointer event.
    session.point("HEADLESS-2", WIDTH // 2, HEIGHT // 2 - 60)
    time.sleep(COUNTDOWN + 1)
    assert "closed" not in session.log("app") and popup_box(), "the pointer over the popup must stop the countdown"
    print("ok   the pointer moving over the popup stops the countdown")
    # The row of buttons is centred: Show is left of the middle.
    session.click("HEADLESS-2", WIDTH // 2 - 50, HEIGHT // 2 + 32)
    time.sleep(0.5)
    session.screen("HEADLESS-2", "answer")
    assert not StubAnki.answers, "Show must not answer the card"
    session.type("shown")
    print("ok   typing goes on below after a click on the popup")
    # Again, Hard, Good, Easy, Close: Good is in the middle, and it is there
    # only once Show has revealed the answer.
    session.click("HEADLESS-2", WIDTH // 2, HEIGHT // 2 + 42)
    wait_for("the answer in Anki", lambda: StubAnki.answers)
    assert StubAnki.answers == [{"cardId": CARD, "ease": 3}], StubAnki.answers
    wait_for("the screen without the popup", lambda: popup_box() is None)
    session.type("after")
    print("ok   Show, then Good: Anki gets one answer and the popup closes")

    # A second start for the countdown; the pointer stays away from it.
    session.point("HEADLESS-1", 5, 5)
    app = session.processes[-1]
    os.killpg(app.pid, signal.SIGTERM)
    app.wait(5)
    session.spawn("app", str(session.binary), "--show-after", "1")
    wait_for("the second popup", shown(1))
    wait_for("the second popup on the screen", popup_box)
    wait_for("the countdown", lambda: "closed by the countdown, not answered" in session.log("app"), COUNTDOWN + 10)
    wait_for("the screen without the popup", lambda: popup_box() is None)
    assert len(StubAnki.answers) == 1, "the countdown must not answer"
    assert session.typed.read_text() == "before during shown after "
    print("ok   the countdown closes the popup without an answer")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--binary", type=Path, default=ROOT / "linux/target/debug/slipcard")
    parser.add_argument("--shots", type=Path, help="keep screenshots in this folder")
    args = parser.parse_args()
    # So that a time limit or a closed terminal also ends what this started.
    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, lambda *_: sys.exit(1))
    missing = [t for t in ("sway", "swaymsg", "foot", "grim", "wtype") if not shutil.which(t)]
    if missing or not args.binary.exists():
        sys.exit(f"missing: {', '.join(missing) or args.binary}")
    if args.shots:
        args.shots.mkdir(parents=True, exist_ok=True)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), StubAnki)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory(prefix="slipcard-sway-") as name:
        tmp = Path(name)
        (tmp / "settings.json").write_text(json.dumps(
            {"ankiConnectUrl": f"http://127.0.0.1:{server.server_port}", "countdownSeconds": COUNTDOWN}))
        session = Session(tmp, args.binary.resolve(), args.shots and args.shots.resolve())
        try:
            check(session)
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            print(f"FAIL {error}", file=sys.stderr)
            for log in ("app", "sway", "foot"):
                print(f"--- {log}\n{session.log(log)[-1500:]}", file=sys.stderr)
            if args.shots:
                try:
                    session.output("grim", str(session.shots / "failure.png"))
                except (OSError, subprocess.SubprocessError) as no_shot:
                    print(f"no screenshot: {no_shot}", file=sys.stderr)
            return 1
        finally:
            session.stop()
    print("all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())

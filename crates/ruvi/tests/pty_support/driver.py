import base64
import fcntl
import json
import os
import pty
import select
import struct
import subprocess
import sys
import termios
import time

bin_path = sys.argv[1]
rows = int(sys.argv[2])
cols = int(sys.argv[3])
args = sys.argv[4:]
steps = json.loads(os.environ.get("TEST_STEPS_JSON", "[]"))
stdin_b64 = os.environ.get("TEST_STDIN_B64")
drain_after_wait = os.environ.get("TEST_DRAIN_AFTER_WAIT") == "1"
post_send_sleep_ms = int(os.environ.get("TEST_POST_SEND_SLEEP_MS", "0"))

master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def setup_ctty():
    os.setsid()
    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)


stdin_arg = subprocess.PIPE if stdin_b64 is not None else slave
proc = subprocess.Popen(
    [bin_path] + args,
    stdin=stdin_arg,
    stdout=slave,
    stderr=slave,
    preexec_fn=setup_ctty,
    close_fds=True,
)
os.close(slave)

if stdin_b64 is not None:
    proc.stdin.write(base64.b64decode(stdin_b64))
    proc.stdin.close()

captured = bytearray()
cursor = 0


def read_until(needle, start_pos, timeout=5.0):
    deadline = time.monotonic() + timeout
    while True:
        found = captured.find(needle, start_pos)
        if found >= 0:
            return found + len(needle)
        rem = deadline - time.monotonic()
        if rem <= 0:
            raise TimeoutError(
                f"timed out waiting for {needle!r}; tail={bytes(captured[start_pos:])!r}"
            )
        r, _, _ = select.select([master], [], [], rem)
        if not r:
            continue
        try:
            chunk = os.read(master, 65536)
        except OSError:
            return len(captured)
        if not chunk:
            return len(captured)
        captured.extend(chunk)


def wait_for_file(path, timeout=5.0):
    """Waits until a program that Ruvi runs wrote something to `path`."""
    deadline = time.monotonic() + timeout
    while not (os.path.exists(path) and os.path.getsize(path) > 0):
        if time.monotonic() >= deadline:
            raise TimeoutError(f"timed out waiting for the file {path!r}")
        drain_quiet(0.02, 0.05)


def drain_quiet(quiet_sec=0.08, max_wait=1.5):
    end_by = time.monotonic() + max_wait
    while time.monotonic() < end_by:
        r, _, _ = select.select([master], [], [], quiet_sec)
        if not r:
            return
        try:
            chunk = os.read(master, 65536)
        except OSError:
            return
        if not chunk:
            return
        captured.extend(chunk)


for step in steps:
    kind = step["kind"]
    if kind == "wait_send":
        wait_bytes = base64.b64decode(step["wait"])
        send_bytes = base64.b64decode(step["send"])
        if wait_bytes == b"__IDLE__":
            drain_quiet()
            found_end = len(captured)
        elif wait_bytes:
            found_end = read_until(wait_bytes, cursor)
            if drain_after_wait:
                drain_quiet(0.03, 0.2)
        else:
            found_end = len(captured)
        # A step that sends nothing leaves the rest of its frame to the next one.
        cursor = len(captured) if send_bytes else found_end
        if send_bytes:
            os.write(master, send_bytes)
            if post_send_sleep_ms > 0:
                time.sleep(post_send_sleep_ms / 1000.0)
    elif kind == "sleep":
        time.sleep(step["ms"] / 1000.0)
        drain_quiet(0.02, 0.05)
    elif kind == "write_file":
        path = step["path"]
        content = step["content"]
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(content)
            fh.flush()
            os.fsync(fh.fileno())
    elif kind == "wait_file":
        wait_for_file(step["path"])
    elif kind == "resize":
        size = struct.pack("HHHH", step["rows"], step["cols"], 0, 0)
        fcntl.ioctl(master, termios.TIOCSWINSZ, size)
        drain_quiet(0.05, 0.3)
    else:
        raise ValueError(f"unknown PTY step kind: {kind!r}")

deadline = time.monotonic() + 5.0
while time.monotonic() < deadline:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 65536)
        except OSError:
            break
        if not chunk:
            break
        captured.extend(chunk)
    elif proc.poll() is not None:
        break

rc = proc.wait(timeout=5.0)
try:
    os.close(master)
except OSError:
    pass

sys.stdout.buffer.write(struct.pack("<i", rc))
sys.stdout.buffer.write(captured)

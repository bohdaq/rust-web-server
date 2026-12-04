#!/usr/bin/env python3
"""Build the library quick start exactly as its page tells a reader to.

    ci/e2e/library_quick_start.py [page]   (default: the Library Quick Start page)

Walks the page's fenced blocks in order, in a fresh temporary directory:

- a block with `title="<path>"` (any language but `text`) writes that file
  into the project, replacing an earlier version;
- in a `bash` block, `cargo new` / `cd` / `cargo add` run (`cargo add
  rust-web-server` becomes a path dependency on this checkout, so the page is
  checked against the code beside it), `cargo run` builds and starts the app,
  `curl` runs against it (failing on an HTTP error) and `cargo test` runs the
  tests;
- the `text title="Output"` block after a bash block with `curl` lines must
  equal what those lines printed.

Every `##` step ends with `cargo build` if it changed a file and ran
nothing, so each step compiles on its own, not just the last. Extra cargo
flags (e.g. `--ignore-rust-version` on an older toolchain) come from
QUICK_START_CARGO_FLAGS; CARGO_TARGET_DIR is honoured.
"""
import os
import re
import shlex
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PAGE = os.path.join(ROOT, "docs/src/content/docs/getting-started/library-quick-start.md")
FLAGS = shlex.split(os.environ.get("QUICK_START_CARGO_FLAGS", ""))
PORT = 7878


def fail(message):
    print(f"FAIL: {message}", file=sys.stderr)
    sys.exit(1)


def blocks(text):
    """(step heading, language, title, body) for every fenced block."""
    step, out = "", []
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        line = lines[i]
        if line.startswith("## "):
            step = line[3:].strip()
        m = re.match(r"^```(\w*)(.*)$", line)
        if m:
            lang, rest = m.group(1), m.group(2)
            title = re.search(r'title="([^"]+)"', rest)
            body = []
            i += 1
            while i < len(lines) and not lines[i].startswith("```"):
                body.append(lines[i])
                i += 1
            out.append((step, lang, title.group(1) if title else None, "\n".join(body) + "\n"))
        i += 1
    return out


class Project:
    def __init__(self, work):
        self.cwd = work
        self.server = None
        self.target = os.environ.get("CARGO_TARGET_DIR") or os.path.join(work, "target")
        self.env = dict(os.environ, CARGO_TARGET_DIR=self.target)

    def run(self, args, capture=False):
        print("$", " ".join(args), flush=True)
        result = subprocess.run(args, cwd=self.cwd, env=self.env, text=True,
                                stdout=subprocess.PIPE if capture else None)
        if result.returncode != 0:
            fail(f"`{' '.join(args)}` exited {result.returncode}")
        return result.stdout

    def cargo(self, *args):
        self.run(["cargo", *args, *FLAGS])

    def start(self):
        self.cargo("build")
        name = os.path.basename(self.cwd)
        log = open(os.path.join(self.cwd, "..", "server.log"), "w")
        self.server = subprocess.Popen([os.path.join(self.target, "debug", name)], cwd=self.cwd,
                                       env=dict(self.env, RWS_CONFIG_PORT=str(PORT)),
                                       stdout=log, stderr=subprocess.STDOUT)
        for _ in range(100):
            if self.server.poll() is not None:
                fail("the app exited at start:\n" + open(log.name).read())
            try:
                socket.create_connection(("127.0.0.1", PORT), timeout=0.2).close()
                return
            except OSError:
                time.sleep(0.1)
        fail("the app didn't listen on port %d" % PORT)

    def stop(self):
        if self.server:
            self.server.send_signal(signal.SIGKILL)
            self.server.wait()
            self.server = None


def main():
    page = sys.argv[1] if len(sys.argv) > 1 else PAGE
    work = tempfile.mkdtemp(prefix="rws-quick-start-")
    project = Project(work)
    pending_output = None  # what the last bash block's curl lines printed
    changed, ran = False, False
    step = None
    all_blocks = blocks(open(page).read())
    if not any(title for _, _, title, _ in all_blocks):
        fail(f"{page} has no files")
    try:
        for block_step, lang, title, body in all_blocks:
            if block_step != step:
                if changed and not ran:
                    project.cargo("build")
                project.stop()
                step, changed, ran = block_step, False, False
                print(f"── {step}", flush=True)
            if lang == "text":
                if title == "Output" and pending_output is not None:
                    if pending_output.strip() != body.strip():
                        fail(f"step '{step}': the page shows\n{body}but curl printed\n{pending_output}")
                    print("   output matches the page")
                pending_output = None
                continue
            pending_output = None
            if title:
                path = os.path.join(project.cwd, title)
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "w") as f:
                    f.write(body)
                print(f"   wrote {title}")
                changed = True
                continue
            if lang not in ("bash", "sh"):
                continue
            printed = []
            for line in body.splitlines():
                line = line.split(" #")[0].strip()
                if not line:
                    continue
                args = shlex.split(line)
                if args[:2] == ["cargo", "new"]:
                    project.run(args)
                elif args[0] == "cd":
                    project.cwd = os.path.join(project.cwd, args[1])
                elif args[:2] == ["cargo", "add"]:
                    if "rust-web-server" in args:
                        args = [a for a in args if a != "rust-web-server"] + ["--path", ROOT]
                    project.run(args)
                elif args[:2] == ["cargo", "run"]:
                    project.start()
                    ran = True
                elif args[:2] == ["cargo", "test"]:
                    project.cargo("test")
                    ran = True
                elif args[0] == "curl":
                    if not project.server:
                        fail(f"step '{step}': curl with no app running")
                    out = project.run(["curl", "-fsS", *args[1:]], capture=True)
                    printed.append(out if out.endswith("\n") else out + "\n")
                else:
                    fail(f"step '{step}': don't know how to check `{line}`")
            if printed:
                pending_output = "".join(printed)
        if changed and not ran:
            project.cargo("build")
    finally:
        project.stop()
    print("library quick start: every step builds, answers as shown, and its tests pass")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Build the projects the docs walk a reader through, exactly as written.

    ci/e2e/doc_walkthrough.py [page ...]   (default: every page in PAGES)

Each page is walked in a fresh temporary directory. A page with a
`<!-- ci:walkthrough -->` line is walked from there to
`<!-- /ci:walkthrough -->` (or its end); a page without one, whole. Its
fenced blocks are taken in order:

- a block with `title="<path>"` (any language but `text`; a path has a `/`,
  a `.` or a `Dockerfile` name and no spaces, so `title="Before: axum"` is only a caption)
  writes that file into the project, replacing an earlier version;
- in a `bash` block, `cargo new` / `cd` / `cargo add` run (`cargo add
  rust-web-server` becomes a path dependency on this checkout, so the page is
  checked against the code beside it), `cargo run` builds and starts the app,
  `curl` runs against it (failing on an HTTP error) and `cargo test` runs the
  tests;
- `docker build` builds the page's Dockerfile with a copy of this checkout
  inside the build context (the path dependency rewritten to it), and
  `docker run -d -p <port>:…` starts the image for the `curl` lines after it;
- the `text title="Output"` block after a bash block with `curl` lines must
  equal what those lines printed.

A page that built an image is then run once more per port its platform
files name (`internal_port = …` in a `fly.toml`, a `value: "…"` under
`PORT` in a `render.yaml`) and once with a port the platform picks, `PORT`
set accordingly, and `/healthz` must answer on that port.

Every step (a `##` or `###` heading) ends with `cargo build` if it changed a file and ran
nothing, so each step compiles on its own, not just the last. Extra cargo
flags (e.g. `--ignore-rust-version` on an older toolchain) come from
QUICK_START_CARGO_FLAGS; CARGO_TARGET_DIR is honoured.
"""
import os
import re
import shutil
import shlex
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
DOCS = os.path.join(ROOT, "docs/src/content/docs")
PAGES = [
    "getting-started/library-quick-start.md",
    "reference/migrating-from-axum.md",
    "reference/migrating-from-actix.md",
    "deployment/platforms.md",
]
FLAGS = shlex.split(os.environ.get("QUICK_START_CARGO_FLAGS", ""))
PORT = 7878


def fail(message):
    print(f"FAIL: {message}", file=sys.stderr)
    sys.exit(1)


def is_path(title):
    return bool(title) and " " not in title and (
        "/" in title or "." in title or title.startswith("Dockerfile"))


def blocks(text):
    """(step heading, language, title, body) for every fenced block."""
    if "<!-- ci:walkthrough -->" in text:
        text = text.split("<!-- ci:walkthrough -->", 1)[1].split("<!-- /ci:walkthrough -->", 1)[0]
    step, out = "", []
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        line = lines[i]
        heading = re.match(r"^#{2,3} (.+)$", line)
        if heading:
            step = heading.group(1).strip()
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


def wait_for(port, exited, seconds=30):
    """Wait until something listens on `port`; `exited()` returns the app's
    output once it has stopped, else None."""
    deadline = time.time() + seconds
    while time.time() < deadline:
        output = exited()
        if output is not None:
            fail("the app exited at start:\n" + output)
        try:
            socket.create_connection(("127.0.0.1", port), timeout=0.2).close()
            return
        except OSError:
            time.sleep(0.2)
    fail("the app didn't listen on port %d" % port)


def platform_ports(text):
    """The ports a page's platform files send traffic to."""
    ports = set(int(p) for p in re.findall(r"^\s*internal_port\s*=\s*(\d+)", text, re.M))
    ports |= set(int(p) for p in re.findall(r'key:\s*PORT\s*\n\s*value:\s*"(\d+)"', text))
    return sorted(ports)


def check_platform_ports(project, text):
    ports = platform_ports(text)
    if not ports:
        fail("the page builds an image but names no platform port")
    for port in ports + [10000]:  # 10000: a port the platform picks (Render's default)
        print(f"── the image with PORT={port}", flush=True)
        project.docker_run(["docker", "run", "-d", "-p", f"{port}:{port}", "-e", f"PORT={port}",
                            project.image])
        out = project.run(["curl", "-fsS", f"http://localhost:{port}/healthz"], capture=True)
        project.stop()
        if out.strip() != "OK":
            fail(f"/healthz on PORT={port} answered {out!r}")
        print(f"   /healthz answers on {port}")


class Project:
    def __init__(self, work):
        self.cwd = work
        self.server = None
        self.container = None
        self.image = None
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
        wait_for(PORT, lambda: open(log.name).read() if self.server.poll() is not None else None)

    def vendor(self):
        """Copy this checkout into the project, so a Docker build sees it."""
        dest = os.path.join(self.cwd, ".rws")
        if not os.path.isdir(dest):
            files = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True,
                                   stdout=subprocess.PIPE).stdout.split(b"\0")
            for name in filter(None, (f.decode() for f in files)):
                src = os.path.join(ROOT, name)
                if os.path.isfile(src):
                    os.makedirs(os.path.dirname(os.path.join(dest, name)), exist_ok=True)
                    shutil.copy2(src, os.path.join(dest, name))
        manifest = os.path.join(self.cwd, "Cargo.toml")
        text, n = re.subn(r'^(rust-web-server\s*=.*\bpath\s*=\s*)"[^"]*"', r'\1".rws"',
                          open(manifest).read(), flags=re.M)
        if n != 1:
            fail("no path dependency on rust-web-server in Cargo.toml")
        open(manifest, "w").write(text)

    def docker_run(self, args):
        """`docker run -d -p host:container …`; waits until the app answers
        on the host port (Docker's own proxy listens there at once)."""
        port = int(args[args.index("-p") + 1].split(":")[0])
        self.container = self.run(args, capture=True).strip()
        deadline = time.time() + 30
        while time.time() < deadline:
            state = subprocess.run(["docker", "inspect", "-f", "{{.State.Running}}", self.container],
                                   stdout=subprocess.PIPE, text=True).stdout.strip()
            if state != "true":
                logs = subprocess.run(["docker", "logs", self.container], stdout=subprocess.PIPE,
                                      stderr=subprocess.STDOUT, text=True).stdout
                fail("the container exited at start:\n" + logs)
            if subprocess.run(["curl", "-fsS", "-o", "/dev/null", f"http://localhost:{port}/healthz"],
                              stderr=subprocess.DEVNULL).returncode == 0:
                return
            time.sleep(0.5)
        fail("the container didn't answer on port %d" % port)

    def stop(self):
        if self.container:
            subprocess.run(["docker", "rm", "-f", self.container], stdout=subprocess.DEVNULL)
            self.container = None
        if self.server:
            self.server.send_signal(signal.SIGKILL)
            self.server.wait()
            self.server = None


def walk(page):
    print(f"══ {os.path.relpath(page, ROOT)}", flush=True)
    work = tempfile.mkdtemp(prefix="rws-quick-start-")
    project = Project(work)
    pending_output = None  # what the last bash block's curl lines printed
    changed, ran = False, False
    step = None
    all_blocks = blocks(open(page).read())
    if not any(is_path(title) for _, lang, title, _ in all_blocks if lang != "text"):
        fail(f"{page} has no files")
    try:
        for block_step, lang, title, body in all_blocks:
            if block_step != step:
                if changed and not ran:
                    project.cargo("build")
                project.stop()
                step, changed, ran = block_step, False, False
                print(f"── {step}", flush=True)
            if lang == "text" and not is_path(title):
                if title == "Output" and pending_output is not None:
                    if pending_output.strip() != body.strip():
                        fail(f"step '{step}': the page shows\n{body}but curl printed\n{pending_output}")
                    print("   output matches the page")
                pending_output = None
                continue
            pending_output = None
            if is_path(title):
                path = os.path.join(project.cwd, title)
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "w") as f:
                    f.write(body)
                print(f"   wrote {title}")
                changed = True
                continue
            if title or lang not in ("bash", "sh"):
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
                elif args[:2] == ["docker", "build"]:
                    project.vendor()
                    project.run(args)
                    project.image = args[args.index("-t") + 1]
                    ran = True
                elif args[:2] == ["docker", "run"] and "-d" in args and "-p" in args:
                    project.stop()
                    project.docker_run(args)
                    ran = True
                elif args[0] == "curl":
                    if not (project.server or project.container):
                        fail(f"step '{step}': curl with no app running")
                    out = project.run(["curl", "-fsS", *args[1:]], capture=True)
                    printed.append(out if out.endswith("\n") else out + "\n")
                else:
                    fail(f"step '{step}': don't know how to check `{line}`")
            if printed:
                pending_output = "".join(printed)
        if changed and not ran:
            project.cargo("build")
        project.stop()
        if project.image:
            check_platform_ports(project, open(page).read())
    finally:
        project.stop()
    print(f"ok: {os.path.relpath(page, ROOT)}: every step builds, answers as shown, and its tests pass")


def main():
    pages = sys.argv[1:] or [os.path.join(DOCS, p) for p in PAGES]
    for page in pages:
        walk(page)


if __name__ == "__main__":
    main()

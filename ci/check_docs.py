#!/usr/bin/env python3
"""Documentation checks, run in CI:

1. Every root-relative link in a docs-site page (`/section/page/`, with an
   optional `#anchor`) points to an existing page and heading.
2. Every relative link in the repository's Markdown files points to an
   existing file.
3. Every `RWS_CONFIG_*` setting the binary accepts is documented on
   configuration/env-vars.md.
4. Every Homebrew install shown to users adds and trusts the tap first
   (Homebrew 7 refuses `brew install bohdaq/tap/rws` on its own, #71).

    python3 ci/check_docs.py
    python3 ci/check_docs.py --self-test   # the Homebrew check's own cases
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOCS = os.path.join(ROOT, "docs", "src", "content", "docs")
# `upstream`: files copied into other repositories, whose links resolve there.
SKIP_DIRS = {"target", "node_modules", ".git", "archive", "dist", ".astro", "upstream"}

errors = []


def md_files(base):
    for d, dirs, files in os.walk(base):
        dirs[:] = [x for x in dirs if x not in SKIP_DIRS]
        for name in files:
            if name.endswith((".md", ".mdx")):
                yield os.path.join(d, name)


def strip_code(text):
    return re.sub(r"`[^`\n]*`", "", re.sub(r"```.*?```", "", text, flags=re.S))


def slug(heading):
    # github-slugger, as used by Astro: lower-case, drop punctuation, spaces -> '-'.
    h = re.sub(r"[`*]|\[([^\]]*)\]\([^)]*\)", r"\1", heading.strip()).lower()
    h = re.sub(r"[^\w\- ]", "", h)
    return h.replace(" ", "-")


def page_for(link):
    rel = link.strip("/") or "index"
    for ext in (".md", ".mdx"):
        if os.path.exists(os.path.join(DOCS, rel + ext)):
            return os.path.join(DOCS, rel + ext)
    return None


def anchors(path):
    with open(path) as f:
        text = re.sub(r"```.*?```", "", f.read(), flags=re.S)
    return {slug(m.group(1)) for m in re.finditer(r"^#{1,6}\s+(.+?)\s*$", text, re.M)}


LINK = re.compile(r"\]\(([^)\s]+)\)")


def check_site_links():
    for path in md_files(DOCS):
        with open(path) as f:
            text = strip_code(f.read())
        for m in LINK.finditer(text):
            target = m.group(1)
            if not target.startswith("/") or target.startswith("//"):
                continue
            link, _, anchor = target.partition("#")
            page = page_for(link)
            where = os.path.relpath(path, ROOT)
            if page is None:
                errors.append(f"{where}: link to missing page {target}")
            elif anchor and anchor not in anchors(page):
                errors.append(f"{where}: link to missing heading {target}")


def check_repo_links():
    for path in md_files(ROOT):
        if path.startswith(DOCS):
            continue
        with open(path) as f:
            text = strip_code(f.read())
        for m in LINK.finditer(text):
            target = m.group(1).split("#")[0]
            if not target or re.match(r"[a-z]+:", target) or target.startswith("/"):
                continue
            if not os.path.exists(os.path.normpath(os.path.join(os.path.dirname(path), target))):
                errors.append(f"{os.path.relpath(path, ROOT)}: link to missing file {target}")


# The settings module, in the rws-http crate since the workspace split.
ENTRY_POINT = os.path.join(ROOT, "crates", "rws-http", "src", "entry_point")


def check_settings_documented():
    src = open(os.path.join(ENTRY_POINT, "config_file", "mod.rs")).read()
    block = re.search(r"SETTINGS_WITHOUT_FLAG[^=]*=\s*&\[(.*?)\];", src, re.S).group(1)
    settings = set(re.findall(r'"(RWS_CONFIG_[A-Z0-9_]+)"', block))
    entry = open(os.path.join(ENTRY_POINT, "mod.rs")).read()
    settings |= {
        s for s in re.findall(r'"(RWS_CONFIG_[A-Z0-9_]+)"', entry) if not s.endswith("_DEFAULT_VALUE")
    }
    with open(os.path.join(DOCS, "configuration", "env-vars.md")) as f:
        documented = set(re.findall(r"RWS_CONFIG_[A-Z0-9_]+", f.read()))
    for name in sorted(settings - documented):
        errors.append(f"configuration/env-vars.md: {name} is not documented")


def check_systemd_unit():
    """deployment/systemd.md shows the unit the deb/rpm packages install."""
    unit = open(os.path.join(ROOT, "packaging", "linux", "rws.service")).read()
    page = open(os.path.join(DOCS, "deployment", "systemd.md")).read()
    block = re.search(r"```ini\n(.*?)```", page, re.S)
    if not block or block.group(1) != unit:
        errors.append("deployment/systemd.md: the ini block must equal packaging/linux/rws.service")


# Where install commands are shown to users; spec/ and the changelog record history.
HOMEBREW_SOURCES = ("README.md", "INSTALL.md", "docs", "site/src", "ci/gen_llms.py", ".github/workflows/release.yml", "starters")


def homebrew_files():
    for entry in HOMEBREW_SOURCES:
        path = os.path.join(ROOT, entry)
        if os.path.isfile(path):
            yield path
        for d, dirs, files in os.walk(path) if os.path.isdir(path) else ():
            dirs[:] = [x for x in dirs if x not in SKIP_DIRS]
            for name in files:
                if name.endswith((".md", ".mdx", ".js", ".html", ".py", ".yml", ".sh")):
                    yield os.path.join(d, name)


def homebrew_install_problems(text):
    """Lines of `text` that install from bohdaq/tap without `brew trust bohdaq/tap`
    on that line or one of the three before it. A line that says it is for
    Homebrew 6 and older, which has no `brew trust`, may show the one-liner."""
    lines = text.splitlines()
    problems = []
    for i, line in enumerate(lines):
        if "brew install bohdaq/tap/rws" not in line or "Homebrew 6" in line:
            continue
        if not any("brew trust bohdaq/tap" in l for l in lines[max(0, i - 3):i + 1]):
            problems.append(i + 1)
    return problems


def check_homebrew_install():
    for path in homebrew_files():
        for n in homebrew_install_problems(open(path, encoding="utf-8").read()):
            errors.append(
                f"{os.path.relpath(path, ROOT)}:{n}: Homebrew 7 needs `brew tap bohdaq/tap` and "
                "`brew trust bohdaq/tap` before `brew install bohdaq/tap/rws` (#71)"
            )


if sys.argv[1:] == ["--self-test"]:
    assert homebrew_install_problems("brew install bohdaq/tap/rws") == [1]
    assert homebrew_install_problems("brew tap bohdaq/tap\nbrew trust bohdaq/tap\nbrew install bohdaq/tap/rws") == []
    assert homebrew_install_problems("brew tap bohdaq/tap && brew trust bohdaq/tap && brew install bohdaq/tap/rws") == []
    assert homebrew_install_problems("Homebrew 6 and older: `brew install bohdaq/tap/rws` alone") == []
    assert homebrew_install_problems("brew trust bohdaq/tap\n\n\n\n\nbrew install bohdaq/tap/rws") == [6]
    print("self-test ok")
    sys.exit(0)

check_site_links()
check_repo_links()
check_settings_documented()
check_systemd_unit()
check_homebrew_install()
for e in errors:
    print(e)
sys.exit(1 if errors else 0)

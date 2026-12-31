#!/usr/bin/env bash
# Installs rws with Homebrew exactly as getting-started/installation.md says
# (#71: Homebrew 7 stopped installing from a tap it wasn't told to trust, and
# the documented one-liner broke without any change on our side). The
# commands are read from the page's marked blocks, not copied here, so the
# docs and this check can't drift apart.
#
#   ci/e2e/homebrew.sh            a new install
#   ci/e2e/homebrew.sh --migrate  rws from the old bohdaq/rust-web-server tap
#                                 first, then the page's upgrade steps
#
# Then: the installed rws is the latest GitHub release and the formula's own
# test passes. Runs Homebrew's latest release (`brew update`), which is what
# a user who installs today gets.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
page=$root/docs/src/content/docs/getting-started/installation.md

# The ```bash block after the line starting with "<!-- $1".
block() {
  awk -v mark="<!-- $1" '
    index($0, mark) == 1 { found = 1; next }
    found && /^```bash/ { inside = 1; next }
    inside && /^```/ { exit }
    inside { print }
  ' "$page"
}
install=$(block homebrew-install)
migrate=$(block homebrew-migrate)
if [ -z "$install" ] || [ -z "$migrate" ]; then
  echo "homebrew-install / homebrew-migrate blocks not found in $page" >&2
  exit 1
fi

run() {
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    echo "+ $line"
    bash -c "$line"
  done <<<"$1"
}

export HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ENV_HINTS=1
brew update --quiet
export HOMEBREW_NO_AUTO_UPDATE=1
brew --version

if [ "${1:-}" = --migrate ]; then
  # The state an old user is in: rws installed from the retired tap.
  brew tap bohdaq/rust-web-server
  if brew help trust >/dev/null 2>&1; then brew trust bohdaq/rust-web-server; fi
  brew install bohdaq/rust-web-server/rws
  run "$migrate"
fi

run "$install"

latest=$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/bohdaq/rust-web-server/releases/latest)
latest=${latest##*/}
version=$("$(brew --prefix)/bin/rws" --version)
echo "installed: $version; latest release: $latest"
case "$version" in
  *"$latest"*) ;;
  *) echo "Homebrew installed $version, not the latest release $latest" >&2; exit 1 ;;
esac
brew test bohdaq/tap/rws
echo "homebrew install ok"

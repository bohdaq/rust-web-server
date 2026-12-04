#!/usr/bin/env bash
# Rebuild a published release archive from source and check it is
# identical, byte for byte, to the one on GitHub Releases.
#
#   ci/reproduce_release.sh <tag> [target]      (default x86_64-unknown-linux-musl)
#
# Needs git, curl, rustup and, for musl targets, musl-tools. It downloads
# the archive, reads the BUILDINFO inside it (commit, features, rustc and
# cargo-auditable versions, SOURCE_DATE_EPOCH), installs that toolchain and
# cargo-auditable, checks the commit out into a fresh directory, builds it
# with ci/release_build.sh and compares the two archives. Releases from
# 18.41.0 on carry a BUILDINFO. KEEP=1 keeps the work directory (both
# archives, the checkout) for comparing a mismatch, e.g. with diffoscope.
set -euo pipefail
tag=$1
target=${2:-x86_64-unknown-linux-musl}
repo=${RWS_REPO:-https://github.com/bohdaq/rust-web-server}
work=$(mktemp -d)
trap '[ -n "${KEEP:-}" ] && echo "kept $work" || rm -rf "$work"' EXIT

find_archive() {
  for suffix in "" "-fips"; do
    local name="rws-$tag-$target$suffix.tar.gz"
    if curl -fsSL -o "$work/published/$name" "$repo/releases/download/$tag/$name"; then
      echo "$name"; return
    fi
  done
  echo "no archive for $tag / $target on $repo/releases" >&2; exit 1
}
mkdir -p "$work/published"
archive=$(find_archive)
tar -xzf "$work/published/$archive" -C "$work/published"
info="$work/published/${archive%.tar.gz}/BUILDINFO"
[ -f "$info" ] || { echo "$archive has no BUILDINFO (releases before 18.41.0 don't)" >&2; exit 1; }
cat "$info"
field() { sed -n "s/^$1: //p" "$info"; }
commit=$(field commit) features=$(field features) suffix=$(field suffix)
rustc_version=$(field rustc | awk '{print $2}')
auditable_version=$(field cargo-auditable | awk '{print $NF}')

rustup toolchain install "$rustc_version" --profile minimal --target "$target"
cargo +"$rustc_version" install cargo-auditable --version "$auditable_version" --locked --root "$work/tools"
export PATH="$work/tools/bin:$PATH" RUSTUP_TOOLCHAIN="$rustc_version" CARGO_AUDITABLE_VERSION="$auditable_version"
export SOURCE_DATE_EPOCH=$(field source_date_epoch)

git clone --quiet "$repo" "$work/src"
git -C "$work/src" checkout --quiet "$commit"
(cd "$work/src" && ci/release_build.sh "$tag" "$target" "$features" $suffix)

published=$(sha256sum "$work/published/$archive" | awk '{print $1}')
rebuilt=$(sha256sum "$work/src/$archive" | awk '{print $1}')
echo "published $published"
echo "rebuilt   $rebuilt"
if [ "$published" != "$rebuilt" ]; then
  echo "$archive does NOT reproduce" >&2
  cmp "$work/published/${archive%.tar.gz}/rws" "$work/src/${archive%.tar.gz}/rws" | head -1 >&2 || true
  exit 1
fi
echo "$archive reproduces bit for bit"

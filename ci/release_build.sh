#!/usr/bin/env bash
# Build one release archive of `rws`, reproducibly: the same commit, target,
# features and toolchain give the same bytes on any machine, in any
# directory. The release workflow builds with it, the Reproducible builds
# workflow builds twice and compares, and ci/reproduce_release.sh rebuilds a
# published release with it.
#
#   ci/release_build.sh <tag> <target> "<features>" [suffix]
#
# Run from the repository root. Writes rws-<tag>-<target><suffix>.tar.gz and
# its .sha256 to the current directory; the archive holds rws, README.md,
# LICENSE and BUILDINFO (what to install to rebuild it). Linux and macOS;
# the bit-for-bit check covers the Linux targets.
#
# What would otherwise differ between two builds:
# - paths: the checkout, CARGO_HOME, RUSTUP_HOME and the target directory
#   end up in panic messages and C objects (aws-lc, mimalloc) — rewritten to
#   fixed names with --remap-path-prefix and -ffile-prefix-map; and the
#   path of cargo-auditable (Cargo hashes it into symbol names) is fixed;
# - time: SOURCE_DATE_EPOCH is the commit's time, the archive's entries
#   carry it as their mtime, are sorted, owned by 0:0, and gzip leaves out
#   its own timestamp and name.
set -euo pipefail
tag=$1 target=$2 features=$3 suffix=${4:-}
root=$(pwd -P)
name="rws-$tag-$target$suffix"

export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
target_dir=${CARGO_TARGET_DIR:-$root/target}
maps=("$root=/rws" "$CARGO_HOME=/cargo" "$RUSTUP_HOME=/rustup")
case $target_dir in "$root"/*) ;; *) maps+=("$target_dir=/target") ;; esac
for m in "${maps[@]}"; do
  RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$m"
  CFLAGS="${CFLAGS:-} -ffile-prefix-map=$m"
done
export RUSTFLAGS CFLAGS CXXFLAGS="$CFLAGS"
# cc and cmake read the per-target variables before the generic ones.
t=${target//-/_}
export "CFLAGS_$t=$CFLAGS" "CXXFLAGS_$t=$CFLAGS"

# `cargo auditable` runs rustc through itself (RUSTC_WORKSPACE_WRAPPER), and
# Cargo hashes the wrapper's path into the workspace crates' symbol names:
# run it from the same path on every machine.
tools=/tmp/rws-release-build/bin
mkdir -p "$tools"
auditable=$(command -v cargo-auditable) || { echo "cargo-auditable is not installed" >&2; exit 1; }
if [ "$auditable" != "$tools/cargo-auditable" ]; then
  cp "$auditable" "$tools/.cargo-auditable.$$" && mv -f "$tools/.cargo-auditable.$$" "$tools/cargo-auditable"
fi
export PATH="$tools:$PATH"

# cargo-auditable has no --version; the workflows pin it and say which.
auditable_version=${CARGO_AUDITABLE_VERSION:-$(cargo install --list | sed -n 's/^cargo-auditable v\(.*\):$/\1/p')}
[ -n "$auditable_version" ] || { echo "set CARGO_AUDITABLE_VERSION (cargo-auditable's version)" >&2; exit 1; }

cargo auditable build --locked --release --bin rws --features "$features" --target "$target"

rm -rf "$name" && mkdir "$name"
cp README.md LICENSE "$name/"
cp "$target_dir/$target/release/rws" "$name/"
{
  echo "tag: $tag"
  echo "commit: $(git rev-parse HEAD)"
  echo "target: $target"
  echo "features: $features"
  echo "suffix: $suffix"
  echo "source_date_epoch: $SOURCE_DATE_EPOCH"
  echo "rustc: $(rustc -V)"
  echo "cargo: $(cargo -V)"
  echo "cargo-auditable: $auditable_version"
  echo "command: ci/release_build.sh $tag $target \"$features\" $suffix"
} > "$name/BUILDINFO"
chmod 0644 "$name/README.md" "$name/LICENSE" "$name/BUILDINFO"
chmod 0755 "$name" "$name/rws"

tar=tar
command -v gtar >/dev/null && tar=gtar
"$tar" --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
  --format=gnu -cf - "$name" | gzip -9 -n > "$name.tar.gz"
if command -v sha256sum >/dev/null; then
  sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
else
  shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256"
fi
cat "$name.tar.gz.sha256"

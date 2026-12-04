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
#   end up in panic messages, C objects (aws-lc, mimalloc) and build
#   scripts' generated code — rewritten to fixed names with
#   --remap-path-prefix (a RUSTC_WRAPPER, so build scripts get it too) and
#   -ffile-prefix-map; and the paths of cargo-auditable and the wrapper
#   (Cargo hashes them into symbol names) are fixed;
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
# The target directory last: rustc and GCC both apply the last matching
# map, so a target directory inside the checkout is /target too, not
# /rws/target (build scripts' generated code is compiled from there).
maps=("$root=/rws" "$CARGO_HOME=/cargo" "$RUSTUP_HOME=/rustup" "$target_dir=/target")
for m in "${maps[@]}"; do
  CFLAGS="${CFLAGS:-} -ffile-prefix-map=$m"
done
export CFLAGS CXXFLAGS="$CFLAGS"
# rustc gets the maps from a wrapper (below), not RUSTFLAGS: with --target,
# RUSTFLAGS skip build scripts and the crates they use, and those write
# paths into generated code (cranelift's file!() comments) that the
# target crates then compile.
RWS_REMAP_PATH_PREFIXES=$(printf '%s\n' "${maps[@]}")
export RWS_REMAP_PATH_PREFIXES
# cc and cmake read the per-target variables before the generic ones.
t=${target//-/_}
export "CFLAGS_$t=$CFLAGS" "CXXFLAGS_$t=$CFLAGS"

# `cargo auditable` runs rustc through itself (RUSTC_WORKSPACE_WRAPPER, its
# own path), and Cargo hashes the wrapper's path into the workspace crates'
# symbol names: run it from the same path on every machine.
tools=/tmp/rws-release-build/bin
mkdir -p "$tools"
auditable=$(command -v cargo-auditable) || { echo "cargo-auditable is not installed" >&2; exit 1; }
if [ "$auditable" != "$tools/cargo-auditable" ]; then
  cp "$auditable" "$tools/.cargo-auditable.$$" && mv -f "$tools/.cargo-auditable.$$" "$tools/cargo-auditable"
fi
export PATH="$tools:$PATH"
cat > "$tools/.rustc-remap.$$" <<'WRAPPER'
#!/usr/bin/env bash
# RUSTC_WRAPPER for ci/release_build.sh: every rustc call gets
# --remap-path-prefix for each line of RWS_REMAP_PATH_PREFIXES.
rustc=$1
shift
args=()
while IFS= read -r m; do
  [ -n "$m" ] && args+=("--remap-path-prefix=$m")
done <<< "${RWS_REMAP_PATH_PREFIXES:-}"
exec "$rustc" "$@" "${args[@]}"
WRAPPER
chmod 0755 "$tools/.rustc-remap.$$" && mv -f "$tools/.rustc-remap.$$" "$tools/rustc-remap"
# Its path is hashed too, so it lives at a fixed one as well.
export RUSTC_WRAPPER="$tools/rustc-remap"

# cargo-auditable has no --version; the workflows pin it and say which.
auditable_version=${CARGO_AUDITABLE_VERSION:-$(cargo install --list | sed -n 's/^cargo-auditable v\(.*\):$/\1/p')}
[ -n "$auditable_version" ] || { echo "set CARGO_AUDITABLE_VERSION (cargo-auditable's version)" >&2; exit 1; }

# Run that copy itself: `cargo auditable` would take the one in
# $CARGO_HOME/bin first, which is somewhere else on every machine.
"$tools/cargo-auditable" auditable build --locked --release --bin rws --features "$features" --target "$target"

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

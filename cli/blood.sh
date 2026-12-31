#!/bin/sh
# The Blood that workspace.blood pins, run in cli/: cli/blood.sh check, test, or
# build --release -o ../target/release/clanka, as the release workflow does.
# app/blood.sh does the same for app/, through BLOOD_PACKAGE, and
# memory/wasm/build.sh builds the Worker's module through it. check, lint and test
# alone mean the package and core/, not all three: app/ is for macOS.
#
# Installs the version workspace.blood names under ~/.blood when it is not there: Blood has no
# compatibility before 1.0, so another may not build this. Building needs
# Clang 16 or newer; on a Mac, macOS 15 and the Xcode Command Line Tools.
set -eu
package=${BLOOD_PACKAGE:-cli}
root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$root/$package"
version=$(sed -n 's/^ *toolchain: "\(.*\)"$/\1/p' "$root/workspace.blood")
blood=$HOME/.blood/toolchains/v$version/blood
if [ ! -x "$blood" ]; then
  installer=$(mktemp)
  trap 'rm -f "$installer"' EXIT
  url=https://raw.githubusercontent.com/anomalyco/blood/v$version/tools/install/install.sh
  curl -fsSL -o "$installer" "$url" || { echo "$url did not download" >&2; exit 1; }
  sh "$installer" --version "$version" --no-default
  rm -f "$installer"
fi

# fetch <file> <url> <sha256>
fetch() {
  curl -fsSL -o "$1" "$2" || { echo "$2 did not download" >&2; exit 1; }
  found=$(openssl dgst -sha256 -r "$1" | cut -d ' ' -f 1)
  if [ "$found" != "$3" ]; then
    rm -f "$1"
    echo "$2 is $found, not $3" >&2
    exit 1
  fi
}

# For cli/, ONNX Runtime 1.31.0: Microsoft's headers, and the static library that ort, a
# Rust binding, downloads. It comes as a tar in bare LZMA2, which Python reads.
if [ "$package" = cli ] && [ ! -d vendor/onnxruntime ]; then
  case $(uname -sm) in
    "Darwin arm64") target=aarch64-apple-darwin+coreml sum=4033efca0e6c1606bd2ec3870d4cb19d0dba0ad0160dbfb616e66cae969ed68c ;;
    "Linux aarch64") target=aarch64-unknown-linux-gnu sum=380c1b63eedf5671e7b39e4aa0f6c377ecc351c3a7b01ae708a707e73fb54709 ;;
    "Linux x86_64") target=x86_64-unknown-linux-gnu sum=02aac0d3b4927026292088986d7a377c657c88761b1c068be217a67b35447678 ;;
    *) echo "no ONNX Runtime to link for $(uname -sm)" >&2; exit 1 ;;
  esac
  new=vendor/onnxruntime.new
  rm -rf "$new"
  mkdir -p "$new"
  headers=https://raw.githubusercontent.com/microsoft/onnxruntime/v1.31.0/include/onnxruntime/core/session
  fetch "$new/onnxruntime_c_api.h" "$headers/onnxruntime_c_api.h" 43d584f596ef66820421317df32a79a95fc1d39ee46cb3971a870c08d8ba4baa
  fetch "$new/onnxruntime_ep_c_api.h" "$headers/onnxruntime_ep_c_api.h" b64036772115dbc6f06a900487ce22d34e862100db03e2ad62210758e27a19b2
  fetch "$new/onnxruntime_error_code.h" "$headers/onnxruntime_error_code.h" 5ce3b054e798eced8d14f5b86e98692fd33470463f96194ce0700a2d53dd8721
  fetch "$new/library" "https://cdn.pyke.io/0/pyke:ort-rs/ms@1.31.0/$target.tar.lzma2" "$sum"
  python3 -c '
import lzma, sys, tarfile
raw = lzma.open(sys.argv[1], format=lzma.FORMAT_RAW, filters=[{"id": lzma.FILTER_LZMA2, "dict_size": 1 << 26}])
with tarfile.open(fileobj=raw, mode="r|") as tar, open(sys.argv[2], "wb") as out:
    for entry in tar:
        if entry.name == "libonnxruntime.a":
            out.write(tar.extractfile(entry).read())
' "$new/library" "$new/libonnxruntime.a"
  rm "$new/library"
  mv "$new" vendor/onnxruntime
fi

# Left alone, Blood builds for the macOS it runs on and for recent CPUs only. 15.0 is
# the oldest macOS it builds for: asked for an older one, it uses 15.0 anyway. A wasm
# build (memory/wasm/build.sh) sets BLOOD_WASM=1 to keep its target's own features,
# SIMD128 among them.
if [ "${BLOOD_WASM-}" != 1 ]; then
  export MACOSX_DEPLOYMENT_TARGET=15.0 BLOOD_CPU=generic
fi
# A run that is stopped leaves its temporary folders behind, so each gets a
# folder of its own, named for its process, which `exec` keeps. The next run
# deletes those of every run that is over, however it ended.
temp=${TMPDIR:-/tmp}
temp=${temp%/}/clanka-blood
for old in "$temp".*; do
  pid=${old##*.}
  [ "$pid" != $$ ] && kill -0 "$pid" 2>/dev/null || rm -rf "$old" || :
done
export TMPDIR="$temp.$$"
mkdir -m 700 "$TMPDIR"
# The packages package.lock pins, which Blood does not fetch by itself. Not
# before `pkg`, which is what mends a lock that no longer fits.
[ "${1-}" = pkg ] || "$blood" pkg fetch >/dev/null
case $# in 1) case $1 in check | lint | test) set -- "$1" . ../core ;; esac ;; esac
exec "$blood" "$@"

#!/bin/sh
# The Blood that cli/ is built with, run in cli/: cli/blood.sh check, test, or
# build --release -o ../target/release/clanka, as the release workflow does.
#
# Installs that version under ~/.blood when it is not there: Blood has no
# compatibility before 1.0, so another may not build this. Building needs
# Clang 16 or newer; on a Mac, macOS 15 and the Xcode Command Line Tools.
set -eu
version=0.0.19
blood=$HOME/.blood/toolchains/v$version/blood
if [ ! -x "$blood" ]; then
  installer=$(mktemp)
  trap 'rm -f "$installer"' EXIT
  curl -fsSL -o "$installer" "https://raw.githubusercontent.com/anomalyco/blood/v$version/tools/install/install.sh"
  sh "$installer" --version "$version" --no-default
  rm -f "$installer"
fi
cd "$(dirname "$0")"

# fetch <file> <url> <sha256>
fetch() {
  curl -fsSL -o "$1" "$2"
  found=$(openssl dgst -sha256 -r "$1" | cut -d ' ' -f 1)
  if [ "$found" != "$3" ]; then
    rm -f "$1"
    echo "$2 is $found, not $3" >&2
    exit 1
  fi
}

# The C that package.blood builds: crate <directory> <directory in it> <name> <version>
# <sha256>, from crates.io, as Cargo.lock pinned them.
crate() {
  [ -d "vendor/$1" ] && return
  mkdir -p vendor
  fetch "vendor/$1.crate" "https://static.crates.io/crates/$3/$3-$4.crate" "$5"
  mkdir "vendor/$1.new"
  tar -xzf "vendor/$1.crate" -C "vendor/$1.new"
  mv "vendor/$1.new/$3-$4$2" "vendor/$1"
  rm -rf "vendor/$1.new" "vendor/$1.crate"
}
crate sqlcipher /sqlcipher sqlcipher-src 420.0.0+sqlcipher-4.20.0-sqlite-3.54.1-libtomcrypt-1.18.2 \
  fd6b5280ed2593d07b2816ec531821c15c306903bcca224716f1fbcc2bbfedfe
crate sqlite-vec "" sqlite-vec 0.1.9 d0ba424237a9a5db2f6071f193319e2b6a32f7f3961debb2fbbfe67067abce3f

# ONNX Runtime 1.31.0: Microsoft's headers, and the static library that ort, the Rust
# engine's binding, links too. It comes as a tar in bare LZMA2, which Python reads.
if [ ! -d vendor/onnxruntime ]; then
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

# Left alone, Blood builds for the macOS it runs on and for recent CPUs only. 13.4 is
# what ONNX Runtime was built for.
export MACOSX_DEPLOYMENT_TARGET=13.4 BLOOD_CPU=generic
exec "$blood" "$@"

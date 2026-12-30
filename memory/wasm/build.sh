#!/bin/sh
# Builds memory/src/assistant.wasm from core/ and memory/wasm/, and records the
# hash of the sources it was built from. Run it after changing either; the
# memory tests fail when the hash no longer matches.
set -eu
here=$(CDPATH= cd "$(dirname "$0")" && pwd)
root=$(CDPATH= cd "$here/../.." && pwd)

find_wasm_ld() {
  if [ -n "${BLOOD_WASM_LD:-}" ] && [ -x "$BLOOD_WASM_LD" ]; then
    printf '%s\n' "$BLOOD_WASM_LD"
    return
  fi
  if command -v wasm-ld >/dev/null 2>&1; then
    command -v wasm-ld
    return
  fi
  if command -v rustc >/dev/null 2>&1; then
    for candidate in "$(rustc --print sysroot)"/lib/rustlib/*/bin/gcc-ld/wasm-ld; do
      if [ -x "$candidate" ]; then
        printf '%s\n' "$candidate"
        return
      fi
    done
  fi
  for candidate in \
    /usr/lib/llvm-*/bin/wasm-ld \
    /usr/bin/wasm-ld-* \
    /opt/homebrew/opt/llvm/bin/wasm-ld \
    /usr/local/opt/llvm/bin/wasm-ld \
    /nix/store/*lld*/bin/wasm-ld; do
    if [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return
    fi
  done
  echo "wasm-ld was not found; install lld or set BLOOD_WASM_LD" >&2
  exit 1
}

sources_hash() {
  cd "$root"
  {
    printf '%s\0' workspace.blood
    cat workspace.blood
    find core memory/wasm -type f -name '*.blood' ! -name '*_tests.blood' | LC_ALL=C sort |
      while IFS= read -r file; do
        printf '%s\0' "$file"
        cat "$file"
      done
  } | openssl dgst -sha256 -r | cut -d ' ' -f 1
}

wasm_ld=$(find_wasm_ld)
export BLOOD_WASM_LD="$wasm_ld"
BLOOD_WASM=1 BLOOD_PACKAGE=memory/wasm "$root/cli/blood.sh" build clanka.wasm.call \
  --target wasm32-unknown-unknown --emit cdylib --opt z -o ../src/assistant.wasm
sources=$(sources_hash)
binary=$(openssl dgst -sha256 -r "$root/memory/src/assistant.wasm" | cut -d ' ' -f 1)
printf 'sources %s\nbinary %s\n' "$sources" "$binary" > "$root/memory/src/assistant.wasm.hash"
echo "built memory/src/assistant.wasm ($sources)"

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
# Left alone, Blood builds for the macOS it runs on and for recent CPUs only.
export MACOSX_DEPLOYMENT_TARGET=13.0 BLOOD_CPU=generic
exec "$blood" "$@"

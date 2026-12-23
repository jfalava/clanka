#!/bin/sh
# Runs the Blood clanka against its engine on a throwaway home:
# cli/smoke.sh <clanka>, with clanka-engine beside it. Only what needs no
# embedding model, which would have to be downloaded.
set -eu
clanka=$1
CLANKA_HOME=$(mktemp -d)
trap 'rm -rf "$CLANKA_HOME"' EXIT
export CLANKA_HOME CLANKA_PROGRAM_STATUS=0
mkdir -p "$CLANKA_HOME/config/souls"
printf '[keys]\nstore = "file"\n' >"$CLANKA_HOME/config/config.toml"

# says <words> <command...>: the command works and prints the words.
says() {
  words=$1
  shift
  out=$("$clanka" "$@" 2>&1) || { echo "clanka $* failed: $out" >&2; exit 1; }
  case $out in *"$words"*) ;; *) echo "clanka $* does not say \"$words\": $out" >&2; exit 1 ;; esac
}
# fails <status> <words> <command...>: the command exits with it, saying the words.
fails() {
  status=$1 words=$2
  shift 2
  code=0
  out=$("$clanka" "$@" 2>&1) || code=$?
  [ "$code" = "$status" ] || { echo "clanka $* exited $code, not $status: $out" >&2; exit 1; }
  case $out in *"$words"*) ;; *) echo "clanka $* does not say \"$words\": $out" >&2; exit 1 ;; esac
}

says "No companions in $CLANKA_HOME/config/souls" list
says "Nothing left to do" tidy
says "Write the entry: " lore new moonrot --title "The moonrot"
says "moonrot: The moonrot (0 lines standing)" lore list
says "# The moonrot (moonrot)" lore show moonrot
says "[lore]" help
printf '+++\nbroken' >"$CLANKA_HOME/config/souls/bad.md"
says "does not load: invalid soul" list
fails 1 "does not load: invalid soul" tidy "$CLANKA_HOME/config/souls/bad.md"
fails 1 "invalid soul" memories "$CLANKA_HOME/config/souls/bad.md"
fails 1 "exists already; edit it with" lore new moonrot
fails 2 "<ID>" doctor delete "$CLANKA_HOME/config/souls/bad.md"
fails 2 "unrecognized subcommand" nope
# One the engine runs in clanka's place, and what the runs above left in the log.
says "doctor" help doctor delete-all
says "lore new 2" diagnostics
# The engine has every command too, which is all Windows gets: one help for both.
sed -n 's/^        "\(.*\)" => .Some(.*/\1/p' "$(dirname "$0")/help.blood" | while read -r command; do
  # shellcheck disable=SC2086
  if [ "$("$clanka" help $command)" != "$("$(dirname "$clanka")/clanka-engine" help $command)" ]; then
    echo "clanka help $command: cli/help.blood and crates/cli differ" >&2
    exit 1
  fi
done
echo "clanka and its engine work together"

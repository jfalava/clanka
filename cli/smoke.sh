#!/bin/sh
# Runs clanka on a throwaway home: cli/smoke.sh <clanka>. Only what needs no
# embedding model, which would have to be downloaded.
set -eu
clanka=$1
CLANKA_HOME=$(mktemp -d)
trap 'rm -rf "$CLANKA_HOME"' EXIT
export CLANKA_HOME CLANKA_PROGRAM_STATUS=0
mkdir -p "$CLANKA_HOME/config/souls"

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
says "1 entries, all well." lore lint
printf '+++\ntitle = "The rot"\n+++\nIt spreads.\n' >"$CLANKA_HOME/rot.md"
says "Wrote " lore set moonrot --file "$CLANKA_HOME/rot.md"
export VISUAL="printf 'By river.' >>"
says "Wrote " lore edit moonrot
says "By river." lore show moonrot
fails 1 "has no line" lore strike moonrot 01234567
says "[lore]" help
printf '+++\nbroken' >"$CLANKA_HOME/config/souls/bad.md"
says "does not load: invalid soul" list
fails 1 "does not load: invalid soul" tidy "$CLANKA_HOME/config/souls/bad.md"
fails 1 "invalid soul" memories "$CLANKA_HOME/config/souls/bad.md"
fails 1 "exists already; edit it with" lore new moonrot
nova=$CLANKA_HOME/config/souls/nova.md
printf '+++\nid = "01a2a373-c7cc-777e-9839-af5727d68623"\nname = "Nova"\ncontrariness = 0.6\npersistence = 0.7\ntime_sense = true\nrecall_window = 2\ndrift = 0.4\ntired_at = 0.7\nsleep_at = 0.9\npushback_window = 20\ndoctor_token = "5f1c0e2a9b7d4c3e8a6f"\n+++\nHonest.\n' >"$nova"
says "af5727d68623, never opened" list
says "Memories (0):" memories "$nova"
[ "$(head -c 13 "$CLANKA_HOME/data/01a2a373-c7cc-777e-9839-af5727d68623.db")" = "clanka sealed" ] || { echo "the database is not encrypted" >&2; exit 1; }
says "keeps no notes on that" lore notes "$nova"
fails 1 "has no note 1" lore forget "$nova" 1
says "Struck 0 lines Nova added." lore strike --by "$nova" --since 1d
fails 1 "no companion model configured" lore redigest "$nova" moonrot
says "MB of memory" list
fails 1 "freeze first" doctor rollback "$nova" --to 1h
says "Frozen" doctor freeze "$nova"
says "0 memories removed" doctor rollback "$nova" --to 1h
says "doctor  rollback  companion" doctor log "$nova"
fails 1 "memory 3 not found" doctor delete "$nova" 3
says "has no conversation open" doctor end-session "$nova"
says "Every fact was said" doctor check-facts "$nova"
says "Took snapshot" doctor snapshot "$nova"
snapshot=$("$clanka" doctor snapshots "$nova" | head -n 1 | cut -d ' ' -f 1)
says "Restored" doctor restore "$nova" "$snapshot"
fails 1 "no companion model configured" doctor reinterpret "$nova" 1
says "2 snapshots of" doctor snapshots "$nova"
says "Deleted snapshot" doctor delete-snapshot "$nova" "$snapshot"
says "Deleted 0 memories, 0 turns" doctor delete-all "$nova"
says "0 snapshots of" doctor snapshots "$nova"
says "Unfrozen" doctor unfreeze "$nova"
says "nova.md: ok (0 core values, 1 warnings)" soul lint "$nova"
fails 1 '"valid": true' soul lint --json --strict "$nova"
says "Honest." soul persona "$nova"
says "# Writing a clanka soul" soul guide
says "has not changed" soul continue "$nova"
says "has not changed" soul update "$nova"
echo "Kind." >>"$nova"
fails 1 "no companion model configured" soul update "$nova"
says "Continued" soul continue "$nova"
fails 1 "no model configured to write the soul" soul draft Mara --brief dry
printf 'Few words. Hard ones. No speeches.' >"$CLANKA_HOME/reply.txt"
says "clipped fragments: \"Few words. Hard ones. No speeches.\"" tics "$CLANKA_HOME/reply.txt"
fails 1 "freeze first" doctor delete-all "$nova"
says "Exported Nova" export "$nova" "$CLANKA_HOME/out"
[ "$(head -c 13 "$CLANKA_HOME/out/companion.db")" = "SQLite format" ] || { echo "the export is encrypted" >&2; exit 1; }
fails 1 "already exists" export "$nova" "$CLANKA_HOME/out"
fails 1 "is already here" import "$CLANKA_HOME/out"
rm "$nova" "$CLANKA_HOME"/data/*.db*
says "Imported Nova" import "$CLANKA_HOME/out"
nova=$CLANKA_HOME/config/souls/01a2a373-c7cc-777e-9839-af5727d68623.md
says "doctor  unfreeze  companion" doctor log "$nova"
says "is archived and read-only, and the soul.md now starts" soul fork "$nova"
says "Memories (0):" memories "$nova"
fails 2 "<ID>" doctor delete "$CLANKA_HOME/config/souls/bad.md"
fails 2 "unrecognized subcommand" nope
fails 1 "invalid soul" chat "$CLANKA_HOME/config/souls/bad.md"
fails 2 "--budget" chat --budget lots "$CLANKA_HOME/config/souls/bad.md"
says "Talk with a companion in the terminal" help chat
says "Serve a companion to an MCP host" help mcp
fails 1 "clanka embedding" mcp "$nova"
fails 1 "memory tokens is 0" mcp --budget 0 "$nova"
memo=$CLANKA_HOME/config/souls/memo.md
printf '+++\nid = "01a2a373-c7cc-777e-9839-af5727d68625"\nname = "Memo"\nkind = "assistant"\n+++\nAnswer in Spanish.\n' >"$memo"
says "memo.md: ok" soul lint "$memo"
says "Nothing is kept yet." memories "$memo"
fails 1 "Memo is an assistant" chat "$memo"
fails 1 "Memo is an assistant" soul persona "$memo"
fails 1 "is a companion" access add "$nova" puck
fails 1 "can't be an app's name" access add "$memo" "Claude AI"
says "clanka_" access add "$memo" puck
fails 1 "has a token already" access add "$memo" puck
says "puck  since " access list "$memo"
says "Shut puck out" access revoke "$memo" puck
says "No app is let in" access list "$memo"
fails 1 "clanka embedding" mcp "$memo"
rm "$memo"
# answers <command> <words> <line...>: the server says the words back.
answers() {
  server=$1 want=$2
  shift 2
  got=$(printf '%s\n' "$@" | "$clanka" "$server")
  case $got in *"$want"*) ;; *) echo "$server: got: $got" >&2 && exit 1 ;; esac
}
answers rpc '"id":1,"result":{"protocol":' '{"jsonrpc":"2.0","id":1,"method":"hello"}'
answers rpc '"name":"Nova"' '{"jsonrpc":"2.0","id":1,"method":"list"}'
answers rpc '"setting":"english"' '{"jsonrpc":"2.0","id":1,"method":"embedding.state"}'
answers host '"name":"wake_up"' '{"jsonrpc":"2.0","id":1,"method":"tools"}'
answers host 'clanka embedding' '{"jsonrpc":"2.0","id":1,"method":"open","params":{"soul":"'"$nova"'"}}'
# On a Hermes of its own, which has no profile and runs nothing.
HERMES_HOME=$CLANKA_HOME/hermes
export HERMES_HOME
says "was set up by clanka" hermes refresh --no-restart
fails 1 "can't be a profile's name" hermes profile Nova "$nova"
fails 1 "no clanka plugin at $HERMES_HOME/plugins/clanka" hermes profile nova "$nova"
fails 1 "program status is off here" debug status progress
says "command.doctor." diagnostics
says "not_frozen 1" diagnostics
says "embedder 1" diagnostics
says '"embedder": 1' diagnostics --json
fails 1 "is not a time" diagnostics --since soon
fails 1 "sending is off" diagnostics send
says "Sent nowhere" diagnostics
says "Nothing is sent yet" diagnostics token --new
printf '[diagnostics.upload]\nurl = "http://127.0.0.1:9/ingest"\n' >>"$CLANKA_HOME/config/config.toml"
says "Sends to http://127.0.0.1:9/ingest" diagnostics
fails 1 "POST http://127.0.0.1:9/ingest: " diagnostics send
says "Dropped the upload token" diagnostics token --clear
fails 2 "--clear" diagnostics token --new --clear
says "installs nothing that does not match" help upgrade
echo "clanka works"

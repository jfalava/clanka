# clanka architecture

clanka gives a chat companion long-term memory. A person writes the companion's persona in a soul.md. Before each reply, a host (Hermes Agent, an MCP client or `clanka chat`) asks clanka for the companion's context; after it, the host hands back the exchange. The companion then reflects on it, using the same model it chats with, and turns each finished conversation into memory while it sleeps. Everything a companion remembers lives in one SQLite database on the user's machine. Beside the Rust workspace, a Bun workspace deploys the documentation site and an opt-in diagnostics endpoint to Cloudflare.

## Packages

The `clanka` people type is written in Blood, in `cli/`. The rest of what runs on the user's machine is the Rust workspace, the root `Cargo.toml`:

```text
cli               the clanka command and its memory engine, in Blood

crates/core       the memory engine of what is still Rust
    ▲
crates/cli        the clanka-engine binary and the host library ──► crates/protocol ◄── crates/app
    ▲                                                                            (runs `clanka rpc`
crates/py         the _clanka Python module                                       as a process)
    ▲
hermes/clanka     the Hermes Agent plugin
```

- `cli` (`clanka`, Blood): the commands. `cli/main.blood` declares them. The memory commands (`cli/memory.blood`, `cli/eval.blood`), the doctor's (`cli/doctor.blood`), those about a soul.md (`cli/soul.blood`, with `cli/soul_file.blood`, which makes the file, `cli/lint.blood`, `cli/draft.blood` and `cli/guide.blood`), the lore's (`cli/lore.blood`) and export and import (`cli/moving.blood`) run on `cli/core/`, on the companion that `cli/place.blood` opens as config.toml says; `cli/embedding.blood` fetches the embedding model's files, for `embedding`, `init`, `soul draft` and the app. `cli/hermes.blood` restarts the Hermes gateway. `cli/ooc.blood` is the Hermes plugin's `/ooc` command, with the only Blood code that changes a soul.md in use. `cli/tidy.blood` does the routine chores over every companion and the lore, for a person, a scheduler and the app, whose messages' types are in `cli/wire.blood`. `cli/rpc.blood` is `clanka rpc`, the app's peer, on `cli/core/` too: a few workers answer requests side by side, each on a `Companion` opened for it. `cli/host.blood` is `clanka host`, a companion for a program with its own model: one task answers its chat and another writes memory, asking that model over the same pipes. `cli/chat.blood` is `clanka chat`, on `cli/core/` too: one task talks, another writes memory behind it with its own `Companion`, and both show what they do through its `Screen` service. `cli/llm.blood` is the OpenAI-compatible model client, on Blood's own `http`, and `cli/config.blood` reads config.toml. `engine_runs` in `cli/main.blood` names the commands it hands over whole by becoming `clanka-engine`, the Rust binary beside it (`cli/engine.blood`): those that serve a host (`mcp`) or replace files (`upgrade`), and a few more. `cli/term.blood` is the terminal: marks, the live row and the program status. `cli/blood.sh` runs the pinned Blood compiler and `cli/smoke.sh` checks the pair. Windows has no Blood `clanka`: its `clanka.exe` is the engine under that name, with only the commands the engine runs.
- `cli/core/` (`clanka.core`, Blood): the part of the memory engine that has moved out of `crates/core`, on the same database: `companion`, `memory`, `recall`, `state` and `soul`; `writer`, the reflection after each reply, without its diagnostics, which asks the `Llm` service of `model` and, for a model without tool calls, reads its JSON through `actions`; `context`, which assembles a turn's context, to which `turn` adds the lore; `sleep` and `dream`, which consolidate a finished conversation or dream, without diagnostics either; `turn`, one exchange from a message and its markers to the recorded reply, for a front end that leaves the history to the database, with `tics` taking the reply's em dashes out and finding the other prose tics for `clanka soul lint` and `clanka tics`; `lore`, the files of the shared world reference, which `file` replaces whole, with `lore_reading`, what a companion reads of them, and `lore_writing`, what it adds to them through the passes above; `doctor`, the repairs, with `snapshot`, which takes and keeps whole copies of a database, and `restore`, which goes back to one and rebuilds every vector; `ooc`, out-of-character mode, with `ooc_evidence`, what the model there is told and may read; and `embed`, which turns text into vectors with `wordpiece` or `unigram` and, through `cli/embed.c`, ONNX Runtime. `cli/store.blood` opens a database and brings its schema (`cli/migrations.blood`) up to date, over `cli/db.blood`, which holds a `bsqlite` database, Blood's own SQLite; `fulltext` ranks text matches as SQLite's `bm25` does, which `bsqlite` lacks.
- `crates/core` (`clanka-core`): the memory engine; `Companion` is its handle on one companion. Its modules under `crates/core/src/`: `db` opens the database (SQLite in WAL mode, sqlite-vec's distance function, the migrations in `crates/core/src/migrations/` listed in `MIGRATIONS`); `soul` reads the soul.md; `context` assembles a turn's context; `recall` is the hybrid full-text and vector search; `memory` is the guarded write path and the transcript; `writer` is the reflection after each reply; `sleep` and `dream` consolidate a finished conversation or dream; `doctor` holds the repair tools; `ooc` is out-of-character mode, where the model that plays the companion reads the evidence and files proposals only the user applies; `lore` is shared world reference; `diagnostics` defines the events the core reports. Everything from outside (the model, the embedder, the clock) comes in through `Deps` in `crates/core/src/deps.rs`.
- `crates/cli` (`clanka`): the `clanka-engine` binary and the library every host uses. `crates/cli/src/main.rs` declares the commands it runs itself, which `engine_runs` in `cli/main.blood` names. Modules under `crates/cli/src/`: `setup` finds config.toml, the diagnostics upload token, the embedding model and the companion's model; `llm` is the OpenAI-compatible model client; `turn` is the begin and end of one exchange, shared by `clanka mcp` and the Hermes plugin; `mcp` is a front end; `hermes`, `upgrade`, `diagnostics` and `triage` are the commands of the same names; `ooc` is the Hermes plugin's `/ooc` command, including the only code that writes a soul.md; `lint` is the soul lint for `ooc`. Depends on `crates/core` and `crates/protocol`.
- `crates/protocol` (`clanka-protocol`): the JSON-RPC methods between `clanka rpc` and the app, each a type implementing `Method`, and `PROTOCOL`, which both ends compare in `Hello` on connect. Depends on no crate here.
- `crates/py` (`_clanka`, PyO3): a companion for Python host plugins. The host's model comes in as a Python callable, and each method releases the GIL while the core works. Depends on `crates/core` and the `crates/cli` library.
- `crates/app` (`clanka-app`): the macOS app, on Rune. It links only `crates/protocol` and reaches companions by starting `clanka rpc`, as a child for this Mac or over SSH for another machine (`crates/app/src/machines.rs`). `crates/app/bundle.sh` builds `Clanka.app`. Linux never builds it.
- `hermes/clanka/`: the Hermes Agent plugin, Python over `_clanka`, wired through Hermes's hooks (`pre_llm_call`, `post_llm_call`, `pre_tool_call`, session finalize) and tools (`recall_memory`, `go_to_sleep`, `wake_up`, `read_lore`, `clanka_ooc`). `hermes/install.sh` installs a release, `hermes/install.ps1` on Windows; `hermes/bench.sh` runs a scripted evening on a profile. `skills/clanka-soul-writer/SKILL.md` is the soul-writing guide and the interview an agent holds before it writes a new companion; `clanka soul guide` prints it without the interview, from a copy in `cli/guide.blood` that a test compares with it. It ships in the release archive under its old folder name, soul-writer, where older `clanka upgrade`s look for it.

The Bun workspace is the root `package.json`. One Alchemy stack deploys all of it:

- `iac`: `iac/alchemy.run.ts` is the stack; `iac/src/deploy-config.ts` reads the deploy config that decides a deployment's hostname, its Access application and whether it has the docs and the console.
- `router`: `router/src/index.ts`, the only Worker with a hostname. It sends `/ingest` to `ingest`, `/admin` to `admin` and everything else to the docs, over service bindings.
- `ingest`: `ingest/src/index.ts`, the diagnostics endpoint. It checks the sender's token and keeps events in D1 (schema in `ingest/migrations/`).
- `admin`: the telemetry console. `admin/src/worker.ts` serves the page (`admin/src/main.ts`) and its read API (`admin/src/api.ts`) after the Access check in `admin/src/server/access.ts`.
- `docs`: the Nimbus (Astro) site. The CLI pages in `docs/src/content/docs/cli/` mirror `clanka help`, `docs/src/content/docs/cli/rpc.mdx` documents the protocol, and `docs/src/pages/install.sh.ts` and `install.ps1.ts` serve `hermes/install.sh` and `hermes/install.ps1`.

## One exchange through Hermes

1. Hermes calls the plugin's `pre_llm_call` in `hermes/clanka/__init__.py`, which calls `begin_turn` on its `_clanka.Companion` (`crates/py/src/lib.rs`).
2. `turn::begin` (`crates/cli/src/turn.rs`) reads the message's markers (`zz` goodnight, `~~` dream), stops at the doctor token or a frozen memory, records the user's turn and gets the context from `Companion::assemble` (`crates/core/src/context.rs`): persona, soul sections, mood, the last note, open threads and recalled memories, within the token budget. The first turn of a host conversation gets all of it; later turns only what the model has not seen.
3. Hermes's model writes the reply. `post_llm_call` calls `end_turn`, and `turn::end` records the reply. A night that ends here (`zz`, `go_to_sleep`, a dream that wakes) is closed at once, so the next message starts a new conversation.
4. On a background thread the plugin calls `reflect`: `Companion::reflect` (`crates/core/src/writer.rs`) asks the host's model, as the companion, which memories to change, and runs its tool calls through the guarded write path. The plugin holds two handles, so a slow reflection never blocks the next turn.
5. After a night ends, the plugin calls `consolidate`: `Companion::consolidate` (`crates/core/src/memory.rs`) runs `Companion::sleep` (`crates/core/src/sleep.rs`) on each night not yet slept, or the wake pass of `crates/core/src/dream.rs` on a dream. Sleep writes the night's episode, settles the mood and lets the night's memories drift; it is the only compaction.

`clanka mcp` runs the same steps through `crates/cli/src/turn.rs` with clanka's own model client, `crates/cli/src/llm.rs`. `clanka chat` runs them in Blood: `Companion.begin_turn` and `Companion.end_turn` of `cli/core/turn.blood`, then `reflect` and `consolidate`, called by `cli/chat.blood`.

## State

- The companion database: one file per companion in clanka's data directory, named by the companion's ID. Only `crates/core` and `cli/core/` read or write it, from every process that holds a `Companion`: the Hermes plugin, `clanka chat`, `clanka mcp`, `clanka rpc` and the CLI commands, several at once. State they must agree on (the doctor's freeze, the accepted persona) is read from the database on each call, never cached. The transcript is append-only, and every change to mood, notes and soul sections is a new row, so the doctor can roll back.
- The diagnostics upload token: an entry `clanka` / `diagnostics-upload-token` in the Secret Service, the macOS keychain or Windows Credential Manager, or a file when config.toml sets `store = "file"` under `[keys]`. Written by `clanka diagnostics token`, read by `crates/cli/src/setup.rs`. The databases have no key: they are plain files only their owner can read.
- soul.md: written by the person. `clanka init` writes the template once and `clanka soul fork` changes its ID; the core only reads and hashes it.
- Lore: one directory for every companion on the machine. The person writes each entry's Markdown; companions append to its ledger beside it (`crates/core/src/lore.rs` and, for the commands and `clanka chat`, `cli/core/lore.blood`).
- config.toml and the embedding model files: read by `crates/cli/src/setup.rs` and by `cli/config.blood` and `cli/core/embed.blood`; `clanka init` and `clanka embedding` download the model.
- The diagnostics log, diagnostics.jsonl in the data directory: `crates/core` emits events, `crates/cli/src/diagnostics.rs` appends them and, only when config.toml has `[diagnostics.upload]`, sends them to `ingest`.
- The `clanka-diagnostics` D1 database: `ingest` writes it, `admin` only reads it.

## Entry points

- The `clanka` binary (`cli/main.blood`) and `clanka-engine` beside it (`crates/cli/src/main.rs`): commands, plus four long-running front ends: `clanka chat` in the terminal, `clanka mcp` as a stdio MCP server, `clanka rpc` as the app's JSON-RPC peer on stdio and `clanka host` as that of a program with its own model.
- The Hermes plugin (`hermes/clanka/`), loaded by each Hermes profile that `clanka hermes profile` sets up.
- `Clanka.app` (`crates/app`), installed by `hermes/install.sh` on macOS.
- `.github/workflows/ci.yml` runs `bun run check` and the Rust jobs; `.github/workflows/advisories.yml` checks `Cargo.lock` against advisories first.
- `.github/workflows/release.yml` runs on `v*` tags and publishes per-target archives with their `SHA256SUMS`, which `hermes/install.sh`, `hermes/install.ps1` and `clanka upgrade` (`crates/cli/src/upgrade.rs`) verify before installing.
- Cloudflare Workers Builds on the `clanka-router` Worker runs `bun run ci:deploy`, which deploys the whole `iac/alchemy.run.ts` stack.

## Invariants

- `crates/core` has no transport, async runtime or network code. Front ends supply the outside world through `Deps`, and async front ends wrap the blocking core.
- The companion's own model writes its memory. The writer, sleep and the doctor's re-interpretation are calls to the model the companion chats with, never a separate model.
- Every memory write checks the freeze and the accepted persona inside its own transaction, and the writer has no tool to edit facts, lower a level, change a seared memory or write the persona. Out of character (`crates/core/src/ooc.rs`), only writes as the `ooc` actor get past the freeze, and only the user's own `/ooc apply` makes them: the model there only proposes.
- clanka writes a soul.md only when the user types `/ooc apply <n> soul … confirm`, keeping the old file beside it, and never runs git. It never writes the Markdown of a lore entry.
- A diagnostics event holds no text that was said, remembered or written by a model: `Event` has only numbers, yes/no and fixed words. Nothing leaves the machine without `[diagnostics.upload]`.
- The app opens no database and no keychain; it only talks to `clanka rpc`, which listens on no port. The Blood `clanka` opens no keychain.
- `admin` never writes to D1, and only `router` has a hostname.
- The Rust build reads nothing from the Bun workspace.

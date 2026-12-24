# clanka architecture

clanka gives a chat companion long-term memory. A person writes the companion's persona in a soul.md. Before each reply, a host (Hermes Agent, an MCP client or `clanka chat`) asks clanka for the companion's context; after it, the host hands back the exchange. The companion then reflects on it, using the same model it chats with, and turns each finished conversation into memory while it sleeps. Everything a companion remembers lives in one SQLite database on the user's machine. Beside the Rust workspace, a Bun workspace deploys the documentation site and a diagnostics endpoint, which nothing in this repository sends to any more, to Cloudflare.

## Packages

The `clanka` people type is written in Blood, in `cli/`. The rest of what runs on the user's machine is the Rust workspace, the root `Cargo.toml`:

```text
cli               the clanka command and its memory engine, in Blood

hermes/clanka     the Hermes Agent plugin (runs `clanka host` as a process)

crates/cli        the clanka-engine binary

crates/protocol ◄── crates/app    the macOS app (runs `clanka rpc` as a process)
```

- `cli` (`clanka`, Blood): the commands. `cli/main.blood` declares them. The memory commands (`cli/memory.blood`, `cli/eval.blood`), the doctor's (`cli/doctor.blood`), those about a soul.md (`cli/soul.blood`, with `cli/soul_file.blood`, which makes the file, `cli/lint.blood`, `cli/draft.blood` and `cli/guide.blood`), the lore's (`cli/lore.blood`) and export and import (`cli/moving.blood`) run on `cli/core/`, on the companion that `cli/place.blood` opens as config.toml says; `cli/embedding.blood` fetches the embedding model's files, for `embedding`, `init`, `soul draft` and the app. `cli/hermes.blood` finds and runs Hermes and restarts its gateway, and `cli/profiles.blood` makes a companion a Hermes profile and brings every one up to a new build. `cli/ooc.blood` is the Hermes plugin's `/ooc` command, with the only Blood code that changes a soul.md in use. `cli/tidy.blood` does the routine chores over every companion and the lore, for a person, a scheduler and the app, whose messages' types are in `cli/wire.blood`. `cli/rpc.blood` is `clanka rpc`, the app's peer, on `cli/core/` too: a few workers answer requests side by side, each on a `Companion` opened for it. `cli/host.blood` is `clanka host`, a companion for a program with its own model: one task answers its chat and another writes memory, asking that model over the same pipes. `cli/chat.blood` is `clanka chat`, on `cli/core/` too: one task talks, another writes memory behind it with its own `Companion`, and both show what they do through its `Screen` service. `cli/mcp.blood` is `clanka mcp`, a stdio MCP server that answers its host on one `Companion` and leaves memory to the same writer behind it. `cli/llm.blood` is the OpenAI-compatible model client, on Blood's own `http`, and `cli/config.blood` reads config.toml. `engine_runs` in `cli/main.blood` names the commands it hands over whole by becoming `clanka-engine`, the Rust binary beside it (`cli/engine.blood`): `upgrade`, which replaces the files both run from. `cli/debug.blood` plays sample program status. `cli/term.blood` is the terminal: marks, the live row and the program status. `cli/blood.sh` runs the pinned Blood compiler and `cli/smoke.sh` checks the pair. Windows has no Blood `clanka`: its `clanka.exe` is the engine under that name, with only the commands the engine runs.
- `cli/core/` (`clanka.core`, Blood): the memory engine; `Companion` is its handle on one companion. Its modules: `companion`, `memory`, `recall`, `state` and `soul`; `writer`, the reflection after each reply, which asks the `Llm` service of `model` and, for a model without tool calls, reads its JSON through `actions`; `context`, which assembles a turn's context, to which `turn` adds the lore; `sleep` and `dream`, which consolidate a finished conversation or dream; `turn`, one exchange from a message and its markers to the recorded reply, for a front end that leaves the history to the database, with `tics` taking the reply's em dashes out and finding the other prose tics for `clanka soul lint` and `clanka tics`; `lore`, the files of the shared world reference, which `file` replaces whole, with `lore_reading`, what a companion reads of them, and `lore_writing`, what it adds to them through the passes above; `doctor`, the repairs, with `snapshot`, which takes and keeps whole copies of a database, and `restore`, which goes back to one and rebuilds every vector; `ooc`, out-of-character mode, with `ooc_evidence`, what the model there is told and may read; and `embed`, which turns text into vectors with `wordpiece` or `unigram` and, through `cli/embed.c`, ONNX Runtime. `cli/store.blood` opens a database and brings its schema (`cli/migrations.blood`) up to date, over `cli/db.blood`, which holds a `bsqlite` database, Blood's own SQLite; `fulltext` ranks text matches as SQLite's `bm25` does, which `bsqlite` lacks.
- `crates/cli` (`clanka`): the `clanka-engine` binary and its library. `crates/cli/src/main.rs` declares the commands it runs itself, which `engine_runs` in `cli/main.blood` names. Modules under `crates/cli/src/`: `upgrade` is the command of that name; `hermes` finds the plugin that `upgrade` replaces; `setup` reads which marks config.toml asks for. Only its tests use `crates/protocol`.
- `crates/protocol` (`clanka-protocol`): the JSON-RPC methods between `clanka rpc` and the app, each a type implementing `Method`, and `PROTOCOL`, which both ends compare in `Hello` on connect. Depends on no crate here.
- `crates/app` (`clanka-app`): the macOS app, on Rune. It links only `crates/protocol` and reaches companions by starting `clanka rpc`, as a child for this Mac or over SSH for another machine (`crates/app/src/machines.rs`). `crates/app/bundle.sh` builds `Clanka.app`. Linux never builds it.
- `hermes/clanka/`: the Hermes Agent plugin, plain Python on Hermes's plugin SDK. `__init__.py` holds one `Companion` per profile and wires Hermes's events, commands and tools (`recall_memory`, `go_to_sleep`, `wake_up`, `read_lore`, `clanka_ooc`) to it; `memory.py` runs `clanka host` and speaks its JSON-RPC, and knows nothing of Hermes. `hermes/tests/` drives the plugin against the real `clanka host`. `hermes/install.sh` installs a release, `hermes/install.ps1` on Windows; `hermes/bench.sh` runs a scripted evening on a profile. `skills/clanka-soul-writer/SKILL.md` is the soul-writing guide and the interview an agent holds before it writes a new companion; `clanka soul guide` prints it without the interview, from a copy in `cli/guide.blood` that a test compares with it. It ships in the release archive under its old folder name, soul-writer, where older `clanka upgrade`s look for it.

The Bun workspace is the root `package.json`. One Alchemy stack deploys all of it:

- `iac`: `iac/alchemy.run.ts` is the stack; `iac/src/deploy-config.ts` reads the deploy config that decides a deployment's hostname, its Access application and whether it has the docs and the console.
- `router`: `router/src/index.ts`, the only Worker with a hostname. It sends `/ingest` to `ingest`, `/admin` to `admin` and everything else to the docs, over service bindings.
- `ingest`: `ingest/src/index.ts`, the diagnostics endpoint, for the clankas up to 0.15 that send to it. It checks the sender's token and keeps events in D1 (schema in `ingest/migrations/`).
- `admin`: the telemetry console. `admin/src/worker.ts` serves the page (`admin/src/main.ts`) and its read API (`admin/src/api.ts`) after the Access check in `admin/src/server/access.ts`.
- `docs`: the Nimbus (Astro) site. The CLI pages in `docs/src/content/docs/cli/` mirror `clanka help`, `docs/src/content/docs/cli/rpc.mdx` documents the protocol, and `docs/src/pages/install.sh.ts` and `install.ps1.ts` serve `hermes/install.sh` and `hermes/install.ps1`.

## One exchange through Hermes

1. Before a reply Hermes calls the plugin (`Companion.begin` in `hermes/clanka/__init__.py`), which asks the profile's `clanka host` (`cli/host.blood`) for `begin_turn` through `hermes/clanka/memory.py`.
2. `begin_host_turn` (`cli/core/turn.blood`) reads the message's markers (`zz` goodnight, `~~` dream), stops at the doctor token or a frozen memory, records the user's turn and gets the context from `cli/core/context.blood`: persona, soul sections, mood, the last note, open threads and recalled memories, within the token budget. The first turn of a host conversation gets all of it; later turns only what the model has not seen.
3. Hermes's model writes the reply. The plugin asks for `end_turn`, which records it. A night that ends here (`zz`, `go_to_sleep`, a dream that wakes) is closed at once, so the next message starts a new conversation.
4. On a background thread the plugin asks for `reflect`: `cli/core/writer.blood` asks, as the companion, which memories to change, and runs the tool calls through the guarded write path. `clanka host` sends each question back over the same pipes and the plugin answers it with the chat's model. A second task with its own `Companion` does this work, so a slow reflection never blocks the next turn.
5. After a night ends, the plugin asks for `consolidate`, which runs `cli/core/sleep.blood` on each night not yet slept, or the wake pass of `cli/core/dream.blood` on a dream. Sleep writes the night's episode, settles the mood and lets the night's memories drift; it is the only compaction.

`clanka chat` runs the same steps: `Companion.begin_turn` and `Companion.end_turn` of `cli/core/turn.blood`, then `reflect` and `consolidate`, called by the writer task in `cli/chat.blood`. `clanka mcp` runs them for an MCP host, whose model replies: `begin_host_turn` for its `begin_turn` tool, then the same writer.

## State

- The companion database: one file per companion in clanka's data directory, named by the companion's ID. Only `cli/core/` reads or writes it, from every process that holds a `Companion`: the Hermes plugin's `clanka host`, `clanka chat`, `clanka mcp`, `clanka rpc` and the CLI commands, several at once. It is a plain file only its owner can read. State they must agree on (the doctor's freeze, the accepted persona) is read from the database on each call, never cached. The transcript is append-only, and every change to mood, notes and soul sections is a new row, so the doctor can roll back.
- soul.md: written by the person. `clanka init` writes the template once and `clanka soul fork` changes its ID; the core only reads and hashes it.
- Lore: one directory for every companion on the machine. The person writes each entry's Markdown; companions append to its ledger beside it (`cli/core/lore.blood`).
- config.toml and the embedding model files: read by `cli/config.blood` and `cli/core/embed.blood`, and the marks of `[ui]` by `crates/cli/src/setup.rs` too; `clanka init` and `clanka embedding` download the model.
- The `clanka-diagnostics` D1 database: `ingest` writes it, `admin` only reads it.

## Entry points

- The `clanka` binary (`cli/main.blood`) and `clanka-engine` beside it (`crates/cli/src/main.rs`): commands, plus four long-running front ends: `clanka chat` in the terminal, `clanka mcp` as a stdio MCP server, `clanka rpc` as the app's JSON-RPC peer on stdio and `clanka host` as that of a program with its own model.
- The Hermes plugin (`hermes/clanka/`), loaded by each Hermes profile that `clanka hermes profile` sets up.
- `Clanka.app` (`crates/app`), installed by `hermes/install.sh` on macOS.
- `.github/workflows/ci.yml` runs `bun run check` and the Rust jobs; `.github/workflows/advisories.yml` checks `Cargo.lock` against advisories first.
- `.github/workflows/release.yml` runs on `v*` tags and publishes per-target archives with their `SHA256SUMS`, which `hermes/install.sh`, `hermes/install.ps1` and `clanka upgrade` (`crates/cli/src/upgrade.rs`) verify before installing.
- Cloudflare Workers Builds on the `clanka-router` Worker runs `bun run ci:deploy`, which deploys the whole `iac/alchemy.run.ts` stack.

## Invariants

- `cli/core/` has no transport and no network code: the model, the embedder and the clock come in as services its callers provide.
- The companion's own model writes its memory. The writer, sleep and the doctor's re-interpretation are calls to the model the companion chats with, never a separate model.
- Every memory write checks the freeze and the accepted persona inside its own transaction, and the writer has no tool to edit facts, lower a level, change a seared memory or write the persona. Out of character (`cli/core/ooc.blood`), only writes as the `ooc` actor get past the freeze, and only the user's own `/ooc apply` makes them: the model there only proposes.
- clanka writes a soul.md only when the user types `/ooc apply <n> soul … confirm`, keeping the old file beside it, and never runs git. It never writes the Markdown of a lore entry.
- clanka keeps no log of what it does and sends nothing about it anywhere: the only hosts it reaches are the model config.toml names, Hugging Face for the embedding model, GitHub for an upgrade and, from the app, the machines you add over SSH.
- The app opens no database; it only talks to `clanka rpc`, which listens on no port. Nothing in clanka opens a keychain.
- `admin` never writes to D1, and only `router` has a hostname.
- The Rust build reads nothing from the Bun workspace.

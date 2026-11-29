# clanka

Long-term memory for chat companions.

A companion is a `soul.md` (its persona and traits) plus an encrypted database
of what it remembers. After each exchange the companion's own model decides, in
character, what to keep; when the conversation ends it sleeps on it and writes
the night down. Later conversations recall those memories.

Documentation: <https://clanka.jfa.dev>

## Layout

| Path                 | What it is                                                                                                         |
| -------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `crates/core`        | The memory engine: storage (SQLCipher, sqlite-vec), souls, recall, reflection, sleep and the doctor. No transport. |
| `crates/cli`         | The `clanka` command: set up companions, chat, serve one over MCP, move and repair them.                           |
| `crates/py`          | Python bindings (`_clanka`) for host plugins.                                                                      |
| `hermes/`            | The Hermes Agent plugin, its installer and the Nightshade persona.                                                 |
| `skills/soul-writer` | An agent skill for writing a soul.md.                                                                              |
| `docs/`              | The documentation site (Nimbus, Astro), served at `clanka.jfa.dev`.                                                |
| `iac/`               | The Alchemy stack that builds and deploys `docs/` to Cloudflare.                                                   |

## Install

Releases are built for Linux (x86_64, arm64) and macOS (Apple Silicon):

```sh
curl -fsSL https://clanka.jfa.dev/install.sh | sh
clanka upgrade                      # later: the latest release
```

The installer and `clanka upgrade` check the archive against the release's
`SHA256SUMS` before installing anything. The installer puts `clanka` in
`~/.local/bin` and the Hermes plugin in `~/.hermes/plugins/clanka`.

## Build

Needs Rust 1.95, a C toolchain, `perl` (for the vendored OpenSSL) and Python
3.11 or newer (for `crates/py`).

```sh
cargo build --release -p clanka     # target/release/clanka
```

## Try it

```sh
clanka init Nova                    # prints the path of a new soul.md
$EDITOR ~/.config/clanka/souls/<id>.md
clanka soul lint ~/.config/clanka/souls/<id>.md
clanka chat ~/.config/clanka/souls/<id>.md
```

`clanka chat` needs the model the companion talks and remembers with, any
OpenAI-compatible endpoint, in `~/.config/clanka/config.toml`:

```toml
[model]
base_url = "https://api.example.com/v1"
model = "some-model"
api_key_env = "CLANKA_MODEL_API_KEY" # the environment variable holding the key
```

The database key goes in the Secret Service (the login keychain on macOS). On a
machine without one, add `[keys]` with `store = "file"` before `clanka init`.

Every command explains itself: `clanka help <command>`.

## Dreams

A message starting with `~~` sends the companion into a dream, ending the
conversation first if one is going on. What you write there is what happens to it, as "you"; it lives it in
first person without knowing it is dreaming, its temperament louder and its
life hazy. In a dream, `<<` shows it an echo, a scene from the past.

It wakes when it chooses to, over something it can't bear or that turns
against a core value or a seared memory: its `wake_up` call has to quote what
you wrote in the dream, since nothing it imagines wakes it. It also wakes when
the dream fills the session, or on `/sleep`. Waking keeps its mood, a few
fragments that come back only in later dreams, and at most one seared memory:
a name, date or place that an echo showed and that you had also written while
it was awake. Anything the dream made up fades. Leaving mid-dream keeps
nothing.

In a waking message, text between `||` and `||` is said out of the
companion's earshot: it is told not to acknowledge it, and memory never keeps
it, until an echo reveals it.

## Lore

Lore is shared reference for a story world: how magic works, the layout of a
house or a dungeon. Each entry is a Markdown file under
`~/.config/clanka/lore/` that you write (`clanka lore new <id>`), and a
companion reads the ones its `soul.md` grants (`lore = ["moonrot",
"ashford/"]`). An entry opens when you name it, when the model calls
`read_lore`, or with `/lore <id>`. Companions add what they did and what they
learned beside your text, each line labelled by how they know it, worked out
from your words; you strike what you don't want with `clanka lore strike`.
Git is needed to keep the lore on record: the directory is a repository and
every change is a commit.

## Hermes

`hermes/install.sh` installs the plugin from the latest release under
`~/.hermes/plugins/clanka` (`hermes/install.sh --source` builds the checkout
instead). Then `clanka hermes profile <profile> <soul.md>`
makes a Hermes profile that is that companion, and `clanka hermes nightshade`
makes an agent that interviews you and writes a soul.

To update, run `clanka upgrade`. It ends with `clanka hermes refresh`, which
gives every profile clanka made the new plugin and restarts the gateway;
`clanka upgrade --no-restart` leaves the gateway running the old build.

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests need no model provider, keyring, Hermes or network. CI's `rust` job
runs the same three commands.

### TypeScript workspaces

`admin/`, `docs/`, `iac/`, `ingest/`, `router/` and `web/` are a Bun workspace of
their own; the Rust build does not need it. Every package defines the same
verbs, and the root runs each one in every workspace with
`bun run --workspaces`. Reach one package with `--cwd`, for example
`bun run --cwd router test`.

| Script                                           | Writes files                  | What it does                                                                                                                                        |
| ------------------------------------------------ | ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `bun run check`                                  | no                            | The gate: `lint`, `format:check`, `typecheck` and `test` in every package (and `web`'s `dist:check`), then `oxfmt --check` on the root's own files. |
| `bun run fix`                                    | yes                           | `lint:fix`, then `format`.                                                                                                                          |
| `bun run lint` / `lint:fix`                      | no / yes                      | `oxlint --type-aware --type-check`.                                                                                                                 |
| `bun run format` / `format:check`                | yes / no                      | `oxfmt`, plus Prettier on `docs/src`.                                                                                                               |
| `bun run typecheck`                              | no                            | `effect-tsgo tsrs --noEmit` in every package: TypeScript and Effect diagnostics in one pass, tests included. The policy is in `tsconfig.base.json`. |
| `bun run test`                                   | no                            | Each package's suite, run once, with vitest.                                                                                                        |
| `bun run --cwd web dist:check`                   | no                            | Builds `web/` into a temporary directory and fails when the committed `web/dist` differs.                                                           |
| `bun run --cwd web build`                        | `web/dist/`                   | The page `clanka web` serves; commit it with the change to `web/src`.                                                                               |
| `bun run --cwd docs build`                       | `docs/dist/`, `docs/.nimbus/` | The docs site; only the build validates the sidebar and produces `docs/dist/pagefind/`.                                                             |
| `bun run --cwd docs dev`                         | no                            | The docs dev server, port 4321.                                                                                                                     |
| `bun run --cwd docs licenses` / `licenses:check` | yes / no                      | Regenerate or verify `docs/src/lib/licenses.ts`. Needs `cargo` and the network.                                                                     |
| `bun run plan` / `deploy` / `destroy`            | no                            | Alchemy from `iac/`, with `iac/clanka.production.deploy.json` and stage `live_jfalava`.                                                             |
| `bun run ci:deploy`                              | no                            | The same deploy, non-interactive (`--yes`).                                                                                                         |
| `bun run ci:build`                               | no                            | What Workers Builds runs before `ci:deploy`: `bun run check`.                                                                                       |

`bun install` runs `prepare`, which patches tsrs and oxlint with the Effect
builds (`effect-tsgo patch --no-typescript --tsrs --oxlint`). Bun is pinned
once, in `packageManager`, and tool versions in the root `catalogs`. Bump
`@effect/tsgo`, `tsrs` and `oxlint` together: `prepare` fails the install on a
tsrs or oxlint version `@effect/tsgo` does not support.

### CI and deploys

GitHub Actions checks, and Cloudflare Workers Builds only deploys, so no
Cloudflare API token lives in GitHub secrets.

- `.github/workflows/ci.yml` runs on every branch push and pull request. Its
  first job, `changes`, sorts the changed files with `dorny/paths-filter` (a
  push to `main` against the commit before it; any other branch and a pull
  request against the merge base with `main`). A later job is skipped only when
  `changes` reports its filter as `false`; if `changes` fails, its outputs are
  empty and every job runs. A job skipped by its `if` counts as passed, so no
  required check is left waiting.

| Job          | Runs when | What it does                                                                  |
| ------------ | --------- | ----------------------------------------------------------------------------- |
| `changes`    | always    | Sets `code` and `rust`, below, in one `some-with-excludes` filter step.       |
| `check`      | `code`    | `bun install --frozen-lockfile`, then `bun run check`.                        |
| `advisories` | `rust`    | `cargo deny check advisories` (`advisories.yml`, which also runs weekly).     |
| `rust`       | `rust`    | `cargo fmt --check`, `clippy` and `test`; fails if `advisories` did not pass. |

| Filter | Matches                                                                                                                                                                                                                                                                                                                 |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `code` | Every file except the standard ignore list: `README.md`, `AGENTS.md` and `CLAUDE.md` anywhere, the root `LICENSE*`, `.agents/**`, `.zed/**`, `.vscode/**` and `.github/dependabot.yml`; and clanka's own: `docs/AGENT.md`, `LICENSES/**` and `REUSE.toml`, which nothing checks. Docs content and workflow files count. |
| `rust` | `crates/**`, `Cargo.toml`, `Cargo.lock`, `deny.toml`, `rust-toolchain*` and `.github/workflows/**`; and clanka's own, the files cargo builds or tests read: `.cargo/**`, `hermes/**`, `skills/**`, `web/dist/**` and `web/test/fixtures/**`.                                                                            |

- The `main` ruleset requires `check` and `rust`, and blocks force pushes and
  deletion. Not `changes`, whose failure runs every job anyway, and not
  `advisories`: `rust` fails when it did not pass. CI always calls
  `advisories.yml` and passes the `rust` filter as its `enabled` input, because
  a skipped call reports its check as `advisories` and one that runs as
  `advisories / advisories`.
- `.github/workflows/release.yml` publishes a release for a `v<version>` tag.
  Dependabot keeps the SHA-pinned actions in every workflow current.
- Workers Builds on the `clanka-router` Worker has one trigger, for `main`. Its
  settings live in the Cloudflare dashboard, so they are recorded here.
  `ci:deploy` deploys the whole Alchemy stack: the docs, router, endpoint,
  console and D1 database.

| Setting                    | Production trigger                                                                                                                                                                                                                                     |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Branch                     | `main`                                                                                                                                                                                                                                                 |
| Root directory             | `/`                                                                                                                                                                                                                                                    |
| Build command              | `bun run ci:build`: `bun run check` again, just before deploying                                                                                                                                                                                       |
| Deploy command             | `bun run ci:deploy`: stage `live_jfalava` with `iac/clanka.production.deploy.json`                                                                                                                                                                     |
| Build watch paths, include | `admin/*`, `docs/*`, `iac/*`, `ingest/*`, `router/*`, `hermes/install.sh` (the docs serve it), `package.json`, `bun.lock`, `bunfig.toml`, `tsconfig.base.json`, `oxlint.config.ts`, `oxfmt.config.ts`. Not `web/`, which ships inside the Rust binary. |
| Build watch paths, exclude | The `code` ignore list in Cloudflare's syntax (excludes apply first): `*README.md`, `*AGENTS.md`, `*CLAUDE.md`, `LICENSE*`, `.agents/*`, `.zed/*`, `.vscode/*`, `.github/dependabot.yml`, `docs/AGENT.md`, `REUSE.toml`.                               |
| Build cache                | on                                                                                                                                                                                                                                                     |
| Build variables            | `NODE_VERSION`, for the `node:sqlite` the tests use; Bun comes from `packageManager` and the stage from the scripts                                                                                                                                    |

Workers Builds still builds a push with no changed files, or with 20 or more
commits or 3000 or more files, whatever the watch paths say.

To run your own diagnostics endpoint, and the telemetry console if you want it,
without the docs, see [iac/README.md](iac/README.md).

### Exceptions to the scripts standard

| Where          | Exception                                                                                                                                                                                                                                                                                              | Why                                                                                                                                                                                                                                 |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Rust workspace | `ci.yml`'s `rust` and `advisories` jobs run cargo inline; `release.yml` is Rust only.                                                                                                                                                                                                                  | Cargo is its own task runner. The TypeScript side follows the standard.                                                                                                                                                             |
| `docs/`        | `typecheck` is `astro check`. `lint` is `lint:oxlint` (`astro sync`, then type-aware oxlint), `lint:astro` (ESLint) and `lint:docs` (`nimbus-docs lint`). `format` runs Prettier on `src/` and oxfmt on the rest. It keeps its own `typescript` 6 and has no tests. `noUncheckedIndexedAccess` is off. | tsrs and oxlint cannot parse `.astro` files, and `@astrojs/check` needs TypeScript 5 or 6. The Nimbus registry components under `src/components/ui/` are upgraded with `nimbus-docs add --overwrite`, which would undo local fixes. |
| `docs/`        | `licenses:check` is not part of `check`, in CI or Workers Builds.                                                                                                                                                                                                                                      | It needs `cargo`, which the Workers Build image lacks, and the network. Run it after changing a dependency.                                                                                                                         |
| `web/`         | `check` ends with `dist:check`. oxfmt skips `dist/` and `test/fixtures/`.                                                                                                                                                                                                                              | `web/dist` is committed and compiled into the binary; `crates/cli/src/web/tests.rs` compares the fixtures byte for byte with what the server sends.                                                                                 |
| Root           | No `dev` script.                                                                                                                                                                                                                                                                                       | There is no single dev stack: `bun run --cwd docs dev`, `--cwd admin dev` and `--cwd web dev` are separate.                                                                                                                         |

## License

AGPL-3.0-only; see [LICENSE](LICENSE). A few copied files keep their own
licenses, listed in [REUSE.toml](REUSE.toml). Releases up to 0.1.6 were
published under MIT.

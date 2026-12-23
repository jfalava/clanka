# clanka

Long-term memory for chat companions.

[![skills.sh](https://skills.sh/b/jfalava/clanka)](https://skills.sh/jfalava/clanka)

Documentation: <https://clanka.jfa.dev>

## Layout

| Path                 | What it is                                                                                                         |
| -------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `crates/core`        | The memory engine: storage (SQLite), souls, recall, reflection, sleep and the doctor. No transport.                |
| `cli`                | The `clanka` command, in Blood: set up companions, move and repair them, and chat, on its own memory engine.       |
| `crates/cli`         | `clanka-engine`, which the command runs for the rest: `clanka rpc`, MCP, upgrades, and the code hosts share.       |
| `crates/protocol`    | The messages `clanka rpc` and the app exchange: JSON-RPC 2.0 over stdio.                                           |
| `crates/app`         | The macOS app, on [Rune](https://github.com/anomalyco/rune): companions here and on other machines over SSH.       |
| `crates/py`          | Python bindings (`_clanka`) for host plugins.                                                                      |
| `hermes/`            | The Hermes Agent plugin and its installer.                                                                         |
| `skills/clanka-soul-writer` | An agent skill that interviews you and writes a soul.md.                                                                              |
| `docs/`              | The documentation site (Nimbus, Astro), served at `clanka.jfa.dev`.                                                |
| `iac/`               | The Alchemy stack that builds and deploys `docs/` to Cloudflare.                                                   |

## Install

Releases are built for Linux (x86_64, arm64), macOS (Apple Silicon) and Windows
(x86_64):

```sh
curl -fsSL https://clanka.jfa.dev/install.sh | sh
clanka upgrade                      # later: the latest release
```

On Windows, in PowerShell:

```powershell
irm https://clanka.jfa.dev/install.ps1 | iex
```

The installers and `clanka upgrade` check the archive against the release's
`SHA256SUMS` before installing anything. The installer puts `clanka` and the
`clanka-engine` it runs in `~/.local/bin`, the Hermes plugin in `~/.hermes/plugins/clanka` and, on a Mac,
the app in `~/Applications/Clanka.app`. On Windows it puts `clanka.exe` in
`%LOCALAPPDATA%\clanka\bin`, which it adds to your `PATH`, and the plugin in
`%LOCALAPPDATA%\hermes\plugins\clanka`; it needs Windows 10 2004 or later and the
Visual C++ runtime.

## Build

The `clanka` command is written in [Blood](https://github.com/anomalyco/blood)
(`cli/`), with a memory engine of its own, and runs the Rust one as
`clanka-engine`, beside it, for what has not moved yet.
Needs Rust 1.99, Clang 16 or newer and
Python 3.11 or newer (for `crates/py`); `cli/blood.sh` installs the Blood it
needs under `~/.blood`.

```sh
cargo build --release -p clanka     # target/release/clanka-engine
cli/blood.sh build --release -o ../target/release/clanka
```

On Windows there is only `clanka-engine.exe`, with the commands it runs itself:
`mcp`, `rpc`, `upgrade`, `diagnostics`, `soul draft`, `hermes profile` and a few
more. The rest need the Blood `clanka`.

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

A companion's database is a plain SQLite file that only you can read. It is not
encrypted, and this version cannot open the encrypted databases clanka made up to
0.15.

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
instead; on Windows, `hermes\install.ps1` and `-Source`). Then `clanka hermes profile <profile> <soul.md>`
makes a Hermes profile that is that companion. The `clanka-soul-writer` skill
in `skills/` has an agent interview you and write a soul.

To update, run `clanka upgrade`. It ends with `clanka hermes refresh`, which
gives every profile clanka made the new plugin and restarts the gateway;
`clanka upgrade --no-restart` leaves the gateway running the old build.

## Development

```sh
cargo fmt --all
cargo clippy --workspace --exclude clanka-app --all-targets -- -D warnings
cargo test --workspace --exclude clanka-app
cli/blood.sh check
cli/blood.sh test
cli/blood.sh build -o ../target/debug/clanka
cli/smoke.sh target/debug/clanka
```

The tests need no model provider, keyring, Hermes or network. CI's `rust` job
runs the same commands on Linux, its `macos` job all but the format check on
macOS, and its `windows` job the Rust lint and tests on Windows (`windows-2025`),
in PowerShell. What each system needs to build is in the docs'
[Building from source](https://clanka.jfa.dev/building/).

CI runs on pushes to `main` and `stable` and on pull requests into them. A
release is tagged on `stable`: the version bump lands on `main`, a pull
request from `main` into `stable` is merged, and then `v<version>` is tagged;
the release workflow refuses a tag whose commit is not on `stable`.

The app is macOS only. Build `clanka` beside it, which it runs as `clanka rpc`
for the companions on this Mac:

```sh
cargo build -p clanka -p clanka-app
cli/blood.sh build -o ../target/debug/clanka
target/debug/clanka-app
cargo clippy -p clanka-app --all-targets -- -D warnings
cargo test -p clanka-app            # headless: no window, no clanka rpc
target/debug/clanka-app --snap app.png --scene overview --size 1100x720
```

CI's `app` job builds, lints and tests it, and `macos` lints and tests the
rest, on a macOS runner: the owner's Mac, a self-hosted runner labelled
`clanka-mac`, when it is online, else GitHub's `macos-15`. The `mac` job
picks, with the `RUNNERS_TOKEN` secret, a fine-grained token that can read
this repository's Administration; without it every macOS job runs on GitHub.
The release's macOS build picks the same way.
`crates/app/bundle.sh target/release <dir>` makes `<dir>/Clanka.app` from a
release build, as the release workflow does; `hermes/install.sh --source`
installs one from the checkout.

## License

AGPL-3.0-only; see [LICENSE](LICENSE). A few copied files keep their own
licenses, listed in [REUSE.toml](REUSE.toml). Releases up to 0.1.6 were
published under MIT.

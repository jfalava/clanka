# clanka

Long-term memory for AI, in two halves:

- **For assistants**: one memory that Claude, Hermes, opencode and any other app
  that speaks MCP share.
- **For role playing**: a companion, a character you write, who remembers your
  story as its own.

[![skills.sh](https://skills.sh/b/jfalava/clanka)](https://skills.sh/jfalava/clanka)

Documentation: <https://clanka.jfa.dev>

## Layout

| Path                 | What it is                                                                                                         |
| -------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `cli`                | The `clanka` command, in Blood: set up companions, move and repair them, and chat, on its own memory engine.       |
| `core`               | What the `clanka` command and the app share, in Blood.                                                             |
| `app`                | The macOS app, in Blood: companions here and on other machines over SSH.                                           |
| `memory/wasm`        | The assistant's rules, in Blood, compiled to WebAssembly for the online memory (`memory/`).                        |
| `hermes/`            | The Hermes Agent plugin, Python on Hermes's SDK that runs `clanka host`, and its installer.                        |
| `skills/clanka-soul-writer` | An agent skill that interviews you and writes a soul.md.                                                                              |
| `docs/`              | The documentation site (Nimbus, Astro), served at `clanka.jfa.dev`.                                                |
| `iac/`               | The Alchemy stack that builds and deploys `docs/` to Cloudflare.                                                   |

## Install

Releases are built for Linux (x86_64, arm64) and macOS 15 or newer (Apple Silicon):

```sh
curl -fsSL https://clanka.jfa.dev/install.sh | sh
clanka upgrade                      # later: the latest release
```

The installer and `clanka upgrade` check the archive against the release's
`SHA256SUMS` before installing anything. The installer puts `clanka` in
`~/.local/bin` and the Hermes plugin in `~/.hermes/plugins/clanka`. The macOS
app is not in releases after 0.16.4; `hermes/install.sh --source` builds and
installs it from a clone.

## Build

The `clanka` command, its memory engine (`cli/`), the macOS app (`app/`),
what they share (`core/`) and the online memory's rules (`memory/wasm/`) are
written in [Blood](https://github.com/anomalyco/blood). It needs Clang 16 or
newer; `cli/blood.sh` and `app/blood.sh` install the Blood that
`workspace.blood` pins under `~/.blood`. `memory/wasm/build.sh` builds the
committed module `memory/src/assistant.wasm` and needs `wasm-ld` (`lld`).

```sh
cli/blood.sh build --release -o ../target/release/clanka
```

## Try it

An assistant, which your apps run as an MCP server
([Connect an app](https://clanka.jfa.dev/assistant/connect/)):

```sh
clanka init Memory --assistant      # prints the path of a new soul.md
clanka mcp ~/.config/clanka/souls/<id>.md
```

A companion:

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

A companion's database is encrypted, with a key in your login keychain on macOS
and in a file only you can read elsewhere. This version cannot open the encrypted
databases clanka made up to 0.15.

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
makes a Hermes profile that is that companion. The `clanka-soul-writer` skill
in `skills/` has an agent interview you and write a soul.

To update, run `clanka upgrade`. It ends with `clanka hermes refresh`, which
gives every profile clanka made the new plugin and restarts the gateway;
`clanka upgrade --no-restart` leaves the gateway running the old build.

## Development

```sh
cli/blood.sh check
cli/blood.sh test
cli/blood.sh build -o ../target/debug/clanka
cli/smoke.sh target/debug/clanka
memory/wasm/build.sh
bun run --cwd memory test
```

The tests need no model provider, Hermes or network. CI's `cli` job runs these
commands on Linux, including the WebAssembly build and the memory tests on it,
and its `macos` job runs the Blood commands on macOS. What each system needs to
build is in the docs'
[Building from source](https://clanka.jfa.dev/building/).

CI runs on pushes to `main` and `stable` and on pull requests into them. A
release is tagged on `stable`: the version bump lands on `main`, a pull
request from `main` into `stable` is merged, and then `v<version>` is tagged;
the release workflow refuses a tag whose commit is not on `stable`.

The app is macOS only. Build `clanka` beside it, which it runs as `clanka rpc`
for the companions on this Mac:

```sh
app/blood.sh check
app/blood.sh lint
app/blood.sh test                   # no window, no clanka rpc
app/blood.sh build app.main.main -o ../target/debug/clanka-app
cli/blood.sh build -o ../target/debug/clanka
target/debug/clanka-app
target/debug/clanka-app --scene overview --headless-render app.png --frames 3
```

CI's `app` job runs these checks on macOS. Releases don't have the app yet.

CI's `macos` and `app` jobs run on the owner's Mac, a self-hosted runner
labelled `clanka-mac`, when it is online, else on GitHub's `macos-15`. The `mac` job picks, with the
`RUNNERS_TOKEN` secret, a fine-grained token that can read this repository's
Administration; without it every macOS job runs on GitHub. The release's macOS
build picks the same way.
`app/bundle.sh target/release <dir>` makes `<dir>/Clanka.app` from a
release build; `hermes/install.sh --source` installs one from the checkout.

## License

AGPL-3.0-only; see [LICENSE](LICENSE). A few copied files keep their own
licenses, listed in [REUSE.toml](REUSE.toml). Releases up to 0.1.6 were
published under MIT.

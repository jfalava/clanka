# clanka's Cloudflare stack

`alchemy.run.ts` deploys, into one Cloudflare account:

- `clanka-docs` (`docs/`): the documentation site.
- `clanka-ingest` (`ingest/`): the diagnostics endpoint `clanka diagnostics send` posts to, and
  the `clanka-diagnostics` D1 database it keeps events in for 90 days.
- `clanka-router` ([`@jfalava/router`](https://www.npmjs.com/package/@jfalava/router), with the
  routes in `src/routes.ts`): the only Worker with a hostname. `/ingest` goes to the endpoint,
  `/admin` to the console, everything else to the docs.
- `clanka-router-blocklist`: the KV namespace with the countries and crawlers the router turns
  away. See [Blocking visitors](#blocking-visitors).
- `clanka-memory` (`memory/`), optional: an assistant's memory, an MCP server at `/memory/mcp` for
  apps with a token, and `clanka-memory-copies`, the R2 bucket with a copy of it for each of the last
  90 days. `destroy` leaves both in the account.
- `clanka-admin` (`admin/`), optional: a console behind Cloudflare Access, with the telemetry, read-only,
  and the memory at `/admin/memory`: read it, delete from it, and make and revoke the apps' tokens.
  **Whoever the Access policy lets in can do all of that**, so keep it to yourself.

## Configuration

A deploy config names a deployment. Alchemy reads `CLANKA_DEPLOY_CONFIG`, which
holds the config itself (JSON starting with `{`) or names its file, else `clanka.deploy.json` in
the directory it runs from (`iac/`, gitignored), else none. A named file that is missing, or a
config with an unknown key, is an error.

| Key                 | Without it                                   |
| ------------------- | -------------------------------------------- |
| `name`              | `clanka`: `clanka-router`, `clanka-docs`…    |
| `domain`            | The router answers on its `workers.dev` URL. |
| `access.teamDomain` | No console; `/admin` answers 404.            |
| `access.aud`        | (Both `access` fields go together.)          |
| `memory.timeZone`   | No memory; `/memory` answers 404.            |
| `memory.jurisdiction` | The database may be anywhere; `eu` keeps it in the EU. |

**Set `memory.jurisdiction` before the first deploy and leave it.** Another value is another, empty
memory. It covers the database and its copies; Workers AI, which turns texts into vectors, isn't
bound by it here.

Make each app a token at `/admin/memory` and give the app `<url>/memory/mcp`, with the token as
`Authorization: Bearer`. Claude.ai takes it as a custom connector with an API key, but shows its
model only the names of a connector's tools, so it seldom calls them by itself. Name the connector
for what it is, such as "My memory", and add this to your instructions in Claude's settings:

```text
My memory is the connector "My memory", and every AI I use shares it. In every chat, load its tools
and call context before your first answer, and call remember as soon as I say something that holds
beyond the chat.
```

Everything lives in the account that deploys it, so a deployment in another account does not
touch this repository's. A second deployment in the same account needs its own `name`: with the
same one it takes over the first one's Workers, database and blocklists.

`bun run deploy`, `plan`, `destroy` and `ci:deploy` run stage `live_jfalava`, clanka.jfa.dev.
Its config is not in the repository: they take `CLANKA_DEPLOY_CONFIG`, which the
Workers Builds trigger sets as a build variable, and without it the gitignored
`iac/clanka.production.deploy.json`; with neither they stop. Run Alchemy directly for any other
deployment.

## Deploying your own

1. `bun install` at the repository root, then connect your Cloudflare account with
   `bunx alchemy profile edit` in `iac/`. It needs to edit Workers, Workers KV, D1 and,
   with a domain, DNS.
2. Copy `clanka.deploy.example.json` to `iac/clanka.deploy.json`. Set `domain` to a hostname in a
   zone of your account, or remove it to use the `workers.dev` URL.
3. For the console, add a Cloudflare Access self-hosted application on `<domain>/admin` (Zero
   Trust → Access → Applications) and put its team domain and Application Audience (AUD) tag in
   `access`. Leave `access` out to skip the console.
4. In `iac/`: `bunx alchemy plan`, then `bunx alchemy deploy`. The output's `url` is the router.

Point a clanka install at it with `url = "<url>/ingest/v1/events"` under
`[diagnostics.upload]`. Each sender makes a token with `clanka diagnostics token --new` and gives
you the hash it prints; let it in on the `<name>-diagnostics` database:

```sh
bunx wrangler d1 execute <name>-diagnostics --remote --command \
  "INSERT INTO tokens (hash, label, created_at) VALUES ('<hash>', '<label>', unixepoch() * 1000)"
```

Revoke it with `UPDATE tokens SET revoked_at = unixepoch() * 1000 WHERE label = '<label>'`.

## Blocking visitors

The router answers 403 to the visitors listed in the `<name>-router-blocklist` KV namespace. Each
key holds a JSON array, and a missing key blocks nobody:

| Key                 | Example               | Matches                                                 |
| ------------------- | --------------------- | ------------------------------------------------------- |
| `blocked-countries` | `["AQ", "T1"]`        | Cloudflare's country code for the visitor; `T1` is Tor. |
| `blocked-crawlers`  | `["GPTBot", "CCBot"]` | A whole name in the `User-Agent`, in any letter case.   |

Edit them in the Cloudflare dashboard; a change takes about a minute to spread. **A malformed
list answers 503 to everyone**, `/ingest` included, until it is fixed; clanka installs keep their
events and send them again later. A deploy never changes the lists, and `destroy` leaves the
namespace in the account.

The code is AGPL-3.0: if you change the Workers and run them for others, offer those users the
changed source.

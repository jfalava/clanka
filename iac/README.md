# clanka's Cloudflare stack

`alchemy.run.ts` deploys, into one Cloudflare account:

- `clanka-docs` (`docs/`): the documentation site.
- `clanka-ingest` (`ingest/`): the diagnostics endpoint `clanka diagnostics send` posts to, and
  the `clanka-diagnostics` D1 database it keeps events in for 90 days.
- `clanka-router` ([`@jfalava/router`](https://www.npmjs.com/package/@jfalava/router), with the
  routes in `src/routes.ts`): the only Worker with a hostname. `/ingest` goes to the endpoint, `/a`
  to the assistants, `/telemetry` and `/assistants` to the hub, everything else to the docs.
- `clanka-router-blocklist`: the KV namespace with the countries and crawlers the router turns
  away. See [Blocking visitors](#blocking-visitors).
- `clanka-memory` (`memory/`), optional: your assistants, each an MCP server at `/a/<id or name>`
  for apps with a token, and `clanka-memory-copies`, the R2 bucket with a copy of each for each of
  the last 90 days. `destroy` leaves both in the account.
- `clanka-admin` (`admin/`), optional: a hub behind Cloudflare Access, with the telemetry at `/telemetry`,
  read-only, and your assistants at `/assistants`: make, rename and delete them, read and delete
  what they remember, and make and revoke the apps' tokens.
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
| `access.teamDomain` | No hub; its paths answer 404.                |
| `access.aud`        | (Both `access` fields go together.)          |
| `memory.timeZone`   | No assistants; `/a` answers 404.             |
| `memory.jurisdiction` | The databases may be anywhere; `eu` keeps them in the EU. |

**Set `memory.jurisdiction` before the first deploy and leave it.** Another value is another, empty
set of databases. It covers them and their copies; Workers AI, which turns texts into vectors, isn't
bound by it here.

You can have several assistants, such as home and work, each with its own memories, notes and apps.
None sees another's. Make the first at `/assistants`.

Make each app a token there, in the assistant it is for, and give the app the address shown beside
it, `<url>/a/<id>`, with the token as `Authorization: Bearer`. That address never changes. The one
by name, `<url>/a/<name>`, stops working when you rename the assistant.

Claude.ai takes it as a custom connector with an API key, but shows its model only the names of a
connector's tools, so it seldom calls them by itself. Name the connector for what it is, such as
"My memory" (one connector for each assistant), and add one of these to your instructions in
Claude's settings. To use it in every chat:

```text
My memory is the connector "My memory", and every AI I use shares it. In every chat, load its tools
and call context before your first answer, and call remember as soon as I say something that holds
beyond the chat.
```

To use it only when you ask:

```text
My memory is the connector "My memory". Use it only when I ask, such as "check my memory" or
"remember this". Otherwise don't read from it or save to it.
```

Everything lives in the account that deploys it, so a deployment in another account does not
touch this repository's. A second deployment in the same account needs its own `name`: with the
same one it takes over the first one's Workers, database and blocklists.

`bun run deploy`, `plan`, `destroy` and `ci:deploy` run stage `live_jfalava`, clanka.jfa.dev.
Its config is not in the repository: they take `CLANKA_DEPLOY_CONFIG`, which the
Workers Builds trigger sets as a build variable, and without it the gitignored
`iac/clanka.production.deploy.json`; with neither they stop. Run Alchemy directly for any other
deployment.

`ci:deploy` runs `ci:history` first. Workers Builds clones one commit, and the docs take each page's
"Updated" date from the Git history of its source, so `ci:history` fetches the rest.

## Deploying your own

1. `bun install` at the repository root, then connect your Cloudflare account with
   `bunx alchemy profile edit` in `iac/`. It needs to edit Workers, Workers KV, D1 and,
   with a domain, DNS.
2. Copy `clanka.deploy.example.json` to `iac/clanka.deploy.json`. Set `domain` to a hostname in a
   zone of your account, or remove it to use the `workers.dev` URL.
3. For the hub, add one Cloudflare Access self-hosted application with two paths,
   `<domain>/telemetry` and `<domain>/assistants` (Zero Trust → Access → Applications), and put its
   team domain and Application Audience (AUD) tag in `access`. Leave `access` out to skip the hub.
   For Clanka Desktop to sign in to it, turn on Managed OAuth and its device authorization in that
   application: through the API, `oauth_configuration` with `enabled`, `device_authorization.enabled`
   and `dynamic_client_registration.enabled` set to `true`. The Access policy still decides who gets
   in.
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

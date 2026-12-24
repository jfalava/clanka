import * as Cloudflare from "@alchemy.run/cloudflare";
import { defineRouter } from "@jfalava/router";
import * as Alchemy from "alchemy";
import { adopt } from "alchemy/AdoptPolicy";
import { retain } from "alchemy/RemovalPolicy";
import * as Effect from "effect/Effect";

import { loadDeployConfig } from "./src/deploy-config";
import { routerTable } from "./src/routes";

// Which names and hostname: see src/deploy-config.ts and README.md.
const config = loadDeployConfig();

const observability = {
  enabled: true,
  logs: { enabled: true, invocationLogs: true },
  traces: { enabled: true },
} as const;

// The docs are static files. They have no hostname of their own: the router
// below has the deployment's and reaches them over a service binding.
const ClankaDocs = Cloudflare.Website.StaticSite("ClankaDocs", {
  name: `${config.name}-docs`,
  cwd: "../docs",
  command: "bun run build",
  outdir: "dist",
  // `null`, not left out: Alchemy keeps a hostname attached to a Worker whose
  // `domain` is missing, and the router could then never take it.
  domain: null,
  workersDev: false,
  compatibility: {
    date: "2026-08-20",
    flags: ["nodejs_compat"],
  },
  assets: { notFoundHandling: "404-page" },
});

// Where the diagnostics events of installs that send them here are kept (`clanka
// diagnostics send`): numbers and fixed words, never anything said. Kept when
// the stack is destroyed.
const Diagnostics = Cloudflare.D1.Database("Diagnostics", {
  name: `${config.name}-diagnostics`,
  primaryLocationHint: "weur",
  migrations: "../ingest/migrations",
}).pipe(retain());

// The endpoint those installs post to (ingest/). It takes a token per sender,
// let in by a row with its hash (see ingest/migrations/0001_events.sql), and
// deletes events 90 days after they came. Only the router reaches it.
const Ingest = Cloudflare.Worker("Ingest", {
  name: `${config.name}-ingest`,
  main: "../ingest/src/index.ts",
  workersDev: false,
  observability,
  compatibility: {
    date: "2026-11-10",
  },
  env: { DB: Diagnostics },
  // Daily, for the events past their 90 days.
  crons: ["17 4 * * *"],
});

// The countries and crawlers the router turns away, edited in the Cloudflare
// dashboard; a deploy never writes to it. Kept with its lists when the stack is
// destroyed, and taken up again by the next deploy under the same name.
const RouterBlocklist = Cloudflare.KV.Namespace("RouterBlocklist", {
  title: `${config.name}-router-blocklist`,
}).pipe(adopt(true), retain());

const services = { INGEST: Ingest, DOCS: ClankaDocs };

// The deployment's hostname: the npm package @jfalava/router, with the routes in
// src/routes.ts.
export const Router = Cloudflare.Worker("Router", {
  name: `${config.name}-router`,
  main: import.meta.resolve("@jfalava/router/worker"),
  // `null` with no domain, so none stays attached (see ClankaDocs).
  domain: config.domain ?? null,
  workersDev: config.domain === undefined,
  observability,
  compatibility: {
    date: "2026-11-10",
  },
  env: {
    ...services,
    ROUTER: defineRouter(services, routerTable),
    ROUTER_BLOCKLIST: RouterBlocklist,
  },
});

export default Alchemy.Stack(
  "Clanka",
  {
    providers: Cloudflare.providers(),
    state: Cloudflare.state(),
  },
  Effect.gen(function* () {
    const router = yield* Router;
    return { url: router.url };
  }),
);

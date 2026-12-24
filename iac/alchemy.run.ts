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

// The countries and crawlers the router turns away, edited in the Cloudflare
// dashboard; a deploy never writes to it. Kept with its lists when the stack is
// destroyed, and taken up again by the next deploy under the same name.
const RouterBlocklist = Cloudflare.KV.Namespace("RouterBlocklist", {
  title: `${config.name}-router-blocklist`,
}).pipe(adopt(true), retain());

const services = { DOCS: ClankaDocs };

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

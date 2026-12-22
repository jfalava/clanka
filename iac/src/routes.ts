// The route table of the Worker on the deployment's hostname, which is the npm
// package @jfalava/router. /ingest goes to the diagnostics endpoint (ingest/),
// /admin to the telemetry console (admin/) and everything else to the docs. All
// three are reached over service bindings, never their hostnames: a subrequest
// to the same zone answers 522.
import type { RouterConfigFor, Upstream } from "@jfalava/router";

export const routerTable = {
  routes: [
    // The endpoint knows its own paths only: /ingest/v1/events reaches it as /v1/events.
    { path: "/ingest", binding: "INGEST", upstreamPath: "/" },
    // The console keeps its prefix: its files are built under /admin/ and its API is
    // /admin/api. Cloudflare Access guards /admin before the request gets here. A
    // deployment may leave out the console and the docs (deploy-config.ts); `optional`
    // makes their paths answer 404 then.
    { path: "/admin", binding: "ADMIN", optional: true },
    // No list of the docs' paths is kept here, unlike the routers in front of a docs
    // Worker that runs code: these docs are static files, which cost nothing to miss,
    // and a list would refuse the first section someone forgot to add to it.
    { path: "/", binding: "DOCS", optional: true },
  ],
} satisfies RouterConfigFor<Record<"INGEST" | "ADMIN" | "DOCS", Upstream>>;

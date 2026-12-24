// The route table of the Worker on the deployment's hostname, which is the npm
// package @jfalava/router. /ingest goes to the diagnostics endpoint (ingest/) and
// everything else to the docs. Both are reached over service bindings, never a
// hostname: a subrequest to the same zone answers 522.
import type { RouterConfigFor, Upstream } from "@jfalava/router";

export const routerTable = {
  routes: [
    // The endpoint knows its own paths only: /ingest/v1/events reaches it as /v1/events.
    { path: "/ingest", binding: "INGEST", upstreamPath: "/" },
    // No list of the docs' paths is kept here, unlike the routers in front of a docs
    // Worker that runs code: these docs are static files, which cost nothing to miss,
    // and a list would refuse the first section someone forgot to add to it.
    { path: "/", binding: "DOCS" },
  ],
} satisfies RouterConfigFor<Record<"INGEST" | "DOCS", Upstream>>;

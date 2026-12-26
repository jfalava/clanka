// The route table of the Worker on the deployment's hostname, which is the npm
// package @jfalava/router. /ingest goes to the diagnostics endpoint (ingest/),
// /a to the assistants (memory/), /telemetry and /assistants to the hub
// (admin/) and everything else to the docs. All are reached over service bindings, never a hostname: a subrequest to the
// same zone answers 522.
import type { RouterConfigFor, Upstream } from "@jfalava/router";

export const routerTable = {
  routes: [
    // The endpoint knows its own paths only: /ingest/v1/events reaches it as /v1/events.
    { path: "/ingest", binding: "INGEST", upstreamPath: "/" },
    // Apps with a token reach an assistant at /a/<its id or alias>. A deployment may leave them
    // out. Not at /memory: the docs have a section there.
    { path: "/a", binding: "MEMORY", upstreamPath: "/", optional: true },
    // The hub keeps its prefixes: its files are built under /telemetry/, its API is
    // /telemetry/api and /assistants has only pages. Cloudflare Access guards both before
    // the request gets here. A deployment may leave the hub out (deploy-config.ts);
    // `optional` makes its paths answer 404 then.
    { path: "/telemetry", binding: "ADMIN", optional: true },
    { path: "/assistants", binding: "ADMIN", optional: true },
    // Where the hub was.
    { path: "/admin", redirectTo: "/telemetry" },
    // No list of the docs' paths is kept here, unlike the routers in front of a docs
    // Worker that runs code: these docs are static files, which cost nothing to miss,
    // and a list would refuse the first section someone forgot to add to it.
    { path: "/", binding: "DOCS" },
  ],
} satisfies RouterConfigFor<Record<"INGEST" | "MEMORY" | "ADMIN" | "DOCS", Upstream>>;

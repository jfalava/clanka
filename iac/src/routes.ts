// The route table of the Worker on the deployment's hostname, which is the npm
// package @jfalava/router: everything goes to the docs. They are reached over a
// service binding, never a hostname: a subrequest to the same zone answers 522.
import type { RouterConfigFor, Upstream } from "@jfalava/router";

export const routerTable = {
  // No list of the docs' paths is kept here, unlike the routers in front of a docs
  // Worker that runs code: these docs are static files, which cost nothing to miss,
  // and a list would refuse the first section someone forgot to add to it.
  routes: [{ path: "/", binding: "DOCS" }],
} satisfies RouterConfigFor<Record<"DOCS", Upstream>>;

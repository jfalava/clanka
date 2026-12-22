import { defineRouter } from "@jfalava/router";
import type { Upstream } from "@jfalava/router";
import router from "@jfalava/router/worker";
import { expect, test } from "vitest";

import { routerTable } from "../src/routes";

interface Services {
  INGEST: Upstream;
  ADMIN?: Upstream;
  DOCS?: Upstream;
}

interface Forwarded {
  path: string;
  method: string;
  authorization: string | null;
  body: string;
}

/** The deployed router's bindings, with services that note the requests each got. */
function bindings() {
  const calls: Record<keyof Services, Forwarded[]> = { INGEST: [], ADMIN: [], DOCS: [] };
  const stub = (service: keyof Services) => ({
    fetch: async (request: Request) => {
      const url = new URL(request.url);
      calls[service].push({
        path: url.pathname + url.search,
        method: request.method,
        authorization: request.headers.get("Authorization"),
        body: await request.text(),
      });
      return new Response(service, { status: service === "INGEST" ? 201 : 200 });
    },
  });
  const deployed = (services: Services) => ({
    ...services,
    ROUTER: defineRouter(services, routerTable),
    ROUTER_BLOCKLIST: { get: async () => null },
  });
  return {
    calls,
    env: deployed({ INGEST: stub("INGEST"), ADMIN: stub("ADMIN"), DOCS: stub("DOCS") }),
    /** A deployment without the console and the docs. */
    endpointOnly: deployed({ INGEST: stub("INGEST") }),
  };
}

const request = (path: string, init?: RequestInit) =>
  new Request(`https://clanka.example${path}`, init);

test("a send reaches the endpoint without the /ingest prefix, as it was sent", async () => {
  const { calls, env } = bindings();
  const response = await router.fetch(
    request("/ingest/v1/events?x=1", {
      method: "POST",
      headers: { Authorization: "Bearer s3cret" },
      body: '{"event":"open"}\n',
    }),
    env,
  );
  // The endpoint's own answer comes back.
  expect([response.status, await response.text()]).toEqual([201, "INGEST"]);
  expect(calls.INGEST).toEqual([
    {
      path: "/v1/events?x=1",
      method: "POST",
      authorization: "Bearer s3cret",
      body: '{"event":"open"}\n',
    },
  ]);
  expect(calls.DOCS).toEqual([]);
});

test("/ingest alone is the endpoint's root", async () => {
  const { calls, env } = bindings();
  await router.fetch(request("/ingest"), env);
  await router.fetch(request("/ingest/"), env);
  expect(calls.INGEST.map((call) => call.path)).toEqual(["/", "/"]);
});

test("everything else goes to the docs untouched", async () => {
  const { calls, env } = bindings();
  const paths = [
    "/",
    "/cli/diagnostics/",
    "/install.sh",
    // These only look like the endpoint's prefix, or the console's. An encoded /admin must
    // not reach the console: Access guards the path as it is written.
    "/ingestion",
    "/cli/ingest/v1/events",
    "/administration",
    "/%61dmin/api/overview",
  ];
  for (const path of paths) {
    const response = await router.fetch(request(path), env);
    expect(await response.text()).toBe("DOCS");
  }
  expect(calls.DOCS.map((call) => call.path)).toEqual(paths);
  expect(calls.INGEST).toEqual([]);
  expect(calls.ADMIN).toEqual([]);
});

test("the console gets /admin with its prefix, files and API alike", async () => {
  const { calls, env } = bindings();
  const paths = ["/admin", "/admin/", "/admin/assets/index.js", "/admin/api/overview?days=7"];
  for (const path of paths) {
    expect(await (await router.fetch(request(path), env)).text()).toBe("ADMIN");
  }
  expect(calls.ADMIN.map((call) => call.path)).toEqual(paths);
  expect(calls.DOCS).toEqual([]);
});

test("a deployment without the console or the docs answers 404 for them", async () => {
  const { calls, endpointOnly } = bindings();
  for (const path of ["/", "/cli/diagnostics/", "/admin", "/admin/api/overview"]) {
    const response = await router.fetch(request(path), endpointOnly);
    expect(response.status).toBe(404);
  }
  await router.fetch(request("/ingest/v1/events", { method: "POST" }), endpointOnly);
  expect(calls.INGEST.map((call) => call.path)).toEqual(["/v1/events"]);
});

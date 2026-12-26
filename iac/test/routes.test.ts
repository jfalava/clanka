import { defineRouter } from "@jfalava/router";
import type { Upstream } from "@jfalava/router";
import router from "@jfalava/router/worker";
import { expect, test } from "vitest";

import { routerTable } from "../src/routes";

interface Services {
  INGEST: Upstream;
  MEMORY?: Upstream;
  ADMIN?: Upstream;
  DOCS: Upstream;
}

/** The deployed router's bindings, with services that note the requests each got. */
function deployment(whole: boolean) {
  const calls: Record<keyof Services, Array<string>> = {
    INGEST: [],
    MEMORY: [],
    ADMIN: [],
    DOCS: [],
  };
  const stub = (service: keyof Services) => ({
    fetch: async (request: Request) => {
      const url = new URL(request.url);
      const token = request.headers.get("Authorization") ?? "";
      calls[service].push(
        [request.method, url.pathname + url.search, token, await request.text()].join(" ").trim(),
      );
      return new Response(service, { status: service === "INGEST" ? 201 : 200 });
    },
  });
  const services: Services = { INGEST: stub("INGEST"), DOCS: stub("DOCS") };
  if (whole) {
    services.MEMORY = stub("MEMORY");
    services.ADMIN = stub("ADMIN");
  }
  const env = {
    ...services,
    ROUTER: defineRouter(services, routerTable),
    ROUTER_BLOCKLIST: { get: async () => null },
  };
  const ask = (path: string, init?: RequestInit) =>
    router.fetch(new Request(`https://clanka.example${path}`, init), env);
  return { calls, ask };
}

test("a send reaches the endpoint without the /ingest prefix, as it was sent", async () => {
  const { calls, ask } = deployment(true);
  const response = await ask("/ingest/v1/events?x=1", {
    method: "POST",
    headers: { Authorization: "Bearer s3cret" },
    body: '{"event":"open"}\n',
  });
  // The endpoint's own answer comes back.
  expect([response.status, await response.text()]).toEqual([201, "INGEST"]);
  await ask("/ingest");
  expect(calls).toEqual({
    INGEST: ['POST /v1/events?x=1 Bearer s3cret {"event":"open"}', "GET /"],
    MEMORY: [],
    ADMIN: [],
    DOCS: [],
  });
});

test("the console gets /admin with its prefix, files and API alike", async () => {
  const { calls, ask } = deployment(true);
  const paths = ["/admin", "/admin/", "/admin/assets/index.js", "/admin/api/overview?days=7"];
  for (const path of paths) {
    expect(await (await ask(path)).text()).toBe("ADMIN");
  }
  expect(calls).toEqual({
    INGEST: [],
    MEMORY: [],
    ADMIN: paths.map((path) => `GET ${path}`),
    DOCS: [],
  });
});

test("an app's message reaches the memory at /mcp with its token", async () => {
  const { calls, ask } = deployment(true);
  await ask("/memory/mcp", {
    method: "POST",
    headers: { Authorization: "Bearer clanka_1" },
    body: "{}",
  });
  expect(calls.MEMORY).toEqual(["POST /mcp Bearer clanka_1 {}"]);
  expect((await deployment(false).ask("/memory/mcp", { method: "POST" })).status).toBe(404);
});

test("without the console /admin answers 404, not the docs", async () => {
  const { calls, ask } = deployment(false);
  expect([(await ask("/admin")).status, (await ask("/admin/api/overview")).status]).toEqual([
    404, 404,
  ]);
  expect(await (await ask("/")).text()).toBe("DOCS");
  expect(calls.DOCS).toEqual(["GET /"]);
});

test("every other path goes to the docs untouched", async () => {
  const { calls, ask } = deployment(true);
  const paths = [
    "/",
    "/cli/doctor/?x=1",
    "/install.sh",
    // These only look like the endpoint's prefix, or the console's. An encoded /admin must
    // not reach the console: Access guards the path as it is written.
    "/ingestion",
    "/cli/ingest/v1/events",
    "/administration",
    "/%61dmin/api/overview",
  ];
  for (const path of paths) {
    expect(await (await ask(path)).text()).toBe("DOCS");
  }
  expect(calls).toEqual({
    INGEST: [],
    MEMORY: [],
    ADMIN: [],
    DOCS: paths.map((path) => `GET ${path}`),
  });
});

import { defineRouter } from "@jfalava/router";
import type { Upstream } from "@jfalava/router";
import router from "@jfalava/router/worker";
import { expect, test } from "vitest";

import docsRoutes from "../../docs/.nimbus/routes.json" with { type: "json" };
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

test("the hub gets its two paths with their prefix, pages, files and API alike", async () => {
  const { calls, ask } = deployment(true);
  const paths = [
    "/telemetry",
    "/telemetry/",
    "/telemetry/assets/index.js",
    "/telemetry/api/overview?days=7",
    "/assistants",
    "/assistants/home",
  ];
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

test("an app's message reaches the assistant it names with its token", async () => {
  const { calls, ask } = deployment(true);
  await ask("/a/home", {
    method: "POST",
    headers: { Authorization: "Bearer clanka_1" },
    body: "{}",
  });
  expect(calls.MEMORY).toEqual(["POST /home Bearer clanka_1 {}"]);
  expect((await deployment(false).ask("/a/home", { method: "POST" })).status).toBe(404);
});

test("the hub's old address leads to its new one", async () => {
  const { calls, ask } = deployment(true);
  const response = await ask("/admin");
  expect([response.status, response.headers.get("Location")]).toEqual([308, "/telemetry"]);
  expect(calls.ADMIN).toEqual([]);
});

test("without the hub its paths answer 404, not the docs", async () => {
  const { calls, ask } = deployment(false);
  for (const path of ["/telemetry", "/telemetry/api/overview", "/assistants/home"]) {
    expect((await ask(path)).status).toBe(404);
  }
  expect(await (await ask("/")).text()).toBe("DOCS");
  expect(calls.DOCS).toEqual(["GET /"]);
});

test("every other path goes to the docs untouched", async () => {
  const { calls, ask } = deployment(true);
  const paths = [
    "/",
    "/cli/doctor/?x=1",
    "/install.sh",
    // These only look like the endpoint's prefix, or the hub's. An encoded one must not
    // reach the hub: Access guards the path as it is written.
    "/ingestion",
    "/about",
    "/cli/ingest/v1/events",
    "/assistant",
    "/%74elemetry/api/overview",
    "/%61ssistants",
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

test("no mount hides a page of the docs", async () => {
  const { calls, ask } = deployment(true);
  const paths = docsRoutes.knownRoutes;
  expect(paths).toContain("/memory/how-memory-works");
  for (const path of paths) {
    await ask(path);
  }
  expect(calls.DOCS).toEqual(paths.map((path) => `GET ${path}`));
});

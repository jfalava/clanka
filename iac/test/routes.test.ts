import { defineRouter } from "@jfalava/router";
import router from "@jfalava/router/worker";
import { expect, test } from "vitest";

import { routerTable } from "../src/routes";

/** The deployed router's bindings, with services that note the requests each got. */
function bindings() {
  const calls: Record<"INGEST" | "DOCS", Array<string>> = { INGEST: [], DOCS: [] };
  const stub = (service: keyof typeof calls) => ({
    fetch: async (request: Request) => {
      const url = new URL(request.url);
      const token = request.headers.get("Authorization") ?? "";
      calls[service].push(
        [request.method, url.pathname + url.search, token, await request.text()].join(" ").trim(),
      );
      return new Response(service, { status: service === "INGEST" ? 201 : 200 });
    },
  });
  const services = { INGEST: stub("INGEST"), DOCS: stub("DOCS") };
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
  const { calls, ask } = bindings();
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
    DOCS: [],
  });
});

test("every other path goes to the docs untouched", async () => {
  const { calls, ask } = bindings();
  // Some only look like the endpoint's prefix.
  const paths = ["/", "/cli/doctor/?x=1", "/install.sh", "/ingestion", "/cli/ingest/v1/events"];
  for (const path of paths) {
    expect(await (await ask(path)).text()).toBe("DOCS");
  }
  expect(calls).toEqual({ INGEST: [], DOCS: paths.map((path) => `GET ${path}`) });
});

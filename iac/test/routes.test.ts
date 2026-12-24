import { defineRouter } from "@jfalava/router";
import router from "@jfalava/router/worker";
import { expect, test } from "vitest";

import { routerTable } from "../src/routes";

test("every path goes to the docs untouched", async () => {
  const asked: Array<string> = [];
  const services = {
    DOCS: {
      fetch: async (request: Request) => {
        const url = new URL(request.url);
        asked.push(url.pathname + url.search);
        return new Response("DOCS");
      },
    },
  };
  const env = {
    ...services,
    ROUTER: defineRouter(services, routerTable),
    ROUTER_BLOCKLIST: { get: async () => null },
  };
  const paths = ["/", "/cli/doctor/?x=1", "/install.sh", "/admin", "/ingest/v1/events"];
  for (const path of paths) {
    const response = await router.fetch(new Request(`https://clanka.example${path}`), env);
    expect(await response.text()).toBe("DOCS");
  }
  expect(asked).toEqual(paths);
});

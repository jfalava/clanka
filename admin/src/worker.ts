// clanka-admin: the hub at clanka.jfa.dev/telemetry and /assistants. The router (iac/src/routes.ts)
// sends it every request of either over a service binding, which skips the platform's asset
// routing, so this Worker serves the pages' files from ASSETS itself and answers /telemetry/api
// with src/api.ts, after checking the request came through Cloudflare Access.
import { Context, Effect, Layer, Schema } from "effect";
import { HttpRouter, HttpServer } from "effect/http";
import { HttpApiBuilder } from "effect/http-api";

import type { Asked } from "../../memory/src/database";
import type { Owner } from "../../memory/src/index";
import { AdminApi, Forbidden, NoMemory, Refused, Unavailable } from "./api";
import { verifyAccess } from "./server/access";
import * as Telemetry from "./server/telemetry";

/** What the hub asks of the memory's `Owner`. */
export type MemoryOwner = Pick<
  Owner,
  "create" | "delete" | "letIn" | "list" | "look" | "remove" | "rename" | "setNotes" | "shutOut"
>;

export interface Env {
  DB: D1Database;
  ASSETS: Fetcher;
  /** The assistant's memory, when the deployment has one. */
  MEMORY?: MemoryOwner;
  /** The Access team's domain, `<team>.cloudflareaccess.com`. */
  ACCESS_TEAM_DOMAIN: string;
  /** The Access application's audience tag. Empty until the application exists. */
  ACCESS_AUD: string;
}

class Bindings extends Context.Service<Bindings, Env>()("clanka/admin/Bindings") {}

const unavailable = (error: string) => Unavailable.make({ error });

// What the Worker answers outside the API: a write, a request it cannot route, a crash.
const MethodNotAllowed = Schema.TaggedStruct("MethodNotAllowed", { error: Schema.String });
const BadRequest = Schema.TaggedStruct("BadRequest", { error: Schema.String });
const ServerError = Schema.TaggedStruct("ServerError", { error: Schema.String });

/** A read that fails says the database is out of reach; what went wrong goes to the logs. */
const read = <A>(query: (db: D1Database) => Effect.Effect<A, Telemetry.StoreError>) =>
  Bindings.use((env) => query(env.DB)).pipe(
    Effect.tapError((error) => Effect.logError("Telemetry read failed", error.cause)),
    Effect.mapError(() =>
      unavailable("The diagnostics database did not answer. Retry in a moment."),
    ),
  );

const TelemetryHandlers = HttpApiBuilder.group(AdminApi, "telemetry", (handlers) =>
  handlers
    .handle("overview", ({ query }) => read((db) => Telemetry.overview(db, query)))
    .handle("events", ({ query: { before, ...filters } }) =>
      read((db) => Telemetry.events(db, filters, before)),
    ),
);

/** Asks the memory, whose own errors go to the logs. */
const memory = <A>(ask: (owner: MemoryOwner) => Promise<A>) =>
  Effect.gen(function* () {
    const { MEMORY: owner } = yield* Bindings;
    if (owner === undefined) {
      return yield* Effect.fail(
        NoMemory.make({
          error: "This deployment has no memory. Add `memory` to its deploy config.",
        }),
      );
    }
    return yield* Effect.tryPromise(() => ask(owner)).pipe(
      Effect.tapError(({ cause }) => Effect.logError("The memory failed", cause)),
      Effect.mapError(() => unavailable("The memory did not answer. Retry in a moment.")),
    );
  });

/** What the memory did, or its refusal. */
const change = <A>(ask: (owner: MemoryOwner) => Promise<Asked<A>>) =>
  Effect.gen(function* () {
    const asked = yield* memory(ask);
    if ("refused" in asked) {
      return yield* Effect.fail(Refused.make({ error: asked.refused }));
    }
    return asked.done;
  });

const AssistantsHandlers = HttpApiBuilder.group(AdminApi, "assistants", (handlers) =>
  handlers
    .handle("list", () => memory((owner) => owner.list()))
    .handle("look", ({ params: { id } }) => memory((owner) => owner.look(id)))
    .handle("create", ({ payload: { alias } }) => change((owner) => owner.create(alias)))
    .handle("remove", ({ params: { id } }) => change((owner) => owner.remove(id)))
    .handle("rename", ({ params: { id }, payload: { alias } }) =>
      change((owner) => owner.rename(id, alias)),
    )
    .handle("setNotes", ({ params: { id }, payload: { notes } }) =>
      change((owner) => owner.setNotes(id, notes)),
    )
    .handle("deleteMemory", ({ params: { id, memory: number } }) =>
      change((owner) => owner.delete(id, number)),
    )
    .handle("letIn", ({ params: { id }, payload: { name } }) =>
      change((owner) => owner.letIn(id, name)).pipe(Effect.map((token) => ({ token }))),
    )
    .handle("shutOut", ({ params: { id, name } }) => change((owner) => owner.shutOut(id, name))),
);

const api = HttpRouter.toWebHandler(
  HttpApiBuilder.layer(AdminApi).pipe(
    Layer.provide([TelemetryHandlers, AssistantsHandlers]),
    Layer.provide(HttpServer.layerServices),
  ),
  { disableLogger: true },
);

const json = (status: number, body: unknown) => Response.json(body, { status });

const TEAM_DOMAIN = /^[a-z0-9-]+\.cloudflareaccess\.com$/;

/** The refusal for a request Access did not let through, or none. */
const refusal = (request: Request, env: Env) =>
  Effect.gen(function* () {
    if (!TEAM_DOMAIN.test(env.ACCESS_TEAM_DOMAIN) || !env.ACCESS_AUD) {
      return json(503, unavailable("Cloudflare Access is not set up for the hub."));
    }
    const assertion = request.headers.get("Cf-Access-Jwt-Assertion");
    const isAllowed =
      assertion !== null &&
      (yield* verifyAccess(assertion, env.ACCESS_TEAM_DOMAIN, env.ACCESS_AUD).pipe(
        Effect.tapError((cause) => Effect.logError("Access keys could not be read", cause)),
        Effect.orElseSucceed(() => null),
      ));
    if (isAllowed === null) {
      return json(503, unavailable("Cloudflare Access could not be reached. Retry in a moment."));
    }
    return isAllowed
      ? null
      : json(403, Forbidden.make({ error: "Sign in through Cloudflare Access." }));
  });

const answer = async (request: Request, env: Env): Promise<Response> => {
  if (request.method !== "GET" && request.method !== "HEAD") {
    const { pathname } = new URL(request.url);
    if (!/^\/telemetry\/api\/assistants(?:\/|$)/.test(pathname)) {
      return json(405, MethodNotAllowed.make({ error: "The telemetry is only read." }));
    }
    // Access lets in whatever the user's browser sends, also from another site's page. Browsers
    // set this header themselves, so a page can't fake it.
    if (request.headers.get("Sec-Fetch-Site") !== "same-origin") {
      return json(403, Forbidden.make({ error: "Only the hub's own page may change this." }));
    }
  }
  const refused = await Effect.runPromise(refusal(request, env));
  if (refused) {
    return refused;
  }
  const response = await api.handler(request, Context.make(Bindings, env));
  // Effect answers a request it can't route or decode with an empty body; keep every one JSON.
  if (response.body === null && response.status >= 400) {
    return json(response.status, BadRequest.make({ error: "There is no such request." }));
  }
  return response;
};

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const { pathname } = new URL(request.url);
    if (pathname !== "/telemetry/api" && !pathname.startsWith("/telemetry/api/")) {
      return env.ASSETS.fetch(request);
    }
    const response = await answer(request, env).catch((error: unknown) => {
      console.error("Admin request failed", error);
      return json(500, ServerError.make({ error: "The hub could not answer." }));
    });
    const headers = new Headers(response.headers);
    headers.set("Cache-Control", "no-store");
    headers.set("X-Content-Type-Options", "nosniff");
    return new Response(request.method === "HEAD" ? null : response.body, {
      status: response.status,
      headers,
    });
  },
} satisfies ExportedHandler<Env>;

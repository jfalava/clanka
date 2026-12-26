import { Schema } from "effect";
import { Route } from "effect/ui";

/**
 * The hub's pages. They are in two places of the hostname, so the paths are whole and the Router
 * has no base. An assistant's page takes its id or its alias, as its address for apps does.
 */
export const HubRoute = Route.union({
  Telemetry: Route.make("/telemetry"),
  Assistants: Route.make("/assistants"),
  Assistant: Route.make("/assistants/:id", { params: { id: Schema.String } }),
  NotFound: Route.make("/*"),
});
export type HubRoute = typeof HubRoute.Type;

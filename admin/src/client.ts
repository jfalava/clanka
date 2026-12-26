import { Context, Layer } from "effect";
import { FetchHttpClient, HttpClient, HttpClientRequest } from "effect/http";
import { HttpApiClient } from "effect/http-api";

import { AdminApi } from "./api";

/**
 * The API's client, for the Commands of the pages. `X-Requested-With` makes Cloudflare Access
 * answer an expired session with a 401 instead of a redirect to its login page, which fetch could
 * not follow.
 */
export class AdminClient extends Context.Service<
  AdminClient,
  HttpApiClient.ForApi<typeof AdminApi>
>()("clanka/admin/AdminClient") {
  static readonly layer = Layer.effect(
    AdminClient,
    HttpApiClient.make(AdminApi, {
      transformClient: (client) =>
        client.pipe(
          HttpClient.mapRequest(HttpClientRequest.setHeader("x-requested-with", "XMLHttpRequest")),
        ),
    }),
  ).pipe(Layer.provide(FetchHttpClient.layer));
}

/** The server's message for a declared failure, or a hint for a request that never got one. */
export const errorText = (cause: unknown) =>
  typeof cause === "object" && cause !== null && "error" in cause && typeof cause.error === "string"
    ? cause.error
    : "The request failed. Check your connection and Access session, then retry.";

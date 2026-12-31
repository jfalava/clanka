// What the hub asks the Worker for. The Worker (src/worker.ts) serves it with HttpApiBuilder
// and its pages (src/pages/) call it through HttpApiClient, so both ends read the same Schemas.
// Only the assistants' endpoints change anything. Clanka Desktop calls those too, through
// cli/online.blood and the shapes in core/wire.blood: change them together.
import { Schema } from "effect";
import { HttpApi, HttpApiEndpoint, HttpApiGroup, HttpApiSchema } from "effect/http-api";

export const Range = Schema.Literals(["1", "7", "30", "90"]);
export type Range = typeof Range.Type;

/** Which events to look at: the last `days`, from one sender, of one kind, only failures. */
export const Filters = Schema.Struct({
  days: Range,
  sender: Schema.optional(Schema.String),
  event: Schema.optional(Schema.String),
  errors: Schema.optional(Schema.Literal("only")),
});
export type Filters = typeof Filters.Type;

const Count = Schema.Finite;
const Time = Schema.Finite;
const Word = Schema.NullOr(Schema.String);

export const Overview = Schema.Struct({
  totals: Schema.Struct({
    events: Count,
    errors: Count,
    installs: Count,
    senders: Count,
    lastAt: Schema.NullOr(Time),
  }),
  /** Each kind of event, with the pass, night, chore, tool or command it was about. */
  byEvent: Schema.Array(
    Schema.Struct({
      event: Schema.String,
      detail: Word,
      count: Count,
      errors: Count,
      avgMs: Schema.NullOr(Schema.Finite),
    }),
  ),
  byError: Schema.Array(
    Schema.Struct({ event: Schema.String, error: Schema.String, count: Count, lastAt: Time }),
  ),
  installs: Schema.Array(
    Schema.Struct({
      sender: Schema.String,
      install: Schema.String,
      host: Word,
      version: Word,
      os: Word,
      arch: Word,
      events: Count,
      errors: Count,
      lastAt: Time,
    }),
  ),
  byDay: Schema.Array(Schema.Struct({ day: Schema.String, count: Count, errors: Count })),
  /** Every sender and kind kept, whatever the filters, for the filter menus. */
  senders: Schema.Array(Schema.String),
  events: Schema.Array(Schema.String),
});
export type Overview = typeof Overview.Type;

export const EventRow = Schema.Struct({
  id: Schema.Finite,
  receivedAt: Time,
  sender: Schema.String,
  install: Schema.String,
  at: Time,
  event: Schema.String,
  host: Word,
  version: Word,
  os: Word,
  arch: Word,
  companion: Word,
  name: Word,
  error: Word,
  ms: Schema.NullOr(Schema.Finite),
  /** The whole event as it was sent, as JSON text. */
  body: Schema.String,
});
export type EventRow = typeof EventRow.Type;

export const EventsPage = Schema.Struct({
  events: Schema.Array(EventRow),
  /** Pass as `before` for the page after this one (`<at>-<id>` of its last event); null on the
   *  last page. */
  next: Schema.NullOr(Schema.String),
});
export type EventsPage = typeof EventsPage.Type;

export const EVENTS_PAGE = 50;

/** Where a page of events starts: just older than the event with this `at` and id. */
export const Cursor = Schema.String.check(Schema.isPattern(/^\d+-\d+$/));

const failure = <const Tag extends string>(tag: Tag, status: number) =>
  Schema.TaggedStruct(tag, { error: Schema.String }).pipe(HttpApiSchema.status(status));

export const Forbidden = failure("Forbidden", 403);
export const Unavailable = failure("Unavailable", 503);
const error = [Forbidden, Unavailable] as const;

export class TelemetryApi extends HttpApiGroup.make("telemetry").add(
  HttpApiEndpoint.get("overview", "/telemetry/api/overview", {
    query: Filters,
    success: Overview,
    error,
  }),
  HttpApiEndpoint.get("events", "/telemetry/api/events", {
    query: Schema.Struct({ ...Filters.fields, before: Schema.optional(Cursor) }),
    success: EventsPage,
    error,
  }),
) {}

export const KINDS = ["fact", "preference", "instruction", "decision", "inquiry"] as const;

/** A memory of the assistant (memory/src/store.ts), as the app that kept it wrote it. */
export const Memory = Schema.Struct({
  id: Schema.Int,
  kind: Schema.Literals(KINDS),
  text: Schema.String,
  /** The user's own words, as the app quoted them. */
  said: Schema.String,
  app: Schema.String,
  /** Inquiries only: where it was found, and what is still unanswered. */
  sources: Schema.Array(Schema.String),
  open: Word,
  supersededBy: Schema.NullOr(Schema.Int),
  forgottenAt: Schema.NullOr(Time),
  createdAt: Time,
});
export type Memory = typeof Memory.Type;

export const App = Schema.Struct({
  name: Schema.String,
  createdAt: Time,
  lastReadAt: Schema.NullOr(Time),
});
export type App = typeof App.Type;

/** An assistant by its id, which never changes, and the alias the user gave it. */
export const Assistant = Schema.Struct({
  id: Schema.String,
  alias: Schema.String,
  createdAt: Time,
});
export type Assistant = typeof Assistant.Type;

/** One assistant, with all it holds. */
export const Kept = Schema.Struct({
  assistant: Assistant,
  /** What the user wrote for every app let in to it. */
  notes: Schema.String,
  /** Oldest first. */
  memories: Schema.Array(Memory),
  apps: Schema.Array(App),
});
export type Kept = typeof Kept.Type;

/** The deployment has no assistants (`memory` in its deploy config). */
export const NoMemory = failure("NoMemory", 404);
/** The memory won't do it, and says why. */
export const Refused = failure("Refused", 409);

const memoryError = [...error, NoMemory] as const;
const changeError = [...memoryError, Refused] as const;
const params = { id: Schema.String };

// Under /telemetry, not /assistants, where any name could be an assistant's alias.
export class AssistantsApi extends HttpApiGroup.make("assistants").add(
  HttpApiEndpoint.get("list", "/telemetry/api/assistants", {
    success: Schema.Array(Assistant),
    error: memoryError,
  }),
  HttpApiEndpoint.post("create", "/telemetry/api/assistants", {
    payload: Schema.Struct({ alias: Schema.String }),
    success: Assistant,
    error: changeError,
  }),
  /** The one with this id or alias; null when there is none. */
  HttpApiEndpoint.get("look", "/telemetry/api/assistants/:id", {
    params,
    success: Schema.NullOr(Kept),
    error: memoryError,
  }),
  HttpApiEndpoint.delete("remove", "/telemetry/api/assistants/:id", {
    params,
    error: changeError,
  }),
  HttpApiEndpoint.put("rename", "/telemetry/api/assistants/:id/alias", {
    params,
    payload: Schema.Struct({ alias: Schema.String }),
    error: changeError,
  }),
  HttpApiEndpoint.put("setNotes", "/telemetry/api/assistants/:id/notes", {
    params,
    payload: Schema.Struct({ notes: Schema.String }),
    error: changeError,
  }),
  HttpApiEndpoint.delete("deleteMemory", "/telemetry/api/assistants/:id/memories/:memory", {
    params: { ...params, memory: Schema.FiniteFromString.check(Schema.isInt()) },
    error: changeError,
  }),
  HttpApiEndpoint.post("letIn", "/telemetry/api/assistants/:id/apps", {
    params,
    payload: Schema.Struct({ name: Schema.String }),
    success: Schema.Struct({ token: Schema.String }),
    error: changeError,
  }),
  HttpApiEndpoint.delete("shutOut", "/telemetry/api/assistants/:id/apps/:name", {
    params: { ...params, name: Schema.String },
    error: changeError,
  }),
) {}

export class AdminApi extends HttpApi.make("admin").add(TelemetryApi).add(AssistantsApi) {}

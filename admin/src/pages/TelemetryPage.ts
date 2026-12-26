import ArrowDown01Icon from "@hugeicons/core-free-icons/ArrowDown01Icon";
import ArrowRight01Icon from "@hugeicons/core-free-icons/ArrowRight01Icon";
import { Frame } from "@jfalava/ui-effect-ui/frame";
import { Icon } from "@jfalava/ui-effect-ui/icon";
import { Ledger } from "@jfalava/ui-effect-ui/ledger";
import { Effect, Layer, Schema } from "effect";
import { Command, Component, UiSchema } from "effect/ui";
import { Html } from "effect/ui/html";

import { Cursor, EventsPage, Filters, Overview, Range } from "../api";
import type { EventRow } from "../api";
import { AdminClient, errorText } from "../client";
import { count, failure, filterSelect, intro, meta, mono, nothing, section, when } from "./parts";

/** The numbers clanka's installs sent: totals, what failed, and the events behind them. */

const FilterField = Schema.Literals(["days", "sender", "event", "errors"]);
type FilterField = typeof FilterField.Type;

const TelemetryModel = Schema.Struct({
  filters: Filters,
  /** Raised on every new request, so an answer to filters since changed is dropped. */
  generation: Schema.Int,
  overview: Schema.NullOr(Overview),
  overviewError: Schema.NullOr(Schema.String),
  isLoading: Schema.Boolean,
  /** The events listed so far, newest first, and where the next page starts. */
  listed: Schema.NullOr(EventsPage),
  listedError: Schema.NullOr(Schema.String),
  isLoadingMore: Schema.Boolean,
  openEvent: Schema.NullOr(Schema.Finite),
});
type TelemetryModel = typeof TelemetryModel.Type;

const TelemetryMessage = UiSchema.TaggedEnum({
  ClickedOpenNavigation: {},
  ClickedReload: {},
  ChangedFilter: { field: FilterField, value: Schema.String },
  ClickedLoadMore: {},
  ClickedEvent: { id: Schema.Finite },
  GotOverview: { generation: Schema.Int, overview: Overview },
  FailedOverview: { generation: Schema.Int, error: Schema.String },
  GotEvents: { generation: Schema.Int, page: EventsPage, isMore: Schema.Boolean },
  FailedEvents: { generation: Schema.Int, error: Schema.String },
});
type TelemetryMessage = typeof TelemetryMessage.Type;
const Message = TelemetryMessage;

const TelemetryEvents = UiSchema.TaggedEnum({ RequestedNavigation: {} });

// COMMANDS

class LoadOverview extends Command.Service<LoadOverview>()("admin/telemetry/LoadOverview", {
  args: { generation: Schema.Int, filters: Filters },
  success: TelemetryMessage,
}) {
  static readonly layer = this.toLayer(
    Effect.gen(function* () {
      const client = yield* AdminClient;
      return ({ generation, filters }) =>
        client.telemetry.overview({ query: filters }).pipe(
          Effect.map((overview) => Message.GotOverview({ generation, overview })),
          Effect.catch((error) =>
            Effect.succeed(Message.FailedOverview({ generation, error: errorText(error) })),
          ),
        );
    }),
  );
}

class LoadEvents extends Command.Service<LoadEvents>()("admin/telemetry/LoadEvents", {
  args: { generation: Schema.Int, filters: Filters, before: Schema.NullOr(Cursor) },
  success: TelemetryMessage,
}) {
  static readonly layer = this.toLayer(
    Effect.gen(function* () {
      const client = yield* AdminClient;
      return ({ generation, filters, before }) =>
        client.telemetry.events({ query: { ...filters, before: before ?? undefined } }).pipe(
          Effect.map((page) => Message.GotEvents({ generation, page, isMore: before !== null })),
          Effect.catch((error) =>
            Effect.succeed(Message.FailedEvents({ generation, error: errorText(error) })),
          ),
        );
    }),
  );
}

const withFilter = (filters: Filters, field: FilterField, value: string): Filters => {
  if (field === "days") {
    return { ...filters, days: Schema.is(Range)(value) ? value : filters.days };
  } else if (field === "errors") {
    return { ...filters, errors: value === "only" ? "only" : undefined };
  } else {
    return { ...filters, [field]: value === "" ? undefined : value };
  }
};

// VIEW

type H = Html.H<TelemetryMessage>;

const RANGES: ReadonlyArray<readonly [Range, string]> = [
  ["1", "Last 24 hours"],
  ["7", "Last 7 days"],
  ["30", "Last 30 days"],
  ["90", "Last 90 days"],
];

const ms = (value: number | null) => (value === null ? "—" : `${count(value)} ms`);
const word = (value: string | null) => value ?? "—";

const pill = (h: H, text: string, tone: "plain" | "red" = "plain") =>
  h.span.attr("data-tone", tone).class("ui-pill inline-block font-mono").children(text);

const errors = (h: H, value: number) =>
  h.span.class(value > 0 ? "text-destructive" : "text-muted-foreground").children(count(value));

const filtersView = (h: H, { filters, overview }: TelemetryModel) => {
  const select = (
    field: FilterField,
    label: string,
    value: string,
    options: ReadonlyArray<readonly [string, string]>,
  ) =>
    filterSelect(h, {
      label,
      value,
      options,
      onChange: (chosen) => Message.ChangedFilter({ field, value: chosen }),
    });
  const same = (names: ReadonlyArray<string>) => names.map((name) => [name, name] as const);
  return h.div.class("grid grid-cols-2 gap-3 sm:flex sm:flex-wrap").children(
    select("days", "Period", filters.days, RANGES),
    select("sender", "Sender", filters.sender ?? "", [
      ["", "Every sender"],
      ...same(overview?.senders ?? []),
    ]),
    select("event", "Event", filters.event ?? "", [
      ["", "Every event"],
      ...same(overview?.events ?? []),
    ]),
    select("errors", "Outcome", filters.errors ?? "", [
      ["", "Everything"],
      ["only", "Failures only"],
    ]),
  );
};

const statsView = (h: H, { totals }: Overview) => {
  const stat = (label: string, value: string, tone = "") =>
    h.div
      .class("ui-card grid gap-1")
      .children(
        h.dt.class("text-xs text-muted-foreground").children(label),
        h.dd.class(`m-0 text-xl font-semibold tracking-tight tabular-nums ${tone}`).children(value),
      );
  return h.dl
    .class("m-0 grid grid-cols-2 gap-3 md:grid-cols-5")
    .children(
      stat("Events", count(totals.events)),
      stat("Failures", count(totals.errors), totals.errors > 0 ? "text-destructive" : ""),
      stat("Installs", count(totals.installs)),
      stat("Senders", count(totals.senders)),
      stat("Last event", totals.lastAt === null ? "—" : when(totals.lastAt), "text-sm!"),
    );
};

/** Events per day as bars, failures stacked in red on top of the rest. */
const daysView = (h: H, { byDay }: Overview) => {
  const highest = Math.max(1, ...byDay.map((day) => day.count));
  const share = (value: number) => ({ height: `${(value / highest) * 100}%` });
  return section(
    h,
    "Per day",
    h.div
      .attrs({ role: "img", "aria-label": "Events per day" })
      .class("ui-card flex h-32 items-end gap-1")
      .children(
        byDay.map(({ day, count: total, errors: failed }) =>
          h.div
            .key(day)
            .attr("title", `${day}: ${count(total)} events, ${count(failed)} failures`)
            .class("flex h-full min-w-1 flex-1 flex-col justify-end overflow-hidden rounded-t-sm")
            .children(
              h.div.class("bg-destructive").style(share(failed)),
              h.div.class("bg-primary").style(share(total - failed)),
            ),
        ),
      ),
  );
};

const table = "ui-card";

const overviewView = (h: H, overview: Overview) =>
  h.div.class("grid gap-6").children(
    statsView(h, overview),
    daysView(h, overview),
    h.div.class("grid gap-6 xl:grid-cols-2").children(
      section(
        h,
        "By event",
        Ledger(h, {
          label: "By event",
          className: table,
          empty: "No events in this period.",
          rows: overview.byEvent,
          rowId: ({ event, detail }) => `${event} ${detail ?? ""}`,
          columns: [
            {
              id: "event",
              heading: "Event",
              isRowHeader: true,
              cell: ({ event }) => h.span.class(mono).children(event),
            },
            {
              id: "about",
              heading: "About",
              cell: ({ detail }) =>
                h.span.class(`${mono} text-muted-foreground`).children(word(detail)),
            },
            { id: "count", heading: "Count", align: "end", cell: (row) => count(row.count) },
            {
              id: "failures",
              heading: "Failures",
              align: "end",
              cell: (row) => errors(h, row.errors),
            },
            { id: "average", heading: "Average", align: "end", cell: (row) => ms(row.avgMs) },
          ],
        }),
      ),
      section(
        h,
        "Failures",
        Ledger(h, {
          label: "Failures",
          className: table,
          empty: "Nothing failed in this period.",
          rows: overview.byError,
          rowId: ({ event, error }) => `${event} ${error}`,
          columns: [
            {
              id: "error",
              heading: "Error",
              isRowHeader: true,
              cell: ({ error }) => pill(h, error, "red"),
            },
            {
              id: "event",
              heading: "Event",
              cell: ({ event }) => h.span.class(mono).children(event),
            },
            { id: "count", heading: "Count", align: "end", cell: (row) => count(row.count) },
            {
              id: "last",
              heading: "Last",
              className: "whitespace-nowrap",
              cell: ({ lastAt }) => when(lastAt),
            },
          ],
        }),
      ),
    ),
    section(
      h,
      "Installs",
      Ledger(h, {
        label: "Installs",
        className: table,
        empty: "No install sent anything in this period.",
        rows: overview.installs,
        rowId: ({ sender, install, host, version }) =>
          [sender, install, host ?? "", version ?? ""].join(" "),
        columns: [
          {
            id: "sender",
            heading: "Sender",
            isRowHeader: true,
            cell: (row) => pill(h, row.sender),
          },
          {
            id: "install",
            heading: "Install",
            cell: ({ install }) =>
              h.span.class(`${mono} text-muted-foreground`).children(install.slice(0, 12)),
          },
          { id: "host", heading: "Host", cell: ({ host }) => word(host) },
          { id: "version", heading: "Version", cell: ({ version }) => word(version) },
          {
            id: "platform",
            heading: "Platform",
            cell: ({ os, arch }) => (os === null ? "—" : `${os}/${word(arch)}`),
          },
          { id: "events", heading: "Events", align: "end", cell: (row) => count(row.events) },
          {
            id: "failures",
            heading: "Failures",
            align: "end",
            cell: (row) => errors(h, row.errors),
          },
          {
            id: "last",
            heading: "Last",
            className: "whitespace-nowrap",
            cell: ({ lastAt }) => when(lastAt),
          },
        ],
      }),
    ),
  );

const EVENT_COLUMNS = ["When", "Event", "About", "Error", "Took", "Sender"] as const;

/** An event, and under it, once opened, all of what was sent. Ledger has no such second row. */
const eventRows = (h: H, row: EventRow, isOpen: boolean) => {
  const cell = h.td.class("ui-ledger-cell");
  return [
    h.tr
      .key(`event-${row.id}`)
      .class("ui-ledger-row")
      .children(
        cell.class("whitespace-nowrap").children(
          h.button
            .attrs({ type: "button", "aria-expanded": isOpen ? "true" : "false" })
            .on("click", Message.ClickedEvent({ id: row.id }))
            .class(
              "-ml-1 inline-flex items-center gap-1.5 rounded-md border-0 bg-transparent px-1 py-0.5 text-inherit hover:bg-raised",
            )
            .children(
              Icon(h, isOpen ? ArrowDown01Icon : ArrowRight01Icon, "size-4 shrink-0"),
              when(row.at),
            ),
        ),
        cell.class(mono).children(row.event),
        cell.class(`${mono} text-muted-foreground`).children(word(row.name ?? row.companion)),
        cell.children(row.error === null ? "—" : pill(h, row.error, "red")),
        cell.class("whitespace-nowrap tabular-nums").children(ms(row.ms)),
        cell.children(pill(h, row.sender)),
      ),
    isOpen &&
      h.tr
        .key(`body-${row.id}`)
        .class("ui-ledger-row")
        .children(
          h.td
            .attr("colspan", String(EVENT_COLUMNS.length))
            .class("ui-ledger-cell")
            .children(
              h.p
                .class(`${meta} m-0 pb-2`)
                .children(
                  `#${row.id} · install ${row.install} · ${word(row.host)} ${word(row.version)} · received ${when(row.receivedAt)}`,
                ),
              h.pre
                .class(`${mono} m-0 overflow-x-auto rounded-lg bg-background p-3`)
                .children(JSON.stringify(JSON.parse(row.body), null, 2)),
            ),
        ),
  ];
};

const eventsView = (h: H, model: TelemetryModel) => {
  const { listed } = model;
  if (listed === null) {
    return null;
  }
  return section(
    h,
    "Events",
    listed.events.length === 0
      ? nothing(h, "No events match these filters.")
      : h.div.class("ui-ledger ui-card").children(
          h.table
            .class("ui-ledger-table")
            .attr("aria-label", "Events")
            .children(
              h.thead.children(
                h.tr.children(
                  EVENT_COLUMNS.map((heading) =>
                    h.th
                      .key(heading)
                      .attr("scope", "col")
                      .class("ui-ledger-heading")
                      .children(heading),
                  ),
                ),
              ),
              h.tbody.children(
                listed.events.flatMap((row) => eventRows(h, row, model.openEvent === row.id)),
              ),
            ),
        ),
    listed.events.length > 0 &&
      (listed.next === null
        ? h.p.class(`${meta} m-0`).children(`${count(listed.events.length)} events, all shown.`)
        : h.button
            .attr("type", "button")
            .disabled(model.isLoadingMore)
            .on("click", Message.ClickedLoadMore())
            .class("ui-button justify-self-start")
            .children(model.isLoadingMore ? "Loading…" : "Show older events")),
  );
};

// COMPONENT

const TelemetryDef = Html.component({
  name: "TelemetryPage",
  props: Schema.Struct({}),
  model: TelemetryModel,
  message: TelemetryMessage,
  events: TelemetryEvents,
  restore: false,
});

/** Asks again for everything under these filters; answers to older requests are dropped. */
const reload = TelemetryDef.update(($) => {
  const generation = $.model.generation + 1;
  const { filters } = $.model;
  return $.evolve({ generation, isLoading: true, isLoadingMore: false })
    .run(LoadOverview.make({ generation, filters }))
    .run(LoadEvents.make({ generation, filters, before: null }));
});

export const TelemetryPage = TelemetryDef.make({
  init: ($) => {
    const filters: Filters = { days: "7" };
    return $.set({
      filters,
      generation: 0,
      overview: null,
      overviewError: null,
      isLoading: true,
      listed: null,
      listedError: null,
      isLoadingMore: false,
      openEvent: null,
    })
      .run(LoadOverview.make({ generation: 0, filters }))
      .run(LoadEvents.make({ generation: 0, filters, before: null }));
  },
  update: {
    ClickedOpenNavigation: ($) => $.emit(TelemetryEvents.RequestedNavigation()),
    ClickedReload: ($) => $.combine(reload),
    ChangedFilter: ($, { field, value }) =>
      $.combine(
        ($) => $.evolve({ filters: withFilter($.model.filters, field, value), openEvent: null }),
        reload,
      ),
    ClickedLoadMore: ($) => {
      const { filters, generation, isLoadingMore, listed } = $.model;
      const before = listed?.next ?? null;
      return isLoadingMore || before === null
        ? $.model
        : $.evolve({ isLoadingMore: true }).run(LoadEvents.make({ generation, filters, before }));
    },
    ClickedEvent: ($, { id }) => $.evolve({ openEvent: $.model.openEvent === id ? null : id }),
    GotOverview: ($, { generation, overview }) =>
      generation === $.model.generation
        ? $.evolve({ overview, overviewError: null, isLoading: false })
        : $.model,
    FailedOverview: ($, { generation, error }) =>
      generation === $.model.generation
        ? $.evolve({ overviewError: error, isLoading: false })
        : $.model,
    GotEvents: ($, { generation, page, isMore }) => {
      if (generation !== $.model.generation) {
        return $.model;
      }
      const shown = isMore ? ($.model.listed?.events ?? []) : [];
      return $.evolve({
        listed: { events: [...shown, ...page.events], next: page.next },
        listedError: null,
        isLoadingMore: false,
      });
    },
    FailedEvents: ($, { generation, error }) =>
      generation === $.model.generation
        ? $.evolve({ listedError: error, isLoadingMore: false })
        : $.model,
  },
  view: (h, model) =>
    Frame(h, {
      title: "Telemetry",
      onOpenNavigation: Message.ClickedOpenNavigation(),
      content: h.div
        .class("grid gap-6")
        .children(
          intro(
            h,
            "Numbers and fixed words clanka's installs sent, never what was said. Read-only; events are kept for 90 days.",
            model.isLoading,
            Message.ClickedReload(),
          ),
          filtersView(h, model),
          model.overviewError !== null &&
            failure(h, "The totals could not be read", model.overviewError),
          model.overview !== null && overviewView(h, model.overview),
          model.listedError !== null &&
            failure(h, "The events could not be read", model.listedError),
          eventsView(h, model),
        ),
    }),
}).pipe(
  Component.provide(
    Layer.mergeAll(LoadOverview.layer, LoadEvents.layer).pipe(Layer.provide(AdminClient.layer)),
  ),
);

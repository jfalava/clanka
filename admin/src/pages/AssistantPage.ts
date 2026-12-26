import { Frame } from "@jfalava/ui-effect-ui/frame";
import { Effect, Layer, Schema } from "effect";
import type { View } from "effect/ui";
import { Command, Component, Router, UiSchema } from "effect/ui";
import { Html, HtmlCommand } from "effect/ui/html";
import { ToastProvider } from "effect/ui/kit";

import { KINDS, Kept } from "../api";
import type { App, Assistant, Memory } from "../api";
import { AdminClient, errorText } from "../client";
import { MemoryFilters, matching, removal, standing } from "../memories";
import { HubRoute } from "../routes";
import {
  failure,
  filterSelect,
  intro,
  meta,
  mono,
  nothing,
  plural,
  section,
  toast,
  when,
} from "./parts";

/**
 * One assistant: what its apps keep of the user, what the user tells them all, which apps are let
 * in, its two addresses and its name. Nothing that can't be undone happens at the first click.
 */

// SCHEMAS

/** What the user can change here. */
const Change = UiSchema.TaggedEnum({
  DeleteMemory: { memory: Schema.Int },
  ShutOut: { name: Schema.String },
  Remove: {},
  LetIn: { name: Schema.String },
  SetNotes: { notes: Schema.String },
  Rename: { alias: Schema.String },
});
type Change = typeof Change.Type;

const AssistantModel = Schema.Struct({
  /** Null until it was read, and when there is none at this address. */
  kept: Schema.NullOr(Kept),
  isMissing: Schema.Boolean,
  isLoading: Schema.Boolean,
  error: Schema.NullOr(Schema.String),
  /** Raised on every read, so an older answer is dropped. */
  generation: Schema.Int,
  filters: MemoryFilters,
  shown: Schema.Int,
  /** What can't be undone, asked of the user before it is done. */
  asked: Schema.NullOr(Change),
  /** A change is on its way. */
  isChanging: Schema.Boolean,
  /** Why a change failed, shown where that change is made. */
  problem: Schema.NullOr(Schema.Struct({ place: Schema.String, error: Schema.String })),
  newApp: Schema.String,
  /** The name and the notes as they are being written; null while they are as kept. */
  alias: Schema.NullOr(Schema.String),
  notes: Schema.NullOr(Schema.String),
  /** A token just made. It is kept nowhere else, so this page stays out of history (`restore`). */
  token: Schema.NullOr(Schema.Struct({ name: Schema.String, token: Schema.String })),
});
type AssistantModel = typeof AssistantModel.Type;

const AssistantMessage = UiSchema.TaggedEnum({
  ClickedOpenNavigation: {},
  ClickedReload: {},
  ChangedId: {},
  GotKept: { generation: Schema.Int, kept: Schema.NullOr(Kept) },
  FailedLoad: { generation: Schema.Int, error: Schema.String },
  ChangedFilter: {
    field: Schema.Literals(["standing", "kind", "app", "text"]),
    value: Schema.String,
  },
  ClickedShowMore: {},
  Asked: { change: Change },
  ClickedKeep: {},
  TypedApp: { value: Schema.String },
  TypedAlias: { value: Schema.String },
  TypedNotes: { value: Schema.String },
  Requested: { change: Change },
  /** `token` only for an app let in. */
  Changed: { change: Change, token: Schema.NullOr(Schema.String) },
  FailedChange: { change: Change, error: Schema.String },
  ClickedCopy: { what: Schema.String, text: Schema.String },
  Copied: { what: Schema.String },
  FailedCopy: { what: Schema.String },
  ClickedDismissToken: {},
});
type AssistantMessage = typeof AssistantMessage.Type;
const Message = AssistantMessage;

const AssistantEvents = UiSchema.TaggedEnum({ RequestedNavigation: {}, ChangedAssistants: {} });

const PAGE = 50;

const fresh: Omit<AssistantModel, "generation"> = {
  kept: null,
  isMissing: false,
  isLoading: true,
  error: null,
  filters: { standing: "current", kind: "", app: "", text: "" },
  shown: PAGE,
  asked: null,
  isChanging: false,
  problem: null,
  newApp: "",
  alias: null,
  notes: null,
  token: null,
};

// COMMANDS

class LoadAssistant extends Command.Service<LoadAssistant>()("admin/assistant/Load", {
  args: { generation: Schema.Int, id: Schema.String },
  success: AssistantMessage,
}) {
  static readonly layer = this.toLayer(
    Effect.gen(function* () {
      const client = yield* AdminClient;
      return ({ generation, id }) =>
        client.assistants.look({ params: { id } }).pipe(
          Effect.map((kept) => Message.GotKept({ generation, kept })),
          Effect.catch((error) =>
            Effect.succeed(Message.FailedLoad({ generation, error: errorText(error) })),
          ),
        );
    }),
  );
}

class MakeChange extends Command.Service<MakeChange>()("admin/assistant/Change", {
  args: { id: Schema.String, change: Change },
  success: AssistantMessage,
}) {
  static readonly layer = this.toLayer(
    Effect.gen(function* () {
      const { assistants } = yield* AdminClient;
      return ({ id, change }) => {
        const params = { id };
        const done = Effect.map(() => Message.Changed({ change, token: null }));
        const failed = Effect.catch((error: unknown) =>
          Effect.succeed(Message.FailedChange({ change, error: errorText(error) })),
        );
        return Change.match(change, {
          DeleteMemory: ({ memory }) =>
            assistants.deleteMemory({ params: { id, memory } }).pipe(done, failed),
          ShutOut: ({ name }) => assistants.shutOut({ params: { id, name } }).pipe(done, failed),
          Remove: () => assistants.remove({ params }).pipe(done, failed),
          LetIn: ({ name }) =>
            assistants.letIn({ params, payload: { name } }).pipe(
              Effect.map(({ token }) => Message.Changed({ change, token })),
              failed,
            ),
          SetNotes: ({ notes }) =>
            assistants.setNotes({ params, payload: { notes } }).pipe(done, failed),
          Rename: ({ alias }) =>
            assistants.rename({ params, payload: { alias } }).pipe(done, failed),
        });
      };
    }),
  );
}

const Copy = Command.make(
  "Copy",
  { args: { what: Schema.String, text: Schema.String } },
  ({ what, text }) =>
    Effect.tryPromise(() => navigator.clipboard.writeText(text)).pipe(
      Effect.as(Message.Copied({ what })),
      Effect.orElseSucceed(() => Message.FailedCopy({ what })),
    ),
);

/** The buttons that ask for a change and that call it off: focus goes from one to the other. */
const Ask = Html.ref("Ask", "button");
const Keep = Html.ref("Keep", "button");

const askId = (change: Change) =>
  Change.match(change, {
    DeleteMemory: ({ memory }) => `memory-${memory}`,
    ShutOut: ({ name }) => `app-${name}`,
    Remove: () => "assistant",
    LetIn: () => "",
    SetNotes: () => "",
    Rename: () => "",
  });

// VIEW

type H = Html.H<AssistantMessage>;

const KIND_NAMES: Record<Memory["kind"], string> = {
  fact: "Fact",
  preference: "Preference",
  instruction: "Instruction",
  decision: "Decision",
  inquiry: "Looked up",
};

const problemView = (h: H, model: AssistantModel, place: Change["_tag"]) =>
  model.problem?.place === place &&
  h.p.attr("role", "alert").class("m-0 text-xs text-destructive").children(model.problem.error);

const isAsked = (model: AssistantModel, change: Change) =>
  model.asked !== null && askId(model.asked) === askId(change);

/** The button that asks for a change. It is gone while `confirmView` shows. */
const askView = (h: H, model: AssistantModel, change: Change, label: string, about: string) =>
  !isAsked(model, change) &&
  h.button
    .ref(Ask.at(askId(change)))
    .attrs({
      type: "button",
      "aria-label": `${label} ${about}`,
      "data-variant": "danger",
      "data-size": "sm",
    })
    .disabled(model.isChanging)
    .on("click", Message.Asked({ change }))
    .class("ui-button")
    .children(label);

/** Once asked: what the change will do, and the two ways on. */
const confirmView = (
  h: H,
  model: AssistantModel,
  change: Change,
  words: Readonly<{ title: string; warning: string; confirm: string }>,
) =>
  isAsked(model, change) &&
  h.div
    .attrs({ role: "group", "aria-label": words.title })
    .class("grid gap-3 rounded-lg bg-destructive/10 p-3")
    .children(
      h.p.class("m-0 text-[0.8125rem] break-words").children(words.warning),
      problemView(h, model, change._tag),
      h.div
        .class("flex flex-wrap gap-2")
        .children(
          h.button
            .attrs({ type: "button", "data-variant": "destructive", "data-size": "sm" })
            .disabled(model.isChanging)
            .on("click", Message.Requested({ change }))
            .class("ui-button")
            .children(words.confirm),
          h.button
            .ref(Keep)
            .attrs({ type: "button", "data-size": "sm" })
            .disabled(model.isChanging)
            .on("click", Message.ClickedKeep())
            .class("ui-button")
            .children("Keep"),
        ),
    );

/** A text to copy, such as an address or a token. */
const copyView = (h: H, what: string, text: string) =>
  h.div.class("flex items-start gap-2").children(
    h.code
      .class(`${mono} min-w-0 flex-1 rounded-lg bg-background p-2 break-all select-all`)
      .children(text),
    h.button
      .attrs({ type: "button", "aria-label": `Copy ${what}`, "data-size": "sm" })
      .on("click", Message.ClickedCopy({ what, text }))
      .class("ui-button")
      .children("Copy"),
  );

const addressOf = (key: string) => `${location.origin}/a/${key}`;

// MEMORIES

const filtersView = (h: H, { filters }: AssistantModel, { memories }: Kept) => {
  const apps = [...new Set(memories.map(({ app }) => app))].toSorted();
  return h.div.class("grid grid-cols-2 gap-3 sm:flex sm:flex-wrap").children(
    h.label.class("ui-field col-span-2 sm:w-56").children(
      "Search",
      h.input
        .attrs({ type: "search", placeholder: "A word, a name, #12" })
        .value(filters.text)
        .on("input", ({ value }) => Message.ChangedFilter({ field: "text", value })),
    ),
    filterSelect(h, {
      label: "Show",
      value: filters.standing,
      options: [
        ["current", "Current"],
        ["replaced", "Replaced"],
        ["forgotten", "Forgotten"],
        ["", "Everything"],
      ],
      onChange: (value) => Message.ChangedFilter({ field: "standing", value }),
    }),
    filterSelect(h, {
      label: "Kind",
      value: filters.kind,
      options: [["", "Every kind"], ...KINDS.map((kind) => [kind, KIND_NAMES[kind]] as const)],
      onChange: (value) => Message.ChangedFilter({ field: "kind", value }),
    }),
    filterSelect(h, {
      label: "Kept by",
      value: filters.app,
      options: [["", "Every app"], ...apps.map((name) => [name, name] as const)],
      onChange: (value) => Message.ChangedFilter({ field: "app", value }),
    }),
  );
};

const memoryView = (h: H, model: AssistantModel, kept: Kept, memory: Memory) => {
  const state = standing(memory);
  const change = Change.DeleteMemory({ memory: memory.id });
  const pill = (text: string) => h.span.attr("data-tone", "plain").class("ui-pill").children(text);
  return h.li
    .key(String(memory.id))
    .class("ui-card grid gap-2")
    .children(
      h.div
        .class("flex min-h-control-sm items-start justify-between gap-3")
        .children(
          h.div
            .class("flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1")
            .children(
              h.span.class(`${mono} text-muted-foreground`).children(`#${memory.id}`),
              pill(KIND_NAMES[memory.kind]),
              state !== "current" &&
                pill(
                  memory.supersededBy === null
                    ? "Forgotten"
                    : `Replaced by #${memory.supersededBy}`,
                ),
              h.span.class(meta).children(`${memory.app}, ${when(memory.createdAt)}`),
            ),
          askView(h, model, change, "Delete", `memory #${memory.id}`),
        ),
      h.p
        .class(
          `m-0 max-w-prose text-sm leading-relaxed break-words whitespace-pre-line ${state === "current" ? "" : "text-muted-foreground"}`,
        )
        .children(memory.text),
      memory.open !== null &&
        h.p.class(`${meta} m-0 max-w-prose`).children(`Still open: ${memory.open}`),
      memory.sources.length > 0 &&
        h.ul
          .class("m-0 grid list-none gap-1 p-0")
          .children(
            memory.sources.map((address) => h.li.key(address).children(sourceView(h, address))),
          ),
      h.p
        .class(`${meta} m-0 max-w-prose break-words`)
        .children(`${memory.kind === "inquiry" ? "You asked" : "You said"}: “${memory.said}”`),
      confirmView(h, model, change, {
        title: `Delete memory #${memory.id}?`,
        warning: removal(memory, kept.memories),
        confirm: "Delete for good",
      }),
    );
};

/** An app wrote it, so only a web address becomes a link. */
const sourceView = (h: H, address: string) =>
  /^https?:\/\//i.test(address)
    ? h.a
        .attrs({ href: address, target: "_blank", rel: "noopener noreferrer" })
        .class("text-xs break-all text-primary")
        .children(address)
    : h.span.class(`${meta} break-all`).children(address);

const memoriesView = (h: H, model: AssistantModel, kept: Kept) => {
  if (kept.memories.length === 0) {
    return section(
      h,
      "Memories",
      nothing(h, "Nothing yet. An app keeps the first one when you tell it something."),
    );
  }
  const found = matching(kept.memories, model.filters);
  const total = plural(found.length, "memory", "memories");
  const isMore = found.length > model.shown;
  return section(
    h,
    "Memories",
    filtersView(h, model, kept),
    found.length === 0
      ? nothing(h, "No memory matches these filters.")
      : h.ul
          .class("m-0 grid list-none gap-2 p-0")
          .children(
            found.slice(0, model.shown).map((memory) => memoryView(h, model, kept, memory)),
          ),
    h.div.class("flex items-center gap-3").children(
      h.p
        .attr("role", "status")
        .class(`${meta} m-0`)
        .children(isMore ? `${model.shown} of ${total}` : total),
      isMore &&
        h.button
          .attrs({ type: "button", "data-size": "sm" })
          .on("click", Message.ClickedShowMore())
          .class("ui-button")
          .children("Show older ones"),
    ),
  );
};

// NOTES

const notesView = (h: H, model: AssistantModel, kept: Kept) => {
  const notes = model.notes ?? kept.notes;
  const isWritten = notes !== kept.notes;
  return section(
    h,
    "What you tell every app",
    h.div.class("ui-card grid gap-3").children(
      h.label
        .class("ui-field")
        .attr("data-changed", isWritten ? "" : undefined)
        .children(
          "Your notes",
          h.textarea
            .attrs({
              rows: "3",
              placeholder: "For example: answer in Spanish. This is for work: keep it short.",
            })
            .value(notes)
            .on("input", ({ value }) => Message.TypedNotes({ value })),
        ),
      problemView(h, model, "SetNotes"),
      isWritten &&
        h.button
          .attrs({ type: "button", "data-variant": "primary" })
          .disabled(model.isChanging)
          .on("click", Message.Requested({ change: Change.SetNotes({ notes }) }))
          .class("ui-button justify-self-start")
          .children("Save"),
    ),
  );
};

// APPS

const appView = (h: H, model: AssistantModel, { name, createdAt, lastReadAt }: App) => {
  const change = Change.ShutOut({ name });
  return h.li
    .key(name)
    .class("grid gap-1 border-t pt-3 first:border-t-0 first:pt-0")
    .children(
      h.div
        .class("flex min-h-control-sm items-center justify-between gap-3")
        .children(
          h.span.class(`${mono} min-w-0 break-all`).children(name),
          askView(h, model, change, "Revoke", name),
        ),
      h.p
        .class(`${meta} m-0`)
        .children(
          `Let in ${when(createdAt)}. ${lastReadAt === null ? "No read in the last 90 days." : `Last read ${when(lastReadAt)}.`}`,
        ),
      confirmView(h, model, change, {
        title: `Revoke ${name}?`,
        warning: `${name}'s token stops working at its next call. What it kept stays.`,
        confirm: "Revoke",
      }),
    );
};

const tokenView = (h: H, { token: made }: AssistantModel, { id, alias }: Assistant) =>
  made !== null &&
  h.div
    .attr("role", "status")
    .class("grid gap-3 rounded-lg bg-primary/10 p-3 text-[0.8125rem]")
    .children(
      h.p
        .class("m-0")
        .children(
          `The token for ${made.name}, for ${alias} alone. Copy it now: it is shown once and kept nowhere.`,
        ),
      copyView(h, "the token", made.token),
      h.p
        .class("m-0")
        .children(
          "Give the app this address, with the token as ",
          h.code.class(mono).children("Authorization: Bearer"),
          ":",
        ),
      copyView(h, "the address", addressOf(id)),
      h.button
        .attrs({ type: "button", "data-size": "sm" })
        .on("click", Message.ClickedDismissToken())
        .class("ui-button justify-self-start")
        .children("I have it"),
    );

const appsView = (h: H, model: AssistantModel, kept: Kept) => {
  const name = model.newApp.trim();
  return section(
    h,
    "Apps let in",
    h.div.class("ui-card grid gap-4").children(
      kept.apps.length === 0
        ? h.p.class(`${meta} m-0`).children("None. An app needs a token to read or keep anything.")
        : h.ul
            .class("m-0 grid list-none gap-3 p-0")
            .children(kept.apps.map((app) => appView(h, model, app))),
      tokenView(h, model, kept.assistant),
      h.form
        .class("grid gap-3 border-t pt-4")
        .on("submit", Message.Requested({ change: Change.LetIn({ name }) }))
        .children(
          h.label.class("ui-field").children(
            "Let in another",
            h.input
              .attrs({ placeholder: "claude-ai", autocomplete: "off", spellcheck: "false" })
              .value(model.newApp)
              .on("input", ({ value }) => Message.TypedApp({ value })),
          ),
          problemView(h, model, "LetIn"),
          h.button
            .attr("type", "submit")
            .disabled(model.isChanging || name === "")
            .class("ui-button justify-self-start")
            .children("Make a token"),
        ),
    ),
  );
};

// THE ASSISTANT ITSELF

const nameView = (h: H, model: AssistantModel, { id, alias }: Assistant) => {
  const written = model.alias ?? alias;
  const wanted = written.trim();
  const isWritten = wanted !== alias;
  return section(
    h,
    "Name and address",
    h.div.class("ui-card grid gap-4 text-[0.8125rem]").children(
      h.form
        .class("grid gap-3")
        .on("submit", Message.Requested({ change: Change.Rename({ alias: wanted }) }))
        .children(
          h.label
            .class("ui-field")
            .attr("data-changed", isWritten ? "" : undefined)
            .children(
              "Name",
              h.input
                .attrs({ autocomplete: "off", spellcheck: "false" })
                .value(written)
                .on("input", ({ value }) => Message.TypedAlias({ value })),
            ),
          problemView(h, model, "Rename"),
          isWritten && [
            h.p
              .class("m-0")
              .children(
                `Apps connected at /a/${alias} stop working when you rename it. Those at the permanent address carry on.`,
              ),
            h.button
              .attrs({ type: "submit", "data-variant": "primary" })
              .disabled(model.isChanging || wanted === "")
              .class("ui-button justify-self-start")
              .children("Rename"),
          ],
        ),
      h.div
        .class("grid gap-1.5")
        .children("Permanent address", copyView(h, "the permanent address", addressOf(id))),
      h.div
        .class("grid gap-1.5")
        .children("Address by name", copyView(h, "the address by name", addressOf(alias))),
      h.p.class(`${meta} m-0`).children("An app also needs its token."),
    ),
  );
};

const removeView = (h: H, model: AssistantModel, { assistant, memories, apps }: Kept) => {
  const change = Change.Remove();
  return h.div.class("grid gap-2").children(
    h.div.children(askView(h, model, change, "Delete assistant", assistant.alias)),
    confirmView(h, model, change, {
      title: `Delete ${assistant.alias}?`,
      warning: `This deletes ${plural(memories.length, "memory", "memories")} and your notes, and shuts out ${plural(apps.length, "app", "apps")}. It can't be undone here. The daily copies hold it for up to 90 days more.`,
      confirm: `Delete ${assistant.alias} for good`,
    }),
  );
};

const keptView = (h: H, model: AssistantModel, kept: Kept) =>
  h.div
    .class("grid grid-cols-1 items-start gap-6 lg:grid-cols-[minmax(0,1fr)_22rem]")
    .children(
      h.div
        .class("grid min-w-0 gap-6")
        .children(notesView(h, model, kept), memoriesView(h, model, kept)),
      h.div
        .class("grid min-w-0 gap-6")
        .children(
          appsView(h, model, kept),
          nameView(h, model, kept.assistant),
          removeView(h, model, kept),
        ),
    );

const contentView = (h: H, model: AssistantModel): View.Input<AssistantMessage> =>
  h.div
    .class("grid gap-6")
    .children(
      intro(
        h,
        "What your apps keep of you, in their words, with yours beside them to check.",
        model.isLoading,
        Message.ClickedReload(),
      ),
      model.error !== null && failure(h, "The assistant could not be read", model.error),
      model.isMissing &&
        nothing(h, "There is no assistant here. It may have been renamed or deleted."),
      model.kept !== null && keptView(h, model, model.kept),
    );

// COMPONENT

const AssistantDef = Html.component({
  name: "AssistantPage",
  props: Schema.Struct({ id: Schema.String }),
  model: AssistantModel,
  message: AssistantMessage,
  events: AssistantEvents,
  // History is written to disk, and the Model can hold a token.
  restore: false,
});

/** Reads the assistant again, by its id once known: its alias may just have changed. */
const reload = AssistantDef.update(($) => {
  const generation = $.model.generation + 1;
  return $.evolve({ generation, isLoading: true }).run(
    LoadAssistant.make({ generation, id: $.model.kept?.assistant.id ?? $.props.id }),
  );
});

export const AssistantPage = AssistantDef.make({
  init: ($) =>
    $.set({ ...fresh, generation: 0 }).run(LoadAssistant.make({ generation: 0, id: $.props.id })),
  onPropsChange: () => Message.ChangedId(),
  update: {
    ClickedOpenNavigation: ($) => $.emit(AssistantEvents.RequestedNavigation()),
    ClickedReload: ($) => $.combine(reload),
    // Another assistant starts afresh; another address of the same one changes nothing.
    ChangedId: ($) => {
      const shown = $.model.kept?.assistant;
      return shown !== undefined && [shown.id, shown.alias].includes($.props.id)
        ? $.model
        : $.combine(($) => $.set({ ...fresh, generation: $.model.generation }), reload);
    },
    GotKept: ($, { generation, kept }) =>
      generation === $.model.generation
        ? $.evolve({ kept, isMissing: kept === null, isLoading: false, error: null })
        : $.model,
    FailedLoad: ($, { generation, error }) =>
      generation === $.model.generation ? $.evolve({ isLoading: false, error }) : $.model,
    ChangedFilter: ($, { field, value }) => {
      const filters = { ...$.model.filters, [field]: value };
      return Schema.is(MemoryFilters)(filters) ? $.evolve({ filters, shown: PAGE }) : $.model;
    },
    ClickedShowMore: ($) => $.evolve({ shown: $.model.shown + PAGE }),
    Asked: ($, { change }) =>
      $.model.isChanging
        ? $.model
        : $.evolve({ asked: change, problem: null }).run(
            HtmlCommand.focus(Keep, () => Component.noop),
          ),
    ClickedKeep: ($) => {
      const { asked } = $.model;
      const kept = $.evolve({ asked: null, problem: null });
      return asked === null
        ? kept
        : kept.run(HtmlCommand.focus(Ask.at(askId(asked)), () => Component.noop));
    },
    TypedApp: ($, { value }) => $.evolve({ newApp: value, problem: null }),
    TypedAlias: ($, { value }) => $.evolve({ alias: value, problem: null }),
    TypedNotes: ($, { value }) => $.evolve({ notes: value, problem: null }),
    Requested: ($, { change }) => {
      const id = $.model.kept?.assistant.id;
      return id === undefined || $.model.isChanging
        ? $.model
        : $.evolve({ isChanging: true, problem: null }).run(MakeChange.make({ id, change }));
    },
    Changed: ($, { change, token }) => {
      const { kept } = $.model;
      const settled = { isChanging: false, asked: null, problem: null };
      const said = (title: string) => toast("assistant", "success", title);
      return Change.match(change, {
        DeleteMemory: ({ memory }) =>
          $.combine(
            ($) => $.evolve(settled).send(ToastProvider, said(`Deleted memory #${memory}`)),
            reload,
          ),
        ShutOut: ({ name }) =>
          $.combine(
            ($) =>
              // A token no longer good is not to be copied.
              $.evolve({
                ...settled,
                token: $.model.token?.name === name ? null : $.model.token,
              }).send(ToastProvider, said(`Revoked ${name}`)),
            reload,
          ),
        Remove: () =>
          $.evolve(settled)
            .send(ToastProvider, said(`Deleted ${kept?.assistant.alias ?? "the assistant"}`))
            .emit(AssistantEvents.ChangedAssistants())
            .run(Router.replace(HubRoute, HubRoute.Assistants()).pipe(Command.asNoop)),
        LetIn: ({ name }) =>
          $.combine(
            ($) =>
              $.evolve({
                ...settled,
                newApp: "",
                token: token === null ? null : { name, token },
              }),
            reload,
          ),
        // What was typed while it saved is still to be saved.
        SetNotes: ({ notes }) =>
          $.combine(
            ($) =>
              $.evolve({
                ...settled,
                kept: kept === null ? null : { ...kept, notes },
                notes: $.model.notes === notes ? null : $.model.notes,
              }).send(ToastProvider, said("Saved your notes")),
            reload,
          ),
        Rename: ({ alias }) =>
          $.evolve({
            ...settled,
            alias: null,
            kept: kept === null ? null : { ...kept, assistant: { ...kept.assistant, alias } },
          })
            .send(ToastProvider, said(`Renamed it to ${alias}`))
            .emit(AssistantEvents.ChangedAssistants())
            .run(
              Router.replace(HubRoute, HubRoute.Assistant({ params: { id: alias } }), {
                scroll: false,
              }).pipe(Command.asNoop),
            ),
      });
    },
    FailedChange: ($, { change, error }) =>
      $.evolve({ isChanging: false, problem: { place: change._tag, error } }),
    ClickedCopy: ($, { what, text }) => $.run(Copy.make({ what, text })),
    Copied: ($, { what }) =>
      $.evolve({}).send(ToastProvider, toast("copy", "success", `Copied ${what}`)),
    FailedCopy: ($, { what }) =>
      $.evolve({}).send(
        ToastProvider,
        toast(
          "copy",
          "error",
          `The browser didn't copy ${what}`,
          "Select it and copy it yourself.",
        ),
      ),
    ClickedDismissToken: ($) => $.evolve({ token: null }),
  },
  view: (h, model) =>
    Frame(h, {
      title: model.kept?.assistant.alias ?? "Assistant",
      onOpenNavigation: Message.ClickedOpenNavigation(),
      content: contentView(h, model),
    }),
}).pipe(
  Component.provide(
    Layer.mergeAll(LoadAssistant.layer, MakeChange.layer).pipe(Layer.provide(AdminClient.layer)),
  ),
);

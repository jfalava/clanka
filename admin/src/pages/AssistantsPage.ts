import { Frame } from "@jfalava/ui-effect-ui/frame";
import { Effect, Layer, Schema } from "effect";
import { Command, Component, Router, UiSchema } from "effect/ui";
import { Html } from "effect/ui/html";

import { Assistant } from "../api";
import { AdminClient, errorText } from "../client";
import { HubRoute } from "../routes";
import { failure, intro, meta, mono, nothing, when } from "./parts";

/** The user's assistants, which the root reads for its sidebar too, and a form to make another. */

const AssistantsMessage = UiSchema.TaggedEnum({
  ClickedOpenNavigation: {},
  ClickedReload: {},
  TypedAlias: { value: Schema.String },
  SubmittedAlias: {},
  Created: { assistant: Assistant },
  FailedCreate: { error: Schema.String },
});
type AssistantsMessage = typeof AssistantsMessage.Type;
const Message = AssistantsMessage;

const AssistantsEvents = UiSchema.TaggedEnum({ RequestedNavigation: {}, ChangedAssistants: {} });

const AssistantsProps = Schema.Struct({
  assistants: Schema.NullOr(Schema.Array(Assistant)),
  error: Schema.NullOr(Schema.String),
  isLoading: Schema.Boolean,
});

const AssistantsModel = Schema.Struct({
  alias: Schema.String,
  isCreating: Schema.Boolean,
  problem: Schema.NullOr(Schema.String),
});
type AssistantsModel = typeof AssistantsModel.Type;

class CreateAssistant extends Command.Service<CreateAssistant>()("admin/assistants/Create", {
  args: { alias: Schema.String },
  success: AssistantsMessage,
}) {
  static readonly layer = this.toLayer(
    Effect.gen(function* () {
      const client = yield* AdminClient;
      return ({ alias }) =>
        client.assistants.create({ payload: { alias } }).pipe(
          Effect.map((assistant) => Message.Created({ assistant })),
          Effect.catch((error) =>
            Effect.succeed(Message.FailedCreate({ error: errorText(error) })),
          ),
        );
    }),
  );
}

type H = Html.H<AssistantsMessage>;

const listView = (h: H, assistants: ReadonlyArray<Assistant>) =>
  assistants.length === 0
    ? nothing(
        h,
        "None yet. Make one, such as home or work. Each has its own memories, notes and apps, and none sees another's.",
      )
    : h.ul.class("m-0 grid list-none gap-2 p-0").children(
        assistants.map(({ id, alias, createdAt }) =>
          h.li.key(id).children(
            h.a
              .attr("href", HubRoute.Assistant.href({ params: { id: alias } }))
              .class("ui-card grid gap-0.5 text-inherit no-underline hover:bg-raised")
              .children(
                h.strong.class("text-sm font-semibold").children(alias),
                h.span.class(`${mono} break-all text-muted-foreground`).children(id),
                h.span.class(meta).children(`Made ${when(createdAt)}`),
              ),
          ),
        ),
      );

const createView = (h: H, model: AssistantsModel) =>
  h.form
    .class("ui-card grid content-start gap-3")
    .on("submit", Message.SubmittedAlias())
    .children(
      h.label
        .class("ui-field")
        .attr("data-invalid", model.problem === null ? undefined : "")
        .children(
          "New assistant",
          h.input
            .attrs({ name: "alias", placeholder: "work", autocomplete: "off", spellcheck: "false" })
            .value(model.alias)
            .on("input", ({ value }) => Message.TypedAlias({ value })),
        ),
      h.p
        .class(`${meta} m-0`)
        .children("Lowercase letters, digits and hyphens. You can change its name later."),
      model.problem !== null &&
        h.p.attr("role", "alert").class("m-0 text-xs text-destructive").children(model.problem),
      h.button
        .attrs({ type: "submit", "data-variant": "primary" })
        .disabled(model.isCreating || model.alias.trim() === "")
        .class("ui-button justify-self-start")
        .children(model.isCreating ? "Making it…" : "Make it"),
    );

export const AssistantsPage = Html.component({
  name: "AssistantsPage",
  props: AssistantsProps,
  model: AssistantsModel,
  message: AssistantsMessage,
  events: AssistantsEvents,
  restore: false,
})
  .make({
    init: () => ({ alias: "", isCreating: false, problem: null }),
    update: {
      ClickedOpenNavigation: ($) => $.emit(AssistantsEvents.RequestedNavigation()),
      ClickedReload: ($) => $.emit(AssistantsEvents.ChangedAssistants()),
      TypedAlias: ($, { value }) => $.evolve({ alias: value, problem: null }),
      SubmittedAlias: ($) => {
        const alias = $.model.alias.trim();
        return alias === "" || $.model.isCreating
          ? $.model
          : $.evolve({ isCreating: true, problem: null }).run(CreateAssistant.make({ alias }));
      },
      Created: ($, { assistant }) =>
        $.evolve({ alias: "", isCreating: false })
          .emit(AssistantsEvents.ChangedAssistants())
          .run(
            Router.push(HubRoute, HubRoute.Assistant({ params: { id: assistant.alias } })).pipe(
              Command.asNoop,
            ),
          ),
      FailedCreate: ($, { error }) => $.evolve({ isCreating: false, problem: error }),
    },
    view: (h, model) => {
      const { assistants, error, isLoading } = h.props;
      return Frame(h, {
        title: "Assistants",
        onOpenNavigation: Message.ClickedOpenNavigation(),
        content: h.div
          .class("grid gap-card")
          .children(
            intro(
              h,
              "What your AI apps remember of you. An app let in to an assistant reads all of that one and nothing of the others.",
              isLoading,
              Message.ClickedReload(),
            ),
            error !== null && failure(h, "Your assistants could not be read", error),
            assistants !== null &&
              h.div
                .class("grid items-start gap-card lg:grid-cols-[minmax(0,1fr)_20rem]")
                .children(listView(h, assistants), createView(h, model)),
          ),
      });
    },
  })
  .pipe(Component.provide(CreateAssistant.layer.pipe(Layer.provide(AdminClient.layer))));

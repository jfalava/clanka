// The memory page: what the user's AI apps keep of them, and which apps are let in.
import { Effect, Option, Result, Schema } from "effect";
import { FetchHttpClient } from "effect/http";
import { HttpApiClient } from "effect/http-api";
import { AsyncData, Command, Dom } from "foldkit";
import type { Update } from "foldkit";
import { defineMessageUnion } from "foldkit/message";
import { defineTaggedUnion } from "foldkit/schema";
import { modifyFields } from "foldkit/struct";

import { AdminApi, KINDS, Kept, errorText } from "./api";
import type { Memory } from "./api";
import { Theme, saveTheme } from "./theme";

// MODEL

export const KeptData = AsyncData.Schema(Kept, Schema.String);

export const Standing = Schema.Literals(["current", "replaced", "forgotten"]);
export type Standing = typeof Standing.Type;

/** An empty string asks for every one. */
export const Filters = Schema.Struct({
  standing: Schema.Union([Standing, Schema.Literal("")]),
  kind: Schema.Union([Schema.Literals(KINDS), Schema.Literal("")]),
  app: Schema.String,
  text: Schema.String,
});
export type Filters = typeof Filters.Type;

/** What can't be undone, asked of the user before it is done. */
export const Ask = defineTaggedUnion({
  Remove: { id: Schema.Int },
  ShutOut: { name: Schema.String },
});
export type Ask = typeof Ask.Type;

export const Model = Schema.Struct({
  /** Raised on every new request, so an older answer is dropped. */
  generation: Schema.Int,
  kept: KeptData.schema,
  filters: Filters,
  shown: Schema.Int,
  maybeAsk: Schema.Option(Ask),
  /** A change is on its way. */
  isChanging: Schema.Boolean,
  maybeProblem: Schema.Option(Schema.String),
  newApp: Schema.String,
  /** A token just made. It is kept nowhere else. */
  maybeToken: Schema.Option(Schema.Struct({ name: Schema.String, token: Schema.String })),
  isCopied: Schema.Boolean,
  theme: Theme,
});
export type Model = typeof Model.Type;

export const PAGE = 50;

export const standing = (memory: Memory): Standing => {
  if (memory.supersededBy !== null) {
    return "replaced";
  } else if (memory.forgottenAt !== null) {
    return "forgotten";
  } else {
    return "current";
  }
};

/** Without case or accents, so "camion" finds "camión". */
const plain = (text: string) => text.normalize("NFD").replaceAll(/\p{M}/gu, "").toLowerCase();

/** The memories the filters ask for, newest first. */
export const matching = (memories: Kept["memories"], filters: Filters): ReadonlyArray<Memory> => {
  const words = plain(filters.text).split(/\s+/u);
  return memories
    .filter((memory) => {
      const text = plain(
        [`#${memory.id}`, memory.text, memory.said, memory.open ?? "", ...memory.sources].join(" "),
      );
      return (
        (filters.standing === "" || filters.standing === standing(memory)) &&
        (filters.kind === "" || filters.kind === memory.kind) &&
        (filters.app === "" || filters.app === memory.app) &&
        words.every((word) => text.includes(word))
      );
    })
    .toReversed();
};

// MESSAGE

export const FilterField = Schema.Literals(["standing", "kind", "app", "text"]);

export const Message = defineMessageUnion({
  ClickedRefresh: {},
  ClickedTheme: { theme: Theme },
  CompletedSaveTheme: {},
  SucceededFetchKept: { generation: Schema.Int, kept: Kept },
  FailedFetchKept: { generation: Schema.Int, error: Schema.String },
  ChangedFilter: { field: FilterField, value: Schema.String },
  ClickedShowMore: {},
  ClickedAsk: { ask: Ask },
  ClickedKeep: {},
  ClickedConfirm: {},
  UpdatedNewApp: { value: Schema.String },
  SubmittedNewApp: {},
  SucceededRemove: {},
  SucceededShutOut: { name: Schema.String },
  SucceededLetIn: { name: Schema.String, token: Schema.String },
  FailedChange: { error: Schema.String },
  ClickedCopyToken: {},
  SucceededCopyToken: {},
  FailedCopyToken: {},
  ClickedDismissToken: {},
  CompletedFocusElement: {},
});
export type Message = typeof Message.Type;

// COMMAND

const client = HttpApiClient.make(AdminApi).pipe(Effect.provide(FetchHttpClient.layer));

const FetchKept = Command.define("FetchKept", {
  args: { generation: Schema.Int },
  messages: [Message.SucceededFetchKept, Message.FailedFetchKept],
  execute: ({ generation }) =>
    client.pipe(
      Effect.flatMap((api) => api.memory.kept()),
      Effect.map((kept) => Message.SucceededFetchKept({ generation, kept })),
      Effect.catch((error) =>
        Effect.succeed(Message.FailedFetchKept({ generation, error: errorText(error) })),
      ),
    ),
});

const failed = (error: unknown) =>
  Effect.succeed(Message.FailedChange({ error: errorText(error) }));

const Remove = Command.define("Remove", {
  args: { id: Schema.Int },
  messages: [Message.SucceededRemove, Message.FailedChange],
  execute: ({ id }) =>
    client.pipe(
      Effect.flatMap((api) => api.memory.remove({ params: { id } })),
      Effect.as(Message.SucceededRemove()),
      Effect.catch(failed),
    ),
});

const ShutOut = Command.define("ShutOut", {
  args: { name: Schema.String },
  messages: [Message.SucceededShutOut, Message.FailedChange],
  execute: ({ name }) =>
    client.pipe(
      Effect.flatMap((api) => api.memory.shutOut({ params: { name } })),
      Effect.as(Message.SucceededShutOut({ name })),
      Effect.catch(failed),
    ),
});

const LetIn = Command.define("LetIn", {
  args: { name: Schema.String },
  messages: [Message.SucceededLetIn, Message.FailedChange],
  execute: ({ name }) =>
    client.pipe(
      Effect.flatMap((api) => api.memory.letIn({ payload: { name } })),
      Effect.map(({ token }) => Message.SucceededLetIn({ name, token })),
      Effect.catch(failed),
    ),
});

const CopyToken = Command.define("CopyToken", {
  args: { token: Schema.String },
  messages: [Message.SucceededCopyToken, Message.FailedCopyToken],
  execute: ({ token }) =>
    Effect.tryPromise(() => navigator.clipboard.writeText(token)).pipe(
      Effect.as(Message.SucceededCopyToken()),
      Effect.orElseSucceed(() => Message.FailedCopyToken()),
    ),
});

const FocusElement = Command.define("FocusElement", {
  args: { id: Schema.String },
  messages: [Message.CompletedFocusElement],
  execute: ({ id }) =>
    Dom.focus(`#${id}`).pipe(Effect.ignore, Effect.as(Message.CompletedFocusElement())),
});

const SaveTheme = Command.define("SaveTheme", {
  args: { theme: Theme },
  messages: [Message.CompletedSaveTheme],
  execute: ({ theme }) => saveTheme(theme).pipe(Effect.as(Message.CompletedSaveTheme())),
});

// UPDATE

/** The buttons that ask for a change and that call it off: focus goes from one to the other. */
export const KEEP_ID = "keep";
export const askId = (ask: Ask) =>
  Ask.match(ask, { Remove: ({ id }) => `remove-${id}`, ShutOut: ({ name }) => `shut-out-${name}` });

const reload = (model: Model): Update.Return<Model, Message> => {
  const generation = model.generation + 1;
  return {
    model: modifyFields(model, {
      generation: () => generation,
      kept: (kept) => Option.getOrElse(AsyncData.revalidateOrLoad(kept), () => kept),
    }),
    commands: [FetchKept({ generation })],
  };
};

/** After a change went through: nothing is asked any more, and the page reads again. */
const changed = (model: Model) =>
  reload(
    modifyFields(model, {
      isChanging: () => false,
      maybeAsk: () => Option.none(),
      maybeProblem: () => Option.none(),
    }),
  );

const withFilter = (filters: Filters, field: typeof FilterField.Type, value: string): Filters => {
  const next = { ...filters, [field]: value };
  return Schema.is(Filters)(next) ? next : filters;
};

export const update = (model: Model, message: Message) =>
  Message.match<Update.Return<Model, Message>>(message, {
    ClickedRefresh: () => reload(model),

    ClickedTheme: ({ theme }) => ({
      model: modifyFields(model, { theme: () => theme }),
      commands: [SaveTheme({ theme })],
    }),

    CompletedSaveTheme: () => ({ model }),

    SucceededFetchKept: ({ generation, kept }) =>
      generation === model.generation
        ? {
            model: modifyFields(model, {
              kept: AsyncData.settle<Kept, string>(Result.succeed(kept)),
            }),
          }
        : { model },

    FailedFetchKept: ({ generation, error }) =>
      generation === model.generation
        ? {
            model: modifyFields(model, {
              kept: AsyncData.settle<Kept, string>(Result.fail(error)),
            }),
          }
        : { model },

    ChangedFilter: ({ field, value }) => ({
      model: modifyFields(model, {
        filters: (filters) => withFilter(filters, field, value),
        shown: () => PAGE,
      }),
    }),

    ClickedShowMore: () => ({ model: modifyFields(model, { shown: (shown) => shown + PAGE }) }),

    ClickedAsk: ({ ask }) =>
      model.isChanging
        ? { model }
        : {
            model: modifyFields(model, {
              maybeAsk: () => Option.some(ask),
              maybeProblem: () => Option.none(),
            }),
            commands: [FocusElement({ id: KEEP_ID })],
          },

    ClickedKeep: () => ({
      model: modifyFields(model, {
        maybeAsk: () => Option.none(),
        maybeProblem: () => Option.none(),
      }),
      commands: Option.match(model.maybeAsk, {
        onNone: () => [],
        onSome: (ask) => [FocusElement({ id: askId(ask) })],
      }),
    }),

    ClickedConfirm: () => {
      if (model.isChanging || Option.isNone(model.maybeAsk)) {
        return { model };
      }
      return {
        model: modifyFields(model, {
          isChanging: () => true,
          maybeProblem: () => Option.none(),
        }),
        commands: [
          Ask.match<Command.Command<Message>>(model.maybeAsk.value, {
            Remove: ({ id }) => Remove({ id }),
            ShutOut: ({ name }) => ShutOut({ name }),
          }),
        ],
      };
    },

    UpdatedNewApp: ({ value }) => ({
      model: modifyFields(model, {
        newApp: () => value,
        maybeProblem: () => Option.none(),
      }),
    }),

    SubmittedNewApp: () => {
      const name = model.newApp.trim();
      if (model.isChanging || name === "") {
        return { model };
      }
      return {
        model: modifyFields(model, {
          isChanging: () => true,
          maybeAsk: () => Option.none(),
          maybeProblem: () => Option.none(),
        }),
        commands: [LetIn({ name })],
      };
    },

    SucceededRemove: () => changed(model),

    SucceededShutOut: ({ name }) =>
      changed(
        modifyFields(model, {
          // A token no longer good is not to be copied.
          maybeToken: Option.filter((made) => made.name !== name),
        }),
      ),

    SucceededLetIn: ({ name, token }) =>
      changed(
        modifyFields(model, {
          newApp: () => "",
          maybeToken: () => Option.some({ name, token }),
          isCopied: () => false,
        }),
      ),

    FailedChange: ({ error }) => ({
      model: modifyFields(model, {
        isChanging: () => false,
        maybeProblem: () => Option.some(error),
      }),
    }),

    ClickedCopyToken: () => ({
      model,
      commands: Option.match(model.maybeToken, {
        onNone: () => [],
        onSome: ({ token }) => [CopyToken({ token })],
      }),
    }),

    SucceededCopyToken: () => ({ model: modifyFields(model, { isCopied: () => true }) }),

    FailedCopyToken: () => ({
      model: modifyFields(model, {
        maybeProblem: () =>
          Option.some("The browser didn't copy it. Select the token and copy it."),
      }),
    }),

    ClickedDismissToken: () => ({
      model: modifyFields(model, { maybeToken: () => Option.none(), isCopied: () => false }),
    }),

    CompletedFocusElement: () => ({ model }),
  });

// INIT

export const init = (theme: Theme): Update.Return<Model, Message> => ({
  model: {
    generation: 0,
    kept: KeptData.Loading(),
    filters: { standing: "current", kind: "", app: "", text: "" },
    shown: PAGE,
    maybeAsk: Option.none(),
    isChanging: false,
    maybeProblem: Option.none(),
    newApp: "",
    maybeToken: Option.none(),
    isCopied: false,
    theme,
  },
  commands: [FetchKept({ generation: 0 })],
});

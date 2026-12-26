import { Option } from "effect";
import { AsyncData } from "foldkit";
import type { Document, Html, HtmlBuilder } from "foldkit/html";

import { KINDS } from "./api";
import type { App, Kept, Memory } from "./api";
import { badge } from "./components/ui/badge";
import { button } from "./components/ui/button";
import { input } from "./components/ui/input";
import { nativeSelect, nativeSelectOption } from "./components/ui/native-select";
import { skeleton } from "./components/ui/skeleton";
import { Ask, KEEP_ID, Message, askId, matching, standing } from "./memory";
import type { Model } from "./memory";
import { count, failure, nothing, section, shell, when } from "./shell";

type Builder = HtmlBuilder<Message>;

const KIND_NAMES: Record<Memory["kind"], string> = {
  fact: "Fact",
  preference: "Preference",
  instruction: "Instruction",
  decision: "Decision",
  inquiry: "Looked up",
};

const plural = (value: number, one: string, many: string) =>
  `${count(value)} ${value === 1 ? one : many}`;

// ASKING FIRST

const problem = (model: Model, h: Builder): Html =>
  Option.match(model.maybeProblem, {
    onNone: () => h.empty,
    onSome: (error) => h.p([h.Role("alert"), h.Class("text-xs text-destructive")], [error]),
  });

const isAsked = (model: Model, ask: Ask) =>
  Option.exists(model.maybeAsk, (asked) => askId(asked) === askId(ask));

/** The button that asks for a change. Its place is empty while `confirming` shows. */
const askButton = (model: Model, ask: Ask, label: string, about: string, h: Builder): Html =>
  isAsked(model, ask)
    ? h.empty
    : button(
        {
          onClick: Message.ClickedAsk({ ask }),
          variant: "ghost",
          className: "-my-1 -mr-2 ml-auto text-muted-foreground hover:text-destructive",
          attributes: [h.Id(askId(ask)), h.AriaLabel(`${label} ${about}`)],
        },
        [label],
        h,
      );

/** Once asked: what the change will do, and the two ways on. */
const confirming = (
  model: Model,
  ask: Ask,
  words: Readonly<{ title: string; warning: string; confirm: string }>,
  h: Builder,
): Html => {
  if (!isAsked(model, ask)) {
    return h.empty;
  }
  return h.div(
    [
      h.Role("group"),
      h.AriaLabel(words.title),
      h.Class(
        "flex w-full flex-col gap-3 rounded-md border border-destructive/40 bg-destructive/5 p-3",
      ),
    ],
    [
      h.p([h.Class("text-sm")], [words.warning]),
      problem(model, h),
      h.div(
        [h.Class("flex gap-2")],
        [
          button(
            {
              onClick: Message.ClickedConfirm(),
              variant: "destructive",
              isDisabled: model.isChanging,
            },
            [words.confirm],
            h,
          ),
          button(
            {
              onClick: Message.ClickedKeep(),
              variant: "outline",
              isDisabled: model.isChanging,
              attributes: [h.Id(KEEP_ID)],
            },
            ["Keep"],
            h,
          ),
        ],
      ),
    ],
  );
};

// MEMORIES

const filters = (model: Model, kept: Kept, h: Builder): Html => {
  const select = (
    label: string,
    field: "standing" | "kind" | "app",
    options: ReadonlyArray<readonly [string, string]>,
  ) =>
    nativeSelect(
      {
        id: `filter-${field}`,
        label,
        value: model.filters[field],
        onChange: (value) => Message.ChangedFilter({ field, value }),
        options: options.map(([value, name]) => nativeSelectOption({ value, label: name }, h)),
        wrapperClass: "w-auto",
        className: "min-w-32",
      },
      h,
    );
  const apps = [...new Set(kept.memories.map(({ app }) => app))].toSorted();
  return h.div(
    [h.Class("flex flex-wrap items-end gap-3")],
    [
      input(
        {
          id: "filter-text",
          label: "Search",
          type: "search",
          placeholder: "A word, a name, #12",
          value: model.filters.text,
          onInput: (value) => Message.ChangedFilter({ field: "text", value }),
          wrapperClass: "w-full sm:w-56",
        },
        h,
      ),
      select("Show", "standing", [
        ["current", "Current"],
        ["replaced", "Replaced"],
        ["forgotten", "Forgotten"],
        ["", "Everything"],
      ]),
      select("Kind", "kind", [
        ["", "Every kind"],
        ...KINDS.map((kind) => [kind, KIND_NAMES[kind]] as const),
      ]),
      select("Kept by", "app", [["", "Every app"], ...apps.map((name) => [name, name] as const)]),
    ],
  );
};

/** What deleting a memory does to the ones it had replaced. */
const removal = (memory: Memory, kept: Kept): string => {
  const older = kept.memories.filter(({ supersededBy }) => supersededBy === memory.id);
  const gone = `No app sees #${memory.id} again, and this can't be undone here. The daily copies hold it for up to 90 days more.`;
  if (older.length === 0 || standing(memory) !== "current") {
    return gone;
  }
  return `${older.map(({ id, text }) => `This makes #${id}, which it replaced, current again: “${text}”`).join(" ")} Delete that one too if you want neither. ${gone}`;
};

const source = (address: string, h: Builder): Html =>
  h.keyed("a")(
    address,
    [
      h.Href(address),
      h.Target("_blank"),
      h.Rel("noopener noreferrer"),
      h.Class("break-all text-xs text-primary"),
    ],
    [address],
  );

const row = (model: Model, kept: Kept, memory: Memory, h: Builder): Html => {
  const state = standing(memory);
  const isFound = memory.kind === "inquiry";
  const ask = Ask.Remove({ id: memory.id });
  return h.keyed("li")(
    String(memory.id),
    [h.Class("flex flex-col gap-2 p-4")],
    [
      h.div(
        [h.Class("flex items-start gap-3")],
        [
          h.div(
            [h.Class("flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1")],
            [
              h.span([h.Class("font-mono text-xs text-muted-foreground")], [`#${memory.id}`]),
              badge({ variant: "outline" }, [KIND_NAMES[memory.kind]], h),
              h.span([h.Class("type-meta")], [`${memory.app}, ${when(memory.createdAt)}`]),
              state === "current"
                ? h.empty
                : badge(
                    { variant: "secondary" },
                    [
                      memory.supersededBy === null
                        ? "Forgotten"
                        : `Replaced by #${memory.supersededBy}`,
                    ],
                    h,
                  ),
            ],
          ),
          askButton(model, ask, "Delete", `memory #${memory.id}`, h),
        ],
      ),
      h.p(
        [
          h.Class(
            `reading-measure text-sm leading-relaxed break-words whitespace-pre-line ${state === "current" ? "" : "text-muted-foreground"}`,
          ),
        ],
        [memory.text],
      ),
      memory.open === null
        ? h.empty
        : h.p([h.Class("reading-measure type-meta")], [`Still open: ${memory.open}`]),
      memory.sources.length === 0
        ? h.empty
        : h.div(
            [h.Class("flex flex-col items-start gap-1")],
            memory.sources.map((address) => source(address, h)),
          ),
      h.p(
        [h.Class("reading-measure type-meta break-words")],
        [`${isFound ? "You asked" : "You said"}: “${memory.said}”`],
      ),
      confirming(
        model,
        ask,
        {
          title: `Delete memory #${memory.id}?`,
          warning: removal(memory, kept),
          confirm: "Delete for good",
        },
        h,
      ),
    ],
  );
};

const memories = (model: Model, kept: Kept, h: Builder): Html => {
  const found = matching(kept.memories, model.filters);
  return section(
    "What they keep",
    h.div(
      [h.Class("flex flex-col gap-4")],
      kept.memories.length === 0
        ? [nothing("Nothing yet. An app keeps the first memory when you tell it something.", h)]
        : [
            filters(model, kept, h),
            found.length === 0
              ? nothing("No memory matches these filters.", h)
              : h.ul(
                  [h.Class("divide-y divide-border rounded-lg border border-border")],
                  found.slice(0, model.shown).map((memory) => row(model, kept, memory, h)),
                ),
            h.div(
              [h.Class("flex items-center gap-3")],
              [
                h.p(
                  [h.Class("type-meta"), h.Role("status")],
                  [
                    found.length > model.shown
                      ? `${count(model.shown)} of ${plural(found.length, "memory", "memories")}`
                      : plural(found.length, "memory", "memories"),
                  ],
                ),
                found.length > model.shown
                  ? button(
                      { onClick: Message.ClickedShowMore(), variant: "outline" },
                      ["Show older ones"],
                      h,
                    )
                  : h.empty,
              ],
            ),
          ],
    ),
    h,
  );
};

// APPS

const app = (model: Model, { name, createdAt, lastReadAt }: App, h: Builder): Html => {
  const ask = Ask.ShutOut({ name });
  return h.keyed("li")(
    name,
    [h.Class("flex flex-col gap-1 p-3")],
    [
      h.div(
        [h.Class("flex min-h-5 items-center gap-3")],
        [
          h.span([h.Class("font-mono text-xs break-all")], [name]),
          askButton(model, ask, "Revoke", name, h),
        ],
      ),
      h.p([h.Class("type-meta")], [`Let in ${when(createdAt)}`]),
      h.p(
        [h.Class("type-meta")],
        [lastReadAt === null ? "No read in the last 90 days" : `Last read ${when(lastReadAt)}`],
      ),
      confirming(
        model,
        ask,
        {
          title: `Revoke ${name}?`,
          warning: `${name}'s token stops working at its next call. What it kept stays.`,
          confirm: "Revoke",
        },
        h,
      ),
    ],
  );
};

const newToken = (model: Model, h: Builder): Html =>
  Option.match(model.maybeToken, {
    onNone: () => h.empty,
    onSome: ({ name, token }) =>
      h.div(
        [
          h.Role("status"),
          h.Class("flex flex-col gap-3 rounded-lg border border-primary/40 bg-primary/5 p-3"),
        ],
        [
          h.p(
            [h.Class("text-sm")],
            [`The token for ${name}. Copy it now: it is shown once and kept nowhere.`],
          ),
          h.code(
            [
              h.Class(
                "rounded-md border border-border bg-background p-2 font-mono text-xs break-all select-all",
              ),
            ],
            [token],
          ),
          h.p(
            [h.Class("type-meta")],
            [
              "Give the app this address, with the token as ",
              h.code([h.Class("font-mono")], ["Authorization: Bearer"]),
              ":",
            ],
          ),
          h.code(
            [h.Class("font-mono text-xs break-all select-all")],
            [`${location.origin}/memory/mcp`],
          ),
          h.div(
            [h.Class("flex gap-2")],
            [
              button(
                { onClick: Message.ClickedCopyToken() },
                [model.isCopied ? "Copied" : "Copy token"],
                h,
              ),
              button(
                { onClick: Message.ClickedDismissToken(), variant: "outline" },
                ["I have it"],
                h,
              ),
            ],
          ),
        ],
      ),
  });

const apps = (model: Model, kept: Kept, h: Builder): Html =>
  section(
    "Apps let in",
    h.div(
      [h.Class("flex flex-col gap-4")],
      [
        kept.apps.length === 0
          ? nothing("None. An app needs a token to read or keep anything.", h)
          : h.ul(
              [h.Class("divide-y divide-border rounded-lg border border-border")],
              kept.apps.map((one) => app(model, one, h)),
            ),
        newToken(model, h),
        h.form(
          [h.Class("flex flex-col gap-2"), h.OnSubmit(Message.SubmittedNewApp())],
          [
            input(
              {
                id: "new-app",
                label: "Let in another",
                placeholder: "claude-ai",
                value: model.newApp,
                onInput: (value) => Message.UpdatedNewApp({ value }),
              },
              h,
            ),
            Option.isNone(model.maybeAsk) ? problem(model, h) : h.empty,
            button(
              {
                type: "submit",
                variant: "outline",
                isDisabled: model.isChanging || model.newApp.trim() === "",
                className: "self-start",
              },
              ["Make a token"],
              h,
            ),
          ],
        ),
      ],
    ),
    h,
  );

// VIEW

const loading = (h: Builder): Html =>
  h.div(
    [h.Class("flex flex-col gap-3"), h.AriaBusy(true)],
    [1, 2, 3].map((index) =>
      h.keyed("div")(String(index), [], [skeleton({ className: "h-28" }, [], h)]),
    ),
  );

const page = (model: Model, h: Builder): Html =>
  AsyncData.matchData(model.kept, {
    onEmpty: () => loading(h),
    onFailure: (error) => failure(error, Message.ClickedRefresh(), h),
    onData: (kept) =>
      h.div(
        [
          h.Class("grid grid-cols-1 items-start gap-8 lg:grid-cols-[minmax(0,1fr)_20rem]"),
          h.AriaBusy(AsyncData.isPending(model.kept)),
        ],
        [
          h.div([h.Class("lg:order-last")], [apps(model, kept, h)]),
          h.div([h.Class("min-w-0")], [memories(model, kept, h)]),
        ],
      ),
  });

export const view = (model: Model, h: Builder): Document => ({
  title: "Memory | clanka",
  body: shell(
    {
      page: "Memory",
      about:
        "What your AI apps keep of you, in their words, with yours beside them to check. Every app let in reads all of it.",
      theme: model.theme,
      isLoading: AsyncData.isPending(model.kept),
      onRefresh: Message.ClickedRefresh(),
      onTheme: (theme) => Message.ClickedTheme({ theme }),
    },
    [page(model, h)],
    h,
  ),
});

import AiBrain01Icon from "@hugeicons/core-free-icons/AiBrain01Icon";
import ChartHistogramIcon from "@hugeicons/core-free-icons/ChartHistogramIcon";
import GithubIcon from "@hugeicons/core-free-icons/GithubIcon";
import PaintBoardIcon from "@hugeicons/core-free-icons/PaintBoardIcon";
import UserMultipleIcon from "@hugeicons/core-free-icons/UserMultipleIcon";
import { Frame } from "@jfalava/ui-effect-ui/frame";
import * as Hotkeys from "@jfalava/ui-effect-ui/hotkeys";
import type { IconData } from "@jfalava/ui-effect-ui/icon";
import { SidebarMenu, ThemeModeSegments, themeModeLabels } from "@jfalava/ui-effect-ui/menu";
import {
  ThemeMode,
  applyThemeMode,
  saveRailCollapsed,
  saveThemeMode,
  systemThemeChanges,
} from "@jfalava/ui-effect-ui/preferences";
import { Sidebar, SidebarLabel } from "@jfalava/ui-effect-ui/sidebar";
import { Toasts } from "@jfalava/ui-effect-ui/toast";
import { Effect, Layer, Schema, Stream } from "effect";
import { Command, Component, Head, Router, Subscription, UiSchema } from "effect/ui";
import { Html } from "effect/ui/html";

import { Assistant } from "./api";
import { AdminClient, errorText } from "./client";
import { AssistantPage } from "./pages/AssistantPage";
import { AssistantsPage } from "./pages/AssistantsPage";
import { TelemetryPage } from "./pages/TelemetryPage";
import { HubRoute } from "./routes";

/**
 * The hub's root: the sidebar with the user's assistants, the colour mode, and beside them the
 * page for the route.
 */

const SOURCE_HREF = "https://github.com/jfalava/clanka";
const SIDEBAR_SHORTCUT = "Mod+B";
const Signature = Html.customElement({ tag: "jfa-signature" });

const AppMessage = UiSchema.TaggedEnum({
  ChangedRoute: { route: HubRoute },
  GotAssistants: { assistants: Schema.Array(Assistant) },
  FailedAssistants: { error: Schema.String },
  RequestedAssistants: {},
  ToggledRail: {},
  LeftRail: {},
  RequestedOpenDrawer: {},
  RequestedCloseDrawer: {},
  RequestedOpenAppearance: {},
  RequestedCloseAppearance: {},
  ChangedTheme: { mode: ThemeMode },
  ChangedSystemTheme: {},
});
type AppMessage = typeof AppMessage.Type;

const AppModel = Schema.Struct({
  route: HubRoute,
  /** Null until they were read once. */
  assistants: Schema.NullOr(Schema.Array(Assistant)),
  assistantsError: Schema.NullOr(Schema.String),
  isLoadingAssistants: Schema.Boolean,
  theme: ThemeMode,
  isRailCollapsed: Schema.Boolean,
  /** The sidebar was just collapsed under the pointer; it opens on hover again once left. */
  isRailSettling: Schema.Boolean,
  isDrawerOpen: Schema.Boolean,
  isAppearanceOpen: Schema.Boolean,
});
type AppModel = typeof AppModel.Type;

// COMMANDS

class LoadAssistants extends Command.Service<LoadAssistants>()("admin/app/LoadAssistants", {
  success: AppMessage,
}) {
  static readonly layer = this.toLayer(
    Effect.gen(function* () {
      const client = yield* AdminClient;
      return () =>
        client.assistants.list().pipe(
          Effect.map((assistants) => AppMessage.GotAssistants({ assistants })),
          Effect.catch((error) =>
            Effect.succeed(AppMessage.FailedAssistants({ error: errorText(error) })),
          ),
        );
    }),
  );
}

const SaveTheme = Command.make("SaveTheme", { args: { mode: ThemeMode } }, ({ mode }) =>
  Effect.sync(() => {
    saveThemeMode(mode);
    return Component.noop;
  }),
);

const RepaintSystemTheme = Command.make("RepaintSystemTheme", {}, () =>
  Effect.sync(() => {
    applyThemeMode("system");
    return Component.noop;
  }),
);

const SaveRail = Command.make(
  "SaveRail",
  { args: { isCollapsed: Schema.Boolean } },
  ({ isCollapsed }) =>
    Effect.sync(() => {
      saveRailCollapsed(isCollapsed);
      return Component.noop;
    }),
);

// VIEW

type H = Html.H<AppMessage>;

const isAt = (route: HubRoute, { id, alias }: Assistant) =>
  HubRoute.guards.Assistant(route) && (route.params.id === id || route.params.id === alias);

const titleOf = (route: HubRoute) =>
  HubRoute.match(route, {
    Telemetry: () => "Telemetry",
    Assistants: () => "Assistants",
    Assistant: ({ params }) => params.id,
    NotFound: () => "Not found",
  });

const sidebarView = (h: H, model: AppModel) => {
  const link = (href: string, label: string, icon: IconData, isCurrent: boolean) =>
    h.a
      .key(href)
      .attrs({ href, "aria-current": isCurrent ? "page" : undefined })
      .children(SidebarLabel(h, icon, label));
  return Sidebar(h, {
    brand: h.a
      .attrs({ href: HubRoute.Assistants.href(), "aria-label": "Clanka by JFA" })
      .children(
        h.span
          .class("font-bold tracking-tight text-primary")
          .children(
            h.span.class("uppercase").children("Clanka"),
            h.span.class("pl-0.5 text-xs tracking-tight").children("by JFA"),
          ),
      ),
    navLabel: "Pages",
    home: link(
      HubRoute.Telemetry.href(),
      "Telemetry",
      ChartHistogramIcon,
      HubRoute.guards.Telemetry(model.route),
    ),
    groups: [
      {
        label: "Assistants",
        items: [
          link(
            HubRoute.Assistants.href(),
            "All assistants",
            UserMultipleIcon,
            HubRoute.guards.Assistants(model.route),
          ),
          ...(model.assistants ?? []).map((assistant) =>
            link(
              HubRoute.Assistant.href({ params: { id: assistant.alias } }),
              assistant.alias,
              AiBrain01Icon,
              isAt(model.route, assistant),
            ),
          ),
        ],
      },
    ],
    footer: [
      h.a
        .attrs({ href: SOURCE_HREF, target: "_blank", rel: "noopener noreferrer" })
        .children(SidebarLabel(h, GithubIcon, "Source")),
      SidebarMenu(h, {
        open: model.isAppearanceOpen,
        icon: PaintBoardIcon,
        label: `Theme: ${themeModeLabels[model.theme]}`,
        onOpen: AppMessage.RequestedOpenAppearance(),
        onClose: () => AppMessage.RequestedCloseAppearance(),
        children: [
          ThemeModeSegments(h, {
            current: model.theme,
            onChange: (mode) => AppMessage.ChangedTheme({ mode }),
          }),
        ],
      }),
    ],
    isRailCollapsed: model.isRailCollapsed,
    isRailSettling: model.isRailSettling,
    toggleLabel: `${model.isRailCollapsed ? "Expand" : "Collapse"} sidebar (${Hotkeys.labelOf(SIDEBAR_SHORTCUT)})`,
    onToggleRail: AppMessage.ToggledRail(),
    onLeaveRail: AppMessage.LeftRail(),
    drawer: {
      open: model.isDrawerOpen,
      title: "Pages",
      closeLabel: "Close navigation",
      onOpen: AppMessage.RequestedOpenDrawer(),
      onClose: AppMessage.RequestedCloseDrawer(),
    },
  });
};

const onEmit = {
  RequestedNavigation: () => AppMessage.RequestedOpenDrawer(),
  ChangedAssistants: () => AppMessage.RequestedAssistants(),
};

const footerView = (h: H) =>
  h.footer.class("px-4 sm:px-6 lg:px-8").children(
    Signature(h).children(
      h.button.attrs({
        type: "button",
        "aria-label": "Animate Jorge Fernando Álava’s signature",
      }),
    ),
  );

const pageView = (h: H, model: AppModel) => {
  const { route } = model;
  if (HubRoute.guards.Telemetry(route)) {
    return TelemetryPage(h, {
      key: "telemetry",
      props: {},
      onEmit: { RequestedNavigation: onEmit.RequestedNavigation },
    });
  }
  if (HubRoute.guards.Assistants(route)) {
    return AssistantsPage(h, {
      key: "assistants",
      props: {
        assistants: model.assistants,
        error: model.assistantsError,
        isLoading: model.isLoadingAssistants,
      },
      onEmit,
    });
  }
  if (HubRoute.guards.Assistant(route)) {
    // One key for them all: a rename changes the address and must not empty the page.
    return AssistantPage(h, { key: "assistant", props: { id: route.params.id }, onEmit });
  }
  return Frame(h, {
    title: "Not found",
    onOpenNavigation: AppMessage.RequestedOpenDrawer(),
    content: h.p
      .class("m-0 text-sm")
      .children(
        "There is no such page. ",
        h.a.attr("href", HubRoute.Assistants.href()).children("Go to your assistants"),
        ".",
      ),
  });
};

export const App = Html.component({
  name: "Hub",
  props: Schema.Struct({ route: HubRoute, theme: ThemeMode, isRailCollapsed: Schema.Boolean }),
  model: AppModel,
  message: AppMessage,
})
  .make({
    init: ($) =>
      $.set({
        ...$.props,
        assistants: null,
        assistantsError: null,
        isLoadingAssistants: true,
        isRailSettling: false,
        isDrawerOpen: false,
        isAppearanceOpen: false,
      }).run(LoadAssistants.make({})),
    update: {
      // Picking a page in the phone's drawer puts the drawer away.
      ChangedRoute: ($, { route }) => $.evolve({ route, isDrawerOpen: false }),
      GotAssistants: ($, { assistants }) =>
        $.evolve({ assistants, assistantsError: null, isLoadingAssistants: false }),
      FailedAssistants: ($, { error }) =>
        $.evolve({ assistantsError: error, isLoadingAssistants: false }),
      RequestedAssistants: ($) =>
        $.evolve({ isLoadingAssistants: true }).run(LoadAssistants.make({})),
      ToggledRail: ($) => {
        const isCollapsed = !$.model.isRailCollapsed;
        return $.evolve({ isRailCollapsed: isCollapsed, isRailSettling: isCollapsed }).run(
          SaveRail.make({ isCollapsed }),
        );
      },
      LeftRail: ($) => $.evolve({ isRailSettling: false }),
      RequestedOpenDrawer: ($) => $.evolve({ isDrawerOpen: true }),
      RequestedCloseDrawer: ($) => $.evolve({ isDrawerOpen: false }),
      RequestedOpenAppearance: ($) => $.evolve({ isAppearanceOpen: true }),
      RequestedCloseAppearance: ($) => $.evolve({ isAppearanceOpen: false }),
      ChangedTheme: ($, { mode }) => $.evolve({ theme: mode }).run(SaveTheme.make({ mode })),
      ChangedSystemTheme: ($) => $.run(RepaintSystemTheme.make({})),
    },
    subscriptions: ({ model }) => [
      Router.subscription(HubRoute, model.route, (route) => AppMessage.ChangedRoute({ route })),
      model.theme === "system" &&
        Subscription.make("system-theme", model.theme, () =>
          systemThemeChanges.pipe(Stream.map(() => AppMessage.ChangedSystemTheme())),
        ),
      Subscription.make(
        "shortcuts",
        Hotkeys.stream<AppMessage>({
          bindings: [{ keys: SIDEBAR_SHORTCUT, mapEvent: () => AppMessage.ToggledRail() }],
        }),
      ),
    ],
    head: ({ model }) => [Head.title(`${titleOf(model.route)} | clanka`)],
    view: (h, model) =>
      Toasts(h, {
        label: "Notifications",
        closeLabel: "Close",
        children: h.div
          .class("min-h-dvh md:grid md:grid-cols-[auto_minmax(0,1fr)]")
          .children(
            sidebarView(h, model),
            h.div
              .class("flex min-h-dvh min-w-0 flex-col")
              .children(h.div.class("flex-1").children(pageView(h, model)), footerView(h)),
          ),
      }),
  })
  .pipe(Component.provide(LoadAssistants.layer.pipe(Layer.provide(AdminClient.layer))));

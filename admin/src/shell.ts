// What the console's two pages share: the header and the frame around their content.
import type { Html, HtmlBuilder } from "foldkit/html";
import { Monitor, Moon, RefreshCw, Sun } from "lucide";

import { button } from "./components/ui/button";
import { Empty } from "./components/ui/empty";
import { icon } from "./lib/icons";
import type { Theme } from "./theme";

export const count = (value: number) => value.toLocaleString("en-GB");
export const when = (at: number) =>
  new Date(at).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" });

const PAGES = [
  ["Telemetry", "/admin/"],
  ["Memory", "/admin/memory"],
] as const;
type Page = (typeof PAGES)[number][0];

const NEXT_THEME: Record<Theme, Theme> = { System: "Light", Light: "Dark", Dark: "System" };
const THEME_ICON = { System: Monitor, Light: Sun, Dark: Moon } as const;

type ShellConfig<M> = Readonly<{
  page: Page;
  about: string;
  theme: Theme;
  isLoading: boolean;
  onRefresh: M;
  onTheme: (theme: Theme) => M;
}>;

/** jfa.dev's SiteHeader: the brand and the pages, the app's actions, a divider, the theme. */
const header = <M>(config: ShellConfig<M>, h: HtmlBuilder<M>): Html =>
  h.header(
    [h.Class("site-header sticky top-0 z-30 shrink-0 border-b border-border bg-background")],
    [
      h.div(
        [h.Class("header-gutters flex min-h-11 items-center justify-between gap-4 sm:gap-6")],
        [
          h.div(
            [h.Class("flex min-w-0 items-baseline gap-3")],
            [
              h.span(
                [h.Class("shrink-0 text-sm font-bold tracking-tight text-primary")],
                [
                  "CLANKA",
                  h.span([h.Class("hidden pl-0.5 text-xs tracking-tight sm:inline")], ["by JFA"]),
                ],
              ),
              h.span([h.Class("text-xs text-muted-foreground/75"), h.AriaHidden(true)], ["/"]),
              h.nav(
                [h.Class("flex items-baseline gap-3"), h.AriaLabel("Pages")],
                PAGES.map(([name, path]) =>
                  h.keyed("a")(
                    name,
                    [
                      h.Href(path),
                      h.Class(
                        name === config.page
                          ? "text-xs font-medium text-foreground"
                          : "text-xs text-muted-foreground hover:text-foreground",
                      ),
                      ...(name === config.page ? [h.AriaCurrent("page")] : []),
                    ],
                    [name],
                  ),
                ),
              ),
            ],
          ),
          h.div(
            [h.Class("flex shrink-0 items-center gap-1")],
            [
              button(
                {
                  onClick: config.onRefresh,
                  variant: "ghost",
                  size: "lg",
                  isDisabled: config.isLoading,
                  className: "text-muted-foreground hover:text-foreground",
                  attributes: [h.AriaLabel("Refresh")],
                },
                [icon(h, RefreshCw, "size-4"), h.span([h.Class("hidden lg:inline")], ["Refresh"])],
                h,
              ),
              h.span([h.AriaHidden(true), h.Class("mx-1 h-4 w-px shrink-0 bg-border sm:mx-1.5")]),
              button(
                {
                  onClick: config.onTheme(NEXT_THEME[config.theme]),
                  variant: "ghost",
                  size: "lg",
                  className: "gap-1.5 px-2 text-muted-foreground hover:text-foreground",
                  attributes: [h.AriaLabel(`Theme: ${config.theme}`)],
                },
                [
                  icon(h, THEME_ICON[config.theme], "size-4"),
                  h.span([h.Class("hidden lg:inline")], [config.theme]),
                ],
                h,
              ),
            ],
          ),
        ],
      ),
    ],
  );

export const shell = <M>(
  config: ShellConfig<M>,
  content: ReadonlyArray<Html>,
  h: HtmlBuilder<M>,
): Html =>
  h.div(
    [h.Class("min-h-screen")],
    [
      header(config, h),
      h.main(
        [h.Class("app-frame page-gutters flex min-h-[calc(100vh-2.75rem)] flex-col gap-8 py-8")],
        [
          h.div(
            [h.Class("flex flex-col gap-2")],
            [
              h.h1([h.Class("type-section-title")], [config.page]),
              h.p([h.Class("type-meta reading-measure")], [config.about]),
            ],
          ),
          ...content,
        ],
      ),
    ],
  );

export const section = <M>(title: string, content: Html, h: HtmlBuilder<M>): Html =>
  h.section(
    [h.Class("flex flex-col gap-2")],
    [h.h2([h.Class("type-label text-muted-foreground")], [title]), content],
  );

export const nothing = <M>(text: string, h: HtmlBuilder<M>) =>
  h.p([h.Class("rounded-lg border border-dashed border-border p-4 type-meta")], [text]);

export const failure = <M>(error: string, onRetry: M, h: HtmlBuilder<M>): Html =>
  Empty(
    { className: "rounded-lg border border-dashed border-destructive/40" },
    [
      Empty.header(
        {},
        [
          Empty.title({ className: "text-destructive" }, ["The console could not load this"], h),
          Empty.description({}, [error], h),
        ],
        h,
      ),
      Empty.content({}, [button({ onClick: onRetry, variant: "outline" }, ["Retry"], h)], h),
    ],
    h,
  );

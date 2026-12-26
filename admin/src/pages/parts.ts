import Alert02Icon from "@hugeicons/core-free-icons/Alert02Icon";
import Refresh01Icon from "@hugeicons/core-free-icons/Refresh01Icon";
import { Icon } from "@jfalava/ui-effect-ui/icon";
import { Toast } from "@jfalava/ui-effect-ui/toast";
import type { View } from "effect/ui";
import type { Html } from "effect/ui/html";

/** What the hub's pages share. */

export const count = (value: number) => value.toLocaleString("en-GB");
export const plural = (value: number, one: string, many: string) =>
  `${count(value)} ${value === 1 ? one : many}`;
export const when = (at: number) =>
  new Date(at).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" });

export const meta = "text-xs leading-relaxed text-muted-foreground";
export const mono = "font-mono text-xs";

/** One toast; a later one with the same `id` replaces it. */
export const toast = (id: string, type: "success" | "error", title: string, description?: string) =>
  Toast.RequestedAdd({ toast: { id, type, title, description } });

export const section = <M>(h: Html.H<M>, title: string, ...content: Array<View.Input<M>>) =>
  h.section
    .class("grid min-w-0 content-start gap-2")
    .children(h.h2.class("m-0 text-sm font-semibold tracking-tight").children(title), ...content);

export const nothing = <M>(h: Html.H<M>, text: string) =>
  h.p.class("ui-card m-0 text-[0.8125rem] text-muted-foreground").children(text);

export const failure = <M>(h: Html.H<M>, title: string, error: string) =>
  h.div
    .attr("role", "alert")
    .class(
      "flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-destructive/10 px-3 py-2.5 text-[0.8125rem]",
    )
    .children(
      Icon(h, Alert02Icon, "size-5 shrink-0 text-destructive"),
      h.strong.class("font-semibold text-destructive").children(title),
      h.span.class("min-w-0").children(error),
    );

/** What a page is about, beside the button that reads it again. */
export const intro = <M>(h: Html.H<M>, about: string, isLoading: boolean, onReload: M) =>
  h.div.class("flex flex-wrap items-center gap-x-3 gap-y-2").children(
    h.p
      .class("m-0 min-w-56 flex-1 text-[0.8125rem] text-pretty text-muted-foreground")
      .children(about),
    h.button
      .attr("type", "button")
      .disabled(isLoading)
      .on("click", onReload)
      .class("ui-button")
      .children(
        Icon(h, Refresh01Icon, isLoading ? "size-4 animate-spin" : "size-4"),
        isLoading ? "Loading…" : "Reload",
      ),
  );

/** A captioned select for a filter. */
export const filterSelect = <M>(
  h: Html.H<M>,
  config: Readonly<{
    label: string;
    value: string;
    options: ReadonlyArray<readonly [value: string, name: string]>;
    onChange: (value: string) => M;
  }>,
) =>
  h.label.class("ui-field min-w-32").children(
    config.label,
    h.select
      .on("change", ({ value }) => config.onChange(value))
      .children(
        config.options.map(([value, name]) =>
          h.option
            .key(value)
            .attr("value", value)
            .selected(value === config.value)
            .children(name),
        ),
      ),
  );

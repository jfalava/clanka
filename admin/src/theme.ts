import { Effect, Match, Schema } from "effect";

export const Theme = Schema.Literals(["System", "Light", "Dark"]);
export type Theme = typeof Theme.Type;

const THEME_COOKIE = "jfa-theme";
const YEAR_SECONDS = 365 * 24 * 60 * 60;

/** The theme jfa.dev apps keep in the `jfa-theme` cookie; index.html painted it already. */
export const savedTheme = () =>
  Match.value(/(?:^|;\s*)jfa-theme=(light|dark|system)/.exec(document.cookie)?.[1]).pipe(
    Match.withReturnType<Theme>(),
    Match.when("light", () => "Light"),
    Match.when("dark", () => "Dark"),
    Match.orElse(() => "System"),
  );

/** jfa.dev's theme cookie and `.dark` class (common/src/preferences.ts, hooks/use-theme.tsx). */
export const applyTheme = (theme: Theme) => {
  const isDark =
    theme === "Dark" ||
    (theme === "System" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.classList.toggle("dark", isDark);
  document.documentElement.style.colorScheme = isDark ? "dark" : "light";
};

export const saveTheme = (theme: Theme) =>
  Effect.sync(() => {
    const secure = location.protocol === "https:" ? "; secure" : "";
    document.cookie = `${THEME_COOKIE}=${theme.toLowerCase()}; path=/; max-age=${YEAR_SECONDS}; samesite=lax${secure}`;
    applyTheme(theme);
  });

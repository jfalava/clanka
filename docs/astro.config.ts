import nimbus, { defineConfig as defineNimbusConfig } from "@cloudflare/nimbus-docs";
import { tableScroll } from "@cloudflare/nimbus-docs/markdown";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "astro/config";

const nimbusConfig = defineNimbusConfig({
  site: "https://clanka.jfa.dev",
  title: "CLANKA by JFA",
  description:
    "Long-term memory for AI: one memory your assistants share, or a life for a character to remember.",
  locale: "en",
  homeLabel: "Clanka",
  github: "https://github.com/jfalava/clanka",
  sidebar: {
    // One of src/lib/halves.ts at a time; DocsSwitcher.astro swaps them.
    scope: "section",
    // Folder indexes (e.g. cli/index.mdx) become a leading "Overview" leaf;
    // the group header is disclosure-only, not a duplicate nav entry.
    indexDisplay: "overview-leaf",
    overviewLabel: "Overview",
    items: [
      {
        label: "Assistants",
        items: ["assistant", "assistant/connect", "assistant/online", "assistant/checking"],
      },
      {
        label: "Role playing",
        items: [
          "getting-started",
          {
            label: "Souls",
            items: ["souls/creating-a-soul", "souls/writing-a-persona", "souls/traits"],
          },
          {
            label: "Lore",
            items: ["lore/writing-lore", "lore/reading", "lore/what-companions-add"],
          },
          {
            label: "Conversations",
            items: [
              "conversations/talking",
              "conversations/sleep",
              "conversations/dreams",
              "conversations/notation",
            ],
          },
          {
            label: "Memory",
            items: ["memory/how-memory-works", "memory/tuning-recall", "memory/repairing-memory"],
          },
          {
            label: "Plugins",
            items: ["plugins/hermes", "plugins/mcp"],
          },
        ],
      },
      {
        label: "Reference",
        items: [
          "install",
          "building",
          "configuration",
          {
            label: "App",
            items: [
              "app",
              "app/assistants",
              "app/companions",
              "app/lore",
              "app/tidy",
              "app/doctor",
              "app/toolbox",
              "app/settings",
              "app/updates",
            ],
          },
          {
            label: "CLI",
            // Long: closed until a page in it is open.
            collapsed: true,
            items: [
              "cli",
              "cli/init",
              "cli/soul",
              "cli/chat",
              "cli/mcp",
              "cli/access",
              "cli/hermes",
              "cli/memories",
              "cli/lore",
              "cli/recall",
              "cli/eval",
              "cli/doctor",
              "cli/tidy",
              "cli/diagnostics",
              "cli/list",
              "cli/export",
              "cli/import",
              "cli/embedding",
              "cli/upgrade",
              "cli/tics",
              "cli/rpc",
              "cli/host",
              "cli/debug",
            ],
          },
          "licenses",
        ],
      },
    ],
  },
  socialImage: "/og.jpg",
  socialImageAlt: "Clanka documentation preview",
});

export default defineConfig({
  base: "/",
  output: "static",
  // Tailwind v4 via its Vite plugin (the integration Astro recommends for
  // Tailwind v4 — replaces the PostCSS plugin, which doesn't build under
  // Astro 7's Vite 8 bundler).
  vite: {
    // Satteri is a build-time Markdown processor. Prefer its host-native
    // binding instead of the browser/WASI condition used by Cloudflare's
    // runtime bundle.
    resolve: { conditions: ["node", "import", "default"] },
    ssr: { external: ["satteri", "satteri-source-parser"] },
    plugins: [tailwindcss()],
  },
  // Hover-prefetch link targets so full-page navigations feel instant without
  // a client-side router.
  prefetch: {
    prefetchAll: true,
    defaultStrategy: "hover",
  },
  integrations: [
    nimbus(nimbusConfig, {
      // Authoring rules are opt-in by design — your repo, your taste. The
      // two below are the load-bearing pair: frontmatter has to validate
      // against the content schema for the page to render properly, and
      // broken internal links are 404s for your readers. Add the others
      // (heading hierarchy, code-block language, style, etc.) when you're
      // ready to enforce them — see `nimbus-docs lint --help`.
      rules: {
        "nimbus/frontmatter-shape": "error",
        "nimbus/internal-link": "error",
      },
      // Wrap wide tables so they scroll instead of overflowing the page
      // (styled by `.nb-table-scroll` in @jfalava/ui-astro's prose styles).
      markdown: {
        hastPlugins: [tableScroll()],
      },
    }),
  ],
});

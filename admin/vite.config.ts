import { themeModeScript } from "@jfalava/ui-effect-ui/preferences";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// The router mounts the hub at clanka.jfa.dev/telemetry and /assistants. Its files live under the
// first, with its API, since any name under the second could be an assistant's alias.
export default defineConfig({
  base: "/telemetry/",
  appType: "spa",
  build: {
    // ui-brand's small font subsets would otherwise go into the CSS, which the browser must read
    // whole before the first paint; as files only the used ones load.
    assetsInlineLimit: (file) => (file.endsWith(".woff2") ? false : undefined),
  },
  plugins: [
    tailwindcss(),
    {
      name: "clanka:first-paint",
      transformIndexHtml: () => [
        { tag: "script", children: themeModeScript(), injectTo: "head-prepend" },
      ],
    },
  ],
});

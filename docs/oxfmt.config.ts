import { defineConfig } from "oxfmt";

import { fmtBase, skippedDocs } from "../oxfmt.config.ts";

export default defineConfig({
  ...fmtBase,
  // `.astro` files format through the optional @astrojs/compiler-rs peer.
  astro: true,
  // `licenses:check` compares src/lib/licenses.ts byte for byte with what `licenses` writes.
  // .nimbus/ is written by the Nimbus build, which would undo any formatting.
  ignorePatterns: [
    "src/lib/licenses.ts",
    "*.md",
    ".nimbus/**",
    "dist/**",
    ".astro/**",
    // Already covered by *.md; named so the skipped docs stay out if that pattern narrows.
    ...skippedDocs,
  ],
});

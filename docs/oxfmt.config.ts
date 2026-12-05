import { defineConfig } from "oxfmt";

import { fmtBase, skippedDocs } from "../oxfmt.config.ts";

export default defineConfig({
  ...fmtBase,
  // Prettier formats src/ (see the format script). .nimbus/ is written by the Nimbus build,
  // which would undo any formatting.
  ignorePatterns: [
    "src/**",
    "*.astro",
    "**/*.astro",
    "*.mdx",
    "*.md",
    ".nimbus/**",
    "dist/**",
    ".astro/**",
    // Already covered by *.md; named so the skipped docs stay out if that pattern narrows.
    ...skippedDocs,
  ],
});

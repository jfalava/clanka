import { defineConfig } from "oxlint";

import { agentIgnores, base } from "../oxlint.config.ts";

// oxlint cannot parse .astro, .md or .mdx files; ESLint and nimbus-docs lint them.
export default defineConfig({
  ...base,
  ignorePatterns: [
    ...agentIgnores,
    "*.d.ts",
    "**/*.d.ts",
    "dist/**",
    ".astro/**",
    ".nimbus/**",
    "**/*.astro",
    "**/*.mdx",
    "**/*.md",
  ],
  globals: {
    Astro: "readonly",
    Fragment: "readonly",
  },
});

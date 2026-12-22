import { defineConfig } from "oxlint";

import { agentIgnores, base } from "../oxlint.config.ts";

// oxlint lints .astro frontmatter and scripts; it cannot parse .md or .mdx files, which
// nimbus-docs lints.
export default defineConfig({
  ...base,
  ignorePatterns: [
    ...agentIgnores,
    "*.d.ts",
    "**/*.d.ts",
    "dist/**",
    ".astro/**",
    ".nimbus/**",
    "**/*.mdx",
    "**/*.md",
  ],
  // .astro frontmatter runs on the server and its scripts in the browser.
  env: { ...base.env, browser: true },
  globals: {
    Astro: "readonly",
    Fragment: "readonly",
  },
});

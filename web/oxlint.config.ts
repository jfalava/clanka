import { defineConfig } from "oxlint";

import { effectWorkspaceConfig } from "../oxlint.config.ts";

export default defineConfig({
  ...effectWorkspaceConfig,
  overrides: [
    ...(effectWorkspaceConfig.overrides ?? []),
    // The theme script runs in the page before the app loads.
    { files: ["public/**/*.js"], env: { browser: true } },
  ],
});

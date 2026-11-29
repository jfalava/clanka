import { defineConfig } from "oxfmt";

import { workspaceFmt } from "../oxfmt.config.ts";

export default defineConfig({
  ...workspaceFmt,
  // dist/ is the committed build (dist:check compares it with what src/ builds), and
  // crates/cli/src/web/tests.rs compares test/fixtures/ byte for byte with what the server sends.
  ignorePatterns: ["dist/**", "test/fixtures/**"],
});

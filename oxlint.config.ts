import { recommended } from "@effect/tsgo/oxlint-presets";
import { defineConfig, type DummyRuleMap } from "oxlint";

// Agent-tool directories can appear anywhere; never lint them as source.
// Patterns resolve relative to each consuming config's directory.
export const agentIgnores = [
  ".agent/**",
  ".agents/**",
  ".amp/**",
  ".claude/**",
  ".codex/**",
  ".cursor/**",
  ".opencode/**",
];

const builtinRules: DummyRuleMap = {
  "typescript/no-explicit-any": "error",
  "typescript/no-unsafe-assignment": "error",
  "typescript/no-unsafe-call": "error",
  "typescript/no-unsafe-member-access": "error",
  "typescript/no-unsafe-return": "error",
  "typescript/no-implied-eval": "error",
  "no-unused-vars": [
    "error",
    {
      vars: "all",
      args: "after-used",
      caughtErrors: "all",
      ignoreRestSiblings: false,
      varsIgnorePattern: "^_",
      argsIgnorePattern: "^_",
      caughtErrorsIgnorePattern: "^_",
    },
  ],
  "no-debugger": "error",
  "no-eval": "error",
  "no-var": "error",
  "prefer-const": "error",
  eqeqeq: ["error", "always", { null: "ignore" }],
  "import/no-duplicates": "error",
  "import/no-cycle": "error",
  "import/no-self-import": "error",
};

// Shared base for every workspace config. Options-free because oxlint accepts
// `options.typeAware`/`typeCheck` only in the root config; workspaces spread this
// and pass `--type-aware --type-check` on the command line. Object spread, not
// oxlint `extends`, which drops env, globals and overrides from the parent.
export const base = defineConfig({
  plugins: [
    ...(recommended.plugins ?? []),
    "eslint",
    "typescript",
    "unicorn",
    "oxc",
    "import",
    "promise",
  ],
  categories: {
    correctness: "error",
  },
  env: {
    es2024: true,
  },
  rules: {
    ...recommended.rules,
    ...builtinRules,
  },
});

// Default config for the one-level-deep workspaces.
export const workspaceConfig = defineConfig({
  ...base,
  ignorePatterns: [...agentIgnores, "dist/**", "*.d.ts", "**/*.d.ts"],
});

export default defineConfig({
  ...base,
  options: {
    typeAware: true,
    typeCheck: true,
  },
});

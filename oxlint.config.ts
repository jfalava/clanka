import cloudflare from "@cloudflare/oxlint-config";
import { defineConfig } from "oxlint";
import type { DummyRule, DummyRuleMap, OxlintConfig } from "oxlint";

// @cloudflare/oxlint-config without its root-only options, which the default export adds.
const { options: presetOptions, ...preset } = cloudflare;

// The anti-slop rules the preset does not carry, published by @jfalava/ts-standard. Absolute
// paths, as the preset uses, resolve the same from every workspace config.
const antiSlop = new URL(import.meta.resolve("@jfalava/ts-standard/oxlint")).pathname;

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
  // Workers and scripts report through console.error; console.log stays out.
  "no-console": ["error", { allow: ["warn", "error", "info"] }],
};

const antiSlopRules: DummyRuleMap = {
  "anti-slop/no-module-mocking": "error",
  "anti-slop/require-safety-comment-for-type-assertion": "error",
};

// Preset rules left as this repo had them, or turned off for good.
const policyRules: DummyRuleMap = {
  // Off as before the preset; not widened yet.
  "typescript/no-non-null-assertion": "off",
  "typescript/no-unsafe-type-assertion": "off",
  // Taste: `T[]` and `Array<T>` are both fine.
  "typescript/array-type": "off",
  // Effect idioms: `import * as Schema`, Data.TaggedError classes checked with instanceof, and
  // generator callbacks declared next to their Effect.gen.
  "import/no-namespace": "off",
  "@nkzw/no-instanceof": "off",
  "unicorn/consistent-function-scoping": "off",
  "array-callback-return": "off",
  // Off with the `react` plugin below: oxlint's version reads only React's `htmlFor`.
  "jsx-a11y/label-has-associated-control": "off",
};

// @cloudflare/oxlint-config rules that fail today, with their finding counts.
// Off until each is fixed or kept off with a reason (its migrate-oxlint-config skill).
const pendingRules: DummyRuleMap = {};

const rules: DummyRuleMap = {
  ...preset.rules,
  ...builtinRules,
  ...antiSlopRules,
  ...policyRules,
  ...pendingRules,
};

// The preset relaxes these in test files; tests stay as strict as the rest of the code.
const testStrictRules = [
  "typescript/no-explicit-any",
  "typescript/no-non-null-assertion",
  "typescript/no-unsafe-argument",
  "typescript/no-unsafe-assignment",
  "typescript/no-unsafe-member-access",
  "typescript/only-throw-error",
].map((rule): [string, DummyRule] => [rule, rules[rule] ?? "off"]);

const plugins: NonNullable<OxlintConfig["plugins"]> = [
  ...(preset.plugins ?? []),
  "eslint",
  "typescript",
  "unicorn",
  "oxc",
  "import",
  "promise",
];

// Shared base for every workspace config: @cloudflare/oxlint-config, the anti-slop plugin and
// this repo's rules, which win where they overlap. Effect's own diagnostics run in typecheck
// and `--type-check` through the base tsconfig's `@effect/language-service` entry.
// Options-free because oxlint accepts `options` only in the root config; workspaces spread
// this and pass `--type-aware --type-check` on the command line. Object spread, not oxlint
// `extends`, which drops env, globals and overrides from the parent.
//
// The preset turns on oxlint's `react` plugin, hooks included. Its rules assume React (any
// `use(...)` call is a hook, so Effect's `Tag.use(...)` is reported) and no package here
// depends on React, so the base leaves it out.
export const base = defineConfig({
  ...preset,
  plugins: plugins.filter(
    (plugin, index) => plugin !== "react" && plugins.indexOf(plugin) === index,
  ),
  jsPlugins: [...(preset.jsPlugins ?? []), { name: "anti-slop", specifier: antiSlop }],
  categories: {
    correctness: "error",
  },
  env: {
    es2024: true,
  },
  overrides: [
    ...(preset.overrides ?? []),
    {
      files: [
        "**/*.{test,spec,integration,e2e}.{ts,tsx,mts,cts}",
        "**/__tests__/**/*.{ts,tsx,mts,cts}",
      ],
      rules: {
        ...Object.fromEntries(testStrictRules),
        // A correctness rule, so it ran in tests before the preset turned it off there.
        "typescript/unbound-method": "error",
      },
    },
  ],
  rules,
});

// Default config for the one-level-deep workspaces.
export const workspaceConfig = defineConfig({
  ...base,
  ignorePatterns: [...agentIgnores, "dist/**", "*.d.ts", "**/*.d.ts"],
});

export default defineConfig({
  ...base,
  options: {
    ...presetOptions,
    typeAware: true,
    typeCheck: true,
  },
});

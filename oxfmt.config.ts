import { defineConfig, type OxfmtConfig } from "oxfmt";

// Shared formatting options for the root, docs, and workspace configs.
export const fmtBase: OxfmtConfig = {
  printWidth: 100,
  tabWidth: 2,
  useTabs: false,
  endOfLine: "lf",
  semi: true,
  singleQuote: false,
  trailingComma: "all",
  insertFinalNewline: true,
  sortImports: true,
  sortPackageJson: true,
  sortTailwindcss: true,
};

// Workspace packages also sort package.json scripts, and leave built output alone.
export const workspaceFmt: OxfmtConfig = {
  ...fmtBase,
  sortPackageJson: { sortScripts: true },
  ignorePatterns: ["dist/**"],
};

// The root formats only its own files; each workspace formats itself with its own
// oxfmt.config.ts. The Rust workspace and the Hermes plugin keep their own tooling.
export default defineConfig({
  ...fmtBase,
  ignorePatterns: [
    "admin/**",
    "docs/**",
    "iac/**",
    "ingest/**",
    "router/**",
    "web/**",
    "crates/**",
    ".cargo/**",
    "Cargo.toml",
    "Cargo.lock",
    "deny.toml",
    "hermes/**",
    "skills/**",
    "target/**",
    // Vendored from upstream anti-slop; not ours to reformat.
    "tools/**",
    "node_modules/**",
    ".agents/**",
    ".amp/**",
    // machine-memory init owns the managed block in this file.
    "AGENTS.md",
  ],
});

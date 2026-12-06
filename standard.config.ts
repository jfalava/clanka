import { defineStandard } from "@jfalava/ts-standard";

// Where this repo differs from the TypeScript scripts and workflows standard; STANDARD.md lists
// every exception with its reason.
export default defineStandard({
  toolchains: { docs: "astro" },
  ci: {
    ignoreAdd: ["docs/AGENT.md", "LICENSES/**", "REUSE.toml"],
    filters: ["rust"],
    jobs: ["advisories", "rust", "windows", "app", "macos", "mac"],
    env: ["CARGO_TERM_COLOR"],
  },
  exceptions: [
    {
      rule: "scripts/check-runs-own-checks",
      where: "docs",
      script: "licenses:check",
      why: "Needs cargo and the network, which Workers Builds lacks.",
    },
    {
      rule: "workflows/release-check",
      where: ".github/workflows/release.yml",
      why: "release.yml is Rust only; cargo is its own task runner.",
    },
    {
      rule: "workflows/release-build",
      where: ".github/workflows/release.yml",
      why: "release.yml is Rust only; cargo is its own task runner.",
    },
    {
      rule: "workflows/ci-reference",
      where: ".github/workflows/ci.yml",
      why: "`on.push.branches` and `on.pull_request.branches` name only main and stable, so a push to a branch with an open pull request runs once.",
    },
  ],
});

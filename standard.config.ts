import { defineStandard } from "@jfalava/ts-standard";

// Where this repo differs from the TypeScript scripts and workflows standard; STANDARD.md lists
// every exception with its reason.
export default defineStandard({
  toolchains: { docs: "astro" },
  ci: {
    ignoreAdd: ["docs/AGENT.md", "LICENSES/**", "REUSE.toml"],
    filters: ["cli", "app"],
    jobs: ["cli", "macos", "mac", "app"],
    branches: ["main", "stable"],
  },
  release: { branch: "stable" },
  exceptions: [
    {
      rule: "scripts/check-runs-own-checks",
      where: "docs",
      script: "licenses:check",
      why: "Needs the network, and a check must not.",
    },
    {
      rule: "workflows/release-check",
      where: ".github/workflows/release.yml",
      why: "release.yml builds only the Blood CLI, with cli/blood.sh.",
    },
    {
      rule: "workflows/release-build",
      where: ".github/workflows/release.yml",
      why: "release.yml builds only the Blood CLI, with cli/blood.sh.",
    },
  ],
});

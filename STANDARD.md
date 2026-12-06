# Standard exceptions

Exceptions to [@jfalava/ts-standard](https://github.com/jfalava/ts-standard) declared in `standard.config.ts`.

| Rule | Where | Script | Why |
| --- | --- | --- | --- |
| `scripts/check-runs-own-checks` | `docs` | `licenses:check` | Needs cargo and the network, which Workers Builds lacks. |
| `workflows/release-check` | `.github/workflows/release.yml` | | release.yml is Rust only; cargo is its own task runner. |
| `workflows/release-build` | `.github/workflows/release.yml` | | release.yml is Rust only; cargo is its own task runner. |

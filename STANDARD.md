# Standard exceptions

Exceptions to [@jfalava/ts-standard](https://github.com/jfalava/ts-standard) declared in `standard.config.ts`.

| Rule | Where | Script | Why |
| --- | --- | --- | --- |
| `scripts/check-runs-own-checks` | `docs` | `licenses:check` | Needs cargo and the network, which Workers Builds lacks. |
| `workflows/release-check` | `.github/workflows/release.yml` | | release.yml builds only the Blood CLI, with cli/blood.sh. |
| `workflows/release-build` | `.github/workflows/release.yml` | | release.yml builds only the Blood CLI, with cli/blood.sh. |

# Standard exceptions

Exceptions to [@jfalava/ts-standard](https://github.com/jfalava/ts-standard) declared in `standard.config.ts`.

| Rule | Where | Script | Why |
| --- | --- | --- | --- |
| `scripts/check-runs-own-checks` | `docs` | `licenses:check` | Needs cargo and the network, which Workers Builds lacks. |
| `workflows/release-check` | `.github/workflows/release.yml` | | release.yml is Rust only; cargo is its own task runner. |
| `workflows/release-build` | `.github/workflows/release.yml` | | release.yml is Rust only; cargo is its own task runner. |
| `workflows/ci-reference` | `.github/workflows/ci.yml` | | `on.push.branches` and `on.pull_request.branches` name only main and stable, so a push to a branch with an open pull request runs once. |

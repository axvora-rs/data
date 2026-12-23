# Data repository instructions

- Purpose: database contracts/providers and typed, injection-resistant query contracts.
- Keep SQLx optional and database backends independently selectable.
- Preserve transaction boundaries, bounded queries, tenant scoping, and bound parameters.
- `axvora-query` consumes the published `axvora-tenancy` version; local ecosystem builds use a transient Cargo CLI patch, never a path in distributable manifests.
- Do not move provider policy or tenant authorization into a shared service locator.
- Run formatting, workspace check, strict clippy, tests, rustdoc, independent backend feature checks, and package dry runs.
- No production data, credentials, database migrations, or releases without authorization.

## Graph-first discovery

- Query `graphify-out/graph.json` (`graphify explain|path` from the ecosystem root) and `.harness/context/` before broad grep/read scans; verify every hit against source.
- Before trusting a graph, check freshness at the ecosystem root: `just graph-status`; rebuild stale graphs with `just graph-sync` (code-only, no LLM).
- Use `rtk <cmd>` (e.g. `rtk cargo test`, `rtk git status`) for verbose command output; check savings with `rtk gain`.
- If the same command fails twice with the same error, stop retrying it unchanged: diagnose, change approach, or report the blocker.

## Documentation

- Discovery entry point: [docs/index.md](docs/index.md) - routes architecture, reference, security, operations and implementation status.
- Update the affected document when behavior, configuration, public contracts or evidence change (documentation impact assessment).
- The ecosystem standard lives in the coordinator checkout at `docs/engineering/documentation-architecture.md`; this repository stays independently understandable.

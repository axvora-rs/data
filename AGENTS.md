# Data repository instructions

- Purpose: database contracts/providers and typed, injection-resistant query contracts.
- Keep SQLx optional and database backends independently selectable.
- Preserve transaction boundaries, bounded queries, tenant scoping, and bound parameters.
- `axvora-query` consumes the published `axvora-tenancy` version; local ecosystem builds use a transient Cargo CLI patch, never a path in distributable manifests.
- Do not move provider policy or tenant authorization into a shared service locator.
- Run formatting, workspace check, strict clippy, tests, rustdoc, independent backend feature checks, and package dry runs.
- No production data, credentials, database migrations, or releases without authorization.

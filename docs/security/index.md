# Security documentation

## Purpose and scope

This section covers the security posture of `data` (`axvora-db`,
`axvora-query`): assets, trust boundaries, STRIDE threats with implemented
controls, evidence, and residual risks. It does not cover deployment
infrastructure or the framework's own security policy.

## Authority

- Implementation threats and controls are owned by this repository's
  [threat model](threat-model.md), grounded in source and tests.
- Cross-repository security policy is owned by the coordinator documentation
  layer, which is not published; it is referenced by name, not by URL
  (DA-N9).
- The vulnerability reporting process is owned by
  [`SECURITY.md`](../../SECURITY.md) in this repository.

## Documents

- [threat-model.md](threat-model.md) - assets, trust boundaries, threats and
  controls per STRIDE, residual risks. Reviewed 2026-12-22.

## Related standards and policies

- Repository security policy: [`SECURITY.md`](../../SECURITY.md) - private
  reporting, supported versions, dependency exception register.
- Framework security policy (unreleased):
  [axvora SECURITY.md](https://github.com/axvora-rs/axvora/blob/master/SECURITY.md).
- Database architecture and constraints:
  [database documentation](../database/index.md), especially
  [architecture.md](../database/architecture.md).
- Capability status: [implementation-status.md](../implementation-status.md).

## Verification

- In-module and integration tests named in the threat model's evidence column,
  for example `rejects_unknown_fields_and_injection_attempts`,
  `tenant_compilation_forces_a_bound_tenant_predicate`,
  `an_archive_cannot_be_imported_as_another_tenant`,
  `config_debug_redacts_credentials`, and
  `cancellation_discards_migration_connection`.
- `crates/axvora-query/tests/debug_privacy.rs` and
  `crates/axvora-db/tests/portability.rs`.
- Live provider tests are `#[ignore]`d and require disposable databases; see
  [compatibility matrix](../database/compatibility-matrix.md).

## Known limitations

- Migration files are not signed; integrity relies on repository integrity.
- Live database conformance tests are not part of a plain `cargo test`.
- Encryption at rest is a deployment/provider concern and is not enforced here.

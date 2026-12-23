# Database architecture

AXVORA Data is optional infrastructure. `axvora-core` and the default `axvora` facade remain database-driver-free. Applications opt into `axvora/database`, then provider features such as `axvora/sqlite`.

## Current boundary

```text
Application composition root
  └─ ProviderRegistry ── DatabaseProvider ── DatabaseEngine
           │                    │                 └─ provider-native pool/API
           └─ DatabaseCatalog ── DatabaseConfig (URL redacted in Debug)
```

The registry is explicit and instance-scoped. It selects a registered provider from an explicit `driver` or a known URL scheme. Each provider declares its database family and capabilities; the live engine must report the same provider identity, family, and capabilities. A mismatched engine is closed before the registry returns an error. PostgreSQL and MySQL features use SQLx with Rustls/native roots and default to certificate identity verification; disabling TLS is explicit. `DatabaseEngine::native_handle` is an intentional downcast escape hatch, not a portable query API.

`DatabaseFamily` distinguishes relational, document, key-value, wide-column, analytical, and graph systems. Family-specific operations must live in family-specific interfaces. A document provider must not emulate SQL transactions, and capability absence must remain visible.

`DatabaseCatalog` validates named configurations and allows callers to apply a process-wide connection budget before opening pools. Providers own their own pools; do not wrap a provider pool in another pool.

## Host lifecycle

Service descriptors may declare named required or optional database dependencies. The host checks required names during build, then initializes only configured databases referenced by registered services before running any service hooks. Each engine passes a health check before startup continues. The host injects each service a private context containing only its declared handles, stops services in reverse dependency order, then shuts down pools. See [`multi-database.md`](multi-database.md).

## Not implemented yet

Portable SQL execution and row decoding, transaction-scoped repository/session interfaces, provider-neutral streaming, query telemetry, config profiles/reload, and non-relational family-specific operations remain future work. Forward SQLx file migrations and rollback are available behind an explicit feature and CLI action; see [`migrations.md`](migrations.md). Keep broader generic contracts out of the stable API until provider conformance experiments settle value, ownership, cancellation, and error semantics. Provider-neutral transaction begin/commit/rollback, provider-bound isolation selection, and savepoints are available with a transaction-bound native connection escape hatch; see [`transactions.md`](transactions.md).

## Architectural constraints

- Keep provider crates and drivers feature-gated. A minimal HTTP app must not compile them.
- Keep third-party ORM and driver types out of the common contracts.
- Keep credentials out of debug output, errors, health models, and exported diagnostics.
- Preserve native provider APIs through a typed adapter-specific feature.
- A transaction implementation must retain one physical connection from begin through commit/rollback.
- Never claim portability by rewriting SQL text or weakening a database's semantics.
- Use real integration tests before listing a server provider as verified.

See [ADR 0002 (unreleased, framework repository)](https://github.com/axvora-rs/axvora/blob/master/docs/adr/0002-database-provider-foundation.md) for the initial decision and evidence.

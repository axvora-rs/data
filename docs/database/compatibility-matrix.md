# Database compatibility matrix

Status is limited to checks actually run in this repository. “Planned” is not a support promise.

| Database/provider | Status | Server/version | Transactions | ORM/migrations | Async/pool/TLS | Platform/known limits |
|---|---|---|---|---|---|---|
| SQLite via SQLx 0.9.1 | Experimental; locally verified | File-backed SQLite database; embedded SQLite library version follows `libsqlite3-sys` 0.40.0 | Native commit/rollback, savepoint, connection-bound transactions, migration persistence/idempotency, rollback, and checksum drift tests pass | SQLx migration runner only; no ORM | Async API and SQLx pool; TLS N/A | Current build host only; no cross-platform matrix |
| PostgreSQL via SQLx 0.9.1 | Experimental; feature compile passed | Server/version not tested; environment-gated integration test exists but was not run | Native transaction/rollback test exists but was not run | None | Tokio async pool; TLS uses Rustls/native roots and defaults to identity verification | Current build host compile only; no server or platform matrix |
| MySQL via SQLx 0.9.1 | Experimental; feature compile passed | Server/version not tested; environment-gated integration test exists but was not run | InnoDB temporary-table rollback test exists but was not run | None | Tokio async pool; TLS uses Rustls/native roots and defaults to identity verification | Current build host compile only; no server or platform matrix |
| MariaDB via SQLx MySQL protocol | Experimental; not server-verified | MariaDB server/version not tested | Expected MySQL-protocol transaction semantics, not verified here | None | Same MySQL provider feature and TLS configuration | Requires MariaDB integration run before support claim |
| Microsoft SQL Server | Planned | Not tested | Unknown | Not tested | Not tested | Candidate driver review required |
| Oracle | Planned | Not tested | Unknown | Not tested | Not tested | Driver/client licensing and deployment requirements require review |
| CockroachDB / TiDB | Planned | Not tested | Unknown | Not tested | Not tested | Must test against server-specific behavior |
| DuckDB / Turso | Planned | Not tested | Unknown | Not tested | Not tested | Analytical/embedded semantics need dedicated capability contracts |
| MongoDB, Redis/Valkey, ClickHouse, Cassandra/ScyllaDB, Snowflake | Planned | Not tested | Unknown | Not tested | Not tested | Non-relational providers need family-specific APIs |

No database is production-ready. PostgreSQL/MySQL/MariaDB real-server tests have not run because no test URL, local server, Docker daemon, or Podman runtime is available in this environment. No external server versions, TLS handshake/certificate matrix, operating-system matrix, pool saturation, recovery, cancellation, migration locking, decimal/timezone behavior, or performance numbers have been verified.

Run the ignored external integration checks against dedicated disposable databases by setting `AXVORA_TEST_POSTGRES_URL`, `AXVORA_TEST_MYSQL_URL`, or `AXVORA_TEST_MARIADB_URL` and invoking the matching test with `cargo test -p axvora-db --features <provider> --test relational -- --ignored <test_name>`. The tests use temporary tables and disable TLS for the isolated test connection; production configuration should keep identity verification enabled.

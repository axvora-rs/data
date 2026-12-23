# Live provider test evidence (2026-12-22)

Scope: the ignored live database tests in `crates/axvora-db/tests/relational.rs`
of the `data` repository, run against disposable containers.

## Environment

- Host: macOS (darwin), Docker daemon + Docker Compose available.
- Toolchain: `rustc 1.100.1`, `cargo 1.100.1`.
- Containers (all named `axvora-live-*`, published on loopback only with
  Docker-assigned dynamic host ports; no existing containers or volumes reused):

| Container | Image | Server version |
|---|---|---|
| `axvora-live-postgres` | `postgres:17` | PostgreSQL 17.12 |
| `axvora-live-mysql` | `mysql:8` | MySQL 8.4.13 |
| `axvora-live-mariadb` | `mariadb:11` | MariaDB 11.8.10 |

All three used user/database `axvora_test`; passwords are omitted from this
record. Test connections used TLS disabled, as documented in
`docs/database/compatibility-matrix.md`.

## Commands (credentials redacted)

```sh
docker run -d --name axvora-live-postgres \
  -e POSTGRES_USER=axvora_test -e POSTGRES_PASSWORD='***' -e POSTGRES_DB=axvora_test \
  -p 127.0.0.1::5432 postgres:17

docker run -d --name axvora-live-mysql \
  -e MYSQL_ROOT_PASSWORD='***' -e MYSQL_DATABASE=axvora_test \
  -e MYSQL_USER=axvora_test -e MYSQL_PASSWORD='***' \
  -p 127.0.0.1::3306 mysql:8

docker run -d --name axvora-live-mariadb \
  -e MARIADB_ROOT_PASSWORD='***' -e MARIADB_DATABASE=axvora_test \
  -e MARIADB_USER=axvora_test -e MARIADB_PASSWORD='***' \
  -p 127.0.0.1::3306 mariadb:11
```

Assigned host ports: PostgreSQL `127.0.0.1:59641`, MySQL `127.0.0.1:59598`,
MariaDB `127.0.0.1:59344`.

```sh
# PostgreSQL (4 tests)
AXVORA_TEST_POSTGRES_URL='postgres://axvora_test:***@127.0.0.1:59641/axvora_test' \
  cargo test -p axvora-db --features postgres,migrations --test relational -- --ignored postgres

# MySQL (4 tests; skip the MariaDB scheme test matched by the "mysql" substring)
AXVORA_TEST_MYSQL_URL='mysql://axvora_test:***@127.0.0.1:59598/axvora_test' \
  cargo test -p axvora-db --features mysql,migrations --test relational \
  -- --ignored --skip mariadb_scheme_selects_mysql_protocol_provider mysql

# MariaDB (4 tests)
AXVORA_TEST_MARIADB_URL='mariadb://axvora_test:***@127.0.0.1:59344/axvora_test' \
  cargo test -p axvora-db --features mysql,migrations --test relational -- --ignored mariadb
```

## Results

| Provider | Tests | Result |
|---|---|---|
| PostgreSQL | `postgres_native_transaction_rolls_back`, `postgres_native_transaction_commits`, `postgres_connection_recovery`, `postgres_migrations_apply_and_rollback` | 4 passed, 0 failed |
| MySQL | `mysql_native_transaction_rolls_back`, `mysql_native_transaction_commits`, `mysql_connection_recovery`, `mysql_migrations_apply_and_rollback` | 4 passed, 0 failed |
| MariaDB | `mariadb_scheme_selects_mysql_protocol_provider`, `mariadb_native_transaction_rolls_back`, `mariadb_native_transaction_commits`, `mariadb_migrations_apply_and_rollback` | 4 passed, 0 failed |

All 12 ignored live tests pass; no product defect was found, so no source or
test change was needed.

### Note on the MySQL filter

The first MySQL invocation used the filter `mysql`, which also matches
`mariadb_scheme_selects_mysql_protocol_provider` (the name contains "mysql").
That test then used the default MariaDB URL `127.0.0.1:3307`, where nothing was
listening, and failed with
`DatabaseError("database provider operation failed (mysql: connect)")` after a
30 s connect timeout. This is a test-selection artifact, not a provider defect:
rerunning the MariaDB suite with `AXVORA_TEST_MARIADB_URL` set passes that same
test, and the MySQL suite passes 4/4 with `--skip mariadb_scheme_selects_mysql_protocol_provider`.

## Teardown

```sh
docker rm -f -v axvora-live-postgres axvora-live-mysql axvora-live-mariadb
```

Confirmed no `axvora-live-*` containers remain and their anonymous volumes were
removed by `rm -v`. The pulled images (`postgres:17`, `mysql:8`, `mariadb:11`)
are kept in the local image cache. One pre-existing dangling anonymous volume
(not referenced by any container) was left untouched rather than risk deleting
unrelated user data.

## Gaps

- TLS-enabled runs were not exercised (`AXVORA_TEST_MYSQL_TLS=required` and
  PostgreSQL TLS) because no test certificates were provisioned; only the
  documented TLS-disabled isolated test path was covered.
- No Redis live tests exist in this repository: `axvora-db` has no `redis`
  feature and `relational.rs` is the only file with `#[ignore]` live tests.
- SQLite tests are not ignored and are covered by the regular test suite.
- The `data` repository had pre-existing uncommitted changes before this run
  (`Cargo.lock`, `crates/axvora-db/Cargo.toml`, `crates/axvora-db/src/sqlite.rs`,
  `crates/axvora-query/src/lib.rs` plus untracked files); they were preserved and
  `git status` was unchanged by these runs.

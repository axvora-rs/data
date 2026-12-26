# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.3] - 2026-12-26

Engineering quality & release checkpoint. Patch-line candidate on top of published `0.2.2`.

### Added

- Typed transaction error classification (`Deadlock`, `SerializationFailure`,
  `LockWaitTimeout`, `CancellationRequested`, `PoolStateInconsistency`) with
  original driver causes preserved as `#[source]` and bounded retry signals
  via `DatabaseError::is_retryable`. Commit failures stay
  `CommitOutcomeUnknown` unless the driver proves non-application.

### Known limitations

- `cargo semver-checks` vs published `0.2.2` flags the new enum variants
  (`enum_variant_added`). Recorded in the Session 7 ledger; publication
  requires a maintainer SemVer decision.

## [0.2.2] - 2026-12-24

Foundation Consolidation & Developer Adoption. Packages remain `axvora-db`, `axvora-query`.

### Changed

- Coordinated workspace version bump to `0.2.2`.
- PostgreSQL pool isolation: SQLx `after_release` runs `DISCARD ALL` with `.persistent(false)` and clears the client statement cache.

## [0.0.1] - 2026-12-19

### Added

- Initial `0.0.1` release.
- Packages: `axvora-db`, `axvora-query`.
- Initial commit (`bf65c80`).

### Changed

- Pin first-party dependencies to 0.0.1 commits (`c432c2a`).
- Rename default branch from main to master (`83b798c`).
- Record first-party git sources in lockfiles (`439a6e0`).

## Published crates.io artifacts (no matching tag)

- `0.1.0` - published 2026-12-06.
- `0.2.0` - published 2026-12-16.

These artifacts predate the corrected version policy. No `v0.1.0` or `v0.2.0` tag exists in this repository, and they are preserved for transparency - never yanked or deleted without explicit maintainer authorization. Their archive `.cargo_vcs_info.json` commits do not exist in this history (see `release/historical-archives.json`).

[Unreleased]: https://github.com/axvora-rs/data/compare/v0.2.2...HEAD
[0.2.2]: https://github.com/axvora-rs/data/releases/tag/v0.2.2
[0.0.1]: https://github.com/axvora-rs/data/releases/tag/v0.0.1

# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Release target

- `0.2.1` - Stabilization & Hardening (supersedes the unpublished `0.0.2`).

### Added

- SQLite portability, recovery and DR drill (`ab3a816`)
- Tenant isolation in the query layer (`d956916`)
- Data residency controls (`81f13c9`)
- Storage portability adapters (`85dcf01`)
- Live provider test evidence (`05703a7`)

### Changed

- Workspace dependency lockfile refresh (`3f70f17`)
- Coordinated workspace version bump to `0.0.2` (superseded by the `0.2.1` stabilization release) (`71e24a5`)
- Version policy: `0.0.1 -> 0.0.2 -> 0.2.1` is authoritative; the crates.io `0.1.0`/`0.2.0` artifacts are premature and preserved, never yanked.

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

[Unreleased]: https://github.com/axvora-rs/data/compare/v0.0.1...HEAD
[0.0.1]: https://github.com/axvora-rs/data/releases/tag/v0.0.1

<div align="center">

# AXVORA Data

**Database contracts, SQLx provider adapters, and typed query contracts.**

[![crates.io](https://img.shields.io/crates/v/axvora-db?style=flat-square)](https://crates.io/crates/axvora-db)
[![docs.rs](https://img.shields.io/docsrs/axvora-db?style=flat-square)](https://docs.rs/axvora-db)
[![License](https://img.shields.io/badge/License-Apache%202.0-2563eb?style=flat-square)](LICENSE)
[![MSRV](https://img.shields.io/badge/MSRV-1.94-d97706?style=flat-square)](Cargo.toml)

[Framework](https://github.com/axvora-rs/axvora) · [Examples](https://github.com/axvora-rs/integration) · [Implementation status](https://github.com/axvora-rs/axvora/blob/master/docs/implementation-status.md) · [Database docs](docs/database/)

</div>

---

Database contracts, SQLx provider adapters, and typed query contracts. The workspace contains `axvora-db` and `axvora-query`; provider features remain opt-in.

## Install (pin 0.2.1 explicitly)

```toml
[dependencies]
axvora-db = "0.2.1"       # providers: sqlite, postgres, mysql (opt-in features)
axvora-query = "0.2.1"    # typed, injection-resistant filtering/sorting/pagination
```

Requires Rust 1.94 or newer. Pre-1.0: APIs may change between minor releases.
The authoritative ecosystem line is `0.2.1`; pin it explicitly — a bare
`cargo add` resolves the historical `0.2.0` artifact, a premature release kept
only for transparency. Until `0.2.1` is published (publication requires
separate authorization), pin the Git revision. This checkout's history carries
the local `v0.0.1` tag; see [CHANGELOG.md](CHANGELOG.md) and the
[version policy](https://github.com/axvora-rs/axvora/blob/master/docs/version-policy.md)
(branch `master`, unreleased).

`axvora-query` depends on the published `axvora-tenancy` crate through a semver requirement. In the local ecosystem checkout, the coordinator supplies a temporary Cargo `patch.crates-io` override to the sibling identity source; no local path is stored in this repository or package metadata. A fresh standalone clone resolves the public version from crates.io.

## Verification

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo check --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo doc --workspace --no-deps
cargo package --workspace --allow-dirty
```

## Support & community

- Questions and ideas: [GitHub Discussions on axvora](https://github.com/axvora-rs/axvora/discussions)
- Bugs and docs fixes: reporting guidance in the [axvora repository](https://github.com/axvora-rs/axvora/blob/master/CONTRIBUTING.md#reporting-bugs); please check the repository-local `AGENTS.md` and the [contribution guide](https://github.com/axvora-rs/axvora/blob/master/CONTRIBUTING.md) first.
- Security issues: follow the [security policy](https://github.com/axvora-rs/axvora/blob/master/SECURITY.md); do not open a public issue with exploit details.

## License

Apache-2.0. See [LICENSE](LICENSE).

## Release notes

See [CHANGELOG.md](CHANGELOG.md) for version changes.

# AXVORA Data

Database contracts, SQLx provider adapters, and typed query contracts. The workspace contains `axvora-db` and `axvora-query`; provider features remain opt-in.

`axvora-query` depends on `axvora-tenancy` through a semver requirement. That package is not published yet. In the local ecosystem checkout, the coordinator supplies a temporary Cargo `patch.crates-io` override to the sibling identity source; no local path is stored in this repository or package metadata. A fresh standalone clone resolves the public version after its authorized release.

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

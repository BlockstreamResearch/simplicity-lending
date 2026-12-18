---
description: The toolchain this repository is built and tested with.
---

# Versions

These are the versions the repository is built and tested with. [Build](./build.md) is where they are installed.

| Tool | Version |
| --- | --- |
| Rust | 1.91.0 or newer. CI also builds with stable. The backend Docker images use `rust:1.96`. The workspace edition is 2024. |
| Simplex | [0.4.0](https://github.com/BlockstreamResearch/smplx/releases/tag/v0.4.0) of [smplx](https://github.com/BlockstreamResearch/smplx). The same version is the `smplx-std` dependency, the `simplex-version` default of `.github/actions/build-contracts` and `SIMPLEX_VERSION` in `deployment/Dockerfile.backend`. |
| git | 2.49 or newer, for `simplex install`. The git that comes with macOS can be older. |
| sqlx-cli | 0.8.0, with the `rustls` and `postgres` features and the default features turned off. |
| Node.js | 20.19.0 or newer, for the web app and this site. |
| pnpm | 10, for the web app. pnpm 11 and newer stop its `pnpm install` with `ERR_PNPM_IGNORED_BUILDS`. This site pins 12.8.1. |
| wasm-pack | Any recent version, to build LWK for the web app. The build also needs `rustup` and a `clang` that targets WebAssembly. On macOS that is `brew install llvm`. |
| PostgreSQL | 16 in both compose files and in CI. The indexer runs on 14 or newer. |
| nginx | 1.27, in the root compose file and in the web image. |

Simplex is the compiler and test runner for the SimplicityHL sources in `crates/contracts/simf/`. It is a separate install from the Rust toolchain. [Simplicity](../simplicity.md) explains what those sources are.

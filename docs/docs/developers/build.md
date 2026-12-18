---
description: How to generate the contract artifacts and build the Rust workspace, the web app, and this site.
---

# Build

Install the toolchain from [Versions](./versions.md) first. The contract artifacts are generated before the Rust workspace will compile, because `lending-contracts` includes them and a part of them, `src/artifacts/simf`, is gitignored.

## Contracts

Simplex is installed with the installer from the Simplicity site, then pinned to the version in [Versions](./versions.md):

```bash
curl -fsSL https://smplx.simplicity-lang.org | bash
~/.simplex/bin/simplexup --install 0.4.0
```

The installer adds `~/.simplex/bin` to `PATH` in your shell profile, so `simplex` is found in a new terminal. If `XDG_CONFIG_HOME` is set, the installer uses `$XDG_CONFIG_HOME/.simplex/bin` instead.

From `crates/contracts`:

```bash
simplex install
simplex build
simplex test
```

`simplex install` downloads the SimplicityHL library the contracts import. `simplex build` writes `src/artifacts/` from the `.simf` sources. `simplex test` runs the contract tests, and `simplex test --no-simplex` runs the plain Rust tests. CI runs both.

## Rust workspace

From the repository root, with the artifacts already generated:

```bash
SQLX_OFFLINE=true cargo check --workspace --locked
SQLX_OFFLINE=true cargo clippy --workspace --all-targets --all-features -- -D warnings
```

`SQLX_OFFLINE=true` uses the checked-in `.sqlx` metadata, so these checks do not need a running database. The indexer and session tests do. They are described in [Run locally](./local-setup.md).

The workspace members under `crates/` are the contracts, the session library that builds protocol transactions, the `lending-cli` binary, the indexer, and the harvester. The indexer binary is `simplicity-lending-indexer`. The harvester binary is `lending-harvester`, and it moves protocol fees into the [fee collector](../contracts/fee-collector.md).

## Web app

The app uses [LWK](https://github.com/Blockstream/lwk) from the `lwk` submodule, compiled to WebAssembly. Build it first, from the repository root:

```bash
git submodule update --init lwk
web/scripts/build-lwk.sh
```

Then, from `web/`:

```bash
pnpm install
pnpm build
```

`pnpm build` typechecks the app and produces the Vite bundle. Running it against a local API is covered in [Run locally](./local-setup.md).

When a pull changes the LWK commit, `pnpm dev` and `pnpm build` stop with an error. Update the submodule again and run `pnpm lwk:build` from `web/`. It rebuilds LWK and reinstalls it into the app.

## This site

From `docs/`:

```bash
pnpm install
pnpm build
```

`pnpm start` serves the site while you edit it.

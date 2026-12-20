# lending-contracts

The [SimplicityHL contracts](simf/) and [Rust wrappers](src/programs/) implement lending, asset issuance, authorization, repayment vaults and fee collection.

## Install Simplex

Use Rust 1.91 or later and install [Simplex](https://github.com/BlockstreamResearch/smplx) 0.4.0 to match [CI](../../.github/actions/build-contracts/action.yml).

```bash
curl -fsSL https://smplx.simplicity-lang.org | bash
export PATH="${XDG_CONFIG_HOME:-$HOME}/.simplex/bin:$PATH"
simplexup --install 0.4.0
```

## Build

From the repository root, generate the artifacts before building the Rust workspace. The files in `src/artifacts/simf/` are excluded from Git.

```bash
cd crates/contracts
simplex install
simplex build
```

## Tests

Run both the contract tests and the plain Rust tests from `crates/contracts/`.

```bash
simplex test --test-threads 4
simplex test --no-simplex --test-threads 4
```

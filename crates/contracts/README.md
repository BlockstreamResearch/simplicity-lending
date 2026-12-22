# lending-contracts

SimplicityHL contracts and covenant logic for the Simplicity Lending protocol.

## Installation

To use the `lending-contracts` crate, the [`simplex`](https://github.com/BlockstreamResearch/smplx) development framework must be installed:

```bash
curl -L https://smplx.simplicity-lang.org | bash
export PATH="${XDG_CONFIG_HOME:-$HOME}/.simplex/bin:$PATH"
simplexup --install 0.4.0
```

## Setup

To build the contracts and update artifacts use the following commands:

```bash
cd crates/contracts
simplex install
simplex build
```

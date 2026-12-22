# Simplicity lending protocol

A pure SimplicityHL implementation of a peer-to-peer lending protocol.

## High-level mechanics

Borrowers create "borrowing offers" with a specified _collateral amount_, _expiry block height_, and _interest rate_. They also specify the _amount of principal_ they are willing to receive for the pledged collateral.

The Borrower can cancel the initial offer before it is accepted.

If a Lender is satisfied with such conditions, they fund the offer, creating a lending contract. The Borrower claims the principal in a separate transaction.

While the loan is active, the Borrower can repay the principal amount with interest and take their collateral back.

Once the expiry height is reached, the Lender can liquidate the position and claim the remaining collateral if any debt is still outstanding.

Repayments can also be partial: they unlock a proportional part of the collateral. Any protocol fee goes to a separate vault. The Lender's share is held in a lender vault until the Lender withdraws it. Liquidation burns the Lender NFT that controls this vault, so when a partially repaid loan is liquidated, the Lender has to empty the vault in the same transaction, otherwise the repaid funds stay locked forever.

## Repository structure

- **crates/** — Rust workspace, including:
  - **Contracts** — Simplicity contracts and covenant logic for the lending protocol.
  - **Indexer** — backend service that indexes offers and exposes an API for the web app.
  - **Session** — Rust library for building borrower and lender transactions.
  - **Harvester** — collects and withdraws protocol fees.
- **web/** — demo frontend (React/TypeScript) for borrowers and lenders.

## How to use

[Build the contracts](crates/contracts/README.md) before building the indexer locally or with the root Docker Compose file.

### Through Docker

From repo root:

1. Create the environment file (in the root):
   ```bash
   cp .env.example .env
   ```
2. Start the services:
   ```bash
   docker compose up --build
   ```


### Locally (without Docker)

To run the **demo frontend** (web app for borrowers and lenders), you need the **Indexer** API running. The web app talks to it to list and manage offers.

The standalone API lacks CORS headers and the price endpoint. For the web app, [proxy a deployed backend](docs/docs/developers/local-setup.md#web-app) or use the [Docker setup](#through-docker) on port 8000 instead of starting the API in step 1.

**Quick start (from repo root):**

1. **Indexer** — set up PostgreSQL, configure `crates/indexer` (see [crates/indexer/README.md](crates/indexer/README.md)), then:
   ```bash
   cd crates/indexer && cargo run -p lending-indexer
   ```
   By default this starts the API (port 8000). For full indexing you also need the indexer worker (`RUN_MODE=indexer`).

2. **Web** — configure `web/.env` (see [web/README.md](web/README.md)), install deps and start the dev server:
   ```bash
   git submodule update --init lwk && git config submodule.recurse true
   web/scripts/build-lwk.sh
   cd web && pnpm install && pnpm dev
   ```
   Open the URL shown (e.g. http://localhost:5173). Set `VITE_API_URL` in `web/.env` if the API is not at `http://localhost:8000`.

**Contracts** are used for building lending transactions and covenant logic; see [crates/contracts/README.md](crates/contracts/README.md) for development and usage.

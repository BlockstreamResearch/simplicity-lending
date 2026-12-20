# Simplicity Lending

A peer-to-peer lending protocol on the Liquid Network. SimplicityHL contracts enforce the loan terms on-chain.

## How a loan works

1. The borrower locks collateral and sets the principal, interest and expiry height. They can cancel the offer until a lender funds it.
2. The lender funds the offer. The borrower claims the principal in a separate transaction.
3. The borrower repays the principal plus interest in full or in installments. Each payment releases a proportional share of the collateral. The lender can withdraw repayments from a vault.
4. If debt remains at expiry, the lender can liquidate the loan and take the remaining collateral. Liquidation burns the lender NFT, so the lender must withdraw any remaining vault balance in the same transaction.

## Run on Liquid testnet

For the web app and backend together, follow the [Docker deployment guide](deployment/README.md).

To run the backend with Docker and develop the web app locally, [install Simplex](crates/contracts/README.md#install-simplex) and run these commands from the repository root.

```bash
(cd crates/contracts && simplex install && simplex build)
cp .env.example .env
docker compose up --build
```

Compose starts PostgreSQL, runs migrations and launches the indexer worker and API. Nginx serves the [API](http://localhost:8000/health) and [Swagger UI](http://localhost:8000/swagger-ui/) on port 8000 by default. Start the [web app](web/README.md) separately.

To run the worker and API directly with Cargo, follow the [indexer guide](crates/indexer/README.md#run-locally).

## Repository guide

- [Contracts](crates/contracts/README.md) — SimplicityHL programs, generated artifacts and Rust wrappers.
- [Session](crates/session/README.md) — Rust library for building borrower and lender transactions.
- [Indexer](crates/indexer/README.md) — chain indexing, HTTP API, event stream and Rust client.
- [Harvester](crates/harvester/README.md) — protocol fee collection and withdrawal.
- [Web](web/README.md) — React app for borrowers and lenders.
- [Docs](docs/README.md) — protocol and developer documentation.

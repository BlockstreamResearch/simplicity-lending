# lending-indexer

The worker reads Liquid blocks from Esplora and tracks issuance factories, lending offers, participant NFTs, repayments and vault withdrawals in PostgreSQL. A separate HTTP API serves the indexed state and streams updates. Rust applications can query the API with [`IndexerClient`](src/client/core.rs).

## Run locally

[Build the contracts](../contracts/README.md#build) first. Run the following commands from `crates/indexer/` with Docker running.

```bash
cargo install sqlx-cli --version '~0.8' --no-default-features --features rustls,postgres
cp .env.example .env
./scripts/init_db.sh
```

The script starts PostgreSQL on port 5432, creates the `lending-indexer` database as `app` and runs migrations. The example `DATABASE_URL` connects as `postgres`.

To use an existing server, set `DATABASE_URL` in `.env` and run `sqlx database create` and `sqlx migrate run` instead of the script.

Start the worker and API in separate terminals with the same `DATABASE_URL`. The API is the default mode.

```bash
RUN_MODE=indexer cargo run -p lending-indexer
```

```bash
cargo run -p lending-indexer
```

## Configuration

[base.yaml](configuration/base.yaml) defaults to Liquid testnet. Set `INDEXER_CONFIGURATION_DIR` to load it from a directory other than `./configuration`. Override individual settings with `INDEXER_<SECTION>__<KEY>` in the environment or `.env` (see [the example](.env.example)).

- On an empty database, the worker starts scanning **after** `indexer.last_indexed_height`. On restart it resumes from the database.
- The worker checks new offers against `indexer.protocol_fee_keeper_asset_id` and `indexer.allowed_protocol_fee_rates`. By default, it indexes offers with a protocol fee of 10% of the interest (1,000 basis points). Set `INDEXER_INDEXER__ALLOWED_PROTOCOL_FEE_RATES=0,1000` to include zero-fee offers.
- Set `INDEXER_INDEXER__ASSET_REGISTRY__DOMAIN` to enable ELIP-0100 registration for factory assets and offer NFTs. An empty `INDEXER_INDEXER__ASSET_REGISTRY__REGISTRY_URL` skips submission.

## API

Use [Swagger UI](http://localhost:8000/swagger-ui/) or the [OpenAPI schema](http://localhost:8000/api-docs/openapi.json) for query parameters and response types. Both routes require the default `swagger-ui` feature. The schema uses the deployment prefix `/api`. Omit it when calling the local API directly.

```bash
curl http://localhost:8000/ready
curl 'http://localhost:8000/offers?status=pending&not_expired=true&limit=10'
curl -N http://localhost:8000/events
```

| GET path | Result |
| --- | --- |
| `/health`, `/ready` | API liveness and database connectivity, respectively |
| `/offers`, `/offers/overview` | Paginated offers and protocol totals |
| `/offers/{id}` | Terms, participants, UTXO history, current vaults, repayments and withdrawals |
| `/offers/by-script` | Offer IDs with an unspent participant output for `script_pubkey` |
| `/borrowers/offers`, `/borrowers/overview` | Offers and totals for a borrower’s `script_pubkey` |
| `/lenders/offers`, `/lenders/overview` | Offers and totals for a lender’s `script_pubkey` |
| `/factories/by-script`, `/factories/{id}` | Active factories for `script_pubkey` or factory details by UUID |
| `/vaults/protocol-fee` | Finalized, unspent protocol fee vaults for `principal_asset` |
| `/.well-known/liquid-asset-proof-{asset_id}` | Domain proof for an indexed factory asset or offer NFT |

Offer IDs and amounts are decimal strings in JSON. Amounts are in satoshis and rates are in basis points. Use `current_debt` and `collateral_remaining` for outstanding balances. The original `principal_amount` and `collateral_amount` stay fixed. The overview fields `active_loan_principal` and `supplied_loans` sum outstanding debt on active loans.

## Events and chain reorganizations

The worker publishes [events](src/events/types.rs) through PostgreSQL `LISTEN/NOTIFY`. The API forwards them as server-sent events on `GET /events`. Refetch affected resources on updates and after reconnecting. Retry with backoff if nginx reaches 256 streams (HTTP 429) or the API reaches 512 (HTTP 503).

If the last indexed block changes, the worker rolls it back and indexes its replacement in one database transaction. Offers and factories keep their IDs when the same creation transactions reappear. On `block_reverted`, discard cached state for that block and refresh after `block_indexed` at the same height. A deeper reorganization or missing rollback data stops the worker and requires manual recovery.

## Tests and SQLx

SQLx creates a database for each integration test that uses PostgreSQL. The role in `DATABASE_URL` needs `CREATEDB`.

```bash
cargo test -p lending-indexer
```

After changing SQL queries, export `DATABASE_URL` for a migrated database and regenerate the [workspace metadata](../../.sqlx) from the repository root. Use the checked-in metadata to compile without PostgreSQL.

```bash
cargo sqlx prepare --workspace -- --all-targets
SQLX_OFFLINE=true cargo check -p lending-indexer
```

# Simplicity Lending Indexer and API

This crate serves as a specialized indexer for a Simplicity-based P2P lending protocol. It is designed to discover lending offers, monitor their state transitions, and track participants throughout the entire lifecycle of a loan.

## Features

- [x] Block-by-block detection of transactions initializing lending offers based on Simplicity covenants.
- [x] Continuous monitoring of offer transitions (e.g., from `Active` to `Repaid`, `Liquidated`) by analyzing UTXO consumption.
- [x] Dynamic tracking of `Borrower` and `Lender` participants by monitoring the movement of role-defining NFTs.
- [x] Paginated offer lists and server-sent events for frontend integration.
- [ ] Aggregated data engine for generating financial metrics (TVL, volume, average interest rates) to power dashboard visualizations.

## Architecture

The indexer consists of two core components: the Indexing Engine (background worker) and a REST API for seamless data retrieval.

### Indexing Engine & Pipeline

#### Background Worker Responsibilities

The background worker continuously monitors the Liquid Network to ensure the database remains synchronized with the blockchain state. Its primary duties include:
1. Identifying transactions that initialize new lending offers through issuance factories.
2. Tracking UTXOs belonging to pending and active offers to trigger status updates (e.g., transitions from `Active` to `Repaid` or `Liquidated`).
3. Monitoring the movement of `Borrower` and `Lender` NFTs to maintain up-to-date information on current offer participants.

#### The Standard Indexing Pipeline

For every block height, the engine executes the following steps:
1. Fetches the block hash for the target height via the Esplora API.
2. Fetches the whole block, including all transactions, from `/block/:hash/raw`.
3. For each transaction, the engine performs the following checks in order:
    - Processes spends of factory, factory authorization and vault outputs.
    - If an input spends an output belonging to an existing offer, the engine processes a state transition.
    - If an input spends a participant-related output (NFT), the engine updates the participant registry for the associated offer.
    - Checks for a new issuance factory.
    - If a tracked factory issued assets and no offer was spent, the transaction is evaluated as a potential offer creation.

#### Offer Creation Transaction Detection Rules

To identify new offers, the engine applies the following checks:
1. `LendingOffer::try_from_tx` decodes the `OP_RETURN` metadata at output 4 and verifies the program ID.
2. It reconstructs the pending offer using the configured protocol fee keeper asset and checks the borrower NFT at output 2, the `ScriptAuth`-locked lender NFT at output 3 and the pending offer at output 5.
3. The indexer accepts only offers whose protocol fee rate is in `indexer.allowed_protocol_fee_rates`.

#### Chain Reorganizations

The indexer can roll back only the last indexed block. It keeps the hashes of the last indexed block and its parent (`indexed_blocks`). It reads each new block whole from Esplora (`/block/:hash/raw`) and, before indexing block `N + 1`, checks that the block is at that height and that its parent is the indexed block `N`. While no new block arrives, it compares the hash at `N` instead.

When block `N` left the chain, the indexer replaces it with the new block `N` in one SQL transaction, so the API never shows the chain without either of them. It rolls `N` back: deletes the rows created at `N`, clears the spends recorded at `N`, restores the offer and factory state saved before `N` changed it (`offer_state_snapshots`, `factory_state_snapshots`), and moves `sync_state` back to `N - 1`. In the same transaction it reloads its UTXO caches and indexes the new block. If anything fails, nothing is committed and the indexer retries with caches reloaded from the DB. An offer re-indexed from the same creation transaction keeps its id: the rollback reserves it in `offer_id_reservations`, and indexing the offer again uses the reservation up. A factory keeps its id because it is derived from the creation txid.

A replacement emits `block_reverted` and then `block_indexed` for the same height. Events already sent for the replaced block no longer hold. Blocks indexed before this mechanism existed, and a reorg deeper than one block, cannot be rolled back: the worker then logs the error and exits with a non-zero code. The separate API can still serve the last committed state.

### API Service

The API is implemented as a REST service built with `Axum`, leveraging `PostgreSQL` and `SQLx` for asynchronous, type-safe persistence. It features integrated `tracing` to provide structured logging and comprehensive request monitoring out of the box.

## Getting started

Follow these steps to get the indexer up and running in your local environment.

### Prerequisites

- Rust: 1.91 or newer
- [Build the contracts](../contracts/README.md) before compiling the indexer.
- PostgreSQL: Version 14 or higher
- sqlx-cli: Required for database setup, migrations and preparing offline query metadata

```bash
cargo install --version='~0.8' sqlx-cli --no-default-features --features rustls,postgres
```

### Configuration

Configuration has two layers:

1. `configuration/base.yaml` holds public defaults (Esplora endpoint, network, start height, asset registry, ...). It is committed and baked into the Docker image.
2. The environment holds secrets and per-deployment values. It is loaded from the process environment and from a `.env` file (searched in the current directory and its parents).

Create `.env` in the **indexer crate root** (`crates/indexer`) from `.env.example`:

```bash
cp .env.example .env
```

`DATABASE_URL` is required. It is used for runtime connectivity, sqlx compile-time validation, `sqlx migrate` and the integration tests:

```bash
DATABASE_URL=postgres://username:password@localhost:5432/indexer_db
```

Any key of `base.yaml` can be overridden as `INDEXER_<SECTION>__<KEY>` (nested keys are joined with `__`):

```bash
INDEXER_APPLICATION__HOST=0.0.0.0
INDEXER_ESPLORA__NETWORK=liquidtestnet
INDEXER_INDEXER__LAST_INDEXED_HEIGHT=2601330
# Protocol fee rates (basis points) of the offers to index; others are skipped
INDEXER_INDEXER__ALLOWED_PROTOCOL_FEE_RATES=0,1000
# Enables ELIP-0100 asset registration (disabled while unset)
INDEXER_INDEXER__ASSET_REGISTRY__DOMAIN=lending.example.com
# An empty value skips registry submission
INDEXER_INDEXER__ASSET_REGISTRY__REGISTRY_URL=
```

`base.yaml` is read from `./configuration`; set `INDEXER_CONFIGURATION_DIR` to use another directory.

> [!TIP]
> If `sqlx` fails to detect the `DATABASE_URL` environment variable while you are using VS Code with the `rust-analyzer` extension, you may need to restart the extension or the editor itself to refresh the environment context.

### Database Setup

The easiest way to initialize the environment is using the provided setup script. It automatically launches a Postgres container, creates the application user, and runs migrations.

Run the following from the **indexer crate root** (`crates/indexer`). Make sure Docker is running, then execute:
```bash
chmod +x scripts/init_db.sh
./scripts/init_db.sh
```
If you already have a database running, the script connects using `APP_USER`, `APP_USER_PWD`, `APP_DB_NAME` and `POSTGRES_PORT`. To skip Docker, the role (default `app`) must already exist and have `CREATEDB`.
```bash
SKIP_DOCKER=true ./scripts/init_db.sh
```

### Running the Project

Commands must be executed from the **indexer crate root** (`crates/indexer`) so that the `configuration/` folder is found (or set `INDEXER_CONFIGURATION_DIR`). The application supports two execution modes via the `RUN_MODE` environment variable:
- `indexer`: Starts the blockchain indexing background worker.
- `api`: Starts the REST API service (Default).

To start the Indexer:
```bash
RUN_MODE=indexer cargo run -p lending-indexer
```

To start the API Service:
```bash
RUN_MODE=api cargo run -p lending-indexer
# Or simply (defaults to API)
cargo run -p lending-indexer
```

> [!TIP]
> For readable, pretty-printed logs in your console, pipe the output to bunyan. If you don't have it installed, run `cargo install bunyan`:
> ```bash
> RUN_MODE=indexer cargo run -p lending-indexer | bunyan
> ```

## Development & Testing

### Code Quality
To ensure code consistency and catch common issues, we use `clippy` and `rustfmt`.

Linting:
```bash
cargo clippy -- -D warnings
```

Formatting:
```bash
cargo fmt --all
```

### Running Tests

Ensure the Postgres server from `DATABASE_URL` is running, then run:

```bash
cargo test -p lending-indexer
```

Each database test runs on its own database, which `#[sqlx::test]` creates with the migrations applied and drops after the test passes, so the tests run in parallel. SQLx tracks test databases in the `_sqlx_test` schema of the database named by `DATABASE_URL`. The user needs the `CREATEDB` privilege.

### SQLx Offline Mode

To build the project or run checks without a live database (e.g., in CI/CD), use the `.sqlx` metadata.

Prepare metadata from the repository root with `DATABASE_URL` exported for a migrated database:
```bash
cargo sqlx prepare --workspace -- --all-targets
```

Verify without DB:
```bash
SQLX_OFFLINE=true cargo check
```

## API Reference

### OpenAPI / Swagger

When the API server is running:

- **Swagger UI:** `http://localhost:8000/swagger-ui/`
- **OpenAPI JSON:** `http://localhost:8000/api-docs/openapi.json`

The spec is generated at API startup from handler annotations (`utoipa`) and matches the current DTO shapes.

The default `swagger-ui` feature enables both routes. Build without it for production-only deployments:

```bash
cargo build -p lending-indexer --no-default-features
```

> [!TIP]
> When running the API **directly** on port 8000, use paths without the `/api` prefix (e.g. `http://localhost:8000/offers`). The OpenAPI `servers` entry uses `/api` for deployments where nginx proxies `/api/*` to the backend. Swagger UI on a direct run still lists `/api/...` in "Try it out" unless you select or override the server URL.

### Server-Sent Events

`GET /events` opens a long-lived SSE stream (`text/event-stream`).

When the indexer commits on-chain updates, it issues Postgres `NOTIFY` on channel `lending_indexer_events` with a JSON `IndexerEvent` payload. The API process listens and fans events out to all SSE subscribers.

Event types:

| SSE `event:` | When emitted | Suggested client action |
| :--- | :--- | :--- |
| `block_indexed` | After each indexed block | Refetch lists using `not_expired`, overviews |
| `block_reverted` | An indexed block was replaced on chain (reorg) and its changes were rolled back | Refetch everything; events already received for that block no longer hold |
| `factory_created` | New issuance factory indexed | Refetch `GET /factories/{id}` or `/factories/by-script` |
| `offer_created` | New offer indexed (`pending`) | Refetch `GET /borrowers/offers` when `borrower_script_pubkey` matches; or `GET /offers/{id}` |
| `offer_status_updated` | Offer status transition | Refetch offer details and role-specific lists |
| `offer_repayment_indexed` | Full or partial repayment indexed | Refetch `GET /offers/{id}` (debt, collateral, vaults, repayments) |
| `offer_vault_withdrawal_indexed` | Vault `WithdrawPart` / `WithdrawAll` / `WithdrawOnLiquidation` indexed | Refetch `GET /offers/{id}` (vaults, withdrawals; lender `WithdrawAll` may also emit `offer_status_updated` → `claimed`) |

Examples:

```
event: block_indexed
data: {"type":"block_indexed","height":2500001}

event: block_reverted
data: {"type":"block_reverted","height":2500001,"hash":"aabb…"}

event: factory_created
data: {"type":"factory_created","id":"a1b2c3d4-e5f6-5890-abcd-ef1234567890","height":2500001,"factory_auth_script_pubkey":"52ac…"}

event: offer_created
data: {"type":"offer_created","id":"42","issuance_factory_id":"…","height":2500001,"created_at_txid":"aabb…","borrower_script_pubkey":"52ac…"}

event: offer_status_updated
data: {"type":"offer_status_updated","id":"42","status":"active","height":2500005}

event: offer_repayment_indexed
data: {"type":"offer_repayment_indexed","id":"42","txid":"aabb…","height":2500010,"amount_repaid":"500","debt_after":"10500","collateral_after":"2864","is_full":false}

event: offer_vault_withdrawal_indexed
data: {"type":"offer_vault_withdrawal_indexed","id":"42","txid":"ccdd…","height":2500015,"vault_type":"lender","is_full":true,"amount_withdrawn":"10900"}
```

Clients should treat events as signals to refetch REST resources rather than as full state snapshots. Keep-alive comments are sent periodically so proxies do not close idle connections. If an nginx (or similar) reverse proxy sits in front of the API, disable response buffering for this path.

Concurrent subscriptions are capped. The bundled nginx configs allow 256 streams in total, answering `429` beyond that; the API itself answers `503` once 512 streams are open. Browsers' `EventSource` does not retry after a non-`200` response, so clients should reconnect themselves with backoff.

API and indexer run as separate processes (`RUN_MODE=api` / `RUN_MODE=indexer`); events cross the process boundary via Postgres LISTEN/NOTIFY.

### Identifiers

- **Offer `id`**: internal auto-increment integer (`BIGINT`), serialized in JSON responses as a **decimal string** (e.g. `"1"`). Assigned by PostgreSQL on insert. Used in nested `offer_id` fields and `GET /offers/by-script` responses. Not present on-chain. The path parameter in `GET /offers/{id}` is a numeric ID (e.g. `/offers/42`).
- **`issuance_factory_id`**: UUID of the issuance factory that created the offer. New factories get a UUID v5 derived from the factory creation txid, so the id stays the same when the factory is re-indexed.
- **`created_at_txid`**: on-chain unique key (hex) of the offer creation transaction.

Example short offer item:

```json
{
  "id": "1",
  "issuance_factory_id": "a1b2c3d4-e5f6-5890-abcd-ef1234567890",
  "status": "pending",
  "collateral_asset": "010101…",
  "principal_asset": "020202…",
  "collateral_amount": "1000",
  "principal_amount": "500",
  "current_debt": "506",
  "collateral_remaining": "1000",
  "interest_rate": 120,
  "protocol_fee_rate": 1000,
  "loan_expiration_height": 1234567,
  "updated_at_height": 42,
  "created_at_height": 42,
  "created_at_txid": "aabbcc…",
  "participants": [
    { "participant_type": "borrower", "script_pubkey": "0014…" },
    { "participant_type": "lender", "script_pubkey": "5120…" }
  ]
}
```

`GET /offers/by-script` returns a JSON array of decimal strings, e.g. `["1", "2", "5"]`.

### Filtering Parameters (Query Params)

The following parameters are available for `GET /offers`, `GET /borrowers/offers`, and `GET /lenders/offers`:

- `status`: Filter by one or more offer states (`pending`, `active`, `repaid`, `liquidated`, `cancelled`, `claimed`). Use a comma-separated list, e.g. `status=pending,active`.
- `factory_id`: Filter by issuance factory UUID.
- `collateral_asset`: Hex identifier of the collateral asset (same byte order as in API responses). Filters by `collateral_asset_id` when set alone.
- `principal_asset`: Hex identifier of the principal asset (same byte order as in API responses). Filters by `principal_asset_id` when set alone. When both `collateral_asset` and `principal_asset` are set, offers must match the asset pair (collateral **and** principal).
- `exclude_participant_script`: Hex script pubkey. Excludes offers where this script is the latest participant for the given role (e.g. hide a user's own pending offers from the lender marketplace list).
- `exclude_participant_role`: `borrower` or `lender` (default: `borrower`). Used together with `exclude_participant_script`; ignored when the script parameter is omitted.
- `not_expired`: When `true`, only returns offers with `loan_expiration_height >= last_indexed_height` from the indexer sync state (i.e. not yet expired at the indexer's current chain height).
- `limit`: Maximum number of records to return (default: 50, max: 100).
- `offset`: Pagination offset (default: 0).
- `sort_by`: `updated_at_height`, `created_at_height`, `collateral_amount`, `principal_amount`, `interest_rate`, `loan_expiration_height` (default: `updated_at_height`).
- `sort_dir`: `asc` or `desc` (default: `desc`).

### Response Shapes

**Short offer** (`OfferListItemShort`) — used in `GET /offers`, `GET /borrowers/offers`, and `GET /lenders/offers`:

- `id` (decimal string, auto-increment offer ID), `issuance_factory_id` (UUID), `status`
- `collateral_asset`, `principal_asset` (hex)
- `collateral_amount`, `principal_amount` (decimal strings, satoshi)
- `current_debt`, `collateral_remaining` (decimal strings, satoshi)
- `interest_rate` (basis points, e.g. 1000 = 10%)
- `protocol_fee_rate` (share of the interest paid to the protocol, basis points)
- `loan_expiration_height` (block height)
- `updated_at_height` (block height of the latest status change or partial repayment)
- `created_at_height` (block height), `created_at_txid` (hex)
- `participants`: latest participant per role (`borrower`, `lender`) — `participant_type` and `script_pubkey`
- `borrower_principal_utxo`: unspent `borrower_principal` UTXO outpoint (`txid`, `vout`), or omitted when none

**Paginated offer list** (`GET /offers`, `GET /borrowers/offers`, `GET /lenders/offers`):

```json
{
  "items": [],
  "total": 0,
  "limit": 50,
  "offset": 0
}
```

**Offer details** (`GET /offers/{id}`) — `{id}` in the path is a numeric offer ID (e.g. `/offers/42`); the response `id` and nested `offer_id` fields are decimal strings. Full offer fields (short + NFT asset ids and `protocol_fee_keeper_asset`) plus:

- `borrower_principal_utxo`: unspent `borrower_principal` UTXO outpoint (`txid`, `vout`), or omitted when none
- `participants`: latest participant UTXO per role (`borrower`, `lender`); each entry includes `offer_id` (decimal string)
- `utxos`: all offer UTXOs for this offer (spent and unspent), ordered by `created_at_height` ascending; each entry includes `offer_id` (decimal string) and optional `spent_txid` / `spent_at_height`. Lifecycle typically includes `pending_offer` → `active_offer` (and continuing `active_offer` rows after partial repayments) plus `borrower_principal` while the loan is active. Convenience field `borrower_principal_utxo` still exposes only the **unspent** principal outpoint when present.
- `current_debt` / `collateral_remaining`: remaining debt and locked collateral after any partial repayments (creation terms remain in `principal_amount` / `collateral_amount`)
- `vaults`: current unspent lender / protocol-fee vault UTXOs only (`spent_txid IS NULL`); each entry includes `offer_id`, balances (`amount`, `already_supplied`), and `is_finalized`
- `repayments`: history rows from `offer_repayments` (newest first), including amounts, before/after debt/collateral, `is_full`, and `phase` (`no_repayments` / `repaying_offer_fee` / `repaying_principal` / `repaid`) computed from offer terms and `debt_before`
- `withdrawals`: history rows from `offer_vault_withdrawals` (newest first) for vault `WithdrawPart` / `WithdrawAll` / `WithdrawOnLiquidation` — `vault_type`, `is_full`, `amount_withdrawn`, and vault balances before/after

**Offers overview** (`GET /offers/overview`):

```json
{
  "collateral_locked": [{ "asset": "…", "amount": "1000" }],
  "active_loan_principal": [{ "asset": "…", "amount": "506" }],
  "active_loans_count": 1
}
```

`collateral_locked` sums `collateral_remaining` for **pending** and **active** offers. `active_loan_principal` sums outstanding `current_debt` for **active** offers (field name kept for compatibility). Amounts are grouped by asset; each `amount` is a decimal satoshi string.

**Borrower overview** (`GET /borrowers/overview`):

```json
{
  "collateral_locked": [{ "asset": "…", "amount": "1000" }],
  "borrowings": [{ "asset": "…", "amount": "506" }],
  "active_loans": 1,
  "pending_offers": 2
}
```

Overview sums use remaining state (`collateral_remaining`, `current_debt`) across the borrower's open offers (`pending` and `active`); each `amount` is a decimal satoshi string. Counts (`active_loans`, `pending_offers`) are totals by status. Overview is not affected by offer-list filters on `GET /borrowers/offers`.

**Lender overview** (`GET /lenders/overview`):

```json
{
  "supplied_loans": [{ "asset": "…", "amount": "506" }],
  "interest_outstanding": [{ "asset": "…", "amount": "6" }],
  "active_loans": 1,
  "to_be_claimed": 1
}
```

`supplied_loans` sums outstanding `current_debt` on **active** offers. `interest_outstanding` uses contracted interest `principal_amount * interest_rate / 10000` (basis points) on active offers. `to_be_claimed` counts offers in `repaid` status. Overview is not affected by offer-list filters on `GET /lenders/offers`.

### Borrowers Endpoints

| Method | Endpoint | Description | Params / Body |
| :--- | :--- | :--- | :--- |
| `GET` | `/borrowers/overview` | Borrower overview totals | `script_pubkey` (query param, hex) |
| `GET` | `/borrowers/offers` | Paginated short offer list for the borrower | `script_pubkey` (query param, hex); offer list filters (see above) |

### Lenders Endpoints

| Method | Endpoint | Description | Params / Body |
| :--- | :--- | :--- | :--- |
| `GET` | `/lenders/overview` | Lender overview totals | `script_pubkey` (query param, hex) |
| `GET` | `/lenders/offers` | Paginated short offer list for the lender | `script_pubkey` (query param, hex); offer list filters (see above) |

### Factories Endpoints

| Method | Endpoint | Description | Params / Body |
| :--- | :--- | :--- | :--- |
| `GET` | `/factories/by-script` | Get active factories owned by a wallet `script_pubkey`, including current auth and program UTXOs | `script_pubkey` (query param, hex) |
| `GET` | `/factories/{id}` | Get factory details by UUID, including latest unspent auth/program UTXOs when present | — |

### Offers Endpoints

| Method | Endpoint | Description | Params / Body |
| :--- | :--- | :--- | :--- |
| `GET` | `/offers/overview` | Protocol-wide collateral and active loan totals | — |
| `GET` | `/offers` | Paginated short offer list | offer list filters (see above) |
| `GET` | `/offers/by-script` | Offer IDs (decimal strings) where `script_pubkey` matches an unspent participant UTXO (borrower or lender); response body is `["1", "2", …]` | `script_pubkey` (query param, hex) |
| `GET` | `/offers/{id}` | Full offer details with latest participant UTXOs and full offer UTXO history (spent + unspent); `{id}` is the numeric offer ID in the path | — |

### Vaults Endpoints

| Method | Endpoint | Description | Params / Body |
| :--- | :--- | :--- | :--- |
| `GET` | `/vaults/protocol-fee` | Unspent, finalized `protocol_fee` vaults for the asset in vault id order, paginated by cursor: pass the response `next_cursor` as `after` until it is `null` | `principal_asset` (query param, hex); `limit` (default 50, max 100); `after` (optional) |

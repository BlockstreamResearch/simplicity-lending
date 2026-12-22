# Lending Harvester

Collects protocol fees from finalized offer vaults (via the indexer) into a single fee collector UTXO, and withdraws the accumulated fees to a given address.

## Setup

Create and fill in `.env` (see `.env.example`):

```
HARVESTER_HARVEST__MNEMONIC=             (wallet holding the protocol-fee keeper asset and paying harvest tx fees)
HARVESTER_WITHDRAW__MNEMONIC=            (wallet signing withdrawals; its key must match the withdraw pubkey)
HARVESTER_COLLECTOR__WITHDRAW_PUBKEY=    (x-only pubkey (hex) allowed to withdraw)
HARVESTER_WITHDRAW__DESTINATION_ADDRESS= (Liquid address receiving fees)
```

Edit `configuration/base.yaml` if needed. A new harvest transaction requires at least `harvest.min_vaults_per_tx` (default 5) eligible vaults.

## Run

Start the indexer and its API before running `run` or `harvest`.

Scheduled harvest loop:

```bash
cargo run --release -- run
```

Single harvest pass:

```bash
cargo run --release -- harvest
```

Withdraw from the fee collector (destination from `.env`, or override with `--to`):

```bash
cargo run --release -- withdraw
cargo run --release -- withdraw --to <ADDRESS>
```

Harvester state is kept in `state.json` (`HARVESTER_STATE_PATH`).

## Tests

Ensure PostgreSQL is running and `DATABASE_URL` is set in the environment or `.env`. Each integration test runs on its own regtest and creates its own database with the indexer migrations (`#[sqlx::test]`), so the role needs the `CREATEDB` privilege. SQLx tracks these databases in the `_sqlx_test` schema of the database in `DATABASE_URL`. Then run:

```bash
cargo test -p lending-harvester
```

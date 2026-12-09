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

Edit `configuration/base.yaml` if needed. A harvest pass does nothing until at least `harvest.min_vaults_per_tx` (default 5) vaults can be collected.

## Run

Run the indexer first.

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

Ensure PostgreSQL is running and `DATABASE_URL` is set in the environment or `.env`. The tests apply the indexer migrations and truncate its tables, so do not point them at a database you need. Then run:

```bash
cargo test -p lending-harvester
```

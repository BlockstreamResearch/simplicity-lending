# lending-harvester

The harvester queries the [indexer API](../indexer/README.md) for finalized protocol fee vaults and combines their fees into one collector UTXO. The collector's configured public key determines who can withdraw the fees.

## Setup

[Build the contracts](../contracts/README.md#build) and start the indexer and API. From `crates/harvester/`, copy [the example](.env.example) and set the variables for the commands you use.

```bash
cp .env.example .env
```

- Both operations use `HARVESTER_COLLECTOR__WITHDRAW_PUBKEY`, the hex-encoded x-only withdrawal public key.
- For harvesting, set `HARVESTER_HARVEST__MNEMONIC` for the wallet holding the protocol fee keeper asset.
- For withdrawals, set `HARVESTER_WITHDRAW__MNEMONIC` for the matching key and `HARVESTER_WITHDRAW__DESTINATION_ADDRESS` for the recipient. The `--to` option overrides the address.

Each wallet pays its own transaction fees. Keep the same `state.json` across runs and withdrawals. It tracks the collector output and pending transactions. Set `HARVESTER_STATE_PATH` to store it elsewhere.

## Run

[The default configuration](configuration/base.yaml) uses Liquid testnet and the API at `http://127.0.0.1:8000`. Each pass collects from 5 to 25 eligible vaults in one transaction and skips the batch if fewer than 5 qualify.

```bash
cargo run --release -- run       # Harvest immediately and repeat every 24 hours
cargo run --release -- harvest   # Run one pass
cargo run --release -- withdraw  # Withdraw the collector balance
```

## Tests

Only the integration tests need PostgreSQL. Set `DATABASE_URL` to use a role with `CREATEDB` and put `elementsd` and `electrs` on `PATH`. Each test starts its own regtest network and database.

```bash
cargo test -p lending-harvester -- --test-threads 4
```

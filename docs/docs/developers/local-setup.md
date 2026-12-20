---
description: Run Postgres, the indexer, and the API on the host, run their tests, and start the web app against the Docker API.
---

# Run locally

This page covers two separate setups. The database, the indexer, and the API on the host are for working on the backend, running its tests, and calling the API directly. The [web app](#web-app) runs from its dev server and takes the API from [Docker](./docker.md), so for that one skip to the last section.

Install the toolchain from [Versions](./versions.md) and generate the contract artifacts as [Build](./build.md) describes.

## Database

Install sqlx-cli:

```bash
cargo install sqlx-cli --version 0.8.0 --no-default-features --features rustls,postgres
```

From `crates/indexer`, with Docker available:

```bash
cp .env.example .env
./scripts/init_db.sh
```

The script starts Postgres, creates the `lending-indexer` database, and runs the migrations. If the `postgres` container already exists, start it with `docker start postgres` instead. `SKIP_DOCKER=true ./scripts/init_db.sh` migrates a Postgres that is already listening on port 5432. It connects as the user `app` with the password `secret`, which has to exist there and be allowed to create databases.

`DATABASE_URL` in `.env` is required. The API, the indexer, sqlx, and the tests all read it, and the value in the example matches the database the script starts. For a Postgres of your own, change it to `postgres://app:secret@localhost:5432/lending-indexer`.

The other settings are in `configuration/base.yaml`. Any of them can be overridden with an `INDEXER_<SECTION>__<KEY>` variable, such as `INDEXER_APPLICATION__PORT`.

## Indexer and API

Run both commands from `crates/indexer`, so the configuration directory is found. Each is its own process:

```bash
RUN_MODE=api cargo run -p lending-indexer
RUN_MODE=indexer cargo run -p lending-indexer
```

`RUN_MODE` defaults to `api`, so a bare `cargo run -p lending-indexer` serves the API and does no indexing. The worker is what watches Liquid testnet and writes offers into the database. Its Esplora URL and network are under `esplora` in `configuration/base.yaml`. On an empty database it starts at the block after `indexer.last_indexed_height`.

The API is at `http://localhost:8000`. Swagger UI is at `http://localhost:8000/swagger-ui/`. A request path on this port is the handler path, such as `/offers`.

## Tests

:::warning[The indexer tests empty the database]

The indexer tests truncate the tables of the database in `DATABASE_URL`, including everything the indexer has written. Give them a database of their own.

:::

From `crates/indexer`, create a second database on the same Postgres and pass it to the tests:

```bash
SKIP_DOCKER=true APP_DB_NAME=lending-indexer-test ./scripts/init_db.sh
DATABASE_URL=postgres://app:secret@localhost:5432/lending-indexer-test cargo test -p lending-indexer
DATABASE_URL=postgres://app:secret@localhost:5432/lending-indexer-test cargo test -p lending-session -- --test-threads 4
```

Each session test creates a database of its own on that Postgres, so the user in `DATABASE_URL` has to be allowed to create databases. Each one also starts a local Liquid node. It runs the `elementsd` and `electrs` that `simplexup` installs, so `~/.simplex/bin` has to be on `PATH`. `--test-threads 4` limits how many nodes run at once. With more of them, requests to the nodes can time out and the tests fail.

## Web app

The app needs the API from the [root compose file](./docker.md#indexer-and-api), not the one started on the host. The nginx in that compose file adds the CORS headers for `localhost` and proxies the price request, and the API itself does neither. Both setups use port 8000, so stop the API on the host first.

Build LWK as [Build](./build.md#web-app) describes. Then, from `web/`:

```bash
cp .env.liquidtestnet .env
pnpm install
pnpm dev
```

`.env.liquidtestnet` points the app at Liquid testnet and at `http://localhost:8000`. Remove `VITE_GA_MEASUREMENT_ID` from the copy, or the local session is reported to Google Analytics. `.env.example` lists every variable, with values for Liquid mainnet.

The dev server can also use a backend that is already deployed. Set `VITE_API_URL` to `/api` and `API_PROXY_TARGET` to the origin of that backend, and no local API is needed.

Open the address Vite prints. `VITE_DEMO_MODE` and `VITE_DEBUG_MNEMONIC` are for a local testnet session.

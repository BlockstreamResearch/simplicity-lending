# Docker deployment

This [Compose stack](docker-compose.yml) runs PostgreSQL, SQLx migrations, the API,
the indexer worker and the web app. Only the web container publishes a port.
For local development with a separate frontend, use the [root stack](../README.md#run-on-liquid-testnet).

## Quick start

From the repository root, initialize LWK and copy the Liquid testnet configuration.

```bash
git submodule update --init lwk
cd deployment
cp configs/compose.env.example configs/compose.env
```

Review [the example settings](configs/compose.env.example) before starting.
Remove `INDEXER_INDEXER__ASSET_REGISTRY__DOMAIN` to disable asset registration
or set it to your public issuer domain.

> [!IMPORTANT]
> [Dockerfile.web](Dockerfile.web) copies the entire `deployment/configs` directory.
> Before building with real credentials, add `deployment/configs/compose.env` to the
> [root .dockerignore](../.dockerignore) to keep the file out of the web image.

Run the remaining commands from `deployment/`.

```bash
docker compose --env-file configs/compose.env config --quiet
docker compose --env-file configs/compose.env up --build -d
```

Open [localhost:8080](http://localhost:8080) or use your configured `WEB_PORT`.
Check [API health](http://localhost:8080/api/health),
[database connectivity](http://localhost:8080/api/ready) and
[the offers endpoint](http://localhost:8080/api/offers?limit=1).

## Configuration

- **Database.** Keep `DATABASE_URL` in sync with `POSTGRES_USER`, `POSTGRES_PASSWORD`
  and `POSTGRES_DB`. Use `postgres:5432` and URL-encode any special characters
  in the password when setting `DATABASE_URL`.
- **Indexer.** Override [backend defaults](../crates/indexer/configuration/base.yaml)
  at runtime with `INDEXER_<SECTION>__<KEY>`. Keep `INDEXER_ESPLORA__NETWORK`,
  `INDEXER_ESPLORA__BASE_URL` and the [web settings](../web/README.md) on the same
  network. See the [indexer README](../crates/indexer/README.md) for indexing and
  fee settings.
- **Web app.** Vite embeds `VITE_*` values in the public bundle. Rebuild the web
  image after changing them. Leave `VITE_DEBUG_MNEMONIC` and `VITE_DEMO_MODE`
  unset in production. The browser uses `VITE_ESPLORA_BASE_URL` directly for
  explorer links and appends `/api` for Esplora requests.

Serve the app at the domain root and keep `VITE_API_URL=/api` for same-origin
requests. The [Nginx configuration](configs/nginx/default.conf.template) defines these routes.

| Path | Destination |
| --- | --- |
| `/api/prices/*` | `WEB_PRICES_API_UPSTREAM` under `/prices/` |
| Other `/api/*` | `api:8000` without the `/api` prefix, including unbuffered `/events` |
| `/esplora/*` | `WEB_ESPLORA_API_UPSTREAM` |
| `/.well-known/liquid-asset-proof-*` | API domain proofs for indexed factory assets and offer NFTs |

## Logs and shutdown

```bash
docker compose --env-file configs/compose.env logs -f web api indexer
docker compose --env-file configs/compose.env down
```

## GitLab builds

The [backend and web image jobs](../gitlab/build.yaml) run automatically on the
default branch and manually on other branches. GitLab project variables can
override the web job's Liquid testnet build defaults.

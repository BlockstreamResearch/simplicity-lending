# Simplicity Lending web app

React and TypeScript app for borrowers and lenders.

## Prerequisites

- Node.js 20.19+
- pnpm 10+

## Environment variables

For the [local Docker backend](../README.md#run-on-liquid-testnet), copy `web/.env.liquidtestnet` to `web/.env`. Keep `VITE_API_URL=http://localhost:8000` and remove `VITE_GA_MEASUREMENT_ID` for local development.

[.env.example](.env.example) lists the settings for Liquid mainnet. Keep the API, Esplora and Waterfalls settings on the same network as `VITE_NETWORK`.

## Stack

- Vite + React + TypeScript
- Tailwind CSS v4
- HeroUI (`@heroui/react`)
- React Router v7
- React Query v5
- Zod v3
- ESLint + Prettier

## Install

The app uses [LWK](https://github.com/Blockstream/lwk) from the `lwk` git submodule, pinned to one commit. Run from the repo root:

```bash
git submodule update --init lwk
git config submodule.recurse true
web/scripts/build-lwk.sh
cd web && pnpm install
```

`submodule.recurse` makes `git pull` update `lwk` too. If LWK changes after a pull, `pnpm dev` stops and tells you to run `pnpm lwk:build`.

The build needs Rust ([rustup](https://rustup.rs)), `cargo install wasm-pack --locked`, and on macOS `brew install llvm`. The script tells you if something is missing.

## Update LWK

From the repository root, replace `<commit>` with the new revision.

```bash
cd lwk && git fetch origin && git checkout '<commit>' && cd ..
git add lwk
cd web && pnpm lwk:build
```

Then test the app and commit the updated `lwk` pin. `PsetBuilder` is experimental and can change.

## Run

Run the dev server from `web/` with the API running.

```bash
pnpm dev
```

## Add an icon

Generate a new icon component in `src/components/icons`.

Command:

```bash
pnpm add-icon '<icon-name>' "<svg>...</svg>"
```

Example:

```bash
pnpm add-icon coins "<svg viewBox='0 0 24 24'>...</svg>"
```

Notes:

- If SVG content is omitted, the script reads SVG from your clipboard.
- The generated component is normalized to use `currentColor` and saved as `<name>-icon.tsx`.

## Lint

```bash
pnpm lint
```

## Docker

See [`deployment/`](../deployment/README.md) for the Docker build and compose stack.

# Simplicity Lending docs

The [documentation site](https://blockstreamresearch.github.io/simplicity-lending/) uses [Docusaurus](https://docusaurus.io/). Edit pages in [docs/](docs/) and update [sidebars.ts](sidebars.ts) when adding pages.

## Local development

Run from `docs/` with Node.js 22 (as in CI) and the pnpm version pinned in [package.json](package.json).

```bash
pnpm install --frozen-lockfile
pnpm start
```

## Build and preview

```bash
pnpm build
pnpm serve
```

The build checks links and writes the static site to `build/`. The [Docs workflow](../.github/workflows/docs.yml) publishes changes on `main` to GitHub Pages.

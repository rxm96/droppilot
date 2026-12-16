# Contributing

Local dev, conventions, and the release process for DropPilot. For the high-level
overview and feature list, see [`README.md`](README.md). For an agent-oriented map
of the codebase, see [`CLAUDE.md`](CLAUDE.md).

## Prerequisites

- **Node 24** (what CI uses) and npm (the repo ships a `package-lock.json`).
- For the Windows app: [Rust](https://rustup.rs) (stable) and the
  [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

## Setup & dev loop

```bash
npm install
npm run tauri:dev   # Windows app (Tauri) with hot reload
npm run dev         # macOS app (Electron) with hot reload
```

- `npm run tauri:build` — Windows installer. It is signed for the updater, so set
  `TAURI_SIGNING_PRIVATE_KEY` (make your own key with `npx tauri signer generate`).
- `npm run build` — Electron build: renderer → `dist/`, main + preload → `dist-electron/`.
- To try the Windows app on a copy of your data, set `DROPPILOT_DATA_DIR` to that folder.
- `npm run preview` — preview the built renderer.

## Quality gates

Run these before pushing — they mirror what CI enforces:

```bash
npm test               # Vitest, full suite
npm run lint           # ESLint
npm run format:check   # Prettier (run `npm run format` to auto-fix)
npm run typecheck      # tsc on the renderer and the main/preload configs
npm run build          # must succeed

cd src-tauri           # when you change Rust code
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Run a single test while iterating:

```bash
npx vitest run src/shared/releaseHistory.test.ts          # one file
npx vitest run src/shared/releaseHistory.test.ts -t "name" # one test
npm run test:watch                                         # watch mode
```

CI runs these on every pull request (`.github/workflows/build.yml` and `tauri.yml`; the
latter only when something the Windows app is built from changes). Installers are built on
pushes to `main` and on `v*` tags, not for pull requests.

## Testing conventions

- `@testing-library/react` is **not** a dependency — tests do not render hooks or
  components. Instead, extract logic into **pure, exported functions** and unit-test
  those; keep the hook/component a thin wrapper. See `watchEngine.test.ts`,
  `statsDaily.test.ts`, `releaseHistory.test.ts`, `inventoryClaimEngine.test.ts`.
- For main-process logic that needs I/O (network, timers), inject the dependency
  (e.g. pass `fetch` / `now` in) so the core stays pure and testable, and keep the
  IPC handler a thin shell. `src/shared/releaseHistory.ts` is the reference pattern.

## Code conventions

- **Design system:** use the `--dp-*` CSS tokens (defined in `src/renderer/app.css`)
  and the `dp-*` Button/Pill variants for new UI. A legacy shadcn token set still
  exists but looks off-palette — prefer `--dp-*`.
- **i18n:** strings live in `src/renderer/shared/i18n.tsx` as flat key→string
  dictionaries for English and German. Add every new key to **both** locales.
- **IPC:** add network/privileged work as a handler in `src/main/ipc/index.ts`,
  expose it on the `api` object in `src/preload/index.ts`, and call it via
  `window.electronAPI.*`. Because `ElectronAPI = typeof api`, adding to the preload
  object types it on the renderer automatically — no separate type declaration. The Windows
  app needs the same call as a Tauri command (`src-tauri/src/app/`, registered in `main.rs`),
  mapped in `src/renderer/shared/platform/tauriBridge.ts`.
- **Watch engine:** its rules exist twice, in `src-tauri/src/engine` (Windows) and in
  `src/renderer/shared/hooks` (macOS). Change both.

## Commits & branches

- **Conventional Commits**: `feat:`, `fix:`, `docs:`, `style:`, `refactor:`,
  `chore(release):`. Keep changes focused.
- Branch off `main`; `main` is protected (changes land via pull request).
- **Changelog:** every change users notice adds a short line under `## [Unreleased]` in
  [`CHANGELOG.md`](CHANGELOG.md), in the same pull request, under `### Added`,
  `### Changed`, `### Fixed` or `### Removed`. Write what users see, not how the code
  changed. These lines are the release notes.

## Releases

Release from an up-to-date `main` with a clean tree. Each script does the whole release
in one go: bump the version, move `## [Unreleased]` under the new version (stable only),
commit `chore(release): vX`, tag `vX` and push `main` with the tag:

```bash
npm run release:patch     # 4.0.0 -> 4.0.1
npm run release:minor     # 4.0.x -> 4.1.0
npm run release:major     # 4.x.x -> 5.0.0
npm run release:rc:start  # 4.0.0 -> 4.0.1-rc.0
npm run release:rc:major  # 4.x.x -> 5.0.0-rc.0
npm run release:rc        # 4.0.1-rc.0 -> 4.0.1-rc.1
npm run release:test      # prerelease on the test preid (draft)
```

The scripts refuse off `main`, with uncommitted changes, when `main` differs from
`origin/main`, when the tag exists, or when there are no notes. Stable and rc releases need
bullets under `Unreleased`; test builds may have none.

Pushing the `v*` tag triggers CI. It first checks that the tag, `package.json` and
`CHANGELOG.md` agree. Then it builds the Windows app with Tauri and the macOS app with
electron-builder, and publishes a GitHub Release whose notes are the changelog section (plus GitHub's PR list).
Stable tags publish a normal release; `rc`/`beta`/`alpha` publish a pre-release; `test`
publishes a draft. Windows clients auto-update per their channel (stable/preview):
version 5 reads `latest.json`, version 4 (Electron) reads `latest.yml` and moves to version 5.

## Documentation

- `README.md` — user/overview.
- `CLAUDE.md` — codebase map for AI agents.
- `docs/watch-engine.md` + `docs/watch-flow.puml` — the watch engine.
- `docs/superpowers/specs/` and `docs/superpowers/plans/` — design specs and
  implementation plans for larger features.

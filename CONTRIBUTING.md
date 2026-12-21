# Contributing

Local dev, conventions, and the release process for DropPilot. For the high-level
overview and feature list, see [`README.md`](README.md). For an agent-oriented map
of the codebase, see [`CLAUDE.md`](CLAUDE.md).

## Prerequisites

- **Node 24** (what CI uses, pinned in `.nvmrc`) and npm (the repo ships a `package-lock.json`).
- [Rust](https://rustup.rs) (stable; `src-tauri/rust-toolchain.toml` adds clippy and rustfmt) and the
  [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

## Setup & dev loop

```bash
npm install
npm run dev   # the app with hot reload
```

- `npm run tauri:build` — Windows installer. It is signed for the updater, so set
  `TAURI_SIGNING_PRIVATE_KEY` (make your own key with `npx tauri signer generate`).
- `npm run build` — only the UI, into `dist/` (both Tauri commands do this themselves).
- To run the app on a copy of your data, set `DROPPILOT_DATA_DIR` to that folder.

## Quality gates

Run these before pushing — they mirror what CI enforces:

```bash
npm test               # Vitest, full suite
npm run lint           # ESLint
npm run format:check   # Prettier (run `npm run format` to auto-fix)
npm run typecheck      # tsc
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
latter only when something the app is built from changes). Installers are built on pushes to `main` and on `v*` tags, not for pull requests.

## Testing conventions

- `@testing-library/react` is **not** a dependency — tests do not render hooks or
  components. Instead, extract logic into **pure, exported functions** and unit-test
  those; keep the hook/component a thin wrapper. See `demoEngine.test.ts`,
  `releaseHistory.test.ts`, `farmPlan.test.ts`.
- For logic that needs I/O (network, timers), inject the dependency (e.g. pass
  `fetch` / `now` in) so the core stays pure and testable.
  `src/shared/releaseHistory.ts` is the reference pattern in TypeScript, the
  `EngineIo` trait in `src-tauri/src/engine/runtime.rs` the one in Rust.

## Code conventions

- **Design system:** use the `--dp-*` CSS tokens (defined in `src/renderer/app.css`)
  and the `dp-*` Button/Pill variants for new UI. A legacy shadcn token set still
  exists but looks off-palette — prefer `--dp-*`.
- **i18n:** strings live in `src/renderer/shared/i18n.tsx` as flat key→string
  dictionaries for English and German. Add every new key to **both** locales.
- **Network and privileged work** happens in Rust, never in the UI. Add a Tauri command in
  `src-tauri/src/app/commands.rs`, register it in `main.rs`, add it to the type in
  `src/renderer/shared/platform/appApiTypes.ts` and map it in `appApi.ts` next to it. The UI
  calls it through `window.appApi.*`.
- **Watch engine:** its rules live only in `src-tauri/src/engine`. Demo mode runs no engine; it
  shows sample data from `src/renderer/shared/platform/demoEngine.ts`.

## Commits & branches

- **Conventional Commits**: `feat:`, `fix:`, `docs:`, `style:`, `refactor:`,
  `chore(release):`. Keep changes focused.
- Branch off `main`; `main` is protected (changes land via pull request).
- **Changelog:** every change users notice adds a short line under `## [Unreleased]` in
  [`CHANGELOG.md`](CHANGELOG.md), in the same pull request, under `### Added`,
  `### Changed`, `### Fixed` or `### Removed`. Write what users see, not how the code
  changed, in plain text without bold, code or links. These lines are the release notes.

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
`CHANGELOG.md` agree. Then it builds the Windows installer and publishes a GitHub Release
whose notes are the changelog section (plus GitHub's PR list).
Stable tags publish a normal release; `rc`/`beta`/`alpha` publish a pre-release; `test`
publishes a draft. Installed apps auto-update per their channel (stable/preview):
version 5 reads `latest.json`, version 4 (Electron) reads `latest.yml` and moves to version 5.

## Documentation

- `README.md` — user/overview.
- `CLAUDE.md` — codebase map for AI agents.
- `docs/watch-engine.md` + `docs/watch-flow.puml` — the watch engine.

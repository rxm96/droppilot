# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

DropPilot is a Windows desktop app that automates Twitch Drops (track inventory, auto-select/switch streams, auto-claim, respect a priority list). It is a Tauri 2 app: the engine and everything with side effects is Rust (`src-tauri/`), the UI is React 19 + TypeScript + Vite 7 + Tailwind v4 (`src/renderer`). Version 4 was an Electron app; what is left of it is the update path from there.

## Commands

```bash
npm run dev            # the app with hot reload (debug build, UI from the Vite dev server)
npm run tauri:build    # Windows installer (needs TAURI_SIGNING_PRIVATE_KEY)
cargo test             # in src-tauri/; CI also runs cargo fmt --check and clippy -D warnings
npm run build          # only the UI -> dist/
npm test               # vitest run — full suite
npm run test:watch     # vitest watch
npx vitest run <path>  # single test file, e.g. src/shared/releaseHistory.test.ts
npx vitest run <path> -t "name"   # single test by name
npm run lint           # eslint (--max-warnings 0: warnings FAIL, and gate CI)
npm run format         # prettier --write
npm run format:check   # prettier --check (this DOES gate CI)
npm run typecheck      # tsc on src/
```

`.claude/settings.json` allows the check commands above without a prompt and runs Prettier on every file Claude writes or edits (`.claude/hooks/format.mjs`).

Release notes live in `CHANGELOG.md` (Keep a Changelog, English only). **Every user-facing change adds a short line under `## [Unreleased]` in the same PR**, written for users (what they notice, not how the code changed) and in plain text (no bold, code or links; the app shows the lines as they are), under `### Added` / `### Changed` / `### Fixed` / `### Removed`.

Releases: `npm run release:patch` (also `:minor`, `:major`, and prerelease `:rc:start` / `:rc:major` / `:rc` / `:test`) runs `scripts/changelog/release.mjs`.

- It refuses unless you are on a clean `main` equal to `origin/main`, the tag is unused, and there are notes. Stable and rc releases need lines under `Unreleased`; test builds may have none.
- It bumps the version with npm's semantics. A stable release moves `Unreleased` under `## [x.y.z] - date`; prereleases leave the changelog alone.
- It commits `chore(release): vX`, tags, and pushes `main` and the tag.

The tag push triggers CI:

- Before packaging, `scripts/changelog/ci.mjs check` verifies that tag, `package.json` and changelog agree.
- The Windows installer is built, plus the two update feeds: `latest.json` for version 5 and `latest.yml`, which moves Electron installs of version 4 over (see `scripts/tauri/`).
- The GitHub Release body is the changelog section plus GitHub's PR list (`ci.mjs body`), in the shape `src/shared/releaseHistory.ts` parses for the in-app update history.

The scripts are dependency-free Node with pure rules in `scripts/changelog/rules.mjs`, tested via `scripts/**/*.test.mjs`.

## CI / verification gotchas (important)

- **CI (`.github/workflows/build.yml`):** pull requests run a `verify` job (ubuntu: lint → `format:check` → `npm run typecheck` → `npm test` → `npm run build`); pushes to `main` and `v*` tags run the full `build` job (same steps + the Windows installer). Packaging/release never runs on PRs. `.github/workflows/tauri.yml` runs `cargo fmt --check`, clippy and `cargo test` on PRs; `build.yml` calls it on `main` and tags, and a release needs it to pass.
- The type check is clean; keep it that way before pushing. `npm run build` uses esbuild/Vite and does NOT type-check, so `tsc` is the only thing catching type regressions.
- A clean `format:check` is required — run `prettier --write` on new/changed files before committing or CI fails.
- `main` is protected (PRs required) but release pushes bypass it. Commit messages follow Conventional Commits (`feat`, `fix`, `docs`, `style`, `refactor`, `chore(release)`).

## Architecture

### Rust (`src-tauri/src`)

- `engine/`: the watch engine. Pure rules plus one tokio task (`runtime.rs`) that owns the state. It runs without a window; the webview is destroyed in the tray, so anything that must work there belongs in Rust.
- `twitch/`: `client.rs` (GQL/persisted queries, cookies, integrity), `service.rs` (inventory, channels, claim, watch ping), `user_pubsub.rs` (live drop progress and claims), `tracker.rs` (live channel lists), `auth.rs` + `profile.rs` (device login and which Twitch client a session talks as).
- `storage/`: the JSON files and the one-time import of version 4 data from `%APPDATA%\droppilot`.
- `app/`: commands, login window, updates (`stable`/`preview` channels), alerts and webhooks, autostart, logs (`logs/engine.log` in the data folder).
- `windows/hooks.nsh` makes the update from the Electron app seamless; read its comments before touching it.
- To test with a copy of the data, set `DROPPILOT_DATA_DIR`. Such runs leave the autostart alone.

The **watch engine** (auto-select / auto-switch / stall recovery / target suppression) is the most subtle subsystem. Read `docs/watch-engine.md` and `docs/watch-flow.puml` before changing anything in `engine/`: the suppression reducer (`watch_engine.rs`) and stall recovery (`stall.rs`) have non-obvious bounce-prevention rules.

### UI (`src/renderer`)

- Feature folders in `features/` (overview, inventory, priority, stats, settings, debug, …); shared code in `shared/` (hooks, domain logic, UI components, i18n, utils). Code without UI dependencies lives in `src/shared/` (settings schema, release history, error codes).
- **The UI never talks to the network.** It calls `window.appApi.*`, built in `shared/platform/appApi.ts` (types in `appApiTypes.ts`); every channel is a Tauri command in `src-tauri/src/app/commands.rs`. A new call needs the command, its registration in `main.rs`, the type and the mapping.
- `shared/platform/engineStore.ts` holds the engine snapshot that Rust pushes. `shared/hooks/app/useAppModel.ts` is the central composition hook that `App.tsx` and the views consume.
- **Demo mode** runs no engine: `shared/platform/demoEngine.ts` fills the engine store with sample data and applies the overview's commands (pause, resume, pick a channel) to it. `shared/hooks/app/engineHooks.ts` reads the snapshot the same way in both modes. Engine rules live only in Rust.

### Design system

`src/renderer/app.css` defines `--dp-*` design tokens (bg/border/text/accent/signal/radius) for light+dark themes. **Use `--dp-*` tokens and the `dp-*` Button/Pill variants** for new UI — a legacy shadcn token set (`background`, `border`, `muted-foreground`, generic button variants) still exists but produces an off-palette look; prefer `--dp-*`. Tailwind v4 (config via `app.css` + `postcss.config.cjs`).

### i18n

The texts are flat key→string dictionaries, one JSON file per language in `src/shared/locales/` (`en`, `de`, `es`, `fr`, `it`, `pl`, `pt-BR`, `ru`, `tr`); `src/shared/languages.ts` lists the languages. Add every new key to **every** file, with the same placeholders (`i18n.test.ts` checks both). User-facing release notes from GitHub render as-is (English) — only UI chrome is translated.

- `src/renderer/shared/i18n.tsx` bundles English (the fallback) and German (the default) and loads the others on first use (`loadLanguage`).
- Rust shows its own texts (notifications, tray) from the same files: `src-tauri/build.rs` copies the keys it needs, `app/texts.rs` looks them up.
- Counts have no plural rules beyond `.one` / `.other`. Where a language needs more forms (Polish, Russian), word the `.other` text so it fits any number ("dropy: {count}").
- A new language is a new JSON file plus its entry in `languages.ts`. Check its layout in the UI: long words must fit at 900 px.

## Testing convention

Tests are Vitest and cover **pure functions, not rendered hooks/components** — `@testing-library/react` is not a dependency. When adding logic, extract it into a pure, exported function (in `shared/domain/`, `shared/` , or a `*.ts` helper next to the hook) and unit-test that; keep the hook/component a thin wrapper. Existing examples: `demoEngine.test.ts`, `releaseHistory.test.ts`, `farmPlan.test.ts`.

## Working style

- **Plan non-trivial work first.** For anything with 3+ steps or an architectural choice, write the approach down before coding. If a task goes sideways, stop and re-plan instead of pushing through.
- **Prove it works before calling it done.** Run the tests, read the output/logs, and for behavioral changes diff against the previous behavior — don't claim success on assertions alone. Remember the CI gotchas above: CI won't catch type errors or PR regressions for you, so verify locally.
- **Fix root causes, not symptoms.** No temporary patches or papered-over failures. Given a bug, trace the logs/failing tests and resolve it rather than asking for hand-holding.
- **Keep changes minimal and focused.** Touch only what the task needs; don't bundle unrelated refactors. Prefer the simplest change that's correct.
- **Aim for elegance on non-trivial changes** — pause and ask whether there's a cleaner approach — but don't over-engineer simple, obvious fixes.

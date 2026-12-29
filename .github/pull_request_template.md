## What changes

<!-- What does a user notice? What changed in the code, in a few lines? -->

## Checklist

- [ ] A line under `## [Unreleased]` in `CHANGELOG.md` (only for user-facing changes)
- [ ] `npm run lint`, `npm run format:check`, `npm run typecheck`, `npm test`
- [ ] For Rust changes: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- [ ] New UI text in every language (`src/shared/locales`)

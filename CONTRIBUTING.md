# Contributing

Thanks for helping improve Skill Cabinet.

## Quick guidelines

- **Small, focused PRs** — one logical change per PR.
- **Tests first** — add a test for any new behavior in `crates/core/src/...` or `test/`.
- **Run locally** — `cargo check --workspace && cargo test --workspace && cargo clippy --workspace && cargo fmt --check` before pushing.
- **Conventional commits** — `feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`.

## Architecture notes

- **Core crate** (`crates/core`) has no GUI dependencies. Keep it that way.
- **Commands** in `src-tauri/src/main.rs` are thin wrappers: validate input, call core, return `Result`.
- **UI** in `src/renderer/` is vanilla HTML/CSS/JS. No framework, no build step.
- **State** lives in `~/.local/share/skill-cabinet/state/` (or platform equivalent). One JSON file per key.

## Adding a new command

1. Add the function to the right module in `crates/core/src/`.
2. Export it from `crates/core/src/lib.rs`.
3. Add a `#[tauri::command]` wrapper in `src-tauri/src/main.rs`.
4. Register it in `tauri::generate_handler![]`.
5. Call it from `src/renderer/app.js` via `window.__TAURI__.invoke()`.

## Testing

```bash
# Core crate
cargo test -p skill-cabinet-core

# Full workspace
cargo test --workspace

# Node tests (frontmatter, paths, store)
node --test test/
```

## Code style

```bash
cargo fmt
cargo clippy -D warnings
```

## License

By contributing, you agree that your contributions will be licensed under the MIT License.

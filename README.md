# Skill Cabinet

> Browse community Agent Skills on GitHub and install them into Claude Code — personal or per-project.

A desktop app that lets you discover, preview and install [Agent Skills](https://docs.claude.com/en/docs/claude-code/skills) from any public GitHub repository into your local `.claude/skills` folders.

## What it does

- **Scan any GitHub repo** — paste `owner/repo` or a GitHub URL; it finds every `SKILL.md` inside.
- **Preview before install** — see the frontmatter, description, version, companion files and the full markdown.
- **Install to personal or project** — one click puts the skill folder into `~/.claude/skills` or `<your-project>/.claude/skills`.
- **Updates & uninstall** — check managed skills for upstream changes, update or remove them cleanly.
- **Write your own** — a built-in editor with live preview generates a valid `SKILL.md` scaffold.
- **No account required** — works anonymously (60 GitHub calls/hour). Add a `gh` CLI token or `GITHUB_TOKEN` to raise the limit to 5,000/hour.

## Architecture

```
Skill Cabinet
├── crates/core          # Rust engine (no GUI)
│   ├── archive          # tarball unpack, file hashing, commit pinning
│   ├── catalog          # curated starter shelf + skill templates
│   ├── frontmatter      # SKILL.md YAML parsing (no serde_yaml dependency in hot path)
│   ├── github           # GitHub REST client with ETag caching + rate limiting
│   ├── installer        # inspect / preview / install / update / uninstall
│   ├── paths            # ~/.claude/skills & <project>/.claude/skills resolution
│   ├── scanner          # reads installed skills from disk, cross-refs registry
│   └── state            # JSON file store (settings, registry, ETag cache)
└── src-tauri            # Tauri 2 desktop shell (Rust + WebView)
    ├── src/main.rs      # command handlers (all async, return Result)
    └── tauri.conf.json  # window, CSP, bundle config
└── src/renderer         # vanilla HTML/CSS/JS (no framework)
    ├── index.html       # three tabs: Browse / Installed / Write
    ├── styles.css       # custom tokens, dark/light, SF Pro / Bricolage / Plex Mono
    └── app.js           # IPC bridge → Rust commands, state machine
```

## Quick start

### Windows (PowerShell)

```powershell
# 1. Install Rust
winget install Rustlang.Rust.GNU
# or download from https://rustup.rs

# 2. Clone & build (WebView2 is built into Windows 10/11)
git clone https://github.com/z1bfrr/Claude-Hub.git
cd Claude-Hub
cargo build --release

# 3. Run
.\target\release\skill-cabinet.exe
```

### Linux (Ubuntu/Debian)

```bash
# 1. Install Rust (if needed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"

# 2. System deps
sudo apt-get update && sudo apt-get install -y \
  libwebkit2gtk-4.1-dev libgtk-4-dev libappindicator3-dev librsvg2-dev \
  patchelf pkg-config libssl-dev

# 3. Clone & build
git clone https://github.com/z1bfrr/Claude-Hub.git
cd Claude-Hub
npm install          # only for fonts + typecheck
cargo build --release

# 4. Run
./target/release/skill-cabinet
```

### macOS

```bash
# 1. Install Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"

# 2. Clone & build
git clone https://github.com/z1bfrr/Claude-Hub.git
cd Claude-Hub
cargo build --release

# 3. Run
./target/release/skill-cabinet
```

## Project layout

```
.
├── Cargo.toml                 # workspace root
├── crates/
│   └── core/                  # engine crate (library)
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs
│           ├── archive.rs
│           ├── catalog.rs
│           ├── frontmatter.rs
│           ├── github.rs
│           ├── installer.rs
│           ├── paths.rs
│           ├── scanner.rs
│           └── state.rs
├── src-tauri/
│   ├── Cargo.toml
│   ├── build.rs
│   ├── tauri.conf.json
│   └── src/
│       └── main.rs
├── src/renderer/
│   ├── index.html
│   ├── styles.css
│   ├── app.js
│   └── fonts/
└── test/
    ├── unit.test.js           # Node unit tests (frontmatter, paths, store)
    └── smoke-main.js          # Electron smoke test (legacy)
```

## Development

```bash
# Run tests
cargo test --workspace
node --test test/

# Dev UI with hot reload (Electron)
npm run dev

# Dev Rust only
cargo run --release

# Lint
cargo clippy --workspace
cargo fmt --check
```

## Building a distributable

```bash
# Linux (AppImage / deb / rpm)
cargo tauri build

# Windows (NSIS installer)
cargo tauri build --target x86_64-pc-windows-gnu

# macOS (DMG)
cargo tauri build --target aarch64-apple-darwin
```

## License

MIT — see `LICENSE`.

---

*Skill Cabinet is not affiliated with Anthropic. "Claude Code" and "Agent Skills" are trademarks of Anthropic, PBC.*

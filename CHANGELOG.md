# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] - 2026-12-03

### Added
- Initial release
- Browse GitHub repositories for Agent Skills (`SKILL.md` files)
- Preview skill frontmatter, description, version, companions, and full markdown
- Install skills to personal (`~/.claude/skills`) or project (`.claude/skills`) scope
- Check for updates on managed skills; update or uninstall
- Write new skills with live preview and scaffold generation
- GitHub token support (gh CLI or GITHUB_TOKEN) to raise rate limits
- Dark/light theme, SF Pro / Bricolage Grotesque / IBM Plex Mono fonts
- Starter shelf with curated repositories (Anthropic skills, Awesome Claude Skills, Marketing skills, Superpowers, Hallmark)
- Full system architecture in Rust (core) + Tauri 2 (shell) + vanilla renderer

### Fixed
- N/A

### Changed
- N/A

### Removed
- N/A

---

[1.0.0]: https://github.com/wxkesh07/Skill-cabinet/releases/tag/v1.0.0

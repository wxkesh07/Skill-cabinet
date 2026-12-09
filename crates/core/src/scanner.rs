use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::archive::hex_hash;
use crate::frontmatter::read_metadata;
use crate::paths::claude_paths_in;
use crate::state::State;

/// A skill as it exists on disk, with enough metadata for the UI to show
/// managed/unmanaged/broken badges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledSkill {
    pub folder: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub dir: String,
    pub scope: String,
    pub scope_root: String,
    pub sha: String,
    pub files: u32,
    pub bytes: u64,
    pub modified_at: Option<String>,
    pub managed: bool,
    pub repo: Option<String>,
    pub ref_: Option<String>,
    pub commit: Option<String>,
    pub skill_path: Option<String>,
    pub installed_at: Option<String>,
    pub broken: bool,
}

pub struct Scanner {
    state: Arc<State>,
}

impl Scanner {
    pub fn new(state: Arc<State>) -> Self {
        Self { state }
    }

    pub fn scan(&self, home: Option<&Path>, project: Option<&Path>) -> Vec<InstalledSkill> {
        let paths = claude_paths_in(home, project);
        let mut out = Vec::new();
        let roots = vec![
            (paths.personal.clone(), "personal".to_string()),
            (
                paths.project.unwrap_or_default(),
                "project".to_string(),
            ),
        ];
        for (root, scope) in roots {
            if !root.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in entries.flatten() {
                let folder = entry.file_name().to_string_lossy().to_string();
                if folder.starts_with(".skill-cabinet-") {
                    continue;
                }
                let dir = root.join(&folder);
                let skill_file = dir.join("SKILL.md");
                if !skill_file.is_file() {
                    out.push(InstalledSkill {
                        name: folder.clone(),
                        folder,
                        dir: dir.to_string_lossy().to_string(),
                        scope: scope.clone(),
                        scope_root: root.to_string_lossy().to_string(),
                        sha: String::new(),
                        files: count_files(&dir),
                        bytes: dir_bytes(&dir),
                        modified_at: mtime(&skill_file),
                        managed: false,
                        repo: None,
                        ref_: None,
                        commit: None,
                        skill_path: None,
                        installed_at: None,
                        broken: true,
                        description: "This folder has no SKILL.md, so Claude Code will not load it.".into(),
                        version: String::new(),
                    });
                    continue;
                }
                let markdown = std::fs::read_to_string(&skill_file).unwrap_or_default();
                let meta = read_metadata(&markdown, &folder);
                let sha = hex_hash(markdown.as_bytes());
                let entry = self.state.registry().into_iter().find(|e| {
                    std::fs::canonicalize(&e.dir)
                        .map(|d| d == std::fs::canonicalize(&dir).unwrap_or_default())
                        .unwrap_or(false)
                });
                out.push(InstalledSkill {
                    folder: folder.clone(),
                    name: meta.name,
                    description: meta.description,
                    version: meta.version,
                    dir: dir.to_string_lossy().to_string(),
                    scope: scope.clone(),
                    scope_root: root.to_string_lossy().to_string(),
                    sha,
                    files: count_files(&dir),
                    bytes: dir_bytes(&dir),
                    modified_at: mtime(&skill_file),
                    managed: entry.is_some(),
                    repo: entry.as_ref().map(|e| e.repo.clone()),
                    ref_: entry.as_ref().map(|e| e.ref_.clone()),
                    commit: entry.as_ref().map(|e| e.commit.clone()),
                    skill_path: entry.as_ref().map(|e| e.skill_path.clone()),
                    installed_at: entry.as_ref().map(|e| e.installed_at.clone()),
                    broken: false,
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

fn count_files(dir: &Path) -> u32 {
    let mut n = 0u32;
    fn walk(d: &Path, n: &mut u32) {
        if let Ok(entries) = std::fs::read_dir(d) {
            for e in entries.flatten() {
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    walk(&e.path(), n);
                } else {
                    *n += 1;
                }
            }
        }
    }
    walk(dir, &mut n);
    n
}

fn dir_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    fn walk(d: &Path, total: &mut u64) {
        if let Ok(entries) = std::fs::read_dir(d) {
            for e in entries.flatten() {
                let p = e.path();
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    walk(&p, total);
                } else if let Ok(meta) = std::fs::metadata(&p) {
                    *total += meta.len();
                }
            }
        }
    }
    walk(dir, &mut total);
    total
}

fn mtime(file: &Path) -> Option<String> {
    std::fs::metadata(file)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Entry, State, Store};

    #[test]
    fn scanner_reports_managed_local_and_broken() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let personal = home.path().join(".claude/skills");
        std::fs::create_dir_all(&personal).unwrap();
        std::fs::create_dir_all(personal.join("pdf")).unwrap();
        std::fs::write(personal.join("pdf/SKILL.md"), "---\nname: pdf\ndescription: \"PDF things\"\n---\n# PDF\n").unwrap();
        std::fs::create_dir_all(personal.join("handmade")).unwrap();
        std::fs::write(personal.join("handmade/SKILL.md"), "# Handmade\n\nBy hand.\n").unwrap();
        std::fs::create_dir_all(personal.join("not-a-skill")).unwrap();

        let state_dir = tempfile::tempdir().unwrap();
        let store = Store::new(state_dir.path().join("state"));
        let state = State::new(store);
        state.add_entry(Entry {
            folder: "pdf".into(),
            dir: personal.join("pdf").to_string_lossy().to_string(),
            name: "pdf".into(),
            repo: "anthropics/skills".into(),
            ..Default::default()
        });

        let list = Scanner::new(state).scan(Some(home.path()), Some(project.path()));
        let pdf = list.iter().find(|s| s.folder == "pdf").unwrap();
        let handmade = list.iter().find(|s| s.folder == "handmade").unwrap();
        let broken = list.iter().find(|s| s.folder == "not-a-skill").unwrap();
        assert!(pdf.managed);
        assert_eq!(pdf.repo.as_deref(), Some("anthropics/skills"));
        assert!(!handmade.managed);
        assert!(broken.broken);
    }
}

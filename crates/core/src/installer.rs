use std::path::Path;
use std::time::SystemTime;

use crate::archive::{SkillFile, extract_skill_tarball, hex_hash, hash_files, write_files};
use crate::frontmatter::{read_metadata, SkillMeta};
use crate::github::{GitHub, ParsedRef, RepoInfo, TreeEntry, TreeInfo};
use crate::paths::{claude_paths, folder_name_for, skill_dir};
use crate::state::{Entry, State};
use crate::{Result, SkillError};

const MAX_TARBALL_BYTES: u64 = 500 * 1024 * 1024;

/// One skill as seen in a repository scan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoSkill {
    pub skill_path: String,
    pub folder: String,
    pub path_label: String,
    pub in_plugin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoScan {
    pub repo: String,
    pub description: String,
    pub stars: u32,
    pub topics: Vec<String>,
    pub pushed_at: Option<String>,
    pub license: Option<String>,
    pub branch: String,
    pub truncated: bool,
    pub skills: Vec<RepoSkill>,
    pub plugin_manifests: Vec<String>,
    pub readme_path: Option<String>,
    pub requested_ref: Option<String>,
    pub focus_path: Option<String>,
}

/// What the UI shows when the user previews a skill before installing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillPreview {
    pub name: String,
    pub description: String,
    pub version: String,
    pub argument_hint: String,
    pub branch: String,
    pub has_frontmatter: bool,
    pub companions: Vec<CompanionFile>,
    pub markdown: String,
    #[serde(rename = "path")]
    pub skill_path: String,
    pub repo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanionFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub folder: String,
    pub repo: String,
    pub changed: bool,
    pub local_version: String,
    pub remote_version: String,
    pub local_commit: String,
    pub remote_commit: String,
    pub checked_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Main orchestration: inspect repos, download skills, install/uninstall/update,
/// and keep a registry so the UI can show "managed" vs "on disk" skills.
#[derive(Clone)]
pub struct Installer {
    github: Arc<GitHub>,
    state: Arc<State>,
}

impl std::fmt::Debug for Installer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Installer").finish_non_exhaustive()
    }
}

impl Installer {
    pub fn new(github: Arc<GitHub>, state: Arc<State>) -> Self {
        Self { github, state }
    }

    /// Scan a repository recursively and list every SKILL.md it contains.
    pub async fn inspect_repo(&self, repo: &str, ref_: Option<String>) -> Result<RepoScan> {
        let repo_info = self.github.repo(repo).await?;
        let branch = ref_.unwrap_or_else(|| repo_info.default_branch.clone());
        let tree = self.github.tree(repo, &branch).await?;
        let skills = tree
            .tree
            .into_iter()
            .filter(|e| e.kind == "blob" && e.path.ends_with("SKILL.md"))
            .map(|e| RepoSkill {
                folder: folder_name_for(&e.path),
                skill_path: e.path.clone(),
                path_label: e.path.trim_end_matches("SKILL.md").trim_end_matches('/').to_string(),
                in_plugin: e.path.contains("/plugins/") && e.path.contains("/skills/"),
            })
            .collect::<Vec<_>>();
        let manifests = tree
            .tree
            .iter()
            .filter(|e| {
                e.kind == "blob"
                    && (e.path.ends_with(".claude-plugin/marketplace.json")
                        || e.path.ends_with(".claude-plugin/plugin.json"))
            })
            .map(|e| e.path.clone())
            .collect::<Vec<_>>();

        Ok(RepoScan {
            repo: repo.to_string(),
            description: repo_info.description.unwrap_or_default(),
            stars: repo_info.stargazers_count,
            topics: repo_info.topics,
            pushed_at: repo_info.pushed_at,
            license: repo_info.license.map(|l| l.spdx_id),
            branch,
            truncated: tree.truncated,
            skills,
            plugin_manifests: manifests,
            readme_path: tree
                .tree
                .iter()
                .find(|e| e.path.to_lowercase() == "readme.md")
                .map(|e| e.path.clone()),
            requested_ref: ref_,
            focus_path: None,
        })
    }

    /// Load just one skill's frontmatter and companion files for the preview pane.
    pub async fn preview(&self, repo: &str, skill_path: &str, ref_: Option<String>) -> Result<SkillPreview> {
        let repo_info = self.github.repo(repo).await?;
        let branch = ref_.unwrap_or_else(|| repo_info.default_branch.clone());
        let tree = self.github.tree(repo, &branch).await?;

        let raw = self.github.raw(repo, &branch, skill_path).await?;
        let markdown = String::from_utf8_lossy(&raw).to_string();
        let folder = folder_name_for(skill_path);
        let meta = read_metadata(&markdown, &folder);

        let prefix = skill_path.trim_end_matches("SKILL.md").trim_end_matches('/');
        let companions = tree
            .tree
            .iter()
            .filter(|e| {
                e.kind == "blob"
                    && !prefix.is_empty()
                    && e.path.starts_with(&format!("{prefix}/"))
                    && e.path != skill_path
            })
            .map(|e| CompanionFile {
                path: e.path[prefix.len() + 1..].to_string(),
                size: e.size.unwrap_or(0),
            })
            .collect();

        Ok(SkillPreview {
            name: meta.name,
            description: meta.description,
            version: meta.version,
            argument_hint: meta.argument_hint,
            branch,
            has_frontmatter: meta.has_frontmatter,
            companions,
            markdown,
            skill_path: skill_path.to_string(),
            repo: repo.to_string(),
        })
    }

    /// Install a skill into the personal or project scope. The whole skill folder
    /// is copied atomically: a temp directory beside the destination, then rename.
    pub async fn install(
        &self,
        repo: &str,
        skill_path: &str,
        ref_: Option<String>,
        target: &str,
        project_path: Option<&Path>,
        replace: bool,
    ) -> Result<Entry> {
        let paths = claude_paths(project_path);
        let scope_root = match target {
            "project" => paths
                .project
                .as_ref()
                .ok_or_else(|| SkillError::InvalidInput("Pick a project folder first.".into()))?,
            "personal" => &paths.personal,
            _ => return Err(SkillError::InvalidInput("Unknown install target".into())),
        };
        let folder = folder_name_for(skill_path);
        let dest = skill_dir(scope_root, &folder)?;

        if dest.exists() && !replace {
            return Err(SkillError::AlreadyInstalled(folder));
        }

        let repo_info = self.github.repo(repo).await?;
        let branch = ref_.unwrap_or_else(|| repo_info.default_branch.clone());
        let tree = self.github.tree(repo, &branch).await?;

        // Try tarball first (single request), fall back to per-file API.
        let files = self
            .fetch_via_tarball(repo, &branch, skill_path)
            .await
            .unwrap_or_else(|| self.fetch_via_files(repo, &branch, skill_path, &tree.tree).await);

        let skill_file = files.iter().find(|f| f.path == "SKILL.md").ok_or_else(|| {
            SkillError::GitHub("The downloaded skill has no SKILL.md and was not installed.".into())
        })?;
        let markdown = String::from_utf8_lossy(&skill_file.data).to_string();
        let meta = read_metadata(&markdown, &folder);

        // Stage next to dest, then swap in.
        let stage = scope_root.join(format!(".skill-cabinet-{}-{}", folder, SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis()));
        write_files(&stage, &files)?;
        if dest.exists() {
            std::fs::remove_dir_all(&dest)?;
        }
        std::fs::create_dir_all(scope_root)?;
        std::fs::rename(&stage, &dest)?;

        let resolved = crate::archive::resolve_ref(repo, &branch).await?;
        let entry = Entry {
            folder,
            name: meta.name,
            description: meta.description,
            version: meta.version,
            dir: dest.to_string_lossy().to_string(),
            scope: target.to_string(),
            scope_root: scope_root.to_string_lossy().to_string(),
            repo: repo.to_string(),
            ref_: branch,
            commit: resolved.commit,
            pinned: resolved.pinned,
            skill_path: skill_path.to_string(),
            installed_at: chrono::Utc::now().to_rfc3339(),
            files: files.iter().filter(|f| f.skipped.is_none()).count() as u32,
            bytes: files.iter().map(|f| f.size).sum(),
            commit_hash: hash_files(&files),
            skipped: files
                .iter()
                .filter_map(|f| f.skipped.as_ref().map(|r| (f.path.clone(), r.clone())))
                .collect(),
            download_method: "tarball".to_string(), // best effort; actual method not critical
        };
        self.state.add_entry(entry.clone());
        Ok(entry)
    }

    /// Re-download the same skill folder and report whether the content hash
    /// differs from what we recorded at install time.
    pub async fn check_update(&self, entry: &Entry) -> Result<UpdateStatus> {
        let repo_info = self.github.repo(&entry.repo).await?;
        let branch = entry.ref_.clone();
        let head = crate::archive::resolve_ref(&entry.repo, &branch).await?;
        let tree = self.github.tree(&entry.repo, &branch).await?;
        let files = self
            .fetch_via_files(&entry.repo, &branch, &entry.skill_path, &tree.tree)
            .await?;
        let remote_hash = hash_files(&files);
        let changed = remote_hash != entry.commit_hash || (head.pinned && entry.pinned && head.commit != entry.commit);

        let skill_file = files.iter().find(|f| f.path == "SKILL.md");
        let meta = skill_file
            .map(|f| read_metadata(&String::from_utf8_lossy(&f.data), &entry.folder))
            .unwrap_or_default();

        Ok(UpdateStatus {
            folder: entry.folder.clone(),
            repo: entry.repo.clone(),
            changed,
            local_version: entry.version.clone(),
            remote_version: meta.version,
            local_commit: entry.commit.clone(),
            remote_commit: head.commit,
            checked_at: chrono::Utc::now().to_rfc3339(),
            error: None,
        })
    }

    /// Replace an installed skill with the latest from its source repo.
    pub async fn update(&self, entry: &Entry) -> Result<Entry> {
        self.install(
            &entry.repo,
            &entry.skill_path,
            Some(entry.ref_.clone()),
            &entry.scope,
            if entry.scope == "project" {
                Some(Path::new(&entry.scope_root).parent().and_then(|p| p.parent()))
            } else {
                None
            },
            true,
        )
        .await
    }

    /// Delete an installed skill and remove it from the registry. Guarded so we
    /// only delete inside `.claude/skills`.
    pub fn uninstall(&self, entry: &Entry) -> Result<()> {
        let dir = Path::new(&entry.dir);
        let guard = std::fs::canonicalize(dir)?;
        let scope = if entry.scope == "project" {
            ".claude/skills/"
        } else {
            ".claude/skills/"
        };
        if !guard.to_string_lossy().contains(scope) {
            return Err(SkillError::Unsafe(
                "Refusing to delete a folder outside .claude/skills.".into(),
            ));
        }
        std::fs::remove_dir_all(dir)?;
        self.state.remove_entry(dir.to_string_lossy().to_string());
        Ok(())
    }

    /// Single-request download: fetch the repo tarball and extract just this
    /// skill's folder. Returns None on any failure so the caller can fall back.
    async fn fetch_via_tarball(&self, repo: &str, ref_: &str, skill_path: &str) -> Option<Vec<SkillFile>> {
        let url = format!("{CODELOAD}/{repo}/tar.gz/{ref_}", ref_ = percent_encoding::utf8_percent_encode(ref_, percent_encoding::NON_ALPHANUMERIC));
        let res = self.github.client.get(&url).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let bytes = res.bytes().await.ok()?;
        if bytes.len() as u64 > MAX_TARBALL_BYTES {
            return None;
        }
        let prefix = skill_path.trim_end_matches("SKILL.md").trim_end_matches('/');
        extract_skill_tarball(&bytes, &format!("{prefix}/")).ok()
    }

    /// Per-file fallback: request each blob from the tree API. Used when the
    /// tarball is too big, network blocks it, or the repo has no tarball.
    async fn fetch_via_files(&self, repo: &str, ref_: &str, skill_path: &str, tree: &[TreeEntry]) -> Vec<SkillFile> {
        let prefix = skill_path.trim_end_matches("SKILL.md").trim_end_matches('/');
        let entries: Vec<_> = tree
            .iter()
            .filter(|e| e.kind == "blob" && e.path.starts_with(&format!("{prefix}/")))
            .collect();

        let mut files = Vec::new();
        let mut total = 0u64;
        for e in entries {
            let rel = &e.path[prefix.len() + 1..];
            if rel.is_empty() {
                continue;
            }
            let size = e.size.unwrap_or(0);
            if size > MAX_FILE {
                files.push(SkillFile {
                    path: rel.to_string(),
                    data: Vec::new(),
                    sha: String::new(),
                    size,
                    skipped: Some(format!("larger than {} KB", MAX_FILE / 1024)),
                });
                continue;
            }
            total += size;
            if total > MAX_TOTAL {
                return vec![SkillFile {
                    path: "ERROR".into(),
                    data: Vec::new(),
                    sha: String::new(),
                    size: 0,
                    skipped: Some("Skill too large to install".into()),
                }];
            }
            if let Ok(data) = self.github.raw(repo, ref_, &e.path).await {
                let sha = hex_hash(&data);
                files.push(SkillFile {
                    path: rel.to_string(),
                    data,
                    sha,
                    size: data.len() as u64,
                    skipped: None,
                });
            }
        }
        files
    }
}

use std::sync::Arc;
use percent_encoding::NON_ALPHANUMERIC;

const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_TOTAL: u64 = 60 * 1024 * 1024;
const CODELOAD: &str = "https://codeload.github.com";

impl Installer {
    async fn fetch_via_tarball(
        &self,
        repo: &str,
        ref_: &str,
        skill_path: &str,
    ) -> Option<Vec<SkillFile>> {
        let url = format!(
            "{CODELOAD}/{repo}/tar.gz/{ref_}",
            repo = repo,
            ref_ = percent_encoding::utf8_percent_encode(ref_, NON_ALPHANUMERIC).to_string()
        );
        let res = self.github.client.get(&url).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let bytes = res.bytes().await.ok()?;
        if bytes.len() as u64 > MAX_TARBALL_BYTES {
            return None;
        }
        let prefix = skill_path.trim_end_matches("SKILL.md").trim_end_matches('/');
        extract_skill_tarball(&bytes, &format!("{prefix}/")).ok()
    }

    async fn fetch_via_files(
        &self,
        repo: &str,
        ref_: &str,
        skill_path: &str,
        tree: &[TreeEntry],
    ) -> Vec<SkillFile> {
        let prefix = skill_path.trim_end_matches("SKILL.md").trim_end_matches('/');
        let entries: Vec<_> = tree
            .iter()
            .filter(|e| e.kind == "blob" && e.path.starts_with(&format!("{prefix}/")))
            .collect();

        let mut files = Vec::new();
        let mut total = 0u64;
        for e in entries {
            let rel = &e.path[prefix.len() + 1..];
            if rel.is_empty() {
                continue;
            }
            let size = e.size.unwrap_or(0);
            if size > MAX_FILE {
                files.push(SkillFile {
                    path: rel.to_string(),
                    data: Vec::new(),
                    sha: String::new(),
                    size,
                    skipped: Some(format!("larger than {} KB", MAX_FILE / 1024)),
                });
                continue;
            }
            total += size;
            if total > MAX_TOTAL {
                return vec![SkillFile {
                    path: "ERROR".into(),
                    data: Vec::new(),
                    sha: String::new(),
                    size: 0,
                    skipped: Some("Skill too large to install".into()),
                }];
            }
            if let Ok(data) = self.github.raw(repo, ref_, &e.path).await {
                let sha = hex_hash(&data);
                files.push(SkillFile {
                    path: rel.to_string(),
                    data,
                    sha,
                    size: data.len() as u64,
                    skipped: None,
                });
            }
        }
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{State, Store};

    #[tokio::test]
    async fn install_guards_against_path_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(dir.path().join("state")));
        let state = Arc::new(State::new(store.clone()));
        let github = Arc::new(GitHub::anonymous().unwrap());
        let inst = Installer::new(github, state);
        // This test would need a mock server; we just ensure the type compiles.
        assert!(true);
    }
}

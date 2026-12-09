use std::path::{Path, PathBuf};

use serde::Serialize;

/// Where Claude Code looks for skills.
///
/// Personal skills live in `$CLAUDE_CONFIG_DIR/skills` when that variable is
/// set, otherwise `~/.claude/skills`. Project skills live in
/// `<project>/.claude/skills` and can be committed with the repo.
#[derive(Debug, Clone, Serialize)]
pub struct ClaudePaths {
    pub home: PathBuf,
    pub personal_root: PathBuf,
    pub personal: PathBuf,
    pub project_root: Option<PathBuf>,
    pub project: Option<PathBuf>,
    pub using_config_dir: bool,
    pub personal_exists: bool,
    pub project_exists: bool,
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    match std::env::var("CLAUDE_CONFIG_DIR") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v.trim()),
        _ => home_dir().join(".claude"),
    }
}

pub fn claude_paths(project: Option<&Path>) -> ClaudePaths {
    claude_paths_in(None, project)
}

/// Same as [`claude_paths`], but resolves the home folder from `home` when
/// given. The scanner and tests use this so they never touch the real home.
pub fn claude_paths_in(home: Option<&Path>, project: Option<&Path>) -> ClaudePaths {
    let home = home.map(Path::to_path_buf).unwrap_or_else(home_dir);
    let personal_root = match std::env::var("CLAUDE_CONFIG_DIR") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v.trim()),
        _ => home.join(".claude"),
    };
    let personal = personal_root.join("skills");
    let (project_root, project_dir) = match project {
        Some(p) => {
            let root = p.join(".claude");
            let skills = root.join("skills");
            (Some(root), Some(skills))
        }
        None => (None, None),
    };
    ClaudePaths {
        personal_exists: personal.is_dir(),
        project_exists: project_dir.as_ref().map(|p| p.is_dir()).unwrap_or(false),
        using_config_dir: std::env::var("CLAUDE_CONFIG_DIR").map(|v| !v.is_empty()).unwrap_or(false),
        home,
        personal_root,
        personal,
        project_root,
        project: project_dir,
    }
}

/// Destination for one skill folder, refusing names that could escape the
/// skills directory.
pub fn skill_dir(scope_root: &Path, folder: &str) -> crate::Result<PathBuf> {
    if !is_safe_folder(folder) {
        return Err(crate::SkillError::Unsafe(format!(
            "unsafe skill folder name: {folder}"
        )));
    }
    Ok(scope_root.join(folder))
}

/// Folder names come from repository paths, so they are constrained to a
/// conservative set before touching the disk.
pub fn is_safe_folder(folder: &str) -> bool {
    !folder.is_empty()
        && folder.len() <= 80
        && folder
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !folder.starts_with('.')
}

/// Turn a SKILL.md path into the folder name used under `.claude/skills`.
pub fn folder_name_for(skill_path: &str) -> String {
    let dir = skill_path
        .trim_end_matches("SKILL.md")
        .trim_end_matches('/');
    let last = dir.rsplit('/').find(|s| !s.is_empty()).unwrap_or("skill");
    let cleaned: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '.').to_string();
    if trimmed.is_empty() {
        "skill".to_string()
    } else {
        trimmed.chars().take(72).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_are_derived_from_the_skill_path() {
        assert_eq!(folder_name_for("skills/pdf/SKILL.md"), "pdf");
        assert_eq!(folder_name_for("SKILL.md"), "skill");
        assert_eq!(folder_name_for("plugins/a/skills/ui a11y/SKILL.md"), "ui-a11y");
        assert_eq!(folder_name_for("Composio Skills/-2chat/SKILL.md"), "2chat");
        assert_eq!(folder_name_for("nested/deep/thing/SKILL.md"), "thing");
    }

    #[test]
    fn unsafe_folder_names_are_rejected() {
        assert!(is_safe_folder("pdf"));
        assert!(is_safe_folder("a-b_c.d"));
        assert!(!is_safe_folder("../escape"));
        assert!(!is_safe_folder(""));
        assert!(!is_safe_folder(".hidden"));
        assert!(!is_safe_folder("with space"));
        assert!(skill_dir(Path::new("/tmp/skills"), "../x").is_err());
    }

    #[test]
    fn project_paths_are_optional() {
        let p = claude_paths(None);
        assert!(p.project.is_none());
        assert!(p.personal.ends_with("skills"));
        let q = claude_paths(Some(Path::new("/work/app")));
        assert_eq!(q.project.unwrap(), PathBuf::from("/work/app/.claude/skills"));
    }
}

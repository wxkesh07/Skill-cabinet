use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Result, SkillError};

const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_TOTAL: u64 = 60 * 1024 * 1024;

/// A single file inside a skill folder (SKILL.md plus scripts, references, assets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillFile {
    pub path: String,
    pub data: Vec<u8>,
    pub sha: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

/// Inflate the gzip layer of a tarball and extract only the entries that belong
/// to the skill directory we want. The caller gives the prefix it expects, e.g.
/// "skills/pdf/" — everything else is ignored.
pub fn extract_skill_tarball(
    gzipped: &[u8],
    skill_prefix: &str,
) -> Result<Vec<SkillFile>> {
    let tar = GzDecoder::new(gzipped);
    let mut archive = tar::Archive::new(tar);
    let mut files = Vec::new();
    let mut total = 0u64;

    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.header().entry_type().is_file() {
            let path = entry.path()?.to_string_lossy().into_owned();
            let path_str = path.as_str();
            // Tarball has a top-level folder like "repo-<sha>/"
            let rel = if let Some(idx) = path_str.find('/') {
                &path_str[idx + 1..]
            } else {
                &path_str
            };
            if !rel.starts_with(skill_prefix) {
                continue;
            }
            let rel_path = &rel[skill_prefix.len()..];
            if rel_path.is_empty() || rel_path.ends_with('/') {
                continue;
            }

            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            if data.len() as u64 > MAX_FILE {
                files.push(SkillFile {
                    path: rel_path.to_string(),
                    data: Vec::new(),
                    sha: String::new(),
                    size: data.len() as u64,
                    skipped: Some(format!("larger than {} KB", MAX_FILE / 1024)),
                });
                continue;
            }
            total += data.len() as u64;
            if total > MAX_TOTAL {
                return Err(SkillError::GitHub("Skill too large to install".into()));
            }
            let sha = hex_hash(&data);
            let size = data.len() as u64;
            files.push(SkillFile {
                path: rel_path.to_string(),
                data,
                sha,
                size,
                skipped: None,
            });
        }
    }

    if files.is_empty() {
        return Err(SkillError::GitHub("No files found in skill folder".into()));
    }
    Ok(files)
}

/// Write files into `dir`, refusing anything that normalises outside it.
pub fn write_files(dir: &Path, files: &[SkillFile]) -> Result<usize> {
    std::fs::create_dir_all(dir)?;
    let root = std::fs::canonicalize(dir)?;
    let mut written = 0;
    for f in files {
        if f.skipped.is_some() {
            continue;
        }
        let abs = root.join(&f.path);
        let parent = abs.parent().unwrap_or(&root);
        std::fs::create_dir_all(parent)?;
        let parent = std::fs::canonicalize(parent)?;
        if parent != root && !parent.starts_with(&root) {
            return Err(SkillError::Unsafe(format!(
                "Refusing to write outside the skill folder: {}",
                f.path
            )));
        }
        std::fs::write(parent.join(abs.file_name().unwrap()), &f.data)?;
        written += 1;
    }
    Ok(written)
}

/// SHA-256 hex for content hashing and commit pinning.
pub fn hex_hash(data: &[u8]) -> String {
    let h = Sha256::digest(data);
    hex::encode(h)
}

/// Hash the whole skill (ordered by path) so we can detect remote changes.
pub fn hash_files(files: &[SkillFile]) -> String {
    let mut hasher = Sha256::new();
    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    for f in sorted {
        if f.skipped.is_some() {
            continue;
        }
        hasher.update(f.path.as_bytes());
        hasher.update(b"\0");
        hasher.update(f.sha.as_bytes());
    }
    hex::encode(hasher.finalize())
}

/// Ask git for the commit a branch or tag points at, so installs can be pinned.
pub async fn resolve_ref(repo: &str, ref_: &str) -> Result<ResolvedRef> {
    let clean = if ref_.is_empty() { "HEAD" } else { ref_ };
    if clean.len() >= 7 && clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(ResolvedRef {
            ref_: clean.to_string(),
            commit: clean.to_string(),
            pinned: true,
        });
    }
    let url = format!("https://github.com/{repo}.git");
    let output = std::process::Command::new("git")
        .args(["ls-remote", &url, clean])
        .output()
        .map_err(|e| SkillError::Io(e.to_string()))?;
    if !output.status.success() {
        return Ok(ResolvedRef {
            ref_: clean.to_string(),
            commit: clean.to_string(),
            pinned: false,
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let sha = stdout
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().next())
        .map(str::to_string);
    let pinned = sha.is_some();
    Ok(ResolvedRef {
        ref_: clean.to_string(),
        commit: sha.unwrap_or_else(|| clean.to_string()),
        pinned,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedRef {
    pub ref_: String,
    pub commit: String,
    pub pinned: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn tar_extract_filters_by_prefix() {
        let gz = make_gz_tar(&[
            ("repo-main/skills/foo/SKILL.md", b"# Foo"),
            ("repo-main/skills/foo/scripts/run.sh", b"echo hi"),
            ("repo-main/README.md", b"readme"),
        ]);
        let files = extract_skill_tarball(&gz, "skills/foo/").unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.iter().any(|f| f.path == "SKILL.md"));
        assert!(files.iter().any(|f| f.path == "scripts/run.sh"));
    }

    #[test]
    fn write_refuses_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let res = write_files(dir.path(), &[SkillFile {
            path: "../../escape.txt".into(),
            data: b"x".to_vec(),
            sha: "x".into(),
            size: 1,
            skipped: None,
        }]);
        assert!(res.is_err());
        assert!(res.unwrap_err().to_string().contains("outside"));
    }

    #[test]
    fn hash_is_deterministic_and_path_ordered() {
        let a = vec![
            SkillFile { path: "b".into(), data: b"1".to_vec(), sha: "sha1".into(), size: 1, skipped: None },
            SkillFile { path: "a".into(), data: b"2".to_vec(), sha: "sha2".into(), size: 1, skipped: None },
        ];
        let b = vec![
            SkillFile { path: "a".into(), data: b"2".to_vec(), sha: "sha2".into(), size: 1, skipped: None },
            SkillFile { path: "b".into(), data: b"1".to_vec(), sha: "sha1".into(), size: 1, skipped: None },
        ];
        assert_eq!(hash_files(&a), hash_files(&b));
        let c = vec![SkillFile { path: "a".into(), data: b"3".to_vec(), sha: "sha3".into(), size: 1, skipped: None }];
        assert_ne!(hash_files(&a), hash_files(&c));
    }

    fn make_gz_tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar = Vec::new();
        {
            let mut w = tar::Builder::new(&mut tar);
            for (name, body) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_path(name).unwrap();
                header.set_size(body.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                w.append(&header, *body).unwrap();
            }
            w.finish().unwrap();
        }
        let mut gz = Vec::new();
        {
            use flate2::write::GzEncoder;
            use flate2::Compression;
            let mut e = GzEncoder::new(&mut gz, Compression::default());
            e.write_all(&tar).unwrap();
            e.finish().unwrap();
        }
        gz
    }
}

use std::sync::Arc;

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, USER_AGENT};
use serde::{Deserialize, Serialize};

use crate::{Result, SkillError};

const API: &str = "https://api.github.com";
const RAW: &str = "https://raw.githubusercontent.com";

/// A small GitHub REST client. Unauthenticated calls are limited to 60/hr, so we
/// store ETags in the cache and serve 304s from disk. A token from the `gh` CLI
/// or the GITHUB_TOKEN env var raises the limit to 5,000/hr.
#[derive(Clone)]
pub struct GitHub {
    client: Arc<std::sync::RwLock<reqwest::Client>>,
    cache: Arc<dyn Cache>,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHub").finish_non_exhaustive()
    }
}

/// Cache is implemented by the app layer so tests can swap in memory.
pub trait Cache: Send + Sync + std::fmt::Debug {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn set(&self, key: &str, value: &[u8]);
    fn delete(&self, key: &str);
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RateInfo {
    pub remaining: Option<u32>,
    pub reset: u64,
    pub authenticated: bool,
}

impl GitHub {
    pub fn new(token: Option<String>, cache: Arc<dyn Cache>) -> Result<Self> {
        let client = Self::build_client(token.as_deref())?;
        Ok(Self {
            client: Arc::new(std::sync::RwLock::new(client)),
            cache,
        })
    }

    /// Swap the token on the shared client without rebuilding the app state.
    pub fn set_token(&self, token: Option<&str>) -> Result<()> {
        let client = Self::build_client(token)?;
        *self.client.write().expect("github client lock") = client;
        Ok(())
    }

    fn build_client(token: Option<&str>) -> Result<reqwest::Client> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/vnd.github+json"));
        headers.insert(
            USER_AGENT,
            HeaderValue::from_static("Skill-Cabinet/1.0 (+github.com)"),
        );
        if let Some(t) = token.filter(|s| !s.trim().is_empty()) {
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {t}"))
                    .map_err(|_| SkillError::InvalidInput("bad token".into()))?,
            );
        }
        reqwest::Client::builder()
            .default_headers(headers)
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| SkillError::Network(e.to_string()))
    }

    /// Convenience for the app: no cache, no token.
    pub fn anonymous() -> Result<Self> {
        Self::new(None, Arc::new(NoCache))
    }

    fn request(&self, url: &str) -> reqwest::RequestBuilder {
        let client = self.client.read().expect("github client lock");
        client.get(url)
    }

    async fn get(&self, url: &str, if_none_match: Option<&str>) -> Result<reqwest::Response> {
        let mut req = self.request(url);
        if let Some(etag) = if_none_match {
            req = req.header("If-None-Match", etag);
        }
        let res = req.send().await?;
        Ok(res)
    }

    async fn cached_get<T: for<'de> Deserialize<'de> + Serialize>(
        &self,
        url: &str,
    ) -> crate::Result<Option<T>> {
        let etag_key = format!("etag:{url}");
        let body_key = format!("body:{url}");

        let etag = self.cache.get(&etag_key).and_then(|b| String::from_utf8(b).ok());
        let res = self.get(url, etag.as_deref()).await?;

        if res.status() == reqwest::StatusCode::NOT_MODIFIED {
            let body = self
                .cache
                .get(&body_key)
                .and_then(|b| serde_json::from_slice(&b).ok());
            return Ok(body);
        }

        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(SkillError::NotFound("Repository or path not found on GitHub.".into()));
        }
        if res.status() == reqwest::StatusCode::FORBIDDEN || res.status() == 429 {
            let remaining = res
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok());
            if remaining == Some(0) {
                let reset = res
                    .headers()
                    .get("x-ratelimit-reset")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                let mins = ((reset * 1000).saturating_sub(now_ms()) / 60000).max(1);
                let authenticated = res.headers().get("x-ratelimit-used").is_some();
                return Err(SkillError::RateLimited {
                    reset_in_minutes: mins,
                    authenticated,
                });
            }
            // If we have a cached copy, use it.
            let body = self
                .cache
                .get(&body_key)
                .and_then(|b| serde_json::from_slice(&b).ok());
            return Ok(body);
        }
        if !res.status().is_success() {
            let status = res.status();
            let text = res.text().await.unwrap_or_default();
            return Err(SkillError::GitHub(format!(
                "GitHub returned {status}. {}",
                text.chars().take(200).collect::<String>()
            )));
        }

        let etag = res
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body: T = res.json().await?;
        if let Some(etag) = etag {
            self.cache.set(&etag_key, etag.as_bytes());
            self.cache.set(&body_key, &serde_json::to_vec(&body)?);
        }
        Ok(Some(body))
    }

    pub async fn repo(&self, full_name: &str) -> Result<RepoInfo> {
        let url = format!("{API}/repos/{full_name}");
        self.cached_get(&url)
            .await?
            .ok_or_else(|| SkillError::NotFound(format!("Repository {full_name} not found")))
    }

    pub async fn tree(&self, full_name: &str, branch: &str) -> Result<TreeInfo> {
        let url = format!(
            "{API}/repos/{full_name}/git/trees/{branch}?recursive=1",
            full_name = full_name,
            branch = utf8_percent_encode(branch, NON_ALPHANUMERIC)
        );
        self.cached_get(&url)
            .await?
            .ok_or_else(|| SkillError::NotFound("Tree not found".into()))
    }

    pub async fn search_repos(&self, query: &str, page: usize) -> Result<Vec<SearchRepo>> {
        let q = utf8_percent_encode(query, NON_ALPHANUMERIC);
        let url = format!("{API}/search/repositories?q={q}&sort=stars&order=desc&per_page=20&page={page}");
        let data: SearchResponse = self
            .cached_get(&url)
            .await?
            .ok_or_else(|| SkillError::GitHub("no search response".into()))?;
        Ok(data.items)
    }

    pub async fn rate(&self) -> Result<RateInfo> {
        let res = self.request(&format!("{API}/rate_limit")).send().await?;
        let remaining = res
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let reset = res
            .headers()
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let authenticated = res.headers().get("x-ratelimit-used").is_some();
        Ok(RateInfo {
            remaining,
            reset,
            authenticated,
        })
    }

    pub async fn user(&self) -> Result<UserInfo> {
        self.cached_get::<UserInfo>(&format!("{API}/user"))
            .await?
            .ok_or_else(|| SkillError::GitHub("not authenticated".into()))
    }

    /// Download a single file from the repository at a specific ref.
    pub async fn raw(&self, repo: &str, ref_: &str, path: &str) -> Result<Vec<u8>> {
        let url = format!(
            "{RAW}/{repo}/{ref_}/{path}",
            repo = repo,
            ref_ = utf8_percent_encode(ref_, NON_ALPHANUMERIC),
            path = path
                .split('/')
                .map(|s| utf8_percent_encode(s, NON_ALPHANUMERIC).to_string())
                .collect::<Vec<_>>()
                .join("/")
        );
        let res = self.request(&url).send().await?;
        if !res.status().is_success() {
            return Err(SkillError::GitHub(format!(
                "Could not download {path} (HTTP {})",
                res.status()
            )));
        }
        Ok(res.bytes().await?.to_vec())
    }

    /// Download an arbitrary URL (used for repository tarballs on codeload).
    pub async fn download(&self, url: &str, max_bytes: u64) -> Result<Option<Vec<u8>>> {
        let res = self.request(url).send().await?;
        if !res.status().is_success() {
            return Ok(None);
        }
        if res.content_length().is_some_and(|len| len > max_bytes) {
            return Ok(None);
        }
        let bytes = res.bytes().await?;
        if bytes.len() as u64 > max_bytes {
            return Ok(None);
        }
        Ok(Some(bytes.to_vec()))
    }
}

/// Parse "owner/repo", repo URLs, blob URLs pointing at a SKILL.md, and tree URLs.
pub fn parse_ref(input: &str) -> crate::Result<ParsedRef> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(SkillError::InvalidInput(
            "Paste a GitHub link or owner/repo.".into(),
        ));
    }
    if let Some((owner, repo)) = raw.split_once('/').filter(|(_, r)| !r.contains('/')) {
        return Ok(ParsedRef {
            repo: format!("{owner}/{repo}"),
            ref_: String::new(),
            subpath: String::new(),
        });
    }
    let url = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .or_else(|| raw.strip_prefix("www."))
        .unwrap_or(raw);
    if !url.starts_with("github.com/") {
        return Err(SkillError::InvalidInput(
            "Only github.com links are supported.".into(),
        ));
    }
    let parts: Vec<&str> = url
        .strip_prefix("github.com/")
        .unwrap_or(url)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() < 2 {
        return Err(SkillError::InvalidInput(
            "That link is missing the repository name.".into(),
        ));
    }
    let repo = format!("{}/{}", parts[0], parts[1].trim_end_matches(".git"));
    let (ref_, subpath) = if let Some(idx) = parts.iter().position(|p| *p == "tree" || *p == "blob") {
        if idx + 1 < parts.len() {
            let ref_ = parts[idx + 1].to_string();
            let subpath = parts[idx + 2..].join("/");
            (ref_, subpath)
        } else {
            (String::new(), String::new())
        }
    } else {
        (String::new(), String::new())
    };
    Ok(ParsedRef {
        repo,
        ref_,
        subpath,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedRef {
    pub repo: String,
    pub ref_: String,
    pub subpath: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoInfo {
    pub full_name: String,
    pub description: Option<String>,
    pub stargazers_count: u32,
    pub default_branch: String,
    pub pushed_at: Option<String>,
    pub topics: Vec<String>,
    pub license: Option<LicenseInfo>,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicenseInfo {
    pub spdx_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeInfo {
    pub tree: Vec<TreeEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeEntry {
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRepo {
    pub full_name: String,
    pub description: Option<String>,
    pub stargazers_count: u32,
    pub topics: Vec<String>,
    pub pushed_at: Option<String>,
    pub language: Option<String>,
    pub license: Option<LicenseInfo>,
    pub homepage: Option<String>,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SearchResponse {
    items: Vec<SearchRepo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserInfo {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone)]
struct NoCache;

impl Cache for NoCache {
    fn get(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn set(&self, _: &str, _: &[u8]) {}
    fn delete(&self, _: &str) {}
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn parses_owner_repo() {
        let p = parse_ref("anthropics/skills").unwrap();
        assert_eq!(p.repo, "anthropics/skills");
        assert_eq!(p.ref_, "");
        assert_eq!(p.subpath, "");
    }

    #[test]
    fn parses_blob_url() {
        let p = parse_ref("https://github.com/anthropics/skills/blob/main/skills/pdf/SKILL.md").unwrap();
        assert_eq!(p.repo, "anthropics/skills");
        assert_eq!(p.ref_, "main");
        assert_eq!(p.subpath, "skills/pdf/SKILL.md");
    }

    #[test]
    fn parses_tree_url() {
        let p = parse_ref("github.com/owner/repo/tree/dev/skills/foo").unwrap();
        assert_eq!(p.repo, "owner/repo");
        assert_eq!(p.ref_, "dev");
        assert_eq!(p.subpath, "skills/foo");
    }

    #[test]
    fn rejects_non_github() {
        assert!(parse_ref("https://gitlab.com/a/b").is_err());
    }

    #[test]
    fn rejects_empty() {
        assert!(parse_ref("").is_err());
    }

    #[test]
    fn sha256_stable() {
        let h1 = Sha256::digest(b"a");
        let h2 = Sha256::digest(b"a");
        assert_eq!(h1, h2);
    }
}

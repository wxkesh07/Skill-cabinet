use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::Result;
use serde::{Deserialize, Serialize};

/// Where the app keeps its tiny database: one JSON file per key.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl AsRef<Path>) -> Arc<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(Self { dir })
    }

    fn file(&self, key: &str) -> PathBuf {
        let safe = key
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
            .collect::<String>();
        self.dir.join(format!("{}.json", &safe[..safe.len().min(120)]))
    }

    pub fn get<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Option<T> {
        let file = self.file(key);
        if !file.exists() {
            return None;
        }
        let bytes = std::fs::read(file).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn set<T: Serialize + ?Sized>(&self, key: &str, value: &T) -> Result<()> {
        let file = self.file(key);
        let tmp = file.with_extension("tmp");
        let json = serde_json::to_vec_pretty(value)?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, file)?;
        Ok(())
    }

    pub fn delete(&self, key: &str) {
        let _ = std::fs::remove_file(self.file(key));
    }

    fn get_raw(&self, key: &str) -> Option<Vec<u8>> {
        std::fs::read(self.file(key)).ok()
    }

    fn set_raw(&self, key: &str, value: &[u8]) {
        let file = self.file(key);
        let tmp = file.with_extension("tmp");
        if std::fs::write(&tmp, value).is_ok() {
            let _ = std::fs::rename(tmp, file);
        }
    }
}

impl crate::github::Cache for Store {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.get_raw(key)
    }
    fn set(&self, key: &str, value: &[u8]) {
        self.set_raw(key, value);
    }
    fn delete(&self, key: &str) {
        let _ = std::fs::remove_file(self.file(key));
    }
}

const REGISTRY_KEY: &str = "registry";
const SETTINGS_KEY: &str = "settings";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub target: String,
    pub project_path: String,
    pub auto_check_updates: bool,
    pub token_from_gh_cli: bool,
    #[serde(default)]
    pub sources: Vec<CatalogSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogSource {
    pub repo: String,
    pub label: String,
    pub trust: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            target: "personal".into(),
            project_path: String::new(),
            auto_check_updates: true,
            token_from_gh_cli: false,
            sources: vec![
                CatalogSource {
                    repo: "anthropics/skills".into(),
                    label: "Anthropic skills".into(),
                    trust: "official".into(),
                },
                CatalogSource {
                    repo: "coreyhaines31/marketingskills".into(),
                    label: "Marketing skills".into(),
                    trust: "community".into(),
                },
                CatalogSource {
                    repo: "obra/superpowers-marketplace".into(),
                    label: "Superpowers marketplace".into(),
                    trust: "community".into(),
                },
            ],
        }
    }
}

/// One skill the app installed and tracks. The registry is a convenience index;
/// the disk is the truth, so skills installed by hand or by another tool show
/// up too, flagged as unfamiliar.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Entry {
    pub folder: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub dir: String,
    pub scope: String,
    pub scope_root: String,
    pub repo: String,
    pub ref_: String,
    pub commit: String,
    pub pinned: bool,
    pub skill_path: String,
    pub installed_at: String,
    pub files: u32,
    pub bytes: u64,
    pub commit_hash: String,
    #[serde(default)]
    pub skipped: Vec<(String, String)>,
    pub download_method: String,
    #[serde(default)]
    pub local: bool,
}

pub struct State {
    store: Arc<Store>,
}

impl State {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        Arc::new(Self { store })
    }

    pub fn settings(&self) -> Settings {
        self.store.get(SETTINGS_KEY).unwrap_or_default()
    }

    pub fn save_settings(&self, patch: &Settings) -> Result<Settings> {
        let mut current = self.settings();
        if !patch.theme.is_empty() {
            current.theme = patch.theme.clone();
        }
        if !patch.target.is_empty() {
            current.target = patch.target.clone();
        }
        if !patch.project_path.is_empty() {
            current.project_path = patch.project_path.clone();
        }
        // other fields set via dedicated IPC
        self.store.set(SETTINGS_KEY, &current)?;
        Ok(current)
    }

    pub fn registry(&self) -> Vec<Entry> {
        self.store.get(REGISTRY_KEY).unwrap_or_default()
    }

    pub fn save_registry(&self, list: &[Entry]) -> Result<()> {
        self.store.set(REGISTRY_KEY, list)
    }

    pub fn add_entry(&self, entry: Entry) {
        let mut list = self.registry();
        list.retain(|e| e.dir != entry.dir);
        list.push(entry);
        let _ = self.save_registry(&list);
    }

    pub fn remove_entry(&self, dir: String) {
        let mut list = self.registry();
        list.retain(|e| e.dir != dir);
        let _ = self.save_registry(&list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn store_roundtrips() {
        let dir = tempdir().unwrap();
        let store = Store::new(dir.path().join("state"));
        store.set("a", &42).unwrap();
        assert_eq!(store.get::<i32>("a"), Some(42));
        store.delete("a");
        assert_eq!(store.get::<i32>("a"), None);
    }

    #[test]
    fn state_keeps_registry_with_dedupe() {
        let dir = tempdir().unwrap();
        let store = Store::new(dir.path().join("state"));
        let state = State::new(store);
        state.add_entry(Entry { folder: "pdf".into(), dir: "/a/pdf".into(), name: "pdf".into(), ..Default::default() });
        state.add_entry(Entry { folder: "pdf".into(), dir: "/a/pdf".into(), name: "pdf2".into(), ..Default::default() });
        assert_eq!(state.registry().len(), 1);
        assert_eq!(state.registry()[0].name, "pdf2");
        state.remove_entry("/a/pdf".into());
        assert_eq!(state.registry().len(), 0);
    }

    #[test]
    fn settings_defaults() {
        let dir = tempdir().unwrap();
        let store = Store::new(dir.path().join("state"));
        let state = State::new(store);
        let s = state.settings();
        assert_eq!(s.theme, "dark");
        assert_eq!(s.target, "personal");
        assert!(!s.sources.is_empty());
    }
}

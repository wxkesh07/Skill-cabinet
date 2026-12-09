// Release builds are GUI apps: without this, Windows opens a console window
// alongside the cabinet. Debug builds keep the console for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use skill_cabinet_core::{
    catalog::CuratedRepo,
    frontmatter::build_frontmatter,
    github::{GitHub, ParsedRef, RateInfo, SearchRepo},
    installer::{Installer, RepoScan, SkillPreview, UpdateStatus},
    paths::claude_paths,
    scanner::{InstalledSkill, Scanner},
    state::{Entry, Settings, State, Store},
};
use tauri::{AppHandle, Manager, State as TauriState};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type CoreState = Arc<AppState>;

const TOKEN_KEY: &str = "github_token";

fn project_dir(settings: &Settings) -> Option<PathBuf> {
    (!settings.project_path.is_empty()).then(|| PathBuf::from(&settings.project_path))
}

/// IPC errors cross as plain strings, but the renderer branches on the stable
/// code (EXISTS offers Replace). Join code and message with a unit separator
/// that the bridge splits back apart.
fn skill_err(error: skill_cabinet_core::SkillError) -> String {
    format!("{}\u{1f}{}", error.code(), error)
}

struct AppState {
    store: Arc<Store>,
    state: Arc<State>,
    github: Arc<GitHub>,
    installer: Arc<Installer>,
    scanner: Arc<Scanner>,
    has_token: AtomicBool,
    token_from_env: bool,
}

/// The token the GitHub client should start with: env var, saved token, then `gh`.
fn stored_token(store: &Store) -> Option<String> {
    std::env::var("GITHUB_TOKEN")
        .ok()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| store.get::<String>(TOKEN_KEY).filter(|t| !t.trim().is_empty()))
        .or_else(|| {
            std::process::Command::new("gh")
                .args(["auth", "token"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|t| !t.is_empty())
        })
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let store = Store::new(handle.path().app_data_dir().unwrap().join("state"));
            let state = State::new(store.clone());
            let token = stored_token(&store);
            let github = Arc::new(GitHub::new(token.clone(), store.clone()).unwrap());
            let installer = Arc::new(Installer::new(github.clone(), state.clone()));
            let scanner = Arc::new(Scanner::new(state.clone()));

            app.manage(Arc::new(AppState {
                store,
                state,
                github,
                installer,
                scanner,
                has_token: AtomicBool::new(token.is_some()),
                token_from_env: std::env::var("GITHUB_TOKEN")
                    .map(|t| !t.trim().is_empty())
                    .unwrap_or(false),
            }));

            #[cfg(debug_assertions)]
            {
                let window = app.get_webview_window("main").unwrap();
                window.open_devtools();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // app
            app_info,
            // settings
            get_settings,
            save_settings,
            pick_project_folder,
            set_github_token,
            test_github_token,
            github_rate,
            // catalog / browse
            get_catalog,
            parse_ref,
            inspect_repo,
            search_repos,
            preview_skill,
            // install / manage
            install_skill,
            list_installed,
            uninstall_skill,
            update_skill,
            check_updates,
            updates_status,
            // compose
            create_skill,
            read_skill,
            write_skill,
            delete_skill_folder,
            // utils
            open_external,
            open_skills_folder,
            reveal_in_folder,
            copy_to_clipboard,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// ---------- app ----------
#[tauri::command]
async fn app_info(state: TauriState<'_, CoreState>) -> Result<AppInfo, String> {
    let settings = state.state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    let info = state.github.rate().await.map_err(skill_err)?;
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        platform: std::env::consts::OS.into(),
        home: dirs::home_dir().unwrap_or_default().to_string_lossy().into(),
        paths: paths.into(),
        settings,
        rate: info,
        has_token: state.has_token.load(Ordering::Relaxed),
        token_from_env: state.token_from_env,
    })
}

#[derive(serde::Serialize)]
struct AppInfo {
    version: String,
    platform: String,
    home: String,
    paths: PathsInfo,
    settings: Settings,
    rate: RateInfo,
    #[serde(rename = "hasToken")]
    has_token: bool,
    #[serde(rename = "tokenFromEnv")]
    token_from_env: bool,
}

#[derive(serde::Serialize)]
struct PathsInfo {
    home: String,
    personal_root: String,
    personal: String,
    project_root: Option<String>,
    project: Option<String>,
    using_config_dir: bool,
    personal_exists: bool,
    project_exists: bool,
}

impl From<skill_cabinet_core::paths::ClaudePaths> for PathsInfo {
    fn from(p: skill_cabinet_core::paths::ClaudePaths) -> Self {
        Self {
            home: p.home.to_string_lossy().into(),
            personal_root: p.personal_root.to_string_lossy().into(),
            personal: p.personal.to_string_lossy().into(),
            project_root: p.project_root.map(|p| p.to_string_lossy().into()),
            project: p.project.map(|p| p.to_string_lossy().into()),
            using_config_dir: p.using_config_dir,
            personal_exists: p.personal_exists,
            project_exists: p.project_exists,
        }
    }
}

/// ---------- settings ----------
#[tauri::command]
async fn get_settings(state: TauriState<'_, CoreState>) -> Result<Settings, String> {
    Ok(state.state.settings())
}

#[tauri::command]
async fn save_settings(state: TauriState<'_, CoreState>, patch: Settings) -> Result<Settings, String> {
    state.state.save_settings(&patch).map_err(skill_err)
}

#[tauri::command]
async fn pick_project_folder(app: AppHandle) -> Result<Option<String>, String> {
    let path = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose a project folder")
            .blocking_pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    match path {
        Some(p) => Ok(Some(p.into_path().map_err(|e| e.to_string())?.to_string_lossy().into())),
        None => Ok(None),
    }
}

#[tauri::command]
async fn set_github_token(state: TauriState<'_, CoreState>, token: String) -> Result<bool, String> {
    let token = token.trim().to_string();
    state
        .github
        .set_token(if token.is_empty() { None } else { Some(&token) })
        .map_err(skill_err)?;
    state.store.set(TOKEN_KEY, &token).map_err(|e| e.to_string())?;
    state.has_token.store(!token.is_empty(), Ordering::Relaxed);
    Ok(!token.is_empty())
}

#[tauri::command]
async fn test_github_token(state: TauriState<'_, CoreState>) -> Result<GithubUser, String> {
    let user = state.github.user().await.map_err(skill_err)?;
    Ok(GithubUser {
        login: user.login,
        name: user.name.unwrap_or_default(),
        avatar: user.avatar_url.unwrap_or_default(),
    })
}

#[tauri::command]
async fn github_rate(state: TauriState<'_, CoreState>) -> Result<RateInfo, String> {
    state.github.rate().await.map_err(skill_err)
}

#[derive(serde::Serialize)]
struct GithubUser {
    login: String,
    name: String,
    avatar: String,
}

/// ---------- catalog / browse ----------
#[tauri::command]
async fn get_catalog(state: TauriState<'_, CoreState>) -> Result<CatalogResponse, String> {
    let curated = skill_cabinet_core::catalog::curated();
    let settings = state.state.settings();
    let targets = claude_paths(project_dir(&settings).as_deref()).into();
    Ok(CatalogResponse {
        curated,
        sources: settings.sources,
        targets,
    })
}

#[derive(serde::Serialize)]
struct CatalogResponse {
    curated: Vec<CuratedRepo>,
    sources: Vec<skill_cabinet_core::state::CatalogSource>,
    targets: PathsInfo,
}

#[tauri::command]
async fn parse_ref(input: String) -> Result<ParsedRef, String> {
    skill_cabinet_core::github::parse_ref(&input).map_err(skill_err)
}

#[tauri::command]
async fn inspect_repo(state: TauriState<'_, CoreState>, input: String, ref_: Option<String>) -> Result<RepoScan, String> {
    let parsed = skill_cabinet_core::github::parse_ref(&input).map_err(skill_err)?;
    let mut scan = state.installer.inspect_repo(&parsed.repo, ref_.or_else(|| if parsed.ref_.is_empty() { None } else { Some(parsed.ref_) })).await.map_err(skill_err)?;
    // If the link pointed at a specific skill file, focus the UI on it.
    if !parsed.subpath.is_empty() && parsed.subpath.ends_with("SKILL.md") {
        scan.focus_path = Some(parsed.subpath);
    }
    Ok(scan)
}

#[tauri::command]
async fn search_repos(state: TauriState<'_, CoreState>, query: String, page: Option<usize>) -> Result<Vec<SearchRepo>, String> {
    state.github.search_repos(&query, page.unwrap_or(1)).await.map_err(skill_err)
}

#[tauri::command]
async fn preview_skill(state: TauriState<'_, CoreState>, repo: String, skill_path: String, ref_: Option<String>) -> Result<SkillPreview, String> {
    state.installer.preview(&repo, &skill_path, ref_).await.map_err(skill_err)
}

/// ---------- install / manage ----------
#[tauri::command]
async fn install_skill(
    state: TauriState<'_, CoreState>,
    repo: String,
    skill_path: String,
    ref_: Option<String>,
    target: Option<String>,
    project_path: Option<String>,
    replace: Option<bool>,
) -> Result<Entry, String> {
    let settings = state.state.settings();
    let tgt = target.unwrap_or_else(|| settings.target.clone());
    let project = project_path
        .or_else(|| Some(settings.project_path.clone()))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let entry = state
        .installer
        .install(
            &repo,
            &skill_path,
            ref_,
            &tgt,
            project.as_deref(),
            replace.unwrap_or(false),
        )
        .await
        .map_err(skill_err)?;
    Ok(entry)
}

#[tauri::command]
async fn list_installed(state: TauriState<'_, CoreState>) -> Result<Vec<InstalledSkill>, String> {
    let settings = state.state.settings();
    Ok(state
        .scanner
        .scan(
            Some(&dirs::home_dir().unwrap_or_default()),
            project_dir(&settings).as_deref(),
        ))
}

#[tauri::command]
async fn uninstall_skill(state: TauriState<'_, CoreState>, folder: String, scope: String) -> Result<(), String> {
    let settings = state.state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.".to_string())?
    } else {
        paths.personal
    };
    let dir = root.join(folder);
    let entry = state
        .state
        .registry()
        .iter()
        .find(|e| e.dir == dir.to_string_lossy().to_string())
        .cloned()
        .unwrap_or_else(|| Entry {
            dir: dir.to_string_lossy().to_string(),
            ..Default::default()
        });
    state.installer.uninstall(&entry).map_err(skill_err)
}

#[tauri::command]
async fn update_skill(state: TauriState<'_, CoreState>, folder: String, scope: String) -> Result<Entry, String> {
    let settings = state.state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.".to_string())?
    } else {
        paths.personal
    };
    let dir = root.join(folder);
    let entry = state
        .state
        .registry()
        .iter()
        .find(|e| e.dir == dir.to_string_lossy().to_string())
        .ok_or("Only skills installed by Skill Cabinet can be updated automatically.".to_string())?
        .clone();
    state.installer.update(&entry).await.map_err(skill_err)
}

#[tauri::command]
async fn check_updates(state: TauriState<'_, CoreState>) -> Result<Vec<UpdateStatus>, String> {
    let settings = state.state.settings();
    let installed = state
        .scanner
        .scan(
            Some(&dirs::home_dir().unwrap_or_default()),
            project_dir(&settings).as_deref(),
        );
    let managed: Vec<_> = installed
        .into_iter()
        .filter(|s| s.managed && s.repo.is_some())
        .collect();
    let mut out = Vec::new();
    for skill in managed {
        let entry = state
            .state
            .registry()
            .iter()
            .find(|e| e.dir == skill.dir)
            .cloned()
            .ok_or("registry missing".to_string())?;
        let upd = state.installer.check_update(&entry).await.map_err(skill_err)?;
        out.push(upd);
    }
    Ok(out)
}

#[tauri::command]
async fn updates_status(_state: TauriState<'_, CoreState>) -> Result<Option<Vec<UpdateStatus>>, String> {
    // Not cached on the Rust side; the UI calls check_updates directly.
    Ok(None)
}

/// ---------- compose ----------
#[tauri::command]
async fn create_skill(
    state: TauriState<'_, CoreState>,
    target: String,
    project_path: Option<String>,
    name: String,
    slug: String,
    description: String,
    body: String,
) -> Result<CreateResult, String> {
    let settings = state.state.settings();
    let scope_root = if target == "project" {
        let p = project_path
            .or_else(|| Some(settings.project_path.clone()))
            .filter(|s| !s.is_empty())
            .ok_or("Pick a project folder first.".to_string())?;
        PathBuf::from(p).join(".claude/skills")
    } else {
        claude_paths(None).personal
    };
    let safe_slug = slug
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect::<String>()
        .trim_matches(|c: char| c == '-' || c == '.')
        .chars()
        .take(60)
        .collect::<String>();
    if safe_slug.is_empty() {
        return Err("Give the skill a name with letters or numbers in it.".into());
    }
    let dir = scope_root.join(&safe_slug);
    if dir.exists() {
        return Err(format!("{safe_slug} already exists in that skills folder."));
    }
    let heading = name.trim();
    let trigger = if description.trim().is_empty() {
        format!("Skill for {heading}.")
    } else {
        description.trim().to_string()
    };
    let prose = if body.trim().is_empty() {
        skill_cabinet_core::catalog::STARTER
            .replace("{{name}}", heading)
            .replace("{{topic}}", &trigger)
            .replace("{{slug}}", &safe_slug)
    } else {
        body.trim().to_string()
    };
    let markdown = build_frontmatter(&safe_slug, &trigger, None) + &format!("# {heading}\n\n{prose}\n");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), markdown).unwrap();
    let entry = Entry {
        folder: safe_slug.clone(),
        name: heading.to_string(),
        description: trigger,
        dir: dir.to_string_lossy().to_string(),
        scope: target.clone(),
        scope_root: scope_root.to_string_lossy().to_string(),
        repo: String::new(),
        local: true,
        installed_at: chrono::Utc::now().to_rfc3339(),
        commit_hash: String::new(),
        ..Default::default()
    };
    state.state.add_entry(entry);
    Ok(CreateResult { dir: dir.to_string_lossy().into(), scope: target })
}

#[derive(serde::Serialize)]
struct CreateResult {
    dir: String,
    scope: String,
}

#[tauri::command]
async fn read_skill(state: TauriState<'_, CoreState>, folder: String, scope: String) -> Result<SkillFileResponse, String> {
    let settings = state.state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.")?
    } else {
        paths.personal
    };
    let file = root.join(folder).join("SKILL.md");
    let markdown = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    Ok(SkillFileResponse { markdown })
}

#[derive(serde::Serialize)]
struct SkillFileResponse {
    markdown: String,
}

#[tauri::command]
async fn write_skill(state: TauriState<'_, CoreState>, folder: String, scope: String, markdown: String) -> Result<(), String> {
    let settings = state.state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.")?
    } else {
        paths.personal
    };
    let file = root.join(folder).join("SKILL.md");
    if !file.to_string_lossy().starts_with(&root.to_string_lossy().to_string()) {
        return Err("Bad path".into());
    }
    std::fs::write(file, markdown).map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_skill_folder(state: TauriState<'_, CoreState>, folder: String, scope: String) -> Result<(), String> {
    let settings = state.state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.")?
    } else {
        paths.personal
    };
    let dir = root.join(folder);
    if !dir.to_string_lossy().starts_with(&root.to_string_lossy().to_string()) {
        return Err("Bad path".into());
    }
    let dir_str = dir.to_string_lossy().to_string();
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    state.state.remove_entry(dir_str);
    Ok(())
}

/// ---------- utils ----------
fn skill_root(app: &AppHandle, scope: &str) -> Result<PathBuf, String> {
    let settings = app.state::<CoreState>().state.settings();
    let paths = claude_paths(project_dir(&settings).as_deref());
    if scope == "project" {
        paths.project.ok_or_else(|| "Pick a project folder first.".to_string())
    } else {
        Ok(paths.personal)
    }
}

#[tauri::command]
async fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Only web links can be opened.".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_skills_folder(app: AppHandle, scope: String) -> Result<(), String> {
    let root = skill_root(&app, &scope)?;
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(root.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn reveal_in_folder(app: AppHandle, folder: String, scope: String) -> Result<(), String> {
    let root = skill_root(&app, &scope)?;
    let dir = if folder.is_empty() { root } else { root.join(folder) };
    app.opener()
        .reveal_item_in_dir(dir)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn copy_to_clipboard(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard().write_text(text).map_err(|e| e.to_string())
}

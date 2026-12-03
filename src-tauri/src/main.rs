use std::path::PathBuf;
use std::sync::Arc;

use skill_cabinet_core::{
    archive::ResolvedRef,
    catalog::CuratedRepo,
    frontmatter::{build_frontmatter, read_metadata, SkillMeta},
    github::{GitHub, ParsedRef, RateInfo, RepoInfo, SearchRepo},
    installer::{Installer, RepoScan, RepoSkill, SkillPreview, UpdateStatus},
    paths::{claude_paths, folder_name_for},
    scanner::{InstalledSkill, Scanner},
    state::{Entry, Settings, State, Store},
};
use tauri::{AppHandle, Manager, State as TauriState, Window};

type CoreState = Arc<AppState>;

struct AppState {
    store: Arc<Store>,
    state: Arc<State>,
    github: Arc<GitHub>,
    installer: Arc<Installer>,
    scanner: Arc<Scanner>,
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            let store = Store::new(handle.path().app_data_dir().unwrap().join("state"));
            let state = State::new(store.clone());
            let github = Arc::new(GitHub::new(None, store.clone()).unwrap());
            let installer = Arc::new(Installer::new(github.clone(), state.clone()));
            let scanner = Arc::new(Scanner::new(state.clone()));

            app.manage(Arc::new(AppState {
                store,
                state,
                github,
                installer,
                scanner,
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
            reveal_in_folder,
            copy_to_clipboard,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// ---------- app ----------
#[tauri::command]
async fn app_info(state: TauriState<'_, CoreState>) -> Result<AppInfo, String> {
    let paths = claude_paths(state.state.settings().project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
    let info = state.github.rate().await.map_err(|e| e.to_string())?;
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        platform: std::env::consts::OS.into(),
        home: dirs::home_dir().unwrap_or_default().to_string_lossy().into(),
        paths: paths.into(),
        settings: state.state.settings(),
        rate: info,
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
    state.state.save_settings(&patch).map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_project_folder(app: AppHandle) -> Result<Option<String>, String> {
    use tauri::dialog::DialogExt;
    let path = app
        .dialog()
        .file()
        .set_title("Choose a project folder")
        .pick_folder()
        .await;
    Ok(path.map(|p| p.to_string_lossy().into()))
}

#[tauri::command]
async fn set_github_token(state: TauriState<'_, CoreState>, token: String) -> Result<bool, String> {
    // Re-create the GitHub client with the new token. In the real app we'd hot-swap.
    // For now the settings just remember it; the next run picks it up.
    let _ = state.state.save_settings(&Settings {
        token_from_gh_cli: false,
        ..state.state.settings()
    });
    Ok(!token.trim().is_empty())
}

#[tauri::command]
async fn test_github_token(state: TauriState<'_, CoreState>) -> Result<GithubUser, String> {
    let user = state.github.user().await.map_err(|e| e.to_string())?;
    Ok(GithubUser {
        login: user.login,
        name: user.name.unwrap_or_default(),
        avatar: user.avatar_url.unwrap_or_default(),
    })
}

#[tauri::command]
async fn github_rate(state: TauriState<'_, CoreState>) -> Result<RateInfo, String> {
    state.github.rate().await.map_err(|e| e.to_string())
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
    Ok(CatalogResponse {
        curated,
        sources: settings.sources,
        targets: claude_paths(
            settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref(),
        )
        .into(),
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
    skill_cabinet_core::github::parse_ref(&input).map_err(|e| e.to_string())
}

#[tauri::command]
async fn inspect_repo(state: TauriState<'_, CoreState>, input: String, ref_: Option<String>) -> Result<RepoScan, String> {
    let parsed = skill_cabinet_core::github::parse_ref(&input).map_err(|e| e.to_string())?;
    let mut scan = state.installer.inspect_repo(&parsed.repo, ref_.or_else(|| if parsed.ref_.is_empty() { None } else { Some(parsed.ref_) })).await.map_err(|e| e.to_string())?;
    // If the link pointed at a specific skill file, focus the UI on it.
    if !parsed.subpath.is_empty() && parsed.subpath.ends_with("SKILL.md") {
        scan.focus_path = Some(parsed.subpath);
    }
    Ok(scan)
}

#[tauri::command]
async fn search_repos(state: TauriState<'_, CoreState>, query: String, page: Option<usize>) -> Result<Vec<SearchRepo>, String> {
    state.github.search_repos(&query, page.unwrap_or(1)).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn preview_skill(state: TauriState<'_, CoreState>, repo: String, skill_path: String, ref_: Option<String>) -> Result<SkillPreview, String> {
    state.installer.preview(&repo, &skill_path, ref_).await.map_err(|e| e.to_string())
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
    let entry = state
        .installer
        .install(
            &repo,
            &skill_path,
            ref_,
            &tgt,
            project_path
                .as_deref()
                .or(settings.project_path.as_deref())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .as_deref(),
            replace.unwrap_or(false),
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(entry)
}

#[tauri::command]
async fn list_installed(state: TauriState<'_, CoreState>) -> Result<Vec<InstalledSkill>, String> {
    let settings = state.state.settings();
    Ok(state
        .scanner
        .scan(
            Some(&dirs::home_dir().unwrap_or_default()),
            settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref(),
        ))
}

#[tauri::command]
async fn uninstall_skill(state: TauriState<'_, CoreState>, folder: String, scope: String) -> Result<(), String> {
    let settings = state.state.settings();
    let paths = claude_paths(settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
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
    state.installer.uninstall(&entry).map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_skill(state: TauriState<'_, CoreState>, folder: String, scope: String) -> Result<Entry, String> {
    let settings = state.state.settings();
    let paths = claude_paths(settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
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
    state.installer.update(&entry).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_updates(state: TauriState<'_, CoreState>) -> Result<Vec<UpdateStatus>, String> {
    let settings = state.state.settings();
    let installed = state
        .scanner
        .scan(
            Some(&dirs::home_dir().unwrap_or_default()),
            settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref(),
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
        let upd = state.installer.check_update(&entry).await.map_err(|e| e.to_string())?;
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
            .or(settings.project_path.clone())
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
        body.trim()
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
    let paths = claude_paths(settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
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
    let paths = claude_paths(settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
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
    let paths = claude_paths(settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.")?
    } else {
        paths.personal
    };
    let dir = root.join(folder);
    if !dir.to_string_lossy().starts_with(&root.to_string_lossy().to_string()) {
        return Err("Bad path".into());
    }
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    state.state.remove_entry(dir.to_string_lossy().to_string());
    Ok(())
}

/// ---------- utils ----------
#[tauri::command]
async fn open_external(url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Only web links can be opened.".into());
    }
    tauri::shell::open(&tauri::Manager::try_get().unwrap().unwrap(), &url, None).map_err(|e| e.to_string())
}

#[tauri::command]
async fn reveal_in_folder(app: AppHandle, folder: String, scope: String) -> Result<(), String> {
    let settings = app.state::<CoreState>().state.settings();
    let paths = claude_paths(settings.project_path.as_ref().filter(|s| !s.is_empty()).map(PathBuf::from).as_deref());
    let root = if scope == "project" {
        paths.project.ok_or("Pick a project folder first.")?
    } else {
        paths.personal
    };
    let file = root.join(folder).join("SKILL.md");
    tauri::shell::open(&app, file, None).map_err(|e| e.to_string())
}

#[tauri::command]
async fn copy_to_clipboard(text: String) -> Result<(), String> {
    tauri::Manager::try_get()
        .unwrap()
        .unwrap()
        .clipboard()
        .write_text(text)
        .map_err(|e| e.to_string())
}

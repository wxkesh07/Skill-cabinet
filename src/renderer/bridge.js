'use strict';

/* Tauri bridge: exposes the `window.cabinet` API the renderer expects. */
(function () {
  const tauri = window.__TAURI__;
  if (!tauri) {
    console.error('Tauri bridge unavailable: window.__TAURI__ is missing.');
    return;
  }
  const { invoke } = tauri.core;
  const { listen } = tauri.event;

  const toCamel = (key) =>
    key.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase()).replace(/_$/, '');

  const camelize = (value) => {
    if (Array.isArray(value)) return value.map(camelize);
    if (value && typeof value === 'object') {
      const out = {};
      for (const [key, inner] of Object.entries(value)) out[toCamel(key)] = camelize(inner);
      return out;
    }
    return value;
  };

  const ok = (value) => ({ ok: true, value });
  const fail = (error) => {
    let message = typeof error === 'string' ? error : (error && error.message) || String(error);
    let code = error && error.code;
    // Rust joins the stable code and the sentence with a unit separator so the
    // renderer can branch on EXISTS, RATE_LIMITED, … after a long IPC trip.
    const sep = typeof message === 'string' ? message.indexOf('\u001f') : -1;
    if (sep > 0) {
      code = code || message.slice(0, sep);
      message = message.slice(sep + 1);
    }
    return { ok: false, error: { message, code } };
  };

  async function wrap(promise) {
    try {
      return ok(camelize(await promise));
    } catch (error) {
      return fail(error);
    }
  }

  const settingsIn = (patch = {}) => {
    const out = {};
    if (patch.theme !== undefined) out.theme = patch.theme;
    if (patch.target !== undefined) out.target = patch.target;
    if (patch.projectPath !== undefined) out.project_path = patch.projectPath;
    if (patch.autoCheckUpdates !== undefined) out.auto_check_updates = patch.autoCheckUpdates;
    if (patch.tokenFromGhCli !== undefined) out.token_from_gh_cli = patch.tokenFromGhCli;
    if (patch.sources !== undefined) out.sources = patch.sources;
    return out;
  };

  window.cabinet = {
    /* app */
    info: () => wrap(invoke('app_info')),
    catalog: () => wrap(invoke('get_catalog')),
    rate: () => wrap(invoke('github_rate')),

    /* settings */
    saveSettings: (patch) => wrap(invoke('save_settings', { patch: settingsIn(patch) })),
    setTheme: (theme) => wrap(invoke('save_settings', { patch: { theme } })),
    pickProject: () => wrap(invoke('pick_project_folder')),
    setToken: (token) => wrap(invoke('set_github_token', { token })),
    testToken: () => wrap(invoke('test_github_token')),

    /* browse */
    inspectRepo: (input, ref) => wrap(invoke('inspect_repo', { input, ref })),
    searchRepos: (query, _sort, page) =>
      wrap(
        invoke('search_repos', { query, page }).then((items) => ({
          results: (items || []).map((r) => ({
            repo: r.full_name,
            description: r.description || '',
            stars: r.stargazers_count || 0,
            topics: r.topics || [],
            pushedAt: r.pushed_at,
            language: r.language,
            license: r.license && (r.license.spdx_id || r.license.name),
            archived: r.archived,
            homepage: r.homepage,
          })),
        }))
      ),
    preview: (repo, skillPath, ref) =>
      wrap(invoke('preview_skill', { repo, skillPath, ref })),

    /* install / manage */
    install: (opts = {}) =>
      wrap(
        invoke('install_skill', {
          repo: opts.repo,
          skillPath: opts.skillPath,
          ref: opts.ref,
          target: opts.target,
          projectPath: opts.projectPath,
          replace: opts.replace,
        })
      ),
    uninstall: (folder, scope) => wrap(invoke('uninstall_skill', { folder, scope })),
    update: (folder, scope) => wrap(invoke('update_skill', { folder, scope })),
    installed: () => wrap(invoke('list_installed')),
    checkUpdates: () =>
      wrap(invoke('check_updates').then((results) => ({ results: results || [] }))),

    /* compose */
    createSkill: (opts = {}) =>
      wrap(
        invoke('create_skill', {
          target: opts.target,
          projectPath: opts.projectPath,
          name: opts.name,
          slug: opts.slug,
          description: opts.description,
          body: opts.body,
        })
      ),
    readSkill: (folder, scope) => wrap(invoke('read_skill', { folder, scope })),
    writeSkill: (folder, scope, markdown) =>
      wrap(invoke('write_skill', { folder, scope, markdown })),

    /* utils */
    openExternal: (url) => wrap(invoke('open_external', { url })),
    openSkillsFolder: (scope) => wrap(invoke('open_skills_folder', { scope })),
    reveal: (folder, scope) => wrap(invoke('reveal_in_folder', { folder, scope })),
    copy: (text) => wrap(invoke('copy_to_clipboard', { text })),

    /* events (no backend emitters yet; keep the subscriptions harmless) */
    onJob: (handler) => listen('job', (event) => handler(event.payload)).catch(() => {}),
    onNewSkill: (handler) => listen('new-skill', () => handler()).catch(() => {}),
  };
})();

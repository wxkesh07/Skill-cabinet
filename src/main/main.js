'use strict';

const { app, BrowserWindow, ipcMain, dialog, shell, Menu, clipboard, nativeTheme } = require('electron');
const path = require('path');
const fs = require('fs');
const os = require('os');

const { Store, State } = require('./state');
const { GitHub } = require('./github');
const { Installer } = require('./installer');
const { Scanner } = require('./scanner');
const { CURATED, STARTER } = require('./catalog');
const { claudePaths, ghToken, isClaudeCodeOnPath, run } = require('./app-paths');
const { buildFrontmatter } = require('./frontmatter');

const isDev = process.argv.includes('--dev');
const stateDir = path.join(app.getPath('userData'), 'state');
const store = new Store(stateDir);
const state = new State(store);
let win = null;
let updatesCache = null;

const github = new GitHub({ store, userAgent: 'Skill-Cabinet/1.0 (+github.com)' });
const installer = new Installer({
  store,
  state,
  github,
  emit: (event) => win && !win.isDestroyed() && win.webContents.send('job:event', event),
});
const scanner = new Scanner({ state });

function currentProject() {
  return state.settings().projectPath || null;
}

function pathsPayload() {
  const p = claudePaths({ home: os.homedir(), projectPath: currentProject() });
  return { ...p, home: os.homedir() };
}

function createWindow() {
  win = new BrowserWindow({
    width: 1360,
    height: 860,
    minWidth: 1040,
    minHeight: 680,
    show: false,
    backgroundColor: '#EDEBE7',
    title: 'Skill Cabinet',
    autoHideMenuBar: true,
    webPreferences: {
      preload: path.join(__dirname, '..', 'preload', 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      spellcheck: false,
    },
  });

  win.loadFile(path.join(__dirname, '..', 'renderer', 'index.html'));
  win.once('ready-to-show', () => win.show());

  win.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//.test(url)) shell.openExternal(url);
    return { action: 'deny' };
  });
  win.webContents.on('will-navigate', (e) => e.preventDefault());

  if (isDev) win.webContents.openDevTools({ mode: 'detach' });
}

function buildMenu() {
  const template = [
    {
      label: 'File',
      submenu: [
        {
          label: 'Add skills folder to Claude Code…',
          click: () => win && win.webContents.send('menu:new-skill'),
        },
        { type: 'separator' },
        { role: 'quit' },
      ],
    },
    {
      label: 'View',
      submenu: [
        { role: 'reload' },
        { role: 'toggleDevTools' },
        { type: 'separator' },
        { role: 'resetZoom' },
        { role: 'zoomIn' },
        { role: 'zoomOut' },
        { type: 'separator' },
        { role: 'togglefullscreen' },
      ],
    },
    {
      label: 'Help',
      submenu: [
        {
          label: 'Claude Code skills documentation',
          click: () => shell.openExternal('https://docs.claude.com/en/docs/claude-code/skills'),
        },
        {
          label: 'Open skills folder',
          click: () => shell.openPath(claudePaths({ projectPath: currentProject() }).personal),
        },
      ],
    },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

app.whenReady().then(async () => {
  nativeTheme.themeSource = state.settings().theme === 'light' ? 'light' : 'dark';

  if (!state.settings().tokenChecked) {
    const token = await ghToken();
    if (token) github.setToken(token);
    state.saveSettings({ tokenChecked: true, tokenFromGhCli: Boolean(token) });
  }

  registerIpc();
  buildMenu();
  createWindow();

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit();
});

function registerIpc() {
  const handle = (channel, fn) => ipcMain.handle(channel, async (_e, arg) => wrap(() => fn(arg)));

  handle('app:info', async () => ({
    version: app.getVersion(),
    platform: process.platform,
    electron: process.versions.electron,
    home: os.homedir(),
    paths: pathsPayload(),
    settings: state.settings(),
    claudeOnPath: await isClaudeCodeOnPath(),
    hasToken: Boolean(github.token()),
    tokenFromEnv: Boolean(process.env.GITHUB_TOKEN),
    rate: github.lastRate,
  }));

  handle('settings:save', (patch) => {
    const next = state.saveSettings(patch || {});
    if (patch && patch.theme) nativeTheme.themeSource = patch.theme === 'light' ? 'light' : 'dark';
    return next;
  });

  handle('settings:theme', (theme) => {
    nativeTheme.themeSource = theme === 'light' ? 'light' : 'dark';
    return state.saveSettings({ theme });
  });

  handle('dialog:pick-project', async () => {
    const res = await dialog.showOpenDialog(win, {
      title: 'Choose a project folder',
      properties: ['openDirectory', 'createDirectory'],
      buttonLabel: 'Use this folder',
    });
    if (res.canceled || !res.filePaths[0]) return null;
    const folder = res.filePaths[0];
    state.saveSettings({ projectPath: folder });
    return folder;
  });

  handle('dialog:open-skills-folder', async (scope) => {
    const p = claudePaths({ projectPath: currentProject() });
    const dir = scope === 'project' ? p.project : p.personal;
    if (!dir) return { ok: false, error: 'Pick a project folder first.' };
    fs.mkdirSync(dir, { recursive: true });
    const err = await shell.openPath(dir);
    return err ? { ok: false, error: err } : { ok: true, dir };
  });

  handle('github:set-token', async ({ token }) => {
    github.setToken(token);
    state.saveSettings({ tokenFromGhCli: false });
    return { hasToken: Boolean(github.token()) };
  });

  handle('github:test-token', async () => {
    const data = await github.request('https://api.github.com/user');
    return { login: data.login, name: data.name || '', avatar: data.avatar_url || '' };
  });

  handle('github:rate', () => github.lastRate);

  handle('catalog:get', () => ({
    curated: CURATED,
    sources: state.settings().sources || [],
    targets: pathsPayload(),
  }));

  handle('repo:inspect', async ({ input, ref }) => {
    const parsed = GitHub.parseRef(input);
    const info = await installer.inspectRepo(parsed.repo, ref || parsed.ref);
    const prefilter = parsed.subpath && /SKILL\.md$/i.test(parsed.subpath) ? parsed.subpath : null;
    return { ...info, requestedRef: parsed.ref, focusPath: prefilter };
  });

  handle('repo:search', async ({ query, sort, page }) => {
    const q = `${query} SKILL.md in:readme` ;
    const results = await github.searchRepos(query, { sort: sort || 'stars', page: page || 1 });
    return { query: q, results };
  });

  handle('skill:preview', ({ repo, skillPath, ref }) => installer.preview(repo, skillPath, ref));

  handle('install:skill', (args) => {
    const target = args.target || state.settings().target || 'personal';
    return installer.install({
      repo: args.repo,
      skillPath: args.skillPath,
      ref: args.ref,
      target,
      projectPath: args.projectPath || currentProject(),
      replace: Boolean(args.replace),
    });
  });

  handle('installed:list', () =>
    scanner.scan({ home: os.homedir(), projectPath: currentProject() })
  );

  handle('installed:uninstall', ({ folder, scope }) => {
    const p = claudePaths({ projectPath: currentProject() });
    const root = scope === 'project' ? p.project : p.personal;
    if (!root) throw new Error('Pick a project folder first.');
    const entry = state.registry().find((e) => e.dir === path.join(root, folder));
    return installer.uninstall(entry || { dir: path.join(root, folder) });
  });

  handle('installed:update', async ({ folder, scope }) => {
    const p = claudePaths({ projectPath: currentProject() });
    const root = scope === 'project' ? p.project : p.personal;
    const entry = state.registry().find((e) => e.dir === path.join(root, folder));
    if (!entry) throw new Error('Only skills installed by Skill Cabinet can be updated automatically.');
    return installer.update(entry);
  });

  handle('updates:check', async () => {
    const list = scanner.scan({ home: os.homedir(), projectPath: currentProject() });
    const managed = list.filter((s) => s.managed && s.repo);
    const results = [];
    for (const item of managed) {
      const entry = state.registry().find((e) => e.dir === item.dir);
      if (!entry) continue;
      try {
        results.push(await installer.checkUpdate(entry));
      } catch (err) {
        results.push({ folder: item.folder, repo: item.repo, error: err.message });
      }
    }
    updatesCache = { at: new Date().toISOString(), results };
    return updatesCache;
  });

  handle('updates:status', () => updatesCache);

  handle('skill:create', ({ target, projectPath, name, slug, description, body }) => {
    const settings = state.settings();
    const scope = target || settings.target || 'personal';
    const root =
      scope === 'project'
        ? path.join(projectPath || settings.projectPath, '.claude', 'skills')
        : path.join(os.homedir(), '.claude', 'skills');
    if (scope === 'project' && !(projectPath || settings.projectPath)) {
      throw new Error('Pick a project folder first.');
    }
    const safeSlug = String(slug || name || 'new-skill')
      .toLowerCase()
      .replace(/[^a-z0-9._-]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 60);
    if (!safeSlug) throw new Error('Give the skill a name with letters or numbers in it.');
    const dir = path.join(root, safeSlug);
    if (fs.existsSync(dir)) throw new Error(`${safeSlug} already exists in that skills folder.`);

    const heading = String(name || safeSlug).trim();
    const trigger = String(description || `Skill for ${heading}.`).trim();
    const prose =
      String(body || '').trim() ||
      STARTER.split('---').slice(2).join('---').replace(/{{name}}/g, heading).replace(/{{topic}}/g, trigger);
    const markdown = `${buildFrontmatter({ name: safeSlug, description: trigger })}# ${heading}\n\n${prose}\n`;

    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, 'SKILL.md'), markdown);
    state.addEntry({
      folder: safeSlug,
      name: heading,
      description: trigger,
      dir,
      scope,
      scopeRoot: root,
      repo: null,
      local: true,
      installedAt: new Date().toISOString(),
      commitHash: '',
    });
    return { dir, scope, folder: safeSlug, markdown };
  });

  handle('skill:read', ({ folder, scope }) => {
    const p = claudePaths({ projectPath: currentProject() });
    const root = scope === 'project' ? p.project : p.personal;
    if (!root) throw new Error('Pick a project folder first.');
    const file = path.join(root, folder, 'SKILL.md');
    return { markdown: fs.readFileSync(file, 'utf8'), file };
  });

  handle('skill:write', ({ folder, scope, markdown }) => {
    const p = claudePaths({ projectPath: currentProject() });
    const root = scope === 'project' ? p.project : p.personal;
    if (!root) throw new Error('Pick a project folder first.');
    const dir = path.join(root, folder);
    const file = path.join(dir, 'SKILL.md');
    if (!file.startsWith(path.resolve(dir) + path.sep)) throw new Error('Bad path');
    fs.writeFileSync(file, markdown);
    return { ok: true, file };
  });

  handle('skill:reveal', async ({ folder, scope }) => {
    const p = claudePaths({ projectPath: currentProject() });
    const root = scope === 'project' ? p.project : p.personal;
    const dir = path.join(root, folder);
    shell.showItemInFolder(path.join(dir, 'SKILL.md'));
    return { ok: true };
  });

  handle('skill:delete-folder', ({ folder, scope }) => {
    const p = claudePaths({ projectPath: currentProject() });
    const root = scope === 'project' ? p.project : p.personal;
    const dir = path.resolve(root, folder);
    if (!dir.startsWith(path.resolve(root) + path.sep)) throw new Error('Bad path');
    fs.rmSync(dir, { recursive: true, force: true });
    state.removeEntry(dir);
    return { ok: true };
  });

  handle('clipboard:write', (text) => {
    clipboard.writeText(String(text || ''));
    return { ok: true };
  });

  handle('shell:external', (url) => {
    if (!/^https?:\/\//.test(String(url))) throw new Error('Only web links can be opened.');
    shell.openExternal(url);
    return { ok: true };
  });

  handle('app:reveal-logs', () => ({ dir: stateDir }));
}

function wrap(fn) {
  return Promise.resolve()
    .then(fn)
    .then((value) => ({ ok: true, value }))
    .catch((err) => ({
      ok: false,
      error: {
        message: err && err.message ? err.message : String(err),
        code: err && err.code ? err.code : null,
      },
    }));
}

module.exports = { buildFrontmatter };

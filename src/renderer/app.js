'use strict';

/* global cabinet */

const api = window.cabinet;

const ICONS = {
  star: '<svg viewBox="0 0 16 16"><path d="M8 1.6l1.9 4 4.4.6-3.2 3.1.8 4.4L8 11.6 4.1 13.7l.8-4.4L1.7 6.2l4.4-.6z"/></svg>',
  folder:
    '<svg viewBox="0 0 16 16"><path d="M1.8 4.4A1.4 1.4 0 0 1 3.2 3h2.6l1.3 1.7h5.7a1.4 1.4 0 0 1 1.4 1.4v5.6a1.4 1.4 0 0 1-1.4 1.4H3.2a1.4 1.4 0 0 1-1.4-1.4z"/></svg>',
};

const ui = {
  info: null,
  catalog: { curated: [], sources: [], targets: {} },
  target: 'personal',
  projectPath: '',
  installed: [],
  installedScope: 'all',
  repo: null,
  shelf: 'starter',
  updates: null,
  peek: null,
  view: 'browse',
  rate: null,
};

const $ = (id) => document.getElementById(id);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

/* ------------------------------------------------------------ DOM helpers */

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key === 'class') node.className = value;
    else if (key === 'text') node.textContent = value;
    else if (key === 'html') node.innerHTML = value; // only trusted icon constants
    else if (key === 'dataset') Object.assign(node.dataset, value);
    else if (key.startsWith('on') && typeof value === 'function') node.addEventListener(key.slice(2), value);
    else if (key in node) node[key] = value;
    else node.setAttribute(key, value);
  }
  for (const child of children.flat()) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child.nodeType ? child : document.createTextNode(String(child)));
  }
  return node;
}

function clear(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
}

function fmtStars(n) {
  if (!n) return '0';
  if (n >= 1000) return `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k`;
  return String(n);
}

function fmtBytes(n) {
  if (!n) return '0 KB';
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function timeAgo(iso) {
  if (!iso) return '';
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return '';
  const mins = Math.round((Date.now() - then) / 60000);
  if (mins < 2) return 'just now';
  if (mins < 60) return `${mins} min ago`;
  const hours = Math.round(mins / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  if (days < 30) return `${days} d ago`;
  return new Date(iso).toLocaleDateString();
}

function initialOf(name) {
  const clean = String(name || '?').replace(/[^a-z0-9]/gi, '');
  return (clean[0] || '?').toUpperCase();
}

function shortSha(sha) {
  return sha ? String(sha).slice(0, 7) : '';
}

/* ------------------------------------------------------------ envelopes */

async function call(promise) {
  const res = await promise;
  if (!res) throw new Error('No response from the app.');
  if (!res.ok) {
    const err = new Error(res.error?.message || 'Something went wrong.');
    err.code = res.error?.code;
    throw err;
  }
  return res.value;
}

function toast(message, kind = 'info', action = null) {
  const box = el('div', { class: `toast is-${kind}` }, el('span', { class: 'toast-dot' }), el('span', { text: message }));
  if (action) {
    box.append(
      el('button', {
        class: 'toast-action',
        text: action.label,
        onclick: () => {
          action.run();
          box.remove();
        },
      })
    );
  }
  $('toasts').append(box);
  setTimeout(() => box.remove(), kind === 'bad' ? 7000 : 4500);
}

/* ------------------------------------------------------------ boot */

// Anchor the splash clock to the first painted frame: WebView2 can spend a
// second starting up, and the animation should be seen, not skipped.
let splashPaintedAt = 0;
requestAnimationFrame(() =>
  requestAnimationFrame(() => {
    splashPaintedAt = performance.now();
  })
);

// The splash is a short opening: it waits for the first data to land, but
// never flashes by faster than one look at the logo.
function dismissSplash() {
  const splash = $('splash');
  if (!splash) return;
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const shownFor = splashPaintedAt ? performance.now() - splashPaintedAt : 0;
  const wait = Math.max(0, (reduced ? 0 : 1000) - shownFor);
  setTimeout(() => {
    splash.classList.add('is-done');
    setTimeout(() => splash.remove(), 420);
  }, wait);
}

async function boot() {
  bindChrome();
  try {
    ui.info = await call(api.info());
  } catch (err) {
    toast(err.message, 'bad');
    return;
  }
  ui.target = ui.info.settings.target || 'personal';
  ui.projectPath = ui.info.settings.projectPath || '';
  document.body.dataset.theme = ui.info.settings.theme || 'dark';
  $('aboutLine').textContent = `Version ${ui.info.version} · Tauri · ${ui.info.platform}`;
  $('personalPath').textContent = ui.info.paths.personal;

  try {
    ui.catalog = await call(api.catalog());
  } catch {
    /* shelf is optional */
  }

  renderTargets();
  renderShelf();
  renderSettings();
  await refreshInstalled();
  if (ui.info.settings.autoCheckUpdates) {
    checkUpdates({ silent: true });
  }
  api.onJob(handleJob);
  api.onNewSkill(() => {
    switchView('compose');
    $('composeName').focus();
  });
}

function bindChrome() {
  $$('.tab').forEach((tab) =>
    tab.addEventListener('click', () => switchView(tab.dataset.view))
  );

  $$('#targetSwitch .target-opt').forEach((btn) =>
    btn.addEventListener('click', () => setTarget(btn.dataset.target))
  );

  $('settingsButton').addEventListener('click', openDrawer);
  $('railSettings').addEventListener('click', openDrawer);
  $('closeDrawer').addEventListener('click', closeDrawer);
  $('scrim').addEventListener('click', closeDrawer);

  $('scanButton').addEventListener('click', () => scan($('repoInput').value));
  $('repoInput').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') scan($('repoInput').value);
  });
  $('searchButton').addEventListener('click', () => search($('searchInput').value));
  $('searchInput').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') search($('searchInput').value);
  });

  $('shelfFilter').addEventListener('input', renderShelf);

  $('refreshInstalled').addEventListener('click', () => refreshInstalled({ loud: true }));
  $('checkUpdates').addEventListener('click', () => checkUpdates({ silent: false }));
  $('installedGoBrowse').addEventListener('click', () => switchView('browse'));
  $$('#installedScope .seg-btn').forEach((btn) =>
    btn.addEventListener('click', () => {
      ui.installedScope = btn.dataset.scope;
      $$('#installedScope .seg-btn').forEach((b) => {
        b.classList.toggle('is-on', b === btn);
        b.setAttribute('aria-pressed', String(b === btn));
      });
      renderInstalled();
    })
  );

  $('closePeek').addEventListener('click', closePeek);

  $('composeForm').addEventListener('submit', createSkill);
  ['composeName', 'composeSlug', 'composeDescription', 'composeBody'].forEach((id) =>
    $(id).addEventListener('input', renderComposePreview)
  );
  $('composeName').addEventListener('blur', () => {
    if (!$('composeSlug').value.trim()) {
      $('composeSlug').value = slugify($('composeName').value);
      renderComposePreview();
    }
  });

  $('pickProject').addEventListener('click', pickProject);
  $('saveToken').addEventListener('click', saveToken);
  $('openPersonal').addEventListener('click', () => call(api.openSkillsFolder('personal')));
  $('openDocs').addEventListener('click', () =>
    call(api.openExternal('https://docs.claude.com/en/docs/claude-code/skills'))
  );
  $$('#themeChoice .choice').forEach((btn) =>
    btn.addEventListener('click', () => setTheme(btn.dataset.theme))
  );
  $$('#drawerTarget .choice').forEach((btn) =>
    btn.addEventListener('click', () => setTarget(btn.dataset.target))
  );

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      if (!$('peek').hidden) closePeek();
      else if (!$('drawer').hidden) closeDrawer();
    }
  });

  renderComposePreview();
}

function switchView(name) {
  ui.view = name;
  $$('.tab').forEach((t) => {
    const on = t.dataset.view === name;
    t.classList.toggle('is-on', on);
    t.setAttribute('aria-selected', String(on));
  });
  $$('.view').forEach((v) => v.classList.toggle('is-active', v.id === `view-${name}`));
  if (name === 'installed') refreshInstalled();
  if (name === 'browse') renderShelf();
}

/* ------------------------------------------------------------ target */

function setTarget(target) {
  if (target === 'project' && !ui.projectPath) {
    pickProject().then((picked) => {
      if (picked) commitTarget('project');
    });
    return;
  }
  commitTarget(target);
}

function commitTarget(target) {
  ui.target = target;
  renderTargets();
  renderRepo();
  renderComposePreview();
  call(api.saveSettings({ target })).catch(() => {});
}

function renderTargets() {
  $$('#targetSwitch .target-opt').forEach((btn) => {
    const on = btn.dataset.target === ui.target;
    btn.classList.toggle('is-on', on);
    btn.setAttribute('aria-pressed', String(on));
  });
  $$('#drawerTarget .choice').forEach((btn) => {
    const on = btn.dataset.target === ui.target;
    btn.classList.toggle('is-on', on);
    btn.setAttribute('aria-pressed', String(on));
  });
  const projectLabel = ui.projectPath ? baseName(ui.projectPath) : 'No project folder';
  $('targetSwitch').querySelector('[data-target="project"]').title = projectLabel;
  $('projectPath').textContent = ui.projectPath || 'No folder chosen';
  $('projectPath').title = ui.projectPath || '';
  $('composeMeta').textContent = ui.projectPath
    ? `${ui.target === 'project' ? baseName(ui.projectPath) : 'Personal'} · ${targetPathLabel()}`
    : targetPathLabel();
}

function targetPathLabel() {
  if (ui.target === 'project' && ui.projectPath) {
    return `${baseName(ui.projectPath)}/.claude/skills`;
  }
  return '~/.claude/skills';
}

function baseName(p) {
  return String(p || '').split(/[\\/]/).filter(Boolean).pop() || '';
}

async function pickProject() {
  try {
    const dir = await call(api.pickProject());
    if (!dir) return null;
    ui.projectPath = dir;
    ui.info.settings.projectPath = dir;
    renderTargets();
    renderSettingsTargets();
    await refreshInstalled();
    toast(`Project set to ${baseName(dir)}.`, 'good');
    return dir;
  } catch (err) {
    toast(err.message, 'bad');
    return null;
  }
}

/* ------------------------------------------------------------ shelf */

function shelfItems() {
  const sources = ui.catalog.sources || [];
  const curated = ui.catalog.curated || [];
  const seen = new Set();
  const items = [];
  for (const s of curated) {
    if (seen.has(s.repo)) continue;
    seen.add(s.repo);
    items.push({ repo: s.repo, title: s.title || s.repo, blurb: s.blurb || '', tags: s.tags || [], curated: true });
  }
  for (const s of sources) {
    if (seen.has(s.repo)) continue;
    seen.add(s.repo);
    items.push({ repo: s.repo, title: s.label || s.repo, blurb: 'Added from your settings.', tags: [s.trust || 'saved'] });
  }
  return items;
}

function renderShelf() {
  const list = $('shelfList');
  const cards = $('shelfCards');
  const filter = $('shelfFilter').value.trim().toLowerCase();
  const items = shelfItems().filter(
    (i) => !filter || `${i.title} ${i.repo} ${(i.tags || []).join(' ')}`.toLowerCase().includes(filter)
  );

  clear(list);
  clear(cards);

  const all = el('button', {
    class: `shelf-item${ui.shelf === 'starter' ? ' is-on' : ''}`,
    onclick: () => {
      ui.shelf = 'starter';
      $('repoPanel').hidden = true;
      $('resultsPanel').hidden = true;
      renderShelf();
    },
  }, el('span', { class: 'shelf-item-name', text: 'Starter shelf' }), el('span', { class: 'shelf-item-meta', text: `${items.length} repositories` }));
  list.append(all);

  for (const item of items) {
    const on = ui.shelf === item.repo;
    list.append(
      el('button', {
        class: `shelf-item${on ? ' is-on' : ''}`,
        title: item.repo,
        onclick: () => {
          ui.shelf = item.repo;
          $('repoInput').value = item.repo;
          renderShelf();
          scan(item.repo);
        },
      },
        el('span', { class: 'shelf-item-name', text: item.title }),
        el('span', { class: 'shelf-item-meta', text: item.repo })
      )
    );
  }

  if (!items.length) {
    cards.append(el('p', { class: 'panel-note', text: 'No shelves match that filter.' }));
    return;
  }

  for (const item of items) {
    cards.append(
      el('button', {
        class: 'card',
        onclick: () => {
          $('repoInput').value = item.repo;
          scan(item.repo);
        },
      },
        el('div', { class: 'card-top' },
          el('span', { class: 'card-title', text: item.title }),
          el('span', { class: 'stars', html: ICONS.star, title: 'Open the repository scan' })
        ),
        el('span', { class: 'card-repo', text: item.repo }),
        el('p', { class: 'card-blurb', text: item.blurb || 'Repository of Agent Skills.' }),
        el('div', { class: 'card-foot' },
          ...(item.tags || []).slice(0, 3).map((t) => el('span', { class: 'tag', text: t }))
        )
      )
    );
  }
}

/* ------------------------------------------------------------ rate line */

function renderRate() {
  const line = $('rateLine');
  if (!ui.rate || ui.rate.remaining === null) {
    line.textContent = ui.info?.hasToken ? 'Signed in to GitHub' : 'Anonymous GitHub access';
    return;
  }
  const who = ui.rate.authenticated ? 'Signed in' : 'Anonymous';
  line.textContent = `${who} · ${ui.rate.remaining} of ${ui.rate.authenticated ? 5000 : 60} lookups left this hour`;
}

/* ------------------------------------------------------------ scan */

async function scan(input) {
  const raw = String(input || '').trim();
  if (!raw) {
    $('repoInput').focus();
    return;
  }
  $('scanButton').disabled = true;
  $('scanButton').textContent = 'Scanning…';
  try {
    const repo = await call(api.inspectRepo(raw));
    ui.repo = repo;
    $('repoInput').value = repo.repo;
    $('resultsPanel').hidden = true;
    $('repoPanel').hidden = false;
    ui.shelf = null;
    renderShelf();
    renderRepo();
    if (repo.focusPath) openPeek(repo.repo, repo.focusPath, repo.branch);
    if (!repo.skills.length) {
      toast(
        repo.pluginManifests.length
          ? 'This repo holds plugin manifests but no SKILL.md files at the top level.'
          : 'No SKILL.md files found in this repository.',
        'info'
      );
    }
  } catch (err) {
    toast(err.message, 'bad');
  } finally {
    $('scanButton').disabled = false;
    $('scanButton').textContent = 'Scan repository';
    api.rate().then((r) => {
      const val = r && r.ok ? r.value : null;
      if (val) {
        ui.rate = val;
        renderRate();
      }
    });
  }
}

function installedFolders() {
  return new Set(ui.installed.map((s) => s.folder));
}

function renderRepo() {
  const panel = $('repoPanel');
  if (!ui.repo) {
    panel.hidden = true;
    return;
  }
  clear(panel);
  const repo = ui.repo;
  const have = installedFolders();
  const filter = ($('repoFilter')?.value || '').toLowerCase();

  const skills = repo.skills.filter(
    (s) => !filter || s.skillPath.toLowerCase().includes(filter) || s.folder.toLowerCase().includes(filter)
  );

  const head = el('div', { class: 'panel-head' },
    el('div', {},
      el('div', { class: 'repo-title' },
        el('a', {
          href: `https://github.com/${repo.repo}`,
          onclick: (e) => {
            e.preventDefault();
            call(api.openExternal(`https://github.com/${repo.repo}`));
          },
          text: repo.repo,
        }),
        el('span', { class: 'tag', text: repo.branch })
      ),
      el('p', { class: 'repo-desc', text: repo.description || 'No description on GitHub.' }),
      el('div', { class: 'repo-stats' },
        el('span', {}, el('b', { text: fmtStars(repo.stars) }), ' stars'),
        el('span', {}, el('b', { text: String(repo.skills.length) }), ' skills'),
        el('span', {}, 'updated ', el('b', { text: timeAgo(repo.pushedAt) || 'unknown' })),
        repo.license ? el('span', {}, 'license ', el('b', { text: repo.license })) : null
      )
    ),
    el('button', {
      class: 'icon-btn',
      title: 'Close',
      'aria-label': 'Close repository',
      onclick: () => {
        ui.repo = null;
        panel.hidden = true;
      },
      html: '<svg viewBox="0 0 20 20"><path d="m5 5 10 10M15 5 5 15"/></svg>',
    })
  );

  const body = el('div', { class: 'repo-body' });

  if (repo.pluginManifests.length) {
    body.append(
      el('p', { class: 'panel-note' },
        'This repository also ships plugin manifests. Skills nested under plugins/ are listed with a plugin badge; installing one copies just that skill folder.'
      )
    );
  }

  const tools = el('div', { class: 'repo-tools' },
    el('input', {
      class: 'mini-input grow',
      id: 'repoFilter',
      type: 'search',
      placeholder: `Filter ${repo.skills.length} skills`,
      value: filter,
      oninput: (e) => {
        const pos = e.target.selectionStart;
        renderRepo();
        const next = $('repoFilter');
        if (next) {
          next.focus();
          try {
            next.setSelectionRange(pos, pos);
          } catch {
            /* input may be re-created */
          }
        }
      },
    }),
    el('button', {
      class: 'btn btn-sm btn-quiet',
      text: 'Copy repo path',
      onclick: () => call(api.copy(repo.repo)).then(() => toast('Repository copied.', 'good')),
    })
  );

  const rows = el('div', { class: 'skill-rows' });
  if (!skills.length) {
    rows.append(el('p', { class: 'panel-note', text: 'No skills match that filter.' }));
  }
  for (const skill of skills) {
    const isInstalled = have.has(skill.folder);
    rows.append(
      el('div', { class: 'skill-row' },
        el('div', { class: 'skill-glyph', text: initialOf(skill.folder) }),
        el('div', { class: 'skill-row-main' },
          el('div', { class: 'skill-row-name' },
            skill.folder,
            skill.inPlugin ? el('span', { class: 'badge badge-plugin', text: 'plugin' }) : null,
            isInstalled ? el('span', { class: 'badge badge-installed', text: 'installed' }) : null
          ),
          el('div', { class: 'skill-row-path', title: skill.skillPath, text: skill.pathLabel })
        ),
        el('div', { class: 'skill-row-actions' },
          el('button', {
            class: 'btn btn-sm btn-quiet',
            text: 'Preview',
            onclick: () => openPeek(repo.repo, skill.skillPath, repo.branch),
          }),
          el('button', {
            class: `btn btn-sm ${isInstalled ? 'is-done' : 'btn-primary'}`,
            text: isInstalled ? 'Reinstall' : 'Install',
            onclick: (e) => installSkill(e.currentTarget, repo.repo, skill.skillPath, repo.branch, isInstalled),
          })
        )
      )
    );
  }

  body.append(tools, rows);
  panel.append(head, body);
}

async function installSkill(button, repo, skillPath, ref, replace) {
  const label = button.textContent;
  button.disabled = true;
  button.textContent = 'Installing…';
  button.classList.add('is-busy');
  try {
    const entry = await call(api.install({ repo, skillPath, ref, target: ui.target, replace }));
    button.classList.remove('is-busy');
    button.classList.add('is-done');
    button.textContent = 'Installed';
    toast(`${entry.name} → ${ui.target === 'project' ? baseName(ui.projectPath) : 'personal'} skills.`, 'good');
    await refreshInstalled();
    renderRepo();
    if (ui.peek) closePeek();
  } catch (err) {
    button.disabled = false;
    button.classList.remove('is-busy');
    button.textContent = label;
    if (err.code === 'EXISTS') {
      confirmDialog({
        title: 'Already installed',
        body: `${baseName(skillPath.replace(/\/?SKILL\.md$/i, ''))} is already in that skills folder. Replace it with this copy?`,
        confirmLabel: 'Replace',
        onConfirm: () => installSkill(button, repo, skillPath, ref, true),
      });
    } else {
      toast(err.message, 'bad');
    }
  }
}

/* ------------------------------------------------------------ search */

async function search(query) {
  const q = String(query || '').trim();
  if (!q) {
    $('searchInput').focus();
    return;
  }
  $('searchButton').disabled = true;
  $('searchButton').textContent = 'Searching…';
  try {
    const { results } = await call(api.searchRepos(q, 'stars', 1));
    renderResults(results, q);
  } catch (err) {
    toast(err.message, 'bad');
  } finally {
    $('searchButton').disabled = false;
    $('searchButton').textContent = 'Search';
  }
}

function renderResults(results, query) {
  const panel = $('resultsPanel');
  clear(panel);
  panel.hidden = false;
  $('repoPanel').hidden = true;

  panel.append(
    el('div', { class: 'panel-head' },
      el('div', {},
        el('h2', { text: `GitHub results for “${query}”` }),
        el('p', { class: 'panel-note', text: 'Open a repository to see the skills it contains. Search results are repositories, not individual skills.' })
      ),
      el('button', {
        class: 'icon-btn',
        title: 'Close',
        'aria-label': 'Close search results',
        onclick: () => (panel.hidden = true),
        html: '<svg viewBox="0 0 20 20"><path d="m5 5 10 10M15 5 5 15"/></svg>',
      })
    )
  );

  const cards = el('div', { class: 'cards', style: 'padding:14px 18px 18px' });
  for (const r of results) {
    cards.append(
      el('button', {
        class: 'card',
        onclick: () => {
          $('repoInput').value = r.repo;
          scan(r.repo);
        },
      },
        el('div', { class: 'card-top' },
          el('span', { class: 'card-title', text: r.repo.split('/')[1] }),
          el('span', { class: 'stars', html: ICONS.star, title: `${r.stars} stars` }),
          el('span', { class: 'card-repo', text: fmtStars(r.stars) })
        ),
        el('span', { class: 'card-repo', text: r.repo }),
        el('p', { class: 'card-blurb', text: r.description || 'No description.' }),
        el('div', { class: 'card-foot' },
          ...(r.topics || []).slice(0, 3).map((t) => el('span', { class: 'tag', text: t })),
          el('span', { class: 'tag', text: timeAgo(r.pushedAt) || 'unknown' })
        )
      )
    );
  }
  if (!results.length) cards.append(el('p', { class: 'panel-note', text: 'No repositories found.' }));
  panel.append(cards);
}

/* ------------------------------------------------------------ peek */

async function openPeek(repo, skillPath, ref) {
  const peek = $('peek');
  peek.hidden = false;
  $('peekName').textContent = 'Loading…';
  $('peekSub').textContent = skillPath;
  $('peekDesc').textContent = '';
  $('peekFacts').textContent = '';
  $('peekFiles').textContent = '';
  $('peekCode').textContent = '';
  $('peekInstall').disabled = true;

  try {
    const preview = await call(api.preview(repo, skillPath, ref));
    ui.peek = { repo, skillPath, ref, preview };
    $('peekName').textContent = preview.name;
    $('peekSub').textContent = `${repo} · ${skillPath}`;
    $('peekDesc').textContent = preview.description || 'No description in frontmatter.';
    const facts = $('peekFacts');
    clear(facts);
    if (preview.version) facts.append(el('span', { class: 'fact' }, 'version ', el('b', { text: preview.version })));
    facts.append(el('span', { class: 'fact' }, 'branch ', el('b', { text: preview.branch })));
    if (preview.companions?.length) {
      facts.append(
        el('span', { class: 'fact' }, el('b', { text: String(preview.companions.length) }), ' extra files')
      );
    }
    if (!preview.hasFrontmatter) {
      facts.append(el('span', { class: 'fact', text: 'no frontmatter — Claude Code may not load it' }));
    }
    const files = $('peekFiles');
    clear(files);
    if (preview.companions?.length) {
      files.append(
        el('span', { text: 'Ships with: ' }),
        ...preview.companions.slice(0, 8).map((c) => el('span', { class: 'tag', text: c.path, style: 'margin:0 4px' })),
        preview.companions.length > 8 ? el('span', { text: `+${preview.companions.length - 8} more` }) : null
      );
    }
    $('peekCode').textContent = preview.markdown;
    $('peekInstall').disabled = false;
    $('peekInstall').textContent = `Install to ${ui.target === 'project' ? baseName(ui.projectPath) || 'project' : 'personal'}`;
  } catch (err) {
    $('peekName').textContent = 'Could not load';
    $('peekDesc').textContent = err.message;
    toast(err.message, 'bad');
  }
}

function closePeek() {
  const code = $('peekCode');
  code.contentEditable = 'false';
  delete $('peekInstall').dataset.mode;
  $('peekCopy').textContent = 'Copy SKILL.md';
  $('peekInstall').textContent = 'Install';
  $('peek').hidden = true;
  ui.peek = null;
}

/* ------------------------------------------------------------ installed */

async function refreshInstalled() {
  try {
    ui.installed = await call(api.installed());
  } catch (err) {
    toast(err.message, 'bad');
    return;
  }
  $('installedCount').textContent = String(ui.installed.length);
  renderInstalled();
  renderRepo();
}

function renderInstalled() {
  const list = $('installedList');
  const empty = $('installedEmpty');
  clear(list);

  const items = ui.installed.filter(
    (s) => ui.installedScope === 'all' || s.scope === ui.installedScope
  );

  if (!items.length) {
    list.hidden = true;
    empty.hidden = false;
    empty.querySelector('h2').textContent =
      ui.installed.length === 0 ? 'Nothing in the cabinet' : 'Nothing in this scope';
    empty.querySelector('p').textContent =
      ui.installed.length === 0
        ? 'Scan a repository and install something, or write your own skill.'
        : 'Switch the filter, or install something into this scope.';
    return;
  }

  list.hidden = false;
  empty.hidden = true;

  for (const skill of items) {
    const update = ui.updates?.results?.find((u) => u.folder === skill.folder && u.changed);
    const badges = [];
    if (skill.scope === 'project') badges.push(el('span', { class: 'badge badge-plugin', text: 'project' }));
    if (skill.managed) badges.push(el('span', { class: 'badge badge-installed', text: 'managed' }));
    if (!skill.managed) badges.push(el('span', { class: 'badge badge-local', text: 'on disk' }));
    if (skill.broken) badges.push(el('span', { class: 'badge badge-broken', text: 'no SKILL.md' }));
    if (update) badges.push(el('span', { class: 'badge badge-installed', text: 'update' }));

    const meta = el('div', { class: 'inst-meta' },
      el('code', { text: skill.repo || skill.dir, title: skill.dir }),
      el('span', {
        text: [
          skill.version ? `v${skill.version.replace(/^v/, '')}` : null,
          skill.commit ? shortSha(skill.commit) : null,
          `${skill.files} file${skill.files === 1 ? '' : 's'} · ${fmtBytes(skill.bytes)}`,
        ]
          .filter(Boolean)
          .join(' · '),
      })
    );

    const actions = el('div', { class: 'inst-actions' },
      el('button', {
        class: 'btn btn-sm btn-quiet',
        text: 'Open',
        title: 'Show the folder in Explorer',
        onclick: () => call(api.reveal(skill.folder, skill.scope)).catch((e) => toast(e.message, 'bad')),
      }),
      el('button', {
        class: 'btn btn-sm btn-quiet',
        text: 'SKILL.md',
        title: 'Edit the skill file',
        onclick: () => editSkill(skill),
      }),
      skill.managed
        ? el('button', {
            class: `btn btn-sm${update ? ' is-done' : ''}`,
            text: update ? 'Update' : 'Check',
            onclick: (e) => updateOne(e.currentTarget, skill),
          })
        : null,
      el('button', {
        class: 'btn btn-sm btn-quiet',
        text: 'Remove',
        onclick: () => removeSkill(skill),
      })
    );

    list.append(
      el('div', { class: 'inst-row' },
        el('div', { class: `inst-glyph${skill.scope === 'project' ? ' is-project' : ''}`, text: initialOf(skill.name) }),
        el('div', { class: 'inst-main' },
          el('div', { class: 'inst-name' }, skill.name, ...badges),
          el('div', { class: 'inst-desc', title: skill.description, text: skill.description || 'No description.' })
        ),
        meta,
        actions
      )
    );
  }
}

async function removeSkill(skill) {
  const ok = await confirmDialog({
    title: `Remove ${skill.name}?`,
    body: `This deletes ${skill.dir}. Claude Code stops loading the skill immediately. It is not recoverable unless the repository is still available.`,
    confirmLabel: 'Remove',
  });
  if (!ok) return;
  try {
    await call(api.uninstall(skill.folder, skill.scope));
    toast(`${skill.name} removed.`, 'good');
    await refreshInstalled();
  } catch (err) {
    toast(err.message, 'bad');
  }
}

async function updateOne(button, skill) {
  button.disabled = true;
  button.textContent = 'Working…';
  try {
    const entry = await call(api.update(skill.folder, skill.scope));
    toast(`${entry.name} updated to ${shortSha(entry.commit) || 'latest'}.`, 'good');
    ui.updates = null;
    $('updateBar').hidden = true;
    await refreshInstalled();
  } catch (err) {
    button.disabled = false;
    button.textContent = 'Update';
    toast(err.message, 'bad');
  }
}

async function checkUpdates({ silent }) {
  if (!ui.installed.some((s) => s.managed)) {
    if (!silent) toast('Nothing installed by Skill Cabinet to check yet.', 'info');
    return;
  }
  const btn = $('checkUpdates');
  btn.disabled = true;
  const label = btn.textContent;
  btn.textContent = 'Checking…';
  try {
    ui.updates = await call(api.checkUpdates());
    const changed = ui.updates.results.filter((r) => r.changed);
    const errored = ui.updates.results.filter((r) => r.error);
    renderInstalled();
    renderUpdateBar(changed, errored);
    if (!silent) {
      toast(
        changed.length
          ? `${changed.length} update${changed.length === 1 ? '' : 's'} available.`
          : errored.length
            ? `${errored.length} could not be checked.`
            : 'Everything is up to date.',
        changed.length ? 'good' : 'info'
      );
    }
  } catch (err) {
    if (!silent) toast(err.message, 'bad');
  } finally {
    btn.disabled = false;
    btn.textContent = label;
  }
}

function renderUpdateBar(changed, errored) {
  const bar = $('updateBar');
  clear(bar);
  if (!changed.length && !errored.length) {
    bar.hidden = true;
    return;
  }
  bar.hidden = false;
  bar.append(
    el('span', {},
      changed.length
        ? `${changed.length} skill${changed.length === 1 ? '' : 's'} can be updated from GitHub.`
        : 'Some skills could not be checked.',
      errored.length ? ` ${errored.length} failed.` : ''
    ),
    changed.length
      ? el('button', { class: 'btn btn-sm btn-primary', text: 'Update all', onclick: updateAll })
      : null
  );
}

async function updateAll() {
  const changed = (ui.updates?.results || []).filter((r) => r.changed);
  for (const item of changed) {
    const skill = ui.installed.find((s) => s.folder === item.folder);
    if (!skill) continue;
    try {
      await call(api.update(skill.folder, skill.scope));
    } catch (err) {
      toast(`${item.folder}: ${err.message}`, 'bad');
    }
  }
  toast(`${changed.length} skill${changed.length === 1 ? '' : 's'} updated.`, 'good');
  ui.updates = null;
  $('updateBar').hidden = true;
  await refreshInstalled();
}

async function editSkill(skill) {
  try {
    const { markdown } = await call(api.readSkill(skill.folder, skill.scope));
    $('peek').hidden = false;
    $('peekName').textContent = skill.name;
    $('peekSub').textContent = skill.dir;
    $('peekDesc').textContent = 'Editing the SKILL.md on disk. Save writes straight to Claude Code.';
    clear($('peekFacts'));
    clear($('peekFiles'));
    const code = $('peekCode');
    code.textContent = markdown;
    code.contentEditable = 'true';
    code.spellcheck = false;
    code.focus();
    ui.peek = { local: skill };
    $('peekCopy').textContent = 'Discard';
    $('peekInstall').textContent = 'Save';
    $('peekInstall').dataset.mode = 'edit';
  } catch (err) {
    toast(err.message, 'bad');
  }
}

/* ------------------------------------------------------------ compose */

function slugify(s) {
  return String(s || '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 60);
}

function renderComposePreview() {
  if (!$('composeCode')) return;
  const name = $('composeName').value.trim() || 'New skill';
  const slug = $('composeSlug').value.trim() || slugify(name) || 'new-skill';
  const description = $('composeDescription').value.trim();
  const body = $('composeBody').value;
  const front = `---\nname: "${slug}"\ndescription: "${description.replace(/\\/g, '\\\\').replace(/"/g, '\\"').replace(/\s+/g, ' ').trim()}"\n---\n\n# ${name}\n\n`;
  $('composeCode').textContent = front + (body || '');
  $('composePath').textContent = `${targetPathLabel()}/${slug}/SKILL.md`;
  $('composeMeta').textContent = `${ui.target === 'project' && ui.projectPath ? baseName(ui.projectPath) : 'Personal'} · ${targetPathLabel()}`;
}

async function createSkill(event) {
  event.preventDefault();
  const name = $('composeName').value.trim();
  if (!name) {
    $('composeName').focus();
    return;
  }
  const slug = $('composeSlug').value.trim() || slugify(name);
  const description = $('composeDescription').value.trim();
  const body = $('composeBody').value.trim();
  const submit = event.target.querySelector('button[type="submit"]');
  submit.disabled = true;
  submit.textContent = 'Creating…';
  try {
    await call(
      api.createSkill({
        target: ui.target,
        projectPath: ui.projectPath,
        name,
        slug,
        description: description || `Skill for ${name}.`,
        body,
      })
    );
    toast(`${name} created in ${targetPathLabel()}.`, 'good');
    $('composeForm').reset();
    renderComposePreview();
    await refreshInstalled();
    switchView('installed');
  } catch (err) {
    toast(err.message, 'bad');
  } finally {
    submit.disabled = false;
    submit.textContent = 'Create skill';
  }
}

/* ------------------------------------------------------------ settings */

function openDrawer() {
  $('drawer').hidden = false;
  $('scrim').hidden = false;
  renderSettings();
}

function closeDrawer() {
  $('drawer').hidden = true;
  $('scrim').hidden = true;
}

function renderSettings() {
  renderSettingsTargets();
  const status = $('tokenStatus');
  if (ui.info.tokenFromEnv) {
    status.textContent = 'Using GITHUB_TOKEN from the environment.';
    status.className = 'token-status is-good';
  } else if (ui.info.hasToken) {
    status.textContent = ui.info.settings.tokenFromGhCli
      ? 'Token picked up from the gh CLI.'
      : 'Token saved on this machine.';
    status.className = 'token-status is-good';
  } else {
    status.textContent = 'No token. Lookups are limited to 60 an hour.';
    status.className = 'token-status';
  }
  $$('#themeChoice .choice').forEach((b) => {
    const on = b.dataset.theme === (ui.info.settings.theme || 'dark');
    b.classList.toggle('is-on', on);
    b.setAttribute('aria-pressed', String(on));
  });
  renderRate();
}

function renderSettingsTargets() {
  $$('#drawerTarget .choice').forEach((b) => b.classList.toggle('is-on', b.dataset.target === ui.target));
  $('projectPath').textContent = ui.projectPath || 'No folder chosen';
  $('projectPath').title = ui.projectPath || '';
}

async function saveToken() {
  const input = $('tokenInput');
  const token = input.value.trim();
  const status = $('tokenStatus');
  status.textContent = token ? 'Checking token…' : 'Token cleared.';
  status.className = 'token-status';
  try {
    await call(api.setToken(token));
    input.value = '';
    if (token) {
      const user = await call(api.testToken());
      status.textContent = `Signed in as ${user.login}. Lookups are now 5,000 an hour.`;
      status.className = 'token-status is-good';
      ui.info.hasToken = true;
    } else {
      status.textContent = 'No token. Lookups are limited to 60 an hour.';
      status.className = 'token-status';
      ui.info.hasToken = false;
    }
  } catch (err) {
    status.textContent = err.message;
    status.className = 'token-status is-bad';
  }
}

async function setTheme(theme) {
  document.body.dataset.theme = theme;
  ui.info.settings.theme = theme;
  $$('#themeChoice .choice').forEach((b) => {
    const on = b.dataset.theme === theme;
    b.classList.toggle('is-on', on);
    b.setAttribute('aria-pressed', String(on));
  });
  try {
    await call(api.setTheme(theme));
  } catch (err) {
    toast(err.message, 'bad');
  }
}

/* ------------------------------------------------------------ confirm */

function confirmDialog({ title, body, confirmLabel = 'Confirm' }) {
  const modal = $('confirmModal');
  $('confirmTitle').textContent = title;
  $('confirmBody').textContent = body;
  $('confirmGo').textContent = confirmLabel;
  return new Promise((resolve) => {
    const done = () => {
      modal.removeEventListener('close', onClose);
      resolve(modal.returnValue === 'confirm');
    };
    const onClose = () => done();
    modal.addEventListener('close', onClose);
    modal.showModal();
  });
}

/* ------------------------------------------------------------ job events */

function handleJob(event) {
  if (!event) return;
  if (event.type === 'installed') {
    refreshInstalled();
  }
}

/* ------------------------------------------------------------ peek buttons */

$('peekInstall').addEventListener('click', async () => {
  const installBtn = $('peekInstall');
  if (installBtn.dataset.mode === 'edit' && ui.peek?.local) {
    const skill = ui.peek.local;
    const markdown = $('peekCode').textContent;
    try {
      await call(api.writeSkill(skill.folder, skill.scope, markdown));
      toast(`${skill.name} saved.`, 'good');
      $('peekCode').contentEditable = 'false';
      delete installBtn.dataset.mode;
      closePeek();
      await refreshInstalled();
    } catch (err) {
      toast(err.message, 'bad');
    }
    return;
  }
  if (!ui.peek?.repo) return;
  installBtn.disabled = true;
  try {
    const entry = await call(
      api.install({
        repo: ui.peek.repo,
        skillPath: ui.peek.skillPath,
        ref: ui.peek.ref,
        target: ui.target,
        replace: true,
      })
    );
    toast(`${entry.name} installed.`, 'good');
    closePeek();
    await refreshInstalled();
    renderRepo();
  } catch (err) {
    toast(err.message, 'bad');
  } finally {
    installBtn.disabled = false;
  }
});

$('peekCopy').addEventListener('click', async () => {
  const code = $('peekCode').textContent;
  if ($('peekCopy').textContent === 'Discard') {
    closePeek();
    return;
  }
  try {
    await call(api.copy(code));
    toast('SKILL.md copied to the clipboard.', 'good');
  } catch (err) {
    toast(err.message, 'bad');
  }
});

boot().finally(dismissSplash);

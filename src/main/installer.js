'use strict';

const fs = require('fs');
const path = require('path');
const { folderNameFor, writeFiles, fetchViaTarball, fetchSkillFiles, resolveRef } = require('./download');
const { readMetadata } = require('./frontmatter');

/**
 * Installing means: copy the skill's folder into .claude/skills/<folder name>
 * and remember where it came from. Nothing is written until every file is in a
 * temp directory beside the destination, so a failed download leaves no trace.
 */
class Installer {
  constructor({ store, state, github, emit }) {
    this.store = store;
    this.state = state;
    this.github = github;
    this.emit = emit || (() => {});
  }

  async inspectRepo(fullName, ref) {
    const repo = await this.github.repo(fullName);
    const branch = ref || repo.default_branch || 'main';
    const tree = await this.github.tree(fullName, branch);
    const files = tree.tree || [];
    const skills = files.filter((f) => f.type === 'blob' && /(^|\/)SKILL\.md$/i.test(f.path));

    const items = [];
    for (const s of skills) {
      items.push({
        skillPath: s.path,
        folder: folderNameFor(s.path),
        pathLabel: s.path.replace(/\/?SKILL\.md$/i, '') || '/ (repo root)',
        inPlugin: /plugins\/[^/]+\/skills\//.test(s.path),
      });
    }

    const plugins = [];
    for (const f of files) {
      if (f.type === 'blob' && /\.claude-plugin\/marketplace\.json$/.test(f.path)) plugins.push(f.path);
      if (f.type === 'blob' && /\.claude-plugin\/plugin\.json$/.test(f.path)) plugins.push(f.path);
    }

    return {
      repo: fullName,
      description: repo.description || '',
      stars: repo.stargazers_count || 0,
      topics: repo.topics || [],
      pushedAt: repo.pushed_at,
      license: repo.license ? repo.license.spdx_id : null,
      branch,
      truncated: Boolean(tree.truncated),
      skills: items,
      pluginManifests: [...new Set(plugins)],
      readmePath: files.find((f) => /^readme\.md$/i.test(f.path))?.path || null,
    };
  }

  async preview(fullName, skillPath, ref) {
    const repo = await this.github.repo(fullName);
    const branch = ref || repo.default_branch || 'main';
    const tree = await this.github.tree(fullName, branch);
    const target = (tree.tree || []).find(
      (f) => f.type === 'blob' && f.path.replace(/^\.\//, '') === skillPath.replace(/^\.\//, '')
    );
    if (!target) throw new Error('That skill file is no longer in the repository.');
    const url = `https://raw.githubusercontent.com/${fullName}/${encodeURIComponent(branch)}/${skillPath
      .split('/')
      .map(encodeURIComponent)
      .join('/')}`;
    const res = await fetch(url, {
      headers: this.github.token() ? { Authorization: `Bearer ${this.github.token()}` } : {},
      signal: AbortSignal.timeout(20000),
    });
    if (!res.ok) throw new Error(`Could not load the skill file (HTTP ${res.status}).`);
    const text = await res.text();
    const meta = readMetadata(text, folderNameFor(skillPath));
    const dirPrefix = skillPath.replace(/\/?SKILL\.md$/i, '').replace(/\/$/, '');
    const companions = (tree.tree || [])
      .filter((f) => f.type === 'blob' && dirPrefix && f.path.startsWith(`${dirPrefix}/`) && f.path !== skillPath)
      .map((f) => ({ path: f.path.slice(dirPrefix.length + 1), size: f.size }));
    return { ...meta, markdown: text, path: skillPath, repo: fullName, branch, companions };
  }

  async install({ repo, skillPath, ref, target, projectPath, replace = false }) {
    const settings = this.state.settings();
    const scopeRoot =
      target === 'project' ? path.join(projectPath || settings.projectPath, '.claude', 'skills') : this.personalRoot();
    if (target === 'project' && !(projectPath || settings.projectPath)) {
      throw new Error('Pick a project folder before installing into a project.');
    }
    const folder = folderNameFor(skillPath);
    const dest = path.join(scopeRoot, folder);

    if (fs.existsSync(dest) && !replace) {
      const err = new Error(`${folder} is already installed. Replace it, or pick a different skill.`);
      err.code = 'EXISTS';
      throw err;
    }

    this.emit({ type: 'progress', phase: 'resolve', skill: folder, done: 0, total: 1 });
    const repoInfo = await this.github.repo(repo);
    const branch = ref || repoInfo.default_branch || 'main';
    const resolved = await resolveRef({ repo, ref: branch });
    const treeData = await this.github.tree(repo, branch);
    const tree = treeData.tree || [];

    this.emit({ type: 'progress', phase: 'download', skill: folder, done: 0, total: 1 });
    let files =
      (await fetchViaTarball({
        repo,
        ref: branch,
        skillPath,
        token: this.github.token(),
        onProgress: (done, total, name) =>
          this.emit({ type: 'progress', phase: 'download', skill: folder, done, total, name }),
      })) || null;

    let method = 'tarball';
    if (!files) {
      method = 'files';
      files = await fetchSkillFiles({
        repo,
        ref: branch,
        skillPath,
        tree,
        token: this.github.token(),
        onProgress: (done, total, name) =>
          this.emit({ type: 'progress', phase: 'download', skill: folder, done, total, name }),
      });
    }

    const skillFile = files.find((f) => f.path === 'SKILL.md');
    if (!skillFile) throw new Error('The downloaded skill has no SKILL.md and was not installed.');
    const meta = readMetadata(skillFile.data.toString('utf8'), folder);

    // Stage next to the destination, then swap in.
    const stage = path.join(scopeRoot, `.skill-cabinet-${folder}-${Date.now()}`);
    try {
      writeFiles(stage, files);
      if (fs.existsSync(dest)) fs.rmSync(dest, { recursive: true, force: true });
      fs.mkdirSync(scopeRoot, { recursive: true });
      fs.renameSync(stage, dest);
    } finally {
      fs.rmSync(stage, { recursive: true, force: true });
    }

    const entry = {
      folder,
      name: meta.name || folder,
      description: meta.description,
      version: meta.version || '',
      dir: dest,
      scope: target,
      scopeRoot,
      repo,
      ref: branch,
      commit: resolved.commit,
      pinned: resolved.pinned,
      skillPath,
      installedAt: new Date().toISOString(),
      files: files.filter((f) => !f.skipped).length,
      bytes: files.reduce((n, f) => n + (f.size || 0), 0),
      commitHash: hashFiles(files),
      skipped: files.filter((f) => f.skipped).map((f) => ({ path: f.path, reason: f.skipped })),
      downloadMethod: method,
    };
    this.state.addEntry(entry);
    this.emit({ type: 'installed', entry });
    return entry;
  }

  personalRoot() {
    return require('./app-paths').claudePaths().personal;
  }

  /** Re-download the same skill folder and report whether it changed. */
  async checkUpdate(entry) {
    const repoInfo = await this.github.repo(entry.repo);
    const branch = entry.ref || repoInfo.default_branch || 'main';
    const head = await resolveRef({ repo: entry.repo, ref: branch });
    const treeData = await this.github.tree(entry.repo, branch);
    const tree = treeData.tree || [];
    const files = await fetchSkillFiles({
      repo: entry.repo,
      ref: branch,
      skillPath: entry.skillPath,
      tree,
      token: this.github.token(),
    });
    const remoteHash = hashFiles(files);
    const changed = remoteHash !== entry.commitHash || (head.commit && entry.commit && head.commit !== entry.commit);
    const skillFile = files.find((f) => f.path === 'SKILL.md');
    const meta = skillFile ? readMetadata(skillFile.data.toString('utf8'), entry.folder) : {};
    return {
      folder: entry.folder,
      repo: entry.repo,
      changed,
      localVersion: entry.version || '',
      remoteVersion: meta.version || '',
      localCommit: entry.commit,
      remoteCommit: head.commit,
      checkedAt: new Date().toISOString(),
    };
  }

  async update(entry) {
    return this.install({
      repo: entry.repo,
      skillPath: entry.skillPath,
      ref: entry.ref,
      target: entry.scope,
      projectPath: entry.scope === 'project' ? path.dirname(path.dirname(entry.scopeRoot)) : undefined,
      replace: true,
    });
  }

  uninstall(entry) {
    const dir = entry.dir;
    const guard = path.normalize(dir);
    if (!/\.claude[\\/]skills[\\/][^\\/]+$/.test(guard)) {
      throw new Error('Refusing to delete a folder outside .claude/skills.');
    }
    fs.rmSync(dir, { recursive: true, force: true });
    this.state.removeEntry(dir);
    this.emit({ type: 'uninstalled', dir });
    return { ok: true, dir };
  }
}

function hashFiles(files) {
  const crypto = require('crypto');
  const h = crypto.createHash('sha256');
  for (const f of [...files].sort((a, b) => a.path.localeCompare(b.path))) {
    if (f.skipped) continue;
    h.update(f.path);
    h.update('\0');
    h.update(f.sha || '');
  }
  return h.digest('hex');
}

module.exports = { Installer, hashFiles };

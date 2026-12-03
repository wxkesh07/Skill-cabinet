'use strict';

const fs = require('fs');
const path = require('path');
const { readMetadata } = require('./frontmatter');
const { sha256 } = require('./download');

const SCOPES = ['personal', 'project'];

/**
 * Reads the skills that are actually on disk. The registry is a convenience
 * index; the disk is the truth, so skills installed by hand or by another tool
 * show up too, flagged as unfamiliar.
 */
class Scanner {
  constructor({ state }) {
    this.state = state;
  }

  scan({ home, projectPath } = {}) {
    const registry = this.state.registry();
    const roots = [{ scope: 'personal', dir: path.join(home || require('os').homedir(), '.claude', 'skills') }];
    if (projectPath) roots.push({ scope: 'project', dir: path.join(projectPath, '.claude', 'skills') });

    const out = [];
    for (const root of roots) {
      if (!fs.existsSync(root.dir)) continue;
      let names = [];
      try {
        names = fs.readdirSync(root.dir, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name);
      } catch {
        continue;
      }
      for (const name of names) {
        if (name.startsWith('.skill-cabinet-')) continue;
        const dir = path.join(root.dir, name);
        const skillFile = path.join(dir, 'SKILL.md');
        if (!fs.existsSync(skillFile)) {
          out.push({
            folder: name,
            name,
            dir,
            scope: root.scope,
            broken: true,
            description: 'This folder has no SKILL.md, so Claude Code will not load it.',
            files: countFiles(dir),
            bytes: dirBytes(dir),
          });
          continue;
        }
        let text = '';
        try {
          text = fs.readFileSync(skillFile, 'utf8');
        } catch {
          text = '';
        }
        const meta = readMetadata(text, name);
        const entry = registry.find((e) => path.resolve(e.dir) === path.resolve(dir));
        out.push({
          folder: name,
          name: meta.name,
          description: meta.description || entry?.description || '',
          version: meta.version || entry?.version || '',
          dir,
          scope: root.scope,
          scopeRoot: root.dir,
          sha: sha256(Buffer.from(text)),
          files: countFiles(dir),
          bytes: dirBytes(dir),
          modifiedAt: mtime(skillFile),
          managed: Boolean(entry),
          repo: entry?.repo || null,
          ref: entry?.ref || null,
          commit: entry?.commit || null,
          skillPath: entry?.skillPath || null,
          installedAt: entry?.installedAt || null,
          broken: false,
        });
      }
    }
    return out.sort((a, b) => a.name.localeCompare(b.name));
  }
}

function countFiles(dir, limit = 500) {
  let n = 0;
  const walk = (d) => {
    let entries = [];
    try {
      entries = fs.readdirSync(d, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      if (n >= limit) return;
      if (e.isDirectory()) walk(path.join(d, e.name));
      else n += 1;
    }
  };
  walk(dir);
  return n;
}

function dirBytes(dir, limit = 500) {
  let total = 0;
  const walk = (d) => {
    let entries = [];
    try {
      entries = fs.readdirSync(d, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      const p = path.join(d, e.name);
      try {
        if (e.isDirectory()) walk(p);
        else total += fs.statSync(p).size;
      } catch {
        /* file vanished mid-scan */
      }
    }
  };
  walk(dir);
  return total;
}

function mtime(file) {
  try {
    return fs.statSync(file).mtime.toISOString();
  } catch {
    return null;
  }
}

module.exports = { Scanner, SCOPES };

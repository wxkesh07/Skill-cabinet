'use strict';

const fs = require('fs');
const path = require('path');

/**
 * JSON-file store: settings, saved repos, the installed-skill registry and the
 * ETag cache all live here, one file per key, written atomically.
 */
class Store {
  constructor(dir) {
    this.dir = dir;
    this.memo = new Map();
  }

  file(key) {
    return path.join(this.dir, `${key.replace(/[^a-z0-9._-]/gi, '_').slice(0, 120)}.json`);
  }

  get(key, fallback = null) {
    if (this.memo.has(key)) return this.memo.get(key);
    try {
      const raw = fs.readFileSync(this.file(key), 'utf8');
      const value = JSON.parse(raw);
      this.memo.set(key, value);
      return value;
    } catch {
      return fallback;
    }
  }

  set(key, value) {
    this.memo.set(key, value);
    fs.mkdirSync(this.dir, { recursive: true });
    const target = this.file(key);
    const tmp = `${target}.${process.pid}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(value, null, 2));
    fs.renameSync(tmp, target);
    return value;
  }

  delete(key) {
    this.memo.delete(key);
    try {
      fs.unlinkSync(this.file(key));
    } catch {
      /* already gone */
    }
  }
}

const DEFAULT_SETTINGS = {
  theme: 'dark',
  target: 'personal',
  projectPath: '',
  autoCheckUpdates: true,
  registry: [],
  sources: [
    { repo: 'anthropics/skills', label: 'Anthropic skills', trust: 'official' },
    { repo: 'coreyhaines31/marketingskills', label: 'Marketing skills', trust: 'community' },
    { repo: 'obra/superpowers-marketplace', label: 'Superpowers marketplace', trust: 'community' },
  ],
};

const REGISTRY_KEY = 'registry';
const SETTINGS_KEY = 'settings';

class State {
  constructor(store) {
    this.store = store;
  }

  settings() {
    return { ...DEFAULT_SETTINGS, ...(this.store.get(SETTINGS_KEY, {}) || {}) };
  }

  saveSettings(patch) {
    const next = { ...this.settings(), ...patch };
    this.store.set(SETTINGS_KEY, next);
    return next;
  }

  registry() {
    const r = this.store.get(REGISTRY_KEY, []);
    return Array.isArray(r) ? r : [];
  }

  saveRegistry(list) {
    this.store.set(REGISTRY_KEY, list);
    return list;
  }

  findEntry(scopeDir, folder) {
    return this.registry().find(
      (e) => path.resolve(e.dir) === path.resolve(scopeDir, folder) || e.folder === folder
    );
  }

  addEntry(entry) {
    const list = this.registry().filter((e) => path.resolve(e.dir) !== path.resolve(entry.dir));
    list.push(entry);
    return this.saveRegistry(list);
  }

  removeEntry(dir) {
    const list = this.registry().filter((e) => path.resolve(e.dir) !== path.resolve(dir));
    return this.saveRegistry(list);
  }
}

module.exports = { Store, State, DEFAULT_SETTINGS };

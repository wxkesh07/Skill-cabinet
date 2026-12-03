'use strict';

const { contextBridge, ipcRenderer } = require('electron');

/**
 * The renderer never touches Node. Everything it can do is a named call here.
 * Calls resolve to { ok, value } or { ok: false, error }, so UI code can tell a
 * real failure from an empty result.
 */
const call = (channel, arg) => ipcRenderer.invoke(channel, arg);

contextBridge.exposeInMainWorld('cabinet', {
  info: () => call('app:info'),
  catalog: () => call('catalog:get'),

  setTheme: (theme) => call('settings:theme', theme),
  saveSettings: (patch) => call('settings:save', patch),
  pickProject: () => call('dialog:pick-project'),
  openSkillsFolder: (scope) => call('dialog:open-skills-folder', scope),

  setToken: (token) => call('github:set-token', { token }),
  testToken: () => call('github:test-token'),
  rate: () => call('github:rate'),

  inspectRepo: (input, ref) => call('repo:inspect', { input, ref }),
  searchRepos: (query, sort, page) => call('repo:search', { query, sort, page }),
  preview: (repo, skillPath, ref) => call('skill:preview', { repo, skillPath, ref }),

  install: (args) => call('install:skill', args),
  installed: () => call('installed:list'),
  uninstall: (folder, scope) => call('installed:uninstall', { folder, scope }),
  update: (folder, scope) => call('installed:update', { folder, scope }),
  checkUpdates: () => call('updates:check'),
  updatesStatus: () => call('updates:status'),

  createSkill: (args) => call('skill:create', args),
  readSkill: (folder, scope) => call('skill:read', { folder, scope }),
  writeSkill: (folder, scope, markdown) => call('skill:write', { folder, scope, markdown }),
  reveal: (folder, scope) => call('skill:reveal', { folder, scope }),
  deleteFolder: (folder, scope) => call('skill:delete-folder', { folder, scope }),

  copy: (text) => call('clipboard:write', text),
  openExternal: (url) => call('shell:external', url),

  onJob: (fn) => {
    const handler = (_e, payload) => fn(payload);
    ipcRenderer.on('job:event', handler);
    return () => ipcRenderer.removeListener('job:event', handler);
  },
  onNewSkill: (fn) => {
    const handler = () => fn();
    ipcRenderer.on('menu:new-skill', handler);
    return () => ipcRenderer.removeListener('menu:new-skill', handler);
  },
});

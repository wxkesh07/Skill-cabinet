'use strict';

const os = require('os');
const path = require('path');
const fs = require('fs');
const { spawn } = require('child_process');

/**
 * Claude Code reads personal skills from ~/.claude/skills, or from
 * $CLAUDE_CONFIG_DIR/skills when that variable is set. Honour both so installs
 * land where Claude Code will actually look.
 */
function configDir({ home = os.homedir() } = {}) {
  const override = process.env.CLAUDE_CONFIG_DIR;
  if (override && override.trim()) return path.resolve(override.trim());
  return path.join(home, '.claude');
}

function claudePaths({ home = os.homedir(), projectPath = null } = {}) {
  const personalRoot = configDir({ home });
  const personal = path.join(personalRoot, 'skills');
  const projectRoot = projectPath ? path.join(projectPath, '.claude') : null;
  const project = projectRoot ? path.join(projectRoot, 'skills') : null;
  return {
    home,
    personalRoot,
    personal,
    projectRoot,
    project,
    usingConfigDir: Boolean(process.env.CLAUDE_CONFIG_DIR),
    personalExists: isDir(personal),
    projectExists: project ? isDir(project) : false,
  };
}

function isDir(p) {
  try {
    return fs.statSync(p).isDirectory();
  } catch {
    return false;
  }
}

/** Run a command without a shell; used for "open folder" and the git lookup. */
function run(cmd, args, { timeout = 8000 } = {}) {
  return new Promise((resolve) => {
    let out = '';
    let child;
    try {
      child = spawn(cmd, args, { windowsHide: true });
    } catch {
      return resolve(null);
    }
    const timer = setTimeout(() => child.kill(), timeout);
    child.stdout.on('data', (d) => (out += d));
    child.on('error', () => {
      clearTimeout(timer);
      resolve(null);
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      resolve(code === 0 ? out.trim() : null);
    });
  });
}

/** If the user has the gh CLI, reuse its token so searches are not rate limited. */
async function ghToken() {
  const out = await run('gh', ['auth', 'token'], { timeout: 6000 });
  return out && /^[A-Za-z0-9_]{20,}$/.test(out) ? out : null;
}

async function isClaudeCodeOnPath() {
  return Boolean(await run(process.platform === 'win32' ? 'where' : 'which', ['claude'], { timeout: 4000 }));
}

module.exports = { claudePaths, isDir, run, ghToken, isClaudeCodeOnPath };

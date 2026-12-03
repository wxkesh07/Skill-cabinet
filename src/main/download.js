'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { spawn } = require('child_process');

const MAX_FILE_BYTES = 2 * 1024 * 1024;
const MAX_TOTAL_BYTES = 60 * 1024 * 1024;
const BINARY_EXT = new Set([
  '.png', '.jpg', '.jpeg', '.gif', '.webp', '.pdf', '.zip', '.ico', '.woff', '.woff2',
  '.ttf', '.otf', '.mp4', '.mp3', '.wav', '.xlsx', '.pptx', '.docx', '.so', '.dll', '.exe',
]);

/** Directory that holds a SKILL.md: 'skills/foo/SKILL.md' -> 'skills/foo/' */
function skillDirOf(skillPath) {
  const clean = skillPath.replace(/\/?SKILL\.md$/i, '').replace(/\/$/, '');
  return clean ? `${clean}/` : '';
}

/** The folder name a skill gets when copied into ~/.claude/skills */
function folderNameFor(skillPath) {
  const dir = skillDirOf(skillPath).replace(/\/$/, '');
  const last = dir ? dir.split('/').pop() : 'skill';
  return last.replace(/[^a-z0-9._-]/gi, '-').replace(/^[-.]+|[-.]+$/g, '').slice(0, 72) || 'skill';
}

function blobUrl(repo, ref, filePath) {
  return `https://raw.githubusercontent.com/${repo}/${ref}/${filePath
    .split('/')
    .map(encodeURIComponent)
    .join('/')}`;
}

/**
 * Per-file download from the Git tree. Used when the tarball path is not
 * available, and as a repair path for a single changed file.
 * `tree` is the recursive tree from the GitHub API (blobs with sizes).
 */
async function fetchSkillFiles({ repo, ref, skillPath, tree, token, onProgress }) {
  const prefix = skillDirOf(skillPath);
  const entries = tree.filter((e) => e.type === 'blob' && e.path.startsWith(prefix));
  if (!entries.length) throw new Error(`No files found in ${prefix || 'repository root'}`);

  const queue = entries.slice();
  const out = [];
  let total = 0;
  let done = 0;

  const take = async () => {
    while (queue.length) {
      const entry = queue.shift();
      const rel = entry.path.slice(prefix.length);
      const size = entry.size || 0;
      if (size > MAX_FILE_BYTES) {
        out.push({ path: rel, skipped: `larger than ${Math.round(MAX_FILE_BYTES / 1024)} KB` });
        continue;
      }
      total += size;
      if (total > MAX_TOTAL_BYTES) throw new Error('This skill is too big to install.');
      const res = await fetch(blobUrl(repo, ref, entry.path), {
        headers: token ? { Authorization: `Bearer ${token}` } : {},
        signal: AbortSignal.timeout(30000),
      });
      if (!res.ok) throw new Error(`Could not download ${rel} (HTTP ${res.status})`);
      const data = Buffer.from(await res.arrayBuffer());
      out.push({ path: rel, data, sha: sha256(data), size: data.length });
      done += 1;
      if (onProgress) onProgress(done, entries.length, rel);
    }
  };

  await Promise.all(Array.from({ length: Math.min(6, entries.length) }, take));
  return out;
}

/**
 * One request for the whole repo tarball, then unpack just this skill's folder.
 * Returns null when the tarball is unavailable so the caller can fall back.
 */
async function fetchViaTarball({ repo, ref, skillPath, token, onProgress }) {
  let zlib;
  try {
    zlib = require('zlib');
  } catch {
    return null;
  }
  if (typeof zlib.gunzipSync !== 'function') return null;

  let res;
  try {
    res = await fetch(`https://codeload.github.com/${repo}/tar.gz/${encodeURIComponent(ref)}`, {
      headers: token ? { Authorization: `Bearer ${token}` } : {},
      signal: AbortSignal.timeout(60000),
    });
  } catch {
    return null;
  }
  if (!res.ok) return null;

  let tar;
  try {
    tar = zlib.gunzipSync(Buffer.from(await res.arrayBuffer()), {
      maxOutputLength: 500 * 1024 * 1024,
    });
  } catch {
    return null;
  }

  const prefix = skillDirOf(skillPath);
  const out = [];
  let total = 0;
  let index = 0;
  const entries = readTar(tar).filter((e) => e.name.slice(e.name.indexOf('/') + 1).startsWith(prefix));
  if (!entries.length) return null;

  for (const entry of entries) {
    const rel = entry.name.slice(entry.name.indexOf('/') + 1).slice(prefix.length);
    if (!rel) continue;
    if (entry.data.length > MAX_FILE_BYTES) {
      out.push({ path: rel, skipped: `larger than ${Math.round(MAX_FILE_BYTES / 1024)} KB` });
      continue;
    }
    total += entry.data.length;
    if (total > MAX_TOTAL_BYTES) return null;
    out.push({ path: rel, data: entry.data, sha: sha256(entry.data), size: entry.data.length });
    index += 1;
    if (onProgress) onProgress(index, entries.length, rel);
  }
  return out.length ? out : null;
}

/** Minimal ustar reader: regular files only, ignores links and pax headers. */
function readTar(buf) {
  const files = [];
  let offset = 0;
  while (offset + 512 <= buf.length) {
    const header = buf.subarray(offset, offset + 512);
    if (header.every((b) => b === 0)) break;
    const name = cstr(header, 0, 100);
    const prefix = cstr(header, 345, 155);
    const size = parseInt(cstr(header, 124, 12).trim(), 8) || 0;
    const type = String.fromCharCode(header[156] || 48);
    offset += 512;
    const data = buf.subarray(offset, offset + size);
    offset += Math.ceil(size / 512) * 512;
    if (type !== '0' && type !== '\u0000' && type !== '7') continue;
    const full = prefix ? `${prefix}/${name}` : name;
    if (full.endsWith('/')) continue;
    files.push({ name: full, data });
  }
  return files;
}

function cstr(buf, start, len) {
  const slice = buf.subarray(start, start + len);
  const end = slice.indexOf(0);
  return (end === -1 ? slice : slice.subarray(0, end)).toString('utf8');
}

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

/** Write files under dir, refusing anything that normalises outside it. */
function writeFiles(dir, files) {
  const root = path.resolve(dir);
  fs.mkdirSync(root, { recursive: true });
  let written = 0;
  for (const f of files) {
    if (f.skipped) continue;
    const abs = path.resolve(root, f.path);
    if (abs !== root && !abs.startsWith(root + path.sep)) {
      throw new Error(`Refusing to write outside the skill folder: ${f.path}`);
    }
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, f.data);
    written += 1;
  }
  return written;
}

/** Ask git for the commit a branch or tag points at, so installs can be pinned. */
function gitLsRemote(url, ref) {
  return new Promise((resolve) => {
    let out = '';
    let child;
    try {
      child = spawn('git', ['ls-remote', url, ref], { windowsHide: true });
    } catch {
      return resolve(null);
    }
    const timer = setTimeout(() => {
      child.kill();
      resolve(null);
    }, 12000);
    child.stdout.on('data', (d) => (out += d));
    child.on('error', () => {
      clearTimeout(timer);
      resolve(null);
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      if (code !== 0) return resolve(null);
      const line = out.trim().split('\n').filter(Boolean)[0];
      return resolve(line ? line.split(/\s+/)[0] : null);
    });
  });
}

async function resolveRef({ repo, ref }) {
  const clean = ref || 'HEAD';
  if (/^[0-9a-f]{7,40}$/i.test(clean)) return { ref: clean, commit: clean, pinned: true };
  const sha = await gitLsRemote(`https://github.com/${repo}.git`, clean === 'HEAD' ? 'HEAD' : clean);
  return { ref: clean, commit: sha || clean, pinned: Boolean(sha) };
}

function looksBinary(filePath) {
  return BINARY_EXT.has(path.extname(filePath).toLowerCase());
}

module.exports = {
  skillDirOf,
  folderNameFor,
  fetchSkillFiles,
  fetchViaTarball,
  writeFiles,
  resolveRef,
  sha256,
  readTar,
  looksBinary,
  MAX_FILE_BYTES,
};

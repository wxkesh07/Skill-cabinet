'use strict';

const test = require('node:test');
const assert = require('node:assert');
const path = require('path');
const fs = require('fs');
const os = require('os');
const zlib = require('zlib');

const { parseFrontmatter, readMetadata, buildFrontmatter } = require('../src/main/frontmatter');
const { folderNameFor, writeFiles, readTar, sha256 } = require('../src/main/download');
const { GitHub } = require('../src/main/github');
const { Store, State } = require('../src/main/state');
const { Scanner } = require('../src/main/scanner');
const { claudePaths } = require('../src/main/app-paths');

test('frontmatter reads quoted, nested and block values', () => {
  const md = `---
name: hallmark
description: "Design skill for websites. Never use on existing designs."
version: 2.0.0
metadata:
  version: 9.9.9
argument-hint: "<prompt> | redesign <path>"
---

# Hallmark

Body text.
`;
  const meta = readMetadata(md, 'folder');
  assert.equal(meta.name, 'hallmark');
  assert.match(meta.description, /Design skill/);
  assert.equal(meta.version, '2.0.0');
  assert.equal(meta.argumentHint, '<prompt> | redesign <path>');
  assert.equal(meta.hasFrontmatter, true);
});

test('frontmatter falls back to first paragraph and folder name', () => {
  const meta = readMetadata('# Title\n\nSome description here.\n', 'my-folder');
  assert.equal(meta.name, 'my-folder');
  assert.equal(meta.description, 'Some description here.');
  assert.equal(meta.hasFrontmatter, false);
});

test('frontmatter handles block scalars', () => {
  const md = `---
name: x
description: >
  Folded text that
  spans lines
metadata:
  version: 1.2.3
---
body`;
  const { data } = parseFrontmatter(md);
  assert.equal(data.description, 'Folded text that spans lines');
  assert.equal(data.metadata.version, '1.2.3');
});

test('buildFrontmatter escapes quotes and collapses newlines', () => {
  const out = buildFrontmatter({ name: 'a', description: 'say "hi"\nthere' });
  assert.match(out, /description: "say \\"hi\\" there"/);
  const long = 'x'.repeat(500);
  const one = buildFrontmatter({ name: 'a', description: long });
  assert.equal(one.split('\n').filter((l) => l.startsWith('description')).length, 1);
});

test('folderNameFor strips SKILL.md and sanitises', () => {
  assert.equal(folderNameFor('skills/pdf/SKILL.md'), 'pdf');
  assert.equal(folderNameFor('SKILL.md'), 'skill');
  assert.equal(folderNameFor('plugins/a/skills/ui a11y/SKILL.md'), 'ui-a11y');
  assert.equal(folderNameFor('Composio Skills/-2chat/SKILL.md'), '2chat');
});

test('writeFiles refuses path traversal', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sc-write-'));
  assert.throws(
    () => writeFiles(dir, [{ path: '../../escape.txt', data: Buffer.from('x') }]),
    /Refusing to write/
  );
  const n = writeFiles(dir, [
    { path: 'SKILL.md', data: Buffer.from('# hi') },
    { path: 'scripts/run.py', data: Buffer.from('print(1)') },
    { path: 'big.bin', skipped: 'too big' },
  ]);
  assert.equal(n, 2);
  assert.equal(fs.readFileSync(path.join(dir, 'scripts/run.py'), 'utf8'), 'print(1)');
  fs.rmSync(dir, { recursive: true, force: true });
});

test('readTar parses a real tar archive', () => {
  const tar = buildTar([
    { name: 'repo-main/skills/foo/SKILL.md', body: '# Foo' },
    { name: 'repo-main/skills/foo/scripts/a.sh', body: 'echo hi' },
    { name: 'repo-main/README.md', body: 'readme' },
  ]);
  const files = readTar(tar);
  assert.equal(files.length, 3);
  assert.equal(files[0].name, 'repo-main/skills/foo/SKILL.md');
  assert.equal(files[0].data.toString(), '# Foo');
});

test('GitHub.parseRef accepts links, blobs and owner/repo', () => {
  assert.deepEqual(GitHub.parseRef('anthropics/skills'), {
    repo: 'anthropics/skills',
    ref: '',
    subpath: '',
  });
  const blob = GitHub.parseRef('https://github.com/anthropics/skills/blob/main/skills/pdf/SKILL.md');
  assert.equal(blob.repo, 'anthropics/skills');
  assert.equal(blob.ref, 'main');
  assert.equal(blob.subpath, 'skills/pdf/SKILL.md');
  const tree = GitHub.parseRef('github.com/owner/repo/tree/dev/skills/foo');
  assert.equal(tree.repo, 'owner/repo');
  assert.equal(tree.ref, 'dev');
  assert.equal(tree.subpath, 'skills/foo');
  assert.equal(GitHub.parseRef('https://github.com/owner/repo.git').repo, 'owner/repo');
  assert.throws(() => GitHub.parseRef('https://gitlab.com/a/b'), /github\.com/);
  assert.throws(() => GitHub.parseRef(''), /Paste a GitHub/);
});

test('store round-trips and state keeps a registry', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sc-store-'));
  const store = new Store(dir);
  const state = new State(store);
  state.saveSettings({ target: 'project', projectPath: 'C:/work/app' });
  assert.equal(state.settings().target, 'project');
  assert.ok(Array.isArray(state.settings().sources));
  state.addEntry({ folder: 'pdf', dir: path.join(dir, 'a', 'pdf'), name: 'pdf' });
  state.addEntry({ folder: 'pdf', dir: path.join(dir, 'a', 'pdf'), name: 'pdf2' });
  assert.equal(state.registry().length, 1, 'same dir replaces, not duplicates');
  assert.equal(state.registry()[0].name, 'pdf2');
  state.removeEntry(path.join(dir, 'a', 'pdf'));
  assert.equal(state.registry().length, 0);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('scanner reports managed, local and broken folders', () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'sc-home-'));
  const project = fs.mkdtempSync(path.join(os.tmpdir(), 'sc-proj-'));
  const personal = path.join(home, '.claude', 'skills');
  fs.mkdirSync(path.join(personal, 'pdf'), { recursive: true });
  fs.writeFileSync(
    path.join(personal, 'pdf', 'SKILL.md'),
    '---\nname: pdf\ndescription: "PDF things"\n---\n# PDF\n'
  );
  fs.mkdirSync(path.join(personal, 'handmade'), { recursive: true });
  fs.writeFileSync(path.join(personal, 'handmade', 'SKILL.md'), '# Handmade\n\nBy hand.\n');
  fs.mkdirSync(path.join(personal, 'not-a-skill'), { recursive: true });

  const store = new Store(fs.mkdtempSync(path.join(os.tmpdir(), 'sc-st-')));
  const state = new State(store);
  state.addEntry({ folder: 'pdf', dir: path.join(personal, 'pdf'), name: 'pdf', repo: 'anthropics/skills' });

  const list = new Scanner({ state }).scan({ home, projectPath: project });
  const pdf = list.find((s) => s.folder === 'pdf');
  const handmade = list.find((s) => s.folder === 'handmade');
  const broken = list.find((s) => s.folder === 'not-a-skill');
  assert.equal(pdf.managed, true);
  assert.equal(pdf.repo, 'anthropics/skills');
  assert.equal(pdf.description, 'PDF things');
  assert.equal(handmade.managed, false);
  assert.equal(broken.broken, true);

  fs.rmSync(home, { recursive: true, force: true });
  fs.rmSync(project, { recursive: true, force: true });
});

test('claudePaths builds personal and project roots', () => {
  const p = claudePaths({ home: 'C:/Users/k', projectPath: 'D:/work/app' });
  assert.equal(p.personal, path.join('C:/Users/k', '.claude', 'skills'));
  assert.equal(p.project, path.join('D:/work/app', '.claude', 'skills'));
  const q = claudePaths({ home: '/home/k' });
  assert.equal(q.project, null);
});

/** Minimal ustar writer so the tar reader can be tested without fixtures. */
function buildTar(entries) {
  const chunks = [];
  for (const entry of entries) {
    const body = Buffer.from(entry.body);
    const header = Buffer.alloc(512, 0);
    header.write(entry.name, 0, 100, 'utf8');
    header.write('000644 \0', 100, 'ascii');
    header.write('000000 \0', 108, 'ascii');
    header.write('000000 \0', 116, 'ascii');
    header.write(body.length.toString(8).padStart(11, '0') + ' ', 124, 'ascii');
    header.write('00000000000 ', 136, 'ascii');
    header.write('0', 156, 'ascii');
    header.write('ustar\0' + '00', 257, 'ascii');
    let sum = 0;
    for (const b of header) sum += b;
    header.write(sum.toString(8).padStart(6, '0') + '\0 ', 148, 'ascii');
    chunks.push(header, body, Buffer.alloc((512 - (body.length % 512)) % 512, 0));
  }
  chunks.push(Buffer.alloc(1024, 0));
  return zlib.gzipSync ? Buffer.concat(chunks) : Buffer.concat(chunks);
}

test('sha256 is stable', () => {
  assert.equal(sha256(Buffer.from('a')), sha256(Buffer.from('a')));
  assert.notEqual(sha256(Buffer.from('a')), sha256(Buffer.from('b')));
});

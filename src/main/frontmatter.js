'use strict';

/**
 * Reads name/description/version out of SKILL.md YAML frontmatter without a
 * YAML dependency. Supports nested maps (metadata:), lists, quoted strings and
 * block scalars (| and >), which is what real skills use.
 */
function parseFrontmatter(text) {
  const src = String(text || '').replace(/^﻿/, '').replace(/\r\n/g, '\n');
  const m = src.match(/^---\n([\s\S]*?)\n---(\n|$)/);
  if (!m) return { data: {}, body: src, hasFrontmatter: false };
  return { data: parseYamlBlock(m[1]), body: src.slice(m[0].length), hasFrontmatter: true };
}

function parseYamlBlock(text) {
  const lines = [];
  for (const raw of text.split('\n')) {
    if (!raw.trim() || /^\s*#/.test(raw)) continue;
    lines.push({ indent: raw.match(/^[ \t]*/)[0].length, text: raw.trim() });
  }

  let pos = 0;

  function parseMap(indent) {
    const map = {};
    while (pos < lines.length) {
      const line = lines[pos];
      if (line.indent < indent) break;
      if (line.indent > indent || line.text.startsWith('- ')) break;
      const m = line.text.match(/^([A-Za-z0-9_.$@-]+)\s*:\s*(.*)$/);
      if (!m) {
        pos += 1;
        continue;
      }
      const key = m[1];
      const rest = m[2].trim();
      pos += 1;

      if (/^[|>][+-]?$/.test(rest)) {
        const block = [];
        let minIndent = Infinity;
        const from = pos;
        while (pos < lines.length && lines[pos].indent > line.indent) {
          minIndent = Math.min(minIndent, lines[pos].indent);
          pos += 1;
        }
        for (let k = from; k < pos; k += 1) {
          block.push(' '.repeat(lines[k].indent - minIndent) + lines[k].text);
        }
        map[key] = rest[0] === '>' ? block.join(' ').replace(/\s+/g, ' ').trim() : block.join('\n').trim();
        continue;
      }

      if (rest === '') {
        if (pos < lines.length && lines[pos].indent > line.indent) {
          const next = lines[pos];
          map[key] = next.text.startsWith('- ') ? parseList(next.indent) : parseMap(next.indent);
        } else {
          map[key] = '';
        }
        continue;
      }

      map[key] = scalar(rest);
    }
    return map;
  }

  function parseList(indent) {
    const arr = [];
    while (pos < lines.length) {
      const line = lines[pos];
      if (line.indent !== indent || !line.text.startsWith('- ')) break;
      arr.push(scalar(line.text.slice(2)));
      pos += 1;
    }
    return arr;
  }

  return parseMap(0);
}

function scalar(v) {
  let s = String(v).trim();
  if (s.length > 1 && s.startsWith('"') && s.endsWith('"')) {
    return s
      .slice(1, -1)
      .replace(/\\n/g, '\n')
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\');
  }
  if (s.length > 1 && s.startsWith("'") && s.endsWith("'")) return s.slice(1, -1).replace(/''/g, "'");
  if (s === 'null' || s === '~') return '';
  if (s === 'true') return true;
  if (s === 'false') return false;
  return s;
}

function readMetadata(skillMarkdown, folder) {
  const { data, body, hasFrontmatter } = parseFrontmatter(skillMarkdown);
  const meta = data.metadata && typeof data.metadata === 'object' ? data.metadata : {};
  return {
    name: pickString(data.name) || folder || 'skill',
    description: pickString(data.description) || firstParagraph(body),
    version: pickString(data.version) || pickString(meta.version) || '',
    argumentHint: pickString(data['argument-hint']),
    license: pickString(data.license),
    tools: toList(data['allowed-tools'] || data.allowed_tools),
    hasFrontmatter,
    summary: firstParagraph(body),
  };
}

function pickString(v) {
  if (typeof v === 'string') return v.trim();
  if (typeof v === 'number' || typeof v === 'boolean') return String(v);
  return '';
}

function toList(v) {
  if (Array.isArray(v)) return v.map(String);
  if (typeof v === 'string' && v.trim()) return v.split(/[,\s]+/).filter(Boolean);
  return [];
}

function firstParagraph(body) {
  return String(body || '')
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('#') && !l.startsWith('<!--'))
    .join(' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 260);
}

/** Frontmatter for a hand-written SKILL.md, escaped for YAML. */
function buildFrontmatter({ name, description, version }) {
  const q = (s) =>
    `"${String(s || '')
      .replace(/\\/g, '\\\\')
      .replace(/"/g, '\\"')
      .replace(/\s+/g, ' ')
      .trim()}"`;
  const lines = ['---', `name: ${q(name)}`, `description: ${q(description)}`];
  if (version) lines.push(`version: ${q(version)}`);
  lines.push('---', '');
  return lines.join('\n');
}

module.exports = { parseFrontmatter, parseYamlBlock, readMetadata, buildFrontmatter, firstParagraph };

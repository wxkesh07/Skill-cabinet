'use strict';

const TOKEN_KEY = 'github_token';

/**
 * Small GitHub REST client. Unauthenticated calls are limited to 60/hr, so we
 * store ETags and serve 304s from cache, and let the app reuse a token the user
 * already has in the gh CLI or GITHUB_TOKEN.
 */
class GitHub {
  constructor({ store, userAgent = 'skill-cabinet' } = {}) {
    this.store = store;
    this.userAgent = userAgent;
    this.lastRate = null;
  }

  token() {
    if (process.env.GITHUB_TOKEN) return process.env.GITHUB_TOKEN.trim();
    const saved = this.store && this.store.get(TOKEN_KEY);
    return saved ? String(saved).trim() : null;
  }

  setToken(t) {
    if (!this.store) return;
    const clean = (t || '').trim();
    if (!clean) this.store.delete(TOKEN_KEY);
    else this.store.set(TOKEN_KEY, clean);
  }

  headers() {
    const h = {
      Accept: 'application/vnd.github+json',
      'X-GitHub-Api-Version': '2022-11-28',
      'User-Agent': this.userAgent,
    };
    const t = this.token();
    if (t) h.Authorization = `Bearer ${t}`;
    return h;
  }

  async request(url) {
    const cached = this.store ? this.store.get(`etag:${url}`) : null;
    const headers = this.headers();
    if (cached && cached.etag) headers['If-None-Match'] = cached.etag;

    let res;
    try {
      res = await fetch(url, { headers, signal: AbortSignal.timeout(20000) });
    } catch (err) {
      if (cached && cached.body) return cached.body;
      throw new Error(describeNetworkError(err));
    }

    const rateHeader = res.headers.get('x-ratelimit-remaining');
    this.lastRate = {
      remaining: rateHeader === null ? null : Number(rateHeader),
      reset: Number(res.headers.get('x-ratelimit-reset') || 0) * 1000,
      authenticated: Boolean(this.token()),
    };

    if (res.status === 304 && cached && cached.body) return cached.body;

    if (res.status === 403 || res.status === 429) {
      if (cached && cached.body) return cached.body;
      if (rateHeader === '0') {
        const mins = Math.max(1, Math.ceil((this.lastRate.reset - Date.now()) / 60000));
        throw new Error(
          this.token()
            ? `GitHub rate limit reached. Try again in about ${mins} min.`
            : `GitHub allows 60 lookups an hour without an account. Add a token in Settings, or try again in about ${mins} min.`
        );
      }
    }

    if (res.status === 404) {
      const e = new Error('Repository or path not found on GitHub.');
      e.code = 'NOT_FOUND';
      throw e;
    }
    if (!res.ok) {
      const text = await res.text().catch(() => '');
      throw new Error(`GitHub returned ${res.status}. ${text.slice(0, 200)}`.trim());
    }

    const body = await res.json();
    const etag = res.headers.get('etag');
    if (this.store && etag) this.store.set(`etag:${url}`, { etag, body, at: Date.now() });
    return body;
  }

  repo(fullName) {
    return this.request(`https://api.github.com/repos/${encodeURIComponent(fullName).replace(/%2F/g, '/')}`);
  }

  tree(fullName, branch) {
    return this.request(
      `https://api.github.com/repos/${fullName}/git/trees/${encodeURIComponent(branch)}?recursive=1`
    );
  }

  async searchRepos(query, { sort = 'stars', perPage = 20, page = 1 } = {}) {
    const q = encodeURIComponent(query);
    const data = await this.request(
      `https://api.github.com/search/repositories?q=${q}&sort=${sort}&order=desc&per_page=${perPage}&page=${page}`
    );
    return (data.items || []).map(mapSearchRepo);
  }

  /** Parse "owner/repo", repo URLs, blob URLs pointing at a SKILL.md, and tree URLs. */
  static parseRef(input) {
    const raw = String(input || '').trim();
    if (!raw) throw new Error('Paste a GitHub link or owner/repo.');

    let m = raw.match(/^([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+)$/);
    if (m) return { repo: `${m[1]}/${m[2].replace(/\.git$/, '')}`, ref: '', subpath: '' };

    let u;
    try {
      u = new URL(raw.includes('://') ? raw : `https://${raw}`);
    } catch {
      throw new Error('That does not look like a GitHub link or owner/repo.');
    }
    if (!/^(www\.)?github\.com$/i.test(u.hostname)) {
      throw new Error('Only github.com links are supported.');
    }
    const parts = u.pathname.split('/').filter(Boolean);
    if (parts.length < 2) throw new Error('That link is missing the repository name.');
    const repo = `${parts[0]}/${parts[1].replace(/\.git$/, '')}`;
    let ref = '';
    let subpath = '';
    const marker = parts.findIndex((p) => p === 'tree' || p === 'blob');
    if (marker !== -1 && parts[marker + 1]) {
      ref = decodeURIComponent(parts[marker + 1]);
      subpath = parts.slice(marker + 2).map(decodeURIComponent).join('/');
    }
    return { repo, ref, subpath };
  }
}

function mapSearchRepo(r) {
  return {
    repo: r.full_name,
    description: r.description || '',
    stars: r.stargazers_count || 0,
    topics: r.topics || [],
    pushedAt: r.pushed_at,
    language: r.language || '',
    license: r.license ? r.license.spdx_id : null,
    homepage: r.homepage || '',
    archived: Boolean(r.archived),
  };
}

function describeNetworkError(err) {
  if (err && /timeout|aborted/i.test(err.name || err.message || '')) {
    return 'GitHub took too long to respond. Check your connection and try again.';
  }
  return 'Could not reach GitHub. Check your connection and try again.';
}

module.exports = { GitHub };

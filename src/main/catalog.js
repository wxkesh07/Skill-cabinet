'use strict';

/**
 * A starter shelf so the app is useful before the user has searched for
 * anything. These are real public repositories; the list is just a shortcut to
 * the same inspect flow that pasted links use.
 */
const CURATED = [
  {
    repo: 'anthropics/skills',
    title: 'Anthropic skills',
    blurb: 'The reference collection: docx, pdf, pptx, xlsx, frontend design, skill creator, MCP builder.',
    tags: ['official', 'documents', 'design'],
  },
  {
    repo: 'ComposioHQ/awesome-claude-skills',
    title: 'Awesome Claude Skills',
    blurb: 'Large community index with hundreds of skills and app automations.',
    tags: ['community', 'index', 'automation'],
  },
  {
    repo: 'coreyhaines31/marketingskills',
    title: 'Marketing skills',
    blurb: 'CRO, copywriting, SEO, analytics, ads and attribution playbooks.',
    tags: ['marketing', 'growth'],
  },
  {
    repo: 'obra/superpowers-marketplace',
    title: 'Superpowers',
    blurb: 'A plugin marketplace repo. Browse the manifest, then install the skills repos it points to.',
    tags: ['marketplace', 'workflow'],
    isMarketplace: true,
  },
  {
    repo: 'Nutlope/hallmark',
    title: 'Hallmark',
    blurb: 'Anti-slop design skill: token discipline and a hard floor against generated-looking UI.',
    tags: ['design', 'single-skill'],
  },
  {
    repo: 'sickn33/agentic-awesome-skills',
    title: 'Agentic awesome skills',
    blurb: 'Thousands of skills packaged as plugins. Filter by path once scanned.',
    tags: ['community', 'large'],
  },
];

const TEMPLATE = `# {{name}}

Describe what this skill does, and when Claude should reach for it. One short
paragraph is enough. Claude reads this file first, so keep the trigger clear.

## When to use it

- The situations where this skill is the right tool.

## How to do the work

1. Steps, checks, and the shape of a good result.
2. Anything to avoid.

## References

Link any extra files you keep beside this one.
`;

const STARTER = `---
name: {{slug}}
description: "Say what this skill does and when to use it, in one or two sentences. This line is how Claude decides to load the skill."
---

# {{name}}

## When to use it

Use this when the user asks for {{topic}}.

## Steps

1. Start by checking what is already in the project.
2. Do the work.
3. Confirm the result before finishing.
`;

module.exports = { CURATED, TEMPLATE, STARTER };

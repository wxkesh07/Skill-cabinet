'use strict';

const { app } = require('electron');
const { buildFrontmatter } = require('./frontmatter');

app.whenReady().then(() => {
  const md = `${buildFrontmatter({ name: 'release-notes', description: 'When the user asks for release notes from commits.' })}# Release notes\n\nDo the thing.\n`;
  if (!md.startsWith('---\nname: "release-notes"')) throw new Error('bad frontmatter');
  console.log('SMOKE_OK');
  app.quit();
});

'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {execFileSync} = require('node:child_process');
const path = require('node:path');
const test = require('node:test');

const root = path.resolve(__dirname, '../..');
const read = file => fs.readFileSync(path.join(root, file), 'utf8');
const resolve = (file, name) => path.posix.normalize(path.posix.join(path.posix.dirname(file), name.replaceAll('\\', '/')));

// Walk only the source directories. A developer may have many GB of Cargo
// output or archived experiments beside them.
function* rustFiles(dir) {
  for (const entry of fs.readdirSync(path.join(root, dir), {withFileTypes: true})) {
    const file = dir + '/' + entry.name;
    if (entry.isDirectory() && entry.name !== 'target') yield* rustFiles(file);
    if (entry.isFile() && entry.name.endsWith('.rs')) yield file;
  }
}

test('Rust module and literal include paths stay inside component boundaries', () => {
  const components = ['desktop', 'overlay'];
  const usesContract = new Set();
  for (const file of rustFiles('src')) {
    const owner = file.split('/')[1];
    const source = read(file);
    for (const [, name] of source.matchAll(/(?:#\[path\s*=\s*|include(?:_str|_bytes)?!\(\s*)"([^"]+)"/g)) {
      const target = resolve(file, name);
      assert.ok(fs.existsSync(path.join(root, target)), file + ' → ' + target);
      assert.ok(!target.startsWith('../'), target);
      for (const component of components) {
        if (component !== owner) assert.ok(!target.startsWith('src/' + component + '/'), file + ' → ' + target);
      }
      if (target === 'src/shared/session.rs') usesContract.add(owner);
    }
  }
  assert.deepEqual(usesContract, new Set(components));
});

test('development samples stay out of runtime data and embedded web resources', () => {
  const preview = read('scripts/dev/preview-panel.mjs');
  const file = preview.match(/text\("(test\/fixtures\/[^"\n]+\.json)"\)/)?.[1];
  assert.ok(file, 'Preview needs a test-only fallback');
  const sample = JSON.parse(read(file));
  assert.ok(sample.bd && sample.variants.length);
  assert.ok(!fs.existsSync(path.join(root, 'data', path.basename(file))));
  for (const name of fs.readdirSync(path.join(root, 'src/desktop/web'), {recursive:true})) {
    if (!/\.(?:js|html|css)$/.test(name)) continue;
    const text = read('src/desktop/web/' + name);
    assert.ok(!text.includes(path.basename(file)) && !text.includes('test/fixtures/'), name);
  }
});

function markdown(text) {
  // Read headings, links and images from prose. Examples often contain fake paths.
  const prose = text.replace(/^ {0,3}(`{3,}|~{3,})[^\n]*\n[\s\S]*?^ {0,3}\1[ \t]*\r?$/gm, '')
    .replace(/<!--[\s\S]*?-->/g, '');
  const headings = new Set();
  for (const [, title] of prose.matchAll(/^ {0,3}#{1,6}[ \t]+(.+)$/gm)) {
    const base = title.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/<[^>]+>/g, '')
      .replace(/[^\p{L}\p{M}\p{N} _-]/gu, '').trim().toLowerCase().replaceAll(' ', '-');
    let slug = base;
    for (let n = 1; headings.has(slug); ++n) slug = base + '-' + n;
    headings.add(slug);
  }
  const links = [];
  for (const line of prose.split(/\r?\n/)) {
    const visible = line.replace(/(`+).*?\1/g, '');
    for (const m of visible.matchAll(/(?:\]\(|^ {0,3}\[[^\]]+\]:)\s*(?:<([^>]+)>|([^\s)]+))/g)) {
      links.push(m[1] || m[2]);
    }
    for (const m of visible.matchAll(/<(?:a|img)\b[^>]*?\b(?:href|src)=["']([^"']+)["']/gi)) links.push(m[1]);
  }
  return {headings, links};
}

function validLink(file, url, pages) {
  if (/^(?:https?:|mailto:|\/\/)/i.test(url)) return true;
  const [pathPart, anchor] = url.split('#');
  const name = decodeURIComponent(pathPart.split('?')[0]);
  const target = name ? resolve(name.startsWith('/') ? 'README.md' : file, name) : file;
  let dir = root;
  for (const part of target.split('/').filter(Boolean)) {
    // GitHub checks case even on paths that Windows can open either way.
    if (!fs.readdirSync(dir).includes(part)) return false;
    dir = path.join(dir, part);
  }
  return !anchor || !target.endsWith('.md') || pages.get(target)?.headings.has(decodeURIComponent(anchor));
}

test('guide links check case and duplicate headings but skip code examples', () => {
  const page = markdown('## GPU 回放！\n## GPU 回放！\n[跳转](#gpu-回放-1) `[示例](x)`\n```md\n[示例](y)\n```');
  assert.deepEqual([...page.headings], ['gpu-回放', 'gpu-回放-1']);
  assert.deepEqual(page.links, ['#gpu-回放-1']);
  const pages = new Map([['README.md', page]]);
  assert.ok(validLink('docs/README.md', '../README.md#gpu-%E5%9B%9E%E6%94%BE', pages));
  assert.ok(validLink('README.md', '#gpu-回放-1', pages));
  assert.ok(!validLink('README.md', '#gpu-回放-2', pages));
  assert.ok(!validLink('README.md', 'docs/readme.md', pages));
});

test('portable documentation never links to unavailable repository files', () => {
  for (const file of ['docs/player-guide.md', 'NOTICE.md']) {
    for (const link of markdown(read(file)).links) {
      assert.ok(/^(?:https:\/\/|#|LICENSE$|NOTICE\.md$)/.test(link), file + ' → ' + link);
    }
  }
});

test('current engineering guides link to existing sources and use reviewed overlay tests', () => {
  // Ignore local caches, build output and removed files even before git add.
  const files = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', '*.md'],
    {cwd: root, encoding: 'utf8', windowsHide: true});
  const pages = new Map();
  for (const file of files.split('\0')) {
    if (!file || !fs.existsSync(path.join(root, file))) continue;
    const text = read(file);
    assert.doesNotMatch(text, /cargo test[^\n]*\s--\s+matcher::tests\b/, file);
    pages.set(file, markdown(text));
  }
  for (const file of ['README.md', 'AGENTS.md', 'docs/README.md', 'docs/ARCHITECTURE.md',
    'docs/development.md', 'docs/maintenance.md', 'CONTRIBUTING.md', 'test/README.md', 'src/shared/README.md']) {
    assert.ok(pages.has(file), file);
  }

  const missing = [];
  for (const [file, page] of pages) {
    for (const url of page.links) {
      if (!validLink(file, url, pages)) missing.push(file + ' → ' + url);
    }
  }
  assert.deepEqual(missing, []);
});

'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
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

test('current engineering guides link to existing sources and use reviewed overlay tests', () => {
  const pages = ['README.md', 'CONTRIBUTING.md', 'src/shared/README.md', 'test/README.md',
    'docs/README.md', 'docs/ARCHITECTURE.md', 'docs/maintenance.md', 'docs/development.md'];
  for (const file of pages) {
    const text = read(file);
    for (const [, url] of text.matchAll(/\]\(([^\s()#]+)(?:#[^)]*)?\)/g)) {
      if (/^https?:\/\//.test(url)) continue;
      const parts = resolve(file, decodeURIComponent(url)).split('/').filter(Boolean);
      let dir = root;
      for (const part of parts) {
        // Windows accepts a wrong case that would break a link on GitHub.
        assert.ok(fs.readdirSync(dir).includes(part), file + ' → ' + url + ' (' + part + ')');
        dir = path.join(dir, part);
      }
    }
    assert.doesNotMatch(text, /cargo test[^\n]*\s--\s+matcher::tests\b/, file);
  }
});

'use strict';
const assert = require('node:assert/strict');
const { readdirSync } = require('node:fs');
const { join } = require('node:path');
const { builds, live, url } = require('./highlight-inventory.cjs');
const baseline = require('../baselines/highlight-01-coverage.json');

// Frozen source inventory, not current feature coverage. Never run image recognition here.
function table(name, width) {
    const {columns, rows} = baseline[name];
    assert.equal(columns.length, width, name);
    assert(rows.length, name);
    for (const row of rows) {
        assert(row.length === width && row.every(v => v != null && v !== ''), name);
    }
    return rows;
}
const fields = table('fields', 9), scenes = table('scenes', 6), rules = table('rules', 9);
const summary = table('summary', 7), manifest = table('manifest', 5);
const statuses = ['已支持', '部分支持', '待开发', '待取样', '无可见对象'];
assert.deepEqual(baseline.summary.columns.slice(1, -1), statuses);
assert.deepEqual(summary.map(row => row[0]), ['字段', '机会']);
const unique = keys => assert.equal(new Set(keys).size, keys.length, 'duplicate row');
unique(fields.map(row => row[0]));
unique(scenes.map(row => row[0] + '@' + row[1]));
unique(rules.map(row => row[0]));
const targets = new Set(rules.map(row => row[0]));
assert.deepEqual(new Set(fields.map(row => row[6])), targets);
assert.deepEqual(new Set(scenes.map(row => row[0])), targets);
for (const [i, rows] of [fields, scenes].entries()) {
    const counts = statuses.map(s => rows.filter(row => row.at(-1) === s).length);
    assert.equal(counts.reduce((a, b) => a + b), rows.length);
    assert.deepEqual(summary[i].slice(1), [...counts, rows.length]);
    console.log(summary[i][0], rows.length, counts);
}

const fixtures = new Set(readdirSync(join(__dirname, '../fixtures'), {withFileTypes: true})
    .filter(entry => entry.isFile()).map(entry => 'test/fixtures/' + entry.name));
const evidence = scenes.map(row => row[4]).filter(path => path.startsWith('test/fixtures/'));
assert.equal(evidence.length, 35);
assert.equal(new Set(evidence).size, 10);
for (const path of evidence) assert(fixtures.has(path), path);

// Retain the original case and one-based variant number without repeating each URL.
assert.deepEqual(manifest.map(row => row[0]), builds);
const samples = new Set(builds);
for (const [id, , , , names] of manifest) {
    const base = baseline.source.planner + id;
    assert.equal(url(id), base);
    assert(Array.isArray(names) && names.length && names.every(name => typeof name === 'string' && name.length), id);
    for (let n = 1; n <= names.length; n++) {
        assert.equal(url(id, n), base + '&var=' + n);
        samples.add(id + '/' + n);
    }
}
assert.equal(samples.size - builds.length, 55);
for (const [key, , sample, , count] of fields) {
    assert(samples.has(sample) && Number.isSafeInteger(count) && count > 0, key);
}
console.log('builds', builds.length, 'variants', samples.size - builds.length, 'targets', targets.size);

if (process.argv.includes('--live')) {
    const catalog = new URL(baseline.source.catalog);
    const catalogSuffix = '/' + catalog.pathname.split('/').slice(-2).join('/') + catalog.search;
    live().then(snapshot => {
        const records = new Map(fields.map(row => [row[0], row[4]]));
        assert.deepEqual(new Set(snapshot.fields.keys()), new Set(records.keys()), 'field drift');
        assert.deepEqual(snapshot.manifest.map(m => m.id), builds);
        for (const [i, m] of snapshot.manifest.entries()) {
            const [, hero, season, revision, names] = manifest[i];
            assert.equal(m.class, hero);
            assert.equal(m.season + '/' + m.channel, season);
            assert.equal(String(m.revision), revision, m.id + ' changed');
            assert.deepEqual(m.names.map(n => n ?? '〔无名〕'), names);
            assert.deepEqual(m.tabs, ['总览', '技能', '巅峰', '雇佣兵', '战争计划', '过滤器']);
            assert(m.catalog.endsWith(catalogSuffix));
        }
        for (const [key, f] of snapshot.fields) assert.equal(f.count, records.get(key), key);
        console.log('live inventory matches');
    }).catch(e => { console.error(e); process.exitCode = 1; });
}

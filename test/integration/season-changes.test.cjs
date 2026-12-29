'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { gunzipSync } = require('node:zlib');
const { compareDirectories, compareGuides, compareToc, failed, run } = require('../../scripts/maintenance/compare-season.cjs');

const product = join(__dirname, '../../data/import-catalog.json.gz');
const snapshots = process.env.D4_SEASON_SNAPSHOTS;
const guides = process.env.D4_SEASON_GUIDES;
const catalog = JSON.parse(gunzipSync(readFileSync(product)));
const toc = Object.fromEntries(Object.entries(catalog.sno).map(([id, key]) => [id, [key, catalog.group[id]]]));

test('shipped directory references agree with the embedded index, including repeated affixes', () => {
    const same = compareDirectories(catalog, catalog, toc, toc, catalog);
    assert.equal(catalog.affix.length - same.affix.before, 21);
    for (const [kind, row] of Object.entries(same)) {
        assert.equal(row.before, row.after, kind);
        for (const [field, value] of Object.entries(row)) {
            if (Array.isArray(value)) assert.equal(value.length, 0, kind + '.' + field);
        }
    }
});

test('incomplete input is not reported as a successful comparison', () => {
    assert.throws(() => compareToc({}, {}), /Empty CoreTOC/);
    assert.throws(() => compareDirectories({}, {}, {}, {}, catalog), /Missing or empty directory/);
    assert.throws(() => compareDirectories({}, {}, {}, {}, {build: 74415}), /client build/);
    assert.throws(() => run(['client', 'a', 'b', 'c']), /Usage/);
});

test('lost affix family, changed group and unexpected extras fail even with valid keys', () => {
    const id = 1859231;
    const original = catalog.affix.filter(r => r.id === id);
    assert.deepEqual(original.map(r => r.groupName), ['巫师控制', '野蛮人创新']);
    const check = (input, shipped) => {
        const directories = compareDirectories(input, input, toc, toc, shipped);
        assert(failed({directories, index: {invalid: [], missing: []}}));
        return directories.affix;
    };
    const omit = row => ({...catalog, affix: catalog.affix.filter(r => r !== row)});
    assert.deepEqual(check(catalog, omit(original[1])).rowMismatch, [id]);
    const repeated = catalog.affix.map(r => r === original[1] ? original[0] : r);
    assert.deepEqual(check(catalog, {...catalog, affix: repeated}).rowMismatch, [id]);
    const first = catalog.affix[0];
    assert.deepEqual(check(omit(first), catalog).unexpectedExtra, [first.id]);
    const compat = catalog.affix.find(r => r.id === 577051);
    assert.deepEqual(check(catalog, omit(compat)).missingAdditions, [compat.key]);
    const incorrect = {...catalog, affix: [...catalog.affix, catalog.uniqueItem[0]]};
    assert.equal(check(catalog, incorrect).invalidShipped.length, 1);
});

test('73552 and 74542 client records vs 73552 and 74415 D2Core directories', {skip: !snapshots}, () => {
    const { inputs, client, directories, index } = run(['client', join(snapshots, 'toc-73552.json'),
        join(snapshots, 'toc-74542.json'), join(snapshots, '73552'), join(snapshots, '74415'), product]);
    assert.equal(inputs.before, '92cbc61273cca15a3674367d7a23d26b6feed83b8090afe61b60f5aab3a428b1');
    assert.equal(inputs.after, '53337579baf1c7fa6f2988ec2f237c7a80cc61eeed4e2a07cd732321c3023ebd');
    function directoryDigest(prefix) {
        const lines = Object.entries(inputs).filter(([k]) => k.startsWith(prefix + '.'))
            .map(([k, hash]) => k.split('.')[1] + ' ' + hash).sort();
        return createHash('sha256').update(lines.join('\n')).digest('hex');
    }
    assert.equal(directoryDigest('oldDir'), '699dde8ef17423fd0a4ba10f8f8b798ce74340879485070a0220f60ac3bcfdbd');
    assert.equal(directoryDigest('newDir'), 'f9949e8c2f912425f330e1bb1aa92aa61228646bae4c3d09ba2e71db9b80a633');
    assert.deepEqual([client.before, client.after, client.added.length, client.removed.length, client.named.length],
        [881520, 886443, 5479, 556, 6313]);
    assert.deepEqual(client.renamed.map(r => r.id), [2581779, 2581780, 2581783, 2581784]);
    assert.deepEqual(index, {build: 74542, size: 30762, invalid: [], missing: []});
    const rows = Object.values(directories);
    assert(!failed({directories, index}));
    assert.deepEqual(Object.fromEntries(Object.entries(directories).map(([kind,r]) =>
        [kind, [r.before, r.after, r.changed.length]])), {
        gem: [63,63,0], rune: [44,44,2], uniqueItem: [380,381,107], aspect: [363,363,32],
        affix: [1049,1050,433], skills: [198,198,196], 'talisman.charm': [389,389,30],
        'talisman.seal': [12,12,0], 'talisman.affixes.charm': [113,112,69], 'talisman.affixes.seal': [277,281,262],
    });
    assert.deepEqual(directories.affix.extra, [577051, 1915407, 1939855]);
    assert.deepEqual(directories.uniqueItem.extra, [2537754]);
    assert.deepEqual(directories['talisman.affixes.charm'].extra, [2684206,2684322,2684336,2684261,2684249,2684253]);
    assert.deepEqual(rows.flatMap(r => r.oldAgainstNew.map(x => x.id)), [2581780, 2581784]);
    assert.deepEqual(rows.flatMap(r => r.keyChanged.map(x => x.id)), [2581780, 2581784]);
    assert.deepEqual(rows.flatMap(r => r.removed), [2666102]);
    assert.deepEqual(rows.flatMap(r => r.added), [2646295,2700740,2546422,2546435,2546438,2546442]);
    assert.equal(rows.flatMap(r => r.labelChanged).length, 20);
});

test('74415 and 74542 have equal sizes but distinct records', {skip: !snapshots}, () => {
    const { inputs, client } = run(['client', join(snapshots, 'toc-74415.json'), join(snapshots, 'toc-74542.json')]);
    assert.equal(inputs.before, 'bb2154050caa0fd5091d92a91bd0cd62dac67ea095450d7e5e6c3f8158147090');
    assert.equal(inputs.after, '53337579baf1c7fa6f2988ec2f237c7a80cc61eeed4e2a07cd732321c3023ebd');
    assert.deepEqual([client.before, client.after, client.added.length, client.removed.length, client.renamed.length,
        client.named.length, client.cleared.length], [886443, 886443, 65, 65, 0, 0, 0]);
});

test('public S16 revisions retain their identities and expected changed positions', {skip: !guides}, () => {
    for (const [id, hero, oldRev, newRev, before, after, modified, added, oldHash, newHash] of [
        ['25At','Spiritborn','1796866212486','1797625124867',7,7,[2,3,4,7],[],
            'f201b9da638a6f329c0c9ea76cbd387b424777f52bb5475b044434b21110aacd',
            '9fc4a40f1952a82c10bba666c40ad322ec88114f2e1a71ab636fc232bead6078'],
        ['25BM','Barbarian','1797043679434','1797481018598',6,7,[1,2,3],[7],
            'f142d75b7a4a4f236888c93500acb9f8f18c383ef0f315e55e5a26d809662650',
            '444ab6cf6ed3365cf0b8593e51a7429e1423ed2931699705ee342281dd957a48'],
        ['25I3','Sorcerer','1796994236962','1797139025605',10,10,[],[],
            '7479960b64afc8e8376a59746cd2832875da0bfa98937ceff726826433bf0e61',
            'ce8016879fccc90bceca50e16bd23da38d712150797251fbab6aec7b466b8ce4'],
        ['25Ks','Necromancer','1796825778368','1797596377624',4,4,[],[],
            '13690619d9aab0943b0645723599dae8303373bf5af9cf8000e293c1a0e15a06',
            'dbb6839aeffe852d8aa8f9c9308d2a94e27a2dc50397ecfa0d69c0f75c8627cc'],
        ['25xA','Warlock','1796916701806','1797451880672',8,9,[8],[9],
            '6e7cf09f943fa09573cdda1ff2d98512ebfa35ddc7dbcae7ae517fbbd387da9d',
            '3588bbeb992f093f9412a2eda177b06b88f05af6050b47b774dcc2ec75afd2db'],
    ]) {
        const { inputs, guide } = run(['guide', join(guides, 'platform-history', id + '-1.json'),
            join(guides, 's16-latest', id + '.json')]);
        assert.deepEqual(inputs, { before: oldHash, after: newHash });
        const { changedSlots, ...metadata } = guide;
        assert.deepEqual(metadata, { class: hero, channel: 'ptr', season: 16, revisions: [oldRev, newRev],
            before, after, catalogsChanged: false });
        assert.deepEqual(changedSlots.map(r => [r.number, r.change]),
            [...modified.map(n => [n,'modified']), ...added.map(n => [n,'added'])]);
        assert.deepEqual(changedSlots.filter(r => r.fields?.includes('name')).map(r => r.number),
            id === '25At' ? [2,7] : []);
    }
});

test('reject mixed identities and incomplete guide metadata without changing the input files', {skip: !guides}, () => {
    const first = JSON.parse(readFileSync(join(guides, 'platform-history', '25At-1.json'))).build;
    const next = JSON.parse(readFileSync(join(guides, 's16-latest', '25At.json')));
    const withSource = patch => ({...next, source: {...next.source, ...patch}});
    for (const bad of [{...next, bd: first.bd.toLowerCase()}, {...next, class: 'Warlock'},
        withSource({channel: 'live'}), withSource({season: 15})]) {
        assert.throws(() => compareGuides(first, bad), /Mismatched guide identity/);
    }
    for (const patch of [{issues: ['partial']}, {issues: null}, {platform: 'Maxroll'}, {channel: ''},
        {season: null}, {revision: ''}, {revision: 1}, {catalogs: {}}]) {
        assert.throws(() => compareGuides(first, withSource(patch)), /complete D2Core/);
    }
    const url = next.source.catalogs.affix;
    for (const affix of [url.replace('https:', 'http:'), url.replace('/affix_', '/aspect_'), url + '&x=1']) {
        const bad = withSource({catalogs: {...next.source.catalogs, affix}});
        assert.throws(() => compareGuides(first, bad), /directory URL/);
    }
    assert.throws(() => compareGuides(first, {...next, variants: next.variants.slice(1)}), /variant source/);
    const [v] = next.variants;
    assert.throws(() => compareGuides(first, {...next, variants: [{...v, name: ''}]}), /variant source/);
});

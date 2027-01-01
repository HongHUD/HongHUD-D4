'use strict';

// Offline only. See test/integration/season-changes.test.cjs for pinned revisions and input layout.
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { isDeepStrictEqual } = require('node:util');
const { gunzipSync } = require('node:zlib');

function read(path, inputs, label) {
    const bytes = readFileSync(path);
    inputs[label] = createHash('sha256').update(bytes).digest('hex');
    const json = path.endsWith('.gz') ? gunzipSync(bytes) : bytes;
    return JSON.parse(json.toString('utf8').replace(/^\uFEFF/, ''));
}

function verifyToc(toc) {
    assert(toc && typeof toc === 'object' && !Array.isArray(toc), 'Expected CoreTOC_flat.json');
    const ids = Object.keys(toc);
    assert(ids.length, 'Empty CoreTOC');
    for (const id of ids) {
        const row = toc[id];
        if (!/^[1-9]\d*$/.test(id) || !Number.isSafeInteger(+id) || !Array.isArray(row) ||
            row.length !== 2 || typeof row[0] !== 'string' || !Number.isSafeInteger(row[1])) {
            throw Error('Invalid CoreTOC record: ' + id);
        }
    }
    return ids;
}

function compareToc(before, after) {
    const left = verifyToc(before), right = verifyToc(after);
    const added = [], removed = [], renamed = [], named = [], cleared = [];
    for (const id of left) {
        const [name, group] = before[id], next = after[id];
        if (!next || next[1] !== group) removed.push({ group, id: +id, name });
        else if (name !== next[0]) {
            // Empty internal names are common. A newly available name is not a rename.
            const bucket = !name ? named : !next[0] ? cleared : renamed;
            bucket.push({ group, id: +id, before: name, after: next[0] });
        }
    }
    for (const id of right) {
        const [name, group] = after[id];
        if (before[id]?.[1] !== group) added.push({ group, id: +id, name });
    }
    return { before: left.length, after: right.length, added, removed, renamed, named, cleared };
}

// Only checked directory families. Skill keys are website aliases, not Power names.
const groups = {
    gem: 73, uniqueItem: 73, rune: 73, aspect: 104, affix: 104, skills: 29,
    'talisman.charm': 73, 'talisman.seal': 73,
    'talisman.affixes.charm': 104, 'talisman.affixes.seal': 104,
};
const files = new Set(Object.keys(groups).map(k => k.split('.')[0]));

// The 74542 generator appends these keys to three specific tables. Their IDs must
// still resolve in the client. Do not accept other extras as compatibility rows.
const additions = {
    uniqueItem: ['OWCSMP_Crown'],
    affix: ['CritChance', 'S04_Resource_Cost_Reduction_AllClasses', 'Tempered_Damage_Generic_Type_Physical_Tier2'],
    'talisman.affixes.charm': ['HellfireTorch_All_Stats_20pct', 'HellfireTorch_All_Skills_4',
        'HellfireTorch_ExtraUnique', 'HellfireTorch_Sorc_04', 'HellfireTorch_Rogue_03', 'HellfireTorch_Rogue_05'],
};
const clientTypes = new Map([
    ['1HFocus_Unique_Sorc_100', 'FocusBookOffHand'], ['1HTotem_Unique_Druid_01_x2', 'OffHandTotem'],
]);

function loadDirectory(dir, inputs, label) {
    const data = {};
    for (const key of files) data[key] = read(join(dir, key + '.json'), inputs, label + '.' + key);
    if (!Array.isArray(data.affix)) data.affix = data.affix.affix;
    return data;
}

function index(data, kind) {
    const rows = kind.split('.').reduce((v, k) => v?.[k], data);
    assert(Array.isArray(rows) && rows.length, 'Missing or empty directory: ' + kind);
    const byId = new Map();
    for (const row of rows) {
        assert(Number.isSafeInteger(row.id) && row.id > 0 && typeof row.key === 'string' && row.key,
            'Invalid id/key in ' + kind);
        // Affix families can repeat a key and id with different attributes. Keep every row.
        if (!byId.has(row.id)) byId.set(row.id, []);
        const values = byId.get(row.id);
        assert(!values.length || values[0].key === row.key, 'Conflicting keys in ' + kind + ': ' + row.id);
        values.push(row);
    }
    return byId;
}

function mismatches(kind, rows, toc) {
    const prefix = kind === 'aspect' ? 'Affix_' : kind === 'gem' ? 'Item_' : '';
    const errors = [];
    for (const [id, [{ key }]] of rows) {
        const target = toc[id];
        if (target?.[1] !== groups[kind] || (kind !== 'skills' && prefix + target[0] !== key)) {
            errors.push({ id, key, target: target ?? null });
        }
    }
    return errors;
}

function compareDirectories(before, after, oldToc, newToc, catalog) {
    assert(catalog.build === 74542, 'Recheck generator projections for this client build');
    const result = {};
    for (const kind of Object.keys(groups)) {
        const left = index(before, kind), right = index(after, kind), shipped = index(catalog, kind);
        const added = [], removed = [], keyChanged = [], labelChanged = [], changed = [], missing = [], extra = [];
        const rowMismatch = [], unexpectedExtra = [];
        for (const [id, rows] of left) {
            const next = right.get(id);
            if (!next) { removed.push(id); continue; }
            if (rows[0].key !== next[0].key) keyChanged.push({ id, before: rows[0].key, after: next[0].key });
            if (!isDeepStrictEqual(rows.map(r => r.name).filter(Boolean), next.map(r => r.name).filter(Boolean))) {
                labelChanged.push(id);
            }
            if (!isDeepStrictEqual(rows, next)) changed.push(id);
        }
        for (const [id, rows] of right) {
            if (!left.has(id)) added.push(id);
            if (!shipped.has(id)) { missing.push(id); continue; }
            // Two item types use client names. Otherwise the generator preserves
            // every original row, including repeated tempered-affix group names.
            const key = rows[0].key, equipType = kind === 'uniqueItem' && clientTypes.get(key);
            const expected = equipType ? rows.map(r => ({ ...r, equipType })) : rows;
            if (!isDeepStrictEqual(shipped.get(id), expected) ||
                (equipType && catalog.itemTypes?.[key] !== equipType)) rowMismatch.push(id);
        }
        const required = new Set(additions[kind]);
        for (const [id, rows] of shipped) {
            const known = required.delete(rows[0].key);
            if (!right.has(id)) {
                extra.push(id);
                if (!known || rows.length !== 1) unexpectedExtra.push(id);
            }
        }
        result[kind] = {
            before: left.size, after: right.size, added, removed, keyChanged, labelChanged, changed,
            invalidBefore: mismatches(kind, left, oldToc), oldAgainstNew: mismatches(kind, left, newToc),
            invalidAfter: mismatches(kind, right, newToc), invalidShipped: mismatches(kind, shipped, newToc),
            missing, rowMismatch, extra, unexpectedExtra, missingAdditions: [...required],
        };
    }
    return result;
}

// This comparison needs complete, channel-specific D2Core v1 exports. The
// importer also supports other platforms and partial data, which are out of scope.
function unpack(data) {
    const { bd, source, variants, title, class: heroClass } = data.build ?? data;
    const text = s => typeof s === 'string' && s.trim().length > 0;
    assert(text(bd) && /^[A-Za-z0-9_-]{1,32}$/.test(bd) && text(heroClass) && typeof title === 'string' &&
        source?.version === 1 && !Object.hasOwn(source, 'platform') && !Object.hasOwn(source, 'url') &&
        text(source.revision) && ['live', 'ptr'].includes(source.channel) && Number.isInteger(source.season) &&
        source.season >= 0 && source.season <= 0xffffffff && Array.isArray(source.issues) && !source.issues.length &&
        source.catalogs?.affix, 'Expected complete D2Core export');
    for (const [kind, value] of Object.entries(source.catalogs)) {
        const url = text(value) && URL.canParse(value) && new URL(value);
        assert(url && url.origin === 'https://cloudstorage.d2core.com' && !url.username && !url.password && !url.hash &&
            /^[/]data[/]d4[/][0-9]+[/]([A-Za-z]+)_zhCN[.]json$/.exec(url.pathname)?.[1] === kind &&
            [...url.searchParams.keys()].every(k => k === 'v' || k === 'env'), 'Invalid D2Core directory URL');
    }
    assert(Array.isArray(variants) && variants.length && variants.length <= 256, 'Invalid variant count');
    const slots = variants.map((v, i) => {
        const original = v.source;
        assert(original?.number === i + 1 && text(v.name) &&
            (original.name === null || original.name === '' || original.name === v.name), 'Invalid variant source');
        return original;
    });
    const fields = ['gear','charms','skill','skillOrder','equipSkills','expertise','paragon','warplan','mercenary',
        'elixirs','seasonPower','seasonpower','bossPower','construct','pact','witch','filters'];
    assert(slots.some(v => fields.some(k => v[k] && typeof v[k] === 'object' && Object.keys(v[k]).length)),
        'Missing source choices');
    return { bd, source, slots, heroClass };
}

function compareGuides(oldExport, newExport) {
    const a = unpack(oldExport), b = unpack(newExport);
    assert(a.bd === b.bd && a.heroClass === b.heroClass && a.source.channel === b.source.channel &&
        a.source.season === b.source.season, 'Mismatched guide identity, class, channel or season');
    const changedSlots = [];
    for (let i = 0; i < Math.max(a.slots.length, b.slots.length); i++) {
        const left = a.slots[i], right = b.slots[i];
        if (!left || !right) {
            changedSlots.push({ number: i + 1, change: left ? 'removed' : 'added' });
            continue;
        }
        const fields = new Set([...Object.keys(left), ...Object.keys(right)]);
        const changed = [...fields].filter(k => !isDeepStrictEqual(left[k], right[k]));
        if (changed.length) changedSlots.push({ number: i + 1, change: 'modified', fields: changed });
    }
    return {
        class: a.heroClass, channel: a.source.channel, season: a.source.season,
        revisions: [a.source.revision, b.source.revision], before: a.slots.length, after: b.slots.length,
        catalogsChanged: !isDeepStrictEqual(a.source.catalogs, b.source.catalogs), changedSlots,
    };
}

function run([mode, first, second, oldDir, newDir, product, ...extra]) {
    const inputs = {};
    const plain = oldDir === undefined, full = oldDir && newDir && product;
    assert(first && second && !extra.length &&
        ((mode === 'guide' && plain) || (mode === 'client' && (plain || full))),
        'Usage: compare-season.cjs guide old.json new.json | client oldTOC newTOC [oldDir newDir catalog.gz]');
    const a = read(first, inputs, 'before'), b = read(second, inputs, 'after');
    if (mode === 'guide') return { inputs, guide: compareGuides(a, b) };
    const client = compareToc(a, b);
    if (!oldDir) return { inputs, client };
    const catalog = read(product, inputs, 'catalog');
    // CoreTOC_flat itself has no build identifier. 74415 and 74542 have the
    // same six indexed groups, so a group-only comparison cannot identify it.
    assert(inputs.after === '53337579baf1c7fa6f2988ec2f237c7a80cc61eeed4e2a07cd732321c3023ebd',
        'Full catalog comparison requires the verified 74542 CoreTOC');
    const directories = compareDirectories(loadDirectory(oldDir, inputs, 'oldDir'),
        loadDirectory(newDir, inputs, 'newDir'), a, b, catalog);
    const ids = Object.keys(catalog.sno);
    assert(ids.length && ids.length === Object.keys(catalog.group).length, 'Invalid packaged index');
    // Same six groups as the import catalog generator. Extra references and omissions are distinct.
    const included = new Set([29, 73, 104, 111, 128, 141]);
    const invalid = ids.filter(id => !included.has(catalog.group[id]) ||
        b[id]?.[0] !== catalog.sno[id] || b[id]?.[1] !== catalog.group[id]);
    const missing = Object.keys(b).filter(id => included.has(b[id][1]) && !Object.hasOwn(catalog.sno, id));
    return { inputs, client, directories, index: { build: catalog.build, size: ids.length, invalid, missing } };
}

function failed(result) {
    return !!result.index && (result.index.invalid.length > 0 || result.index.missing.length > 0 ||
        Object.values(result.directories).some(d => d.invalidBefore.length || d.invalidAfter.length ||
            d.invalidShipped.length || d.missing.length || d.rowMismatch.length ||
            d.unexpectedExtra.length || d.missingAdditions.length));
}

if (require.main === module) {
    const result = run(process.argv.slice(2));
    console.log(JSON.stringify(result));
    if (failed(result)) process.exitCode = 1;
}
module.exports = { run, failed, compareGuides, compareToc, compareDirectories };

'use strict';
// node test/overlay/check-class-options.cjs --prepare <verified.json> <new.json>
// node test/overlay/check-class-options.cjs <manifest.json> <results.jsonl> <selection.json>
// Only independently reviewed fields are asserted. Missing selection labels
// are unscored. An explicit null requires the reader to abstain.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {createHash} = require('node:crypto');
const base = require('../baselines/phase7-expertise.json');
const {checkGuideFields} = require('./replay-fields.cjs');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const args = process.argv.slice(2);
assert.equal(args.length, 3, 'See usage in check-class-options.cjs');
const [input, output, selection] = args;
const prepare = input === '--prepare';
const list = read(prepare ? output : input);
const index = new Map(list.map(item => [item.id, item]));
assert.equal(index.size, list.length, 'Duplicate input id');
const seen = new Set();
const originals = base.samples.map(({id, sha256}) => {
    const entry = index.get(id);
    assert.ok(entry && !seen.has(sha256), id);
    assert.deepEqual(entry.client, base.client, id);
    assert.ok(entry.client[3] >= 1080 && (!entry.scene || entry.scene === 'Expertise'), id);
    assert.equal(sha(entry.path), sha256, id);
    seen.add(sha256);
    return {id, path:entry.path, client:base.client, scene:'Expertise'};
});
if (prepare) {
    fs.writeFileSync(selection, JSON.stringify(originals, null, 2) + '\n', {flag:'wx'});
    console.log('Prepared verified expertise originals', originals.length);
    process.exit(0);
}
assert.equal(sha(selection), base.selectionSha256, 'Use the reviewed selection');
const {build, variant} = read(selection);
assert.deepEqual(build.variants[variant].source.expertise, [base.target]);
const rows = fs.readFileSync(output, 'utf8').trim().split(/\r?\n/).map(line => JSON.parse(line));
assert.deepEqual(rows.map(r => r.id), list.map(t => t.id), 'Replay order differs from manifest');
const results = new Map(rows.map(r => [r.id, r]));
const [left, top, width, height] = base.titleInk;
for (const ref of base.samples) {
    const row = results.get(ref.id);
    const label = ref.id + ' ' + ref.note;
    assert.equal(row.scene, 'Expertise', label);
    assert.deepEqual(row.size, base.client.slice(2), label);
    const s = row.class_options;
    assert.ok(s?.preview && !s.guidance && s.authorized === 'Idle', label);
    assert.equal(s.input, ref.input, label);
    checkGuideFields(row);
    // A pending controller page has no scan permission. The two keyboard
    // stills can run the no-pointer global detector before confirmation.
    const pendingPad = ref.input === 'Xbox';
    assert.equal(s.card_policy, pendingPad ? 'Skip' : 'AllowGlobal', label);
    assert.equal(s.card_task, pendingPad ? 'skip' : 'global', label);
    assert.equal(s.card_present, false, label);
    assert.deepEqual(s.card_bounds, [null, null], label);
    assert.equal(s.option_reader, null, label);
    assert.equal(s.guide_class, build.class, label);
    assert.equal(s.variant, variant, label);
    assert.deepEqual(s.source, {
        channel:build.source.channel ?? null, id:build.bd, revision:build.source.revision,
    }, label);
    assert.deepEqual(s.raw, [base.target], label);
    assert.deepEqual(s.goals.map(g => g.key), [base.target], label);
    assert.equal(s.weapon?.target, base.target, label);
    assert.equal(s.weapon.level, base.level, label);
    const line = s.paint.weapon;
    const [x, y, w, h] = line.ink;
    assert.ok(y >= top + height && y + h <= base.separatorY && h > 0, label);
    assert.ok(Math.abs(x - left) <= 1 && Math.abs(x + w - left - width) <= 1, label);
    if (Object.hasOwn(ref, 'selected')) {
        assert.equal(s.weapon.selected, ref.selected, label);
        assert.equal(s.weapon.current, ref.selected ? base.target : null, label);
        assert.ok(ref.selected ? line.gold > 0 && line.white === 0 : line.white > 0 && line.gold === 0, label);
    }
    assert.equal(s.weapon.badge_visible, ref.badge, label);
    const [icon, caption] = s.paint.badge_ink;
    assert.ok(ref.badge ? icon > 0 && caption > 0 : icon === 0 && caption === 0, label);
}
console.log('Expertise checks passed', {
    originals:seen.size,
    technique:base.samples.filter(r => Object.hasOwn(r, 'selected')).length,
    protected:base.samples.filter(r => !r.badge).length,
});

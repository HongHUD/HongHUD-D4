const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

test('packaged mercenary metadata contains the reviewed definitions and references client artwork', () => {
  const meta = require('../../data/panel-meta.json');
  const icons = require('../../data/panel-index.json');
  const {catalog} = require('../baselines/mercenary-11.json');
  assert.deepEqual(meta.mercenaryCatalog, catalog);
  const checkIcon = id => {
    const entry = icons['merc-' + id];
    assert(entry && entry[1] > 0, 'Missing mercenary art ' + id);
    assert(entry[2].startsWith('client/') && entry[2].endsWith('/' + id), entry[2]);
  };
  for (const member of catalog.members) {
    for (const {skill} of member.nodes) {
      assert.equal(skill.char, member.key);
      assert.equal(meta.merc[skill.key].id, skill.id);
      assert(meta.merc[skill.key].desc.trim().length > 0);
      checkIcon(skill.icon);
    }
  }
  for (const opportunity of catalog.opportunities) checkIcon(opportunity.icon);
});

if (process.env.D4_CLIENT_LIBRARY && process.env.D4_IMPORT_REPLAY) {
  test('the offline mercenary directory reproduces the shipped metadata without writing', () => {
    const file = path.resolve(__dirname,'../../data/panel-meta.json');
    const before = fs.readFileSync(file);
    const tool = path.resolve(__dirname,'../../scripts/assets/panel/panel-mercenary.cjs');
    const run = dir => execFileSync(process.execPath, [tool, '--library',
      process.env.D4_CLIENT_LIBRARY, '--dirs', dir], {encoding:'utf8', stdio:'pipe'});
    assert.match(run(path.join(process.env.D4_IMPORT_REPLAY,'dirs.json')), /\bunchanged\s*$/);
    assert.throws(() => run(file), /Missing or unreviewed mercenary directory/);
    assert(before.equals(fs.readFileSync(file)));
  });
}

test('client refresh preserves custom portraits and validates before installing a deduplicated pack', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(),'panel assets '));
  t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
  const data = path.join(root,'data');
  const candidate = path.join(root,'candidate');
  const tool = path.join(root,'scripts/assets/panel-assets.mjs');
  for (const dir of [data,candidate,path.dirname(tool)]) fs.mkdirSync(dir,{recursive:true});
  fs.copyFileSync(path.resolve(__dirname,'../../scripts/assets/panel-assets.mjs'),tool);
  const run = (...args)=>execFileSync(process.execPath,[tool,...args],{stdio:'pipe'});
  const portrait = fs.readFileSync(path.resolve(__dirname,'../../data/assets/hub_basic.webp'));
  const icon = fs.readFileSync(path.resolve(__dirname,'../../data/assets/hub_core.webp'));
  const original = {'portrait-Druid':[0,portrait.length,'generated/portrait/Druid']};
  fs.writeFileSync(path.join(data,'panel-meta.json'),'{}');
  fs.writeFileSync(path.join(data,'panel.pack'),portrait);
  fs.writeFileSync(path.join(data,'panel-index.json'),JSON.stringify(original));
  const index = {...original, b:[portrait.length,icon.length,'client/74542/b'],
    a:[portrait.length+icon.length,icon.length,'client/74542/a']};
  const bytes = Buffer.concat([portrait,icon,icon]);
  fs.writeFileSync(path.join(candidate,'panel.pack'),bytes);
  const refresh = () => {
    fs.writeFileSync(path.join(candidate,'panel-index.json'),JSON.stringify(index));
    run('--write','--from',candidate);
  };
  index['portrait-Druid'][2] = 'client/74542/portrait/Druid';
  assert.throws(refresh,/Changed portrait origin/);
  index['portrait-Druid'][2] = 'generated/portrait/Druid';
  bytes[12] ^= 1;
  fs.writeFileSync(path.join(candidate,'panel.pack'),bytes);
  assert.throws(refresh,/Changed portrait bytes/);
  assert.deepEqual(fs.readFileSync(path.join(data,'panel.pack')),portrait);
  bytes[12] ^= 1;
  fs.writeFileSync(path.join(candidate,'panel.pack'),bytes);
  refresh();
  run('--check');
  const summary = JSON.parse(fs.readFileSync(path.join(data,'panel-assets.json')));
  assert.equal(summary.entries,3);
  assert.equal(summary.unique,2);
  assert.equal(summary.bytes,portrait.length+icon.length);
});

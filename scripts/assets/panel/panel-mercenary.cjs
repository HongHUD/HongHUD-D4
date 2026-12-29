// Generate plain text locally, never evaluate imported guide text as code.
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const {values} = require('node:util').parseArgs({options: {
  library: {type:'string'}, dirs: {type:'string'}, write: {type:'boolean'}
}});
if (!values.library || !values.dirs) throw Error('Expected --library <current> --dirs <dirs.json> [--write]');
const root = path.resolve(__dirname, '../../..');
const read = name => fs.readFileSync(path.resolve(root, name), 'utf8');
const report = JSON.parse(fs.readFileSync(path.resolve(values.library, "report.json"), "utf8"));
if (report.build !== "74542_Win64Client_3_3_1") throw Error("Unexpected client export version");
const client = {formula:JSON.parse(read(path.resolve(values.library, 'formula.json')))};
const code = read('experiments/build-planner/formula.js').split('function rollValue(')[0];
const engine = new Function('client',code+'\nconst bastionKey="Spiritborn_Talent_Forest_4";return {interpreter,calcMissing}')(client);
// Project the reviewed 74415 mercenary_zhCN directory, revision 2026120301.
// Only client definitions go into the panel. Never consume planner sessions.
const raw = JSON.parse(fs.readFileSync(values.dirs, 'utf8')).zhCN_mercenary;
if (!raw || createHash('sha256').update(JSON.stringify(raw)).digest('hex') !==
    '7e7263ac93be62da232ec5dde1ac57ab81496cf6f5834c98b616a07f7184e39e') {
  throw Error('Missing or unreviewed mercenary directory. Check the source version and mappings.');
}
const fields = (row, keys) => Object.fromEntries(keys.filter(k => Object.hasOwn(row,k)).map(k => [k,row[k]]));
const skills = new Map(raw.skills.map(skill => [skill.key,skill]));
if (skills.size !== raw.skills.length) throw Error('Duplicate mercenary skill key');
const members = raw.mecenaries.map(member => {
  const nodes = raw.skillTree.filter(n => n.mercenary === member.key).map(n => {
    const skill = skills.get(n.key);
    if (!skill || skill.char !== member.key || skill.ranks !== n.total_rank ||
        !client.formula.powers[n.key]?.text?.desc) throw Error('Unresolved mercenary skill: '+n.key);
    return {
      ...fields(n,['id','key','section','group','active_rank','total_rank','no_interact',
        'global_req','choice','pre_req','left','top']),
      skill:fields(skill,['id','key','char','name','icon','active','ranks'])
    };
  });
  return {...fields(member,['key','name','typeName']),nodes};
});
const catalog = {members, opportunities:raw.opportunity.map(o => fields(o,['key','icon','desc']))};
const meta = JSON.parse(read('data/panel-meta.json'));
meta.mercenaryCatalog = catalog;
meta.merc = {};
delete meta.unique.S15_Charm_Unique_Annihilus;
for (const {nodes} of members) for (const {skill} of nodes) {
  const template = client.formula.powers[skill.key].text.desc;
  // No player weapon is equipped in the static catalog. Use the game's qualitative branch.
  const cfg = {attrs:{},weapon:0,cdr:0,equipped:new Map()};
  const desc = engine.interpreter(cfg,skill.key,1).text(template).replaceAll('<br>','\n').replace(/<[^>]*>/g,'');
  const valid = desc.split('\n').filter(line=>!/(待定|NaN|undefined|Infinity)/.test(line)).join('\n');
  if(valid.trim()) meta.merc[skill.key] = {id:skill.id,desc:valid};
}
const output = JSON.stringify(meta,null,1)+'\n';
console.log(Object.keys(meta.merc).length, [...engine.calcMissing].slice(0,5),
  output === read('data/panel-meta.json') ? 'unchanged' : 'changed');
if (values.write) fs.writeFileSync(path.join(root,'data/panel-meta.json'),output);

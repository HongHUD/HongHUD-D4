'use strict';
// node test/overlay/check-activities.cjs --prepare <verified.json> <new directory>
// node test/overlay/check-activities.cjs --panels <manifests> <results> <selection directory>
// node test/overlay/check-activities.cjs --sequences <manifests> <results> <selection.json>
// node test/overlay/check-activities.cjs --screenshot <original> <results> <selection directory>
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const base = require('../baselines/phase7-activities.json');
const {warplan:war, mercenary:merc} = base;
const [mode, input, output, session] = process.argv.slice(2);
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const lines = file => fs.readFileSync(file, 'utf8').trim().split(/\r?\n/).map(JSON.parse);
const hash = data => createHash('sha256').update(data).digest('hex');
const digest = file => hash(fs.readFileSync(file));
const num = (a,b) => a-b;
const origins = new Map();
for (const group of base.origins) {
  for (const [id, sha] of Object.entries(group.sha256)) {
    assert.ok(!origins.has(id));
    origins.set(id, {...group, sha});
  }
}
assert.equal(origins.size, 131);
assert.equal(new Set([...origins.values()].map(v=>v.sha)).size, origins.size);
const headings = new Map();
for (const [branch, level, ids] of war.branchLevelFrames) {
  for (const id of ids) {
    assert.ok(!headings.has(id));
    headings.set(id, {branch, level, available:war.available, sidebar:war.sidebar.includes(id)});
  }
}
const panels = [...headings.keys(), ...merc.home, ...merc.reinforcement, ...Object.keys(merc.tree).map(Number)].sort(num);
assert.equal(new Set(panels).size, 88);
function original(item) {
  const ref = origins.get(item.id);
  assert.ok(ref && ref.region[3] >= 1080, item.id);
  assert.deepEqual(item.client, ref.region, item.id);
  assert.equal(digest(item.path), ref.sha, item.id);
}
function recording(items, segment) {
  const dir = path.dirname(path.dirname(items[0].path));
  const file = path.join(dir, 'meta.jsonl');
  assert.equal(path.basename(dir), segment.source);
  const records = lines(file);
  const start = records.findIndex(r=>r.frame_id === segment.first);
  assert.ok(start >= 0);
  const rows = records.slice(start, start+items.length);
  assert.equal(rows.length, items.length);
  for (const [i, r] of rows.entries()) {
    const item = items[i];
    assert.equal(item.id, String(segment.ids[i]));
    assert.equal(r.frame_id, segment.first+i);
    assert.equal(r.window_gen, rows[0].window_gen);
    assert.deepEqual([r.width, r.height], origins.get(item.id).shape);
    assert.equal(fs.realpathSync(item.path), fs.realpathSync(path.join(dir,'frames',r.file)));
    if (i) assert.ok(r.timestamp_ms > rows[i-1].timestamp_ms);
  }
  return {file, rows};
}
if (mode === '--prepare') {
  const verified = read(input);
  const lookup = new Map(verified.map(t=>[t.id,t]));
  assert.equal(lookup.size, verified.length);
  const get = id => {
    const item = lookup.get(String(id));
    original(item);
    // Preserve the registered region. Whole historical images with no
    // window measurement are not evidence of a particular client height.
    return item;
  };
  const files = {panels:panels.map(get), runs:{}};
  for (const [name, segment] of Object.entries(base.sequences)) {
    files[name] = segment.ids.map(get);
    files.runs[name] = recording(files[name], segment).file;
  }
  fs.mkdirSync(output);
  for (const [name, data] of Object.entries(files)) {
    fs.writeFileSync(path.join(output, name+'.json'), JSON.stringify(data,null,2), {flag:'wx'});
  }
  console.log('Verified 88 individual inputs and six contiguous recordings, 131 distinct originals.');
  process.exit(0);
}
assert.ok(['--panels','--sequences','--screenshot'].includes(mode) && session, 'See check-activities.cjs usage');
const continuous = mode === '--sequences';
const files = continuous ? [session] : fs.readdirSync(session).filter(f=>f.endsWith('.json')).map(f=>path.join(session,f));
if (continuous) assert.equal(digest(session),base.sequenceSelectionSha256);
else {
  assert.equal(files.length,55);
  assert.equal(hash(files.map(digest).sort().join('\n')),base.selectionSetSha256);
}
const key = ({channel,id,revision,variant})=>JSON.stringify([channel,id,revision,variant]);
const selections = new Map(files.map(file=>{
  const {build,variant} = read(file);
  const {channel,revision} = build.source;
  return [key({channel,revision,id:build.bd,variant}),{build,source:build.variants[variant].source}];
}));
assert.equal(selections.size,files.length);
const stats = {frames:0, selections:0, warMarks:0, playerValues:0, mercMarks:0, empty:0,
  sequenceWithdrawals:0, reputation:0, redRims:new Set(), maxEdgePx:0, maxCenterPx:0, maxPaintPx:0};
const center = ([l,r,t,b])=>[(l+r)/2,(t+b)/2];
const distance = (p,q)=>Math.max(...p.map((v,i)=>Math.abs(v-q[i])));
function paintChecks(paint, marks, context) {
  assert.equal(paint.header_ink,0,context);
  assert.equal(paint.marks.length,marks.length,context);
  if (!marks.length) {
    stats.empty++;
    assert.equal(paint.panel_ink,0,context);
  }
  for(const [i,m] of marks.entries()) {
    const ink=paint.marks[i];
    if (m.Line) {
      assert.ok(ink.line_ink>0,context);
      assert.equal(ink.color,m.Line.matched ? 'gold' : 'white',context);
    } else {
      assert.ok(ink.arcs.every(n=>n>0),context);
      assert.equal(ink.center_ink,0,context);
      assert.ok(distance(ink.xy,center(ink.ink_edges))<=1,context);
      if (m.Ring) assert.equal(ink.color,m.Ring.matched ? 'gold' : 'white',context);
      else {
        assert.equal(ink.id,m.id,context);
        assert.ok(ink.badge_ink>0,context);
        assert.equal(ink.color, m.current===null ? 'unknown' : m.current===0 ? 'white' :
          m.current<m.target ? 'blue' : 'gold',context);
      }
    }
  }
}
function checkWar(id, result, source, label, context) {
  const v=result.view;
  for (const k of ['branch','level','available','sidebar']) assert.equal(v[k],label[k],context);
  const raw=source.warplan?.[label.branch] ?? null;
  assert.deepEqual(result.raw,raw,context);
  const goals=Object.keys(raw??{}).filter(k=>raw[k]>0).map(Number).sort(num);
  assert.equal(v.has_targets,goals.length>0,context);
  const marked=v.marks.map(m=>m.id).sort(num);
  assert.equal(new Set(marked).size,marked.length,context);
  if (!v.has_targets || !v.located) assert.equal(marked.length,0,context);
  if (v.has_targets) assert.equal(v.located,true,context);
  const visible=label.visible??war.visible[id];
  if (visible) assert.deepEqual(marked, goals.filter(k=>visible.includes(k)),context);
  for (const k of label.covered??war.covered[id]??[]) assert.ok(!marked.includes(k),context);
  for (const k of war.uncovered[id]??[]) {
    if (goals.includes(k)) assert.ok(marked.includes(k),context);
  }
  for (const k of war.sharedIconUnknown[id]??[]) {
    if (goals.includes(k)) assert.equal(v.marks.find(m=>m.id===k)?.current,null,context);
  }
  if (war.pannedCard.includes(id) && v.has_targets) {
    assert.ok(v.tooltip && result.paint.tooltip_ink===0,context);
  }
  if (id==='screenshot' && v.has_targets) {
    const accounted = [...label.visible,...label.covered,...label.clipped];
    assert.ok(goals.every(k=>accounted.includes(k)),context);
    assert.ok(v.tooltip && result.paint.tooltip_ink===0,context);
  }
  for (const m of v.marks) {
    assert.equal(m.target,raw[m.id],context);
    assert.ok(m.target>0&&m.radius>0,context);
    const center=war.centers[id]?.[m.id];
    if (center) assert.ok(distance([m.x,m.y],center)<=2,context+' '+m.id);
    if (m.locked===true) assert.ok(war.locked[id]?.includes(m.id),context);
  }
  for(const [k,value] of Object.entries(label.current??war.current[id]??{})) {
    if (!goals.includes(+k)) continue;
    const m=v.marks.find(m=>m.id===+k);
    assert.equal(m?.current,value,context);
    stats.playerValues++;
  }
  for(const k of war.locked[id]??[]) {
    if (goals.includes(k)) assert.equal(v.marks.find(m=>m.id===k)?.locked,true,context);
  }
  paintChecks(result.paint,v.marks,context);
  stats.warMarks+=v.marks.length;
}
function checkMerc(id, result, build, source, panel, context) {
  const m=source.mercenary;
  assert.deepEqual(result.raw,m??null,context);
  const members=build.mercenaryCatalog?.members??[];
  const primary=members.find(p=>p.key===m?.primary);
  const reserve=members.find(p=>p.key===m?.reinforcement);
  const marks=(result.marks??[]).filter(Boolean);
  const v=result.view;
  const wanted=primary?.nodes.filter(n=>!n.no_interact&&m.spentMap[n.key]>0).map(n=>n.id).sort(num);
  assert.deepEqual(result.goals,primary?[primary.key,wanted]:null,context);
  if (merc.home.includes(id)) {
    assert.equal(panel,'home',context);
    assert.equal(!!v,!!primary,context);
    const expected = [primary,merc.coveredSupport.includes(id)?null:reserve];
    let count=0;
    for (const [i,member] of expected.entries()) {
      const row=v?.Home?.[i];
      if (!member) {assert.ok(!row,context);continue;}
      const active=i?merc.support:merc.primary;
      assert.equal(row.active,active,context);
      assert.equal(row.target,member.name,context);
      assert.equal(result.marks[i].Line.matched,active===member.name,context);
      count++;
    }
    assert.equal(count,marks.length,context);
  } else if (merc.tree[id]) {
    assert.equal(panel,'tree',context);
    const {otherVisibleGoals,selectedEdges}=merc.tree[id];
    const expected=primary?.name===merc.primary ? wanted.filter(n=>selectedEdges[n]||otherVisibleGoals.includes(n)) : [];
    const tree=v?.Tree;
    assert.deepEqual(tree?.ids.filter(n=>n!=null)??[],expected,context);
    if (tree) {
      assert.equal(tree.total,wanted.length,context);
      assert.equal(tree.name,merc.primary,context);
      assert.equal(marks.length,expected.length,context);
      for (const [j,n] of expected.entries()) {
        const edge=selectedEdges[n];
        assert.equal(marks[j].Ring.matched,!!edge,context);
        if (!edge) continue;
        stats.redRims.add(id+'/'+n);
        const measured=tree.edges[j], stroke=result.paint.marks[j];
        stats.maxEdgePx=Math.max(stats.maxEdgePx,distance(measured,edge));
        stats.maxCenterPx=Math.max(stats.maxCenterPx,distance(stroke.xy,center(edge)));
        stats.maxPaintPx=Math.max(stats.maxPaintPx,distance(center(stroke.ink_edges),center(edge)));
      }
    }
  } else {
    assert.equal(panel,'reinforcement',context);
    assert.equal(!!v,reserve?.name===merc.support,context);
    if (v) {
      const skill=reserve.nodes.find(n=>n.key===m.skill && n.skill.active);
      const a=v.Reinforcement;
      assert.equal(a.member,merc.support,context);
      assert.equal(a.active,merc.equipped,context);
      assert.equal(a.target,skill.skill.name,context);
      const met=skill.skill.name===merc.equipped;
      const offer=skill.skill.name===merc.skillChoice&&!merc.triggerPicker.includes(id);
      const timing=m.opportunity===merc.opportunity;
      assert.equal(!!a.candidate,offer,context);
      assert.equal(!!a.trigger,timing,context);
      assert.equal(result.marks[0]?.Ring?.matched??null,met?true:offer?false:null,context);
      assert.equal(result.marks[1]?.Ring?.matched??false,timing,context);
    }
  }
  assert.deepEqual(result.paint.portrait_ink.map(n=>n>0),[!!v&&!!primary,!!v&&!!reserve],context);
  paintChecks(result.paint,marks,context);
  stats.mercMarks+=marks.length;
}
function reviewedPage(id) {
  if (headings.has(id)) return 'Warplan';
  if (merc.home.includes(id)||merc.tree[id]||merc.reinforcement.includes(id)) return 'Mercenary';
  return null;
}
function checkRow(row,id,label,record,previousId) {
  stats.frames++;
  const a=row.activity;
  assert.equal(a.recorded,continuous,String(id));
  assert.equal(a.readings.length,selections.size,String(id));
  const wanted=label?'Warplan':reviewedPage(id);
  if (wanted) assert.equal(row.scene,wanted,String(id));
  if (merc.reputation.includes(id)) {
    assert.equal(a.panel,'other',String(id));
    stats.reputation++;
  }
  if (record) {
    assert.equal(row.sequence.frame_id,record.frame_id);
    assert.equal(row.sequence.timestamp_ms,record.timestamp_ms);
  }
  const seen=new Set();
  for(const r of a.readings) {
    const k=key(r.guide);
    const context=id+' '+k;
    assert.ok(!seen.has(k)&&selections.has(k),context);
    seen.add(k);
    stats.selections++;
    // Two consecutive manually reviewed panels in the same recording
    // provide an independent check on grant and immediate revocation.
    const prior=reviewedPage(previousId);
    if (record && prior && wanted) assert.equal(r.guidance,prior===wanted,context);
    if (!record) {
      assert.equal(r.guidance,false,context);
      assert.equal(r.page,'Idle',context);
    } else if (row.sequence.pending || a.panel==='other') {
      assert.equal(r.guidance,false,context);
      assert.equal(r.read_us,null,context);
      assert.equal(r.view,undefined,context);
      paintChecks(r.paint,[],context);
      stats.sequenceWithdrawals++;
      continue;
    } else {
      assert.equal(r.guidance,true,context);
      assert.equal(r.page,row.scene,context);
    }
    const {source,build}=selections.get(k);
    if (label) checkWar(id,r,source,label,context);
    else checkMerc(id,r,build,source,a.panel,context);
  }
}
if (mode==='--screenshot') {
  const sample=base.screenshot;
  assert.equal(digest(input),sample.sha256);
  const rows=lines(path.join(output,'screenshot.jsonl'));
  assert.equal(rows.length,1);
  assert.equal(rows[0].client,null);
  assert.deepEqual(rows[0].image_size,sample.imageSize);
  checkRow(rows[0],'screenshot',{...sample,sidebar:false});
} else {
  const groups=continuous?base.sequences:{panels:{ids:panels}};
  for(const [group,ref] of Object.entries(groups)) {
    const items=read(path.join(input,group+'.json'));
    assert.deepEqual(items.map(t=>t.id),ref.ids.map(String));
    items.forEach(original);
    const records=continuous?recording(items,ref).rows:null;
    const rows=lines(path.join(output,group+'.jsonl'));
    assert.deepEqual(rows.map(r=>r.id),items.map(t=>t.id));
    for(const [i,row] of rows.entries()) {
      const id=+row.id;
      assert.deepEqual(row.size,items[i].client.slice(2));
      checkRow(row,id,headings.get(id),records?.[i],ref.ids[i-1]);
    }
  }
}
if (mode==='--panels') assert.equal(stats.redRims.size,19);
if (continuous) assert.equal(stats.reputation,9);
assert.ok(stats.maxEdgePx<=2 && stats.maxCenterPx<=1 && stats.maxPaintPx<=1.5,JSON.stringify(stats));
console.log({...stats,redRims:stats.redRims.size});

const {test} = require('node:test');
const assert = require('node:assert/strict');
const {extract,check} = require('./check-equipment-browse.cjs');

const route=[
    {point:[1992,413],cards:[[0,'手套',1402,[474,510]]],rail:true},
    {point:[1722,1011],cards:[]},
    {point:[2018,1012],cards:[[0,'胸甲',1425,[]],[1,'胸甲',877,[679,714]]]},
    {point:[2290,1228],cards:[],hidden:true},
];
function events() {
    const hover=i=>({event:'hover',point:route[i].point});
    const end=(i,ms,scanner_frames=[])=>({event:'hover_end',point:route[i].point,ms,
        presented:[0,1].map(j=>route[i].cards.some(c=>c[0]===j)),scanner_frames});
    const send=scan=>({event:'scan',scan,frame_ms:75,hover_ms:80});
    const done=(scan,card,x,current=true)=>({event:'scan_done',scan,card,crop:[x,78,533,1065],
        current_generation:current,changed:current,result:'view'});
    const show=(scan,card,slot,row_centers,ms)=>({event:'present',scan,card,slot,
        rows:row_centers.length,row_centers,ms});
    // Historical 02-gloves geometry. Durations and other events are simulated.
    const frames=[ [218,[1395,180,540,952]], [249,[1402,78,533,1065]], [349,[1402,146,533,881]],
        [410,[1402,78,533,1065]] ].map(([started_ms,located])=>({started_ms,located,candidate_since_ms:218}));
    return [
        hover(0),send(1),done(1,0,1402),show(1,0,'手套',[474,509.5],496),end(0,1350,frames),
        hover(1),{event:'hidden'},send(2),end(1,92),
        hover(2),done(2,0,1140,false),send(3),send(4),done(3,0,1425),show(3,0,'胸甲',[],311),
        done(4,1,877),show(4,1,'胸甲',[679,714],403),end(2,1420),
        hover(3),{event:'hidden'},end(3,1300),
    ];
}
test('in-flight switch, changed glove border, confirmed zero and independent peer',()=>{
    const data=extract(events());
    const result=check(data,route);
    assert.deepEqual(result.errors,[]);
    assert.equal(data.discarded,1);
    assert.equal(result.ready,2);
    assert.equal(result.negatives,1);
    assert.equal(result.rows,4);
    assert.equal(result.p95,496);
});
for(const [name,corrupt] of Object.entries({
    'missed visible row': e=>{e[16].row_centers.pop();e[16].rows--;},
    'wrong comparison crop': e=>e[15].crop[0]=1425,
    'wrong card role': e=>e[16].card=0,
    'applied stale generation': e=>e[10].changed=true,
    'applied previous hover': e=>{e[10].current_generation=true;e[10].changed=true;},
    'wrong label': e=>e[3].slot='胸甲',
    'old rows after switch': e=>{e[14].row_centers=[474,510];e[14].rows=2;},
    'candidate reset': e=>e[4].scanner_frames[3].candidate_since_ms=410,
    'duplicate submission': e=>e.splice(4,0,e[3]),
    'flicker': e=>e.splice(4,0,{event:'hidden'}),
    'missing withdrawal': e=>e.splice(19,1),
    'no zero-row diagnosis': e=>e.splice(14,1),
    'late submission': e=>e[16].ms=1201,
    'truncated file': e=>e.pop(),
})) {
    test('reject '+name,()=>{
        const records=events();
        corrupt(records);
        assert(check(extract(records),route).errors.length>0);
    });
}

test('the initial 25BM run exposed two overlong aspect blocks', () => {
    const truth = require('../overlay_native/tests/equipment-08-browse.json');
    const log = require('node:fs').readFileSync(require('node:path').join(__dirname,
        '../overlay_native/tests/equipment-08-browse-initial.jsonl'), 'utf8').trim().split(/\r?\n/).map(JSON.parse);
    const data = extract(log);
    assert.deepEqual(data.errors, []);
    assert.equal(data.scans, 28);
    const result = check(data,truth);
    assert.deepEqual(result.errors, ['13  wrong rows on side 1','17  wrong rows on side 0']);
    assert.deepEqual([result.positives,result.negatives,result.rows,result.missed,result.extras,result.timeouts],
        [23,5,49,0,12,0]);
    for (const [i,j] of [[12,1],[16,0]]) {
        const line = data.groups[i].cards[j];
        assert.equal(line[3].length - truth[i].cards[j][3].length, 6);
    }
    const comparisons = log.filter(e=>e.event==='comparison');
    assert(comparisons.every(e=>!e.overlap));
    assert.deepEqual(comparisons.map(e=>e.changes.slice(1)),
        [['持平  怒气回复'],['增加 85  武器伤害','减少 2  点力量']]);
    assert.deepEqual(log.filter(e=>e.event==='present').map(e=>e.power), [
        850,850,850,850,850,850,850,762,850,814,850,670,850,850,850,762,850,850,
        850,850,850,789,850,850,850,850,836,789
    ].map(actual=>[actual,900]));
});

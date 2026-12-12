// 04: verify the one fixed inventory route. With a local trace directory,
// emit only game coordinates, row centers, state names and relative durations.
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const input = process.argv[2];
const read = file => readFileSync(join(input, file), 'utf8').trim().split(/\r?\n/).map(line=>JSON.parse(line));
function reduce() {
    const states = read('perf.jsonl').filter(r=>r.event==='overlay_state_changed').map(r=>r.message);
    const groups = [];
    const scans = new Map();
    for (const e of read('affix.jsonl')) {
        if (e.event==='hover') groups.push({point:e.point, cards:[]});
        if (e.event==='scan_done') scans.set(e.scan,e);
        if (e.event==='hidden') groups.at(-1).hidden = true;
        if (e.event==='present') {
            const scan = scans.get(e.scan);
            assert(scan?.current_generation && scan.changed && e.slot==='胸甲');
            assert.equal(scan.card,e.card);
            groups.at(-1).cards.push({scan:e.scan,side:e.card,x:scan.crop[0],y:e.row_centers,ms:+e.ms.toFixed(3)});
        }
    }
    return {states,groups};
}
const data = input ? reduce() : JSON.parse(readFileSync(join(__dirname,'../overlay_native/tests/scene-live.json')));
const primary = [[523,588],[483,519]];
const expected = [[],primary,[[624],[]],primary,primary,[[],[679,714]],[]];
assert.equal(data.groups.length,expected.length);
let scans=0, rows=0;
for (const [i,g] of data.groups.entries()) {
    assert.equal(g.cards.length,expected[i].length);
    if (i>=5) assert(g.hidden);
    if (!g.cards.length) continue;
    assert.deepEqual(g.point,i===5 ? [2018,1012] : [1945,1015]);
    assert(g.cards[0].x>g.cards[1].x);
    for (const [side,c] of g.cards.entries()) {
        assert.equal(c.side,side);
        assert.equal(c.scan,++scans);
        assert(c.ms>0 && c.ms<=1200);
        assert.equal(c.y.length,expected[i][side].length);
        for (const [j,y] of c.y.entries()) {
            assert(Math.abs(y-expected[i][side][j])<=8);
            rows++;
        }
    }
}
// A state change may be delayed in the log. Check order, not display latency.
const sequence = ['affixes','class_mismatch','affixes','idle','affixes','waiting_equipment'];
for (const state of data.states) if (state===sequence[0]) sequence.shift();
assert.deepEqual(sequence,[]);
assert.equal(data.states.at(-1),'waiting_equipment');
console.error({scans,rows});
if (input) console.log(JSON.stringify(data,null,2));

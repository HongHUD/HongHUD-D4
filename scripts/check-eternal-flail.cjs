// 2560 x 1440 keyboard/mouse, one Eternal Barbarian. Compare one item
// against two planner variants without ever equipping it.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { join } = require("node:path");
const path = process.argv[2] || join(__dirname, "../overlay_native/tests/equipment-08-eternal-flail.jsonl");
const events = fs.readFileSync(path, "utf8").trim().split(/\r?\n/).map(JSON.parse);
const of = name => events.filter(e => e.event === name);
const shown = of("present");
assert.deepEqual(of("scan_done").map(e => [e.scan, e.current_generation, e.result]),
    [1,2,3,4,5].map(n => [n,true,"view"]));
assert.deepEqual(shown.map(e => [e.scan,e.card,e.rows]),
    [[1,0,2],[2,1,4],[3,0,2],[4,1,4],[5,0,9]]);
assert.ok(shown.every(e => e.power[0] === 900 && e.power[1] === 900));
const sword = shown[4];
assert.equal(sword.slot, "剑 · 拉玛兰迪的杰作");
for (const y of [677,707,737,767]) assert.ok(sword.row_centers.some(v => Math.abs(y-v) <= 2));
const details = of("comparison");
const power = "减少 65  点力量", crit = "减少 13 个百分点  暴击伤害增倍";
const damage = "减少 63 个百分点  暴击伤害";
assert.deepEqual(details.map(e => e.changes.slice(1)), [
    [power,crit,"减少 6.3 个百分点  暴击几率"],
    [power,crit,damage],
    [power,crit,"减少 35  资源上限",damage],
]);
assert.equal(of("single_detail").length,1);
assert.ok([...details,...of("single_detail")].every(e => e.overlap === false));
assert.ok(events.slice(events.indexOf(details[1]),events.indexOf(details[2])).every(e => e.event !== "scan"));
assert.ok(events.slice(events.indexOf(details[2]),events.indexOf(sword)).some(e => e.event === "hidden"));
console.log("5 scan results, 3 comparisons and 1 detail verified");
console.table(shown.map(e => ({scan:e.scan,totalMs:e.ms,fromReadableMs:+(e.ms-e.readable_ms).toFixed(3)})));

// The public session projection includes rune IDs in original socket order.
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {createHash} = require("node:crypto");
const rows = readFileSync(join(__dirname,"../overlay_native/tests/gear-09-source.jsonl"),"utf8")
    .trim().split(/\r?\n/).map(JSON.parse);
assert.equal(rows.length,55);
const moni = 2063887, yax = 1969054, tzic = 2093514;
const pairs = r => r.gear.filter(g => g[1] === "rune");
const count = id => rows.flatMap(pairs).flatMap(g => g.slice(2)).filter(n => n === id).length;
assert.deepEqual([moni,yax,tzic].map(count),[12,0,6]);
const selected = (id,n) => pairs(rows.find(r => r.id === id && r.number === n));
assert.deepEqual(selected("25BM",5).find(g => g[0] === 12),[12,"rune",moni,2043182]);
assert(!selected("25BM",6).some(r => r.includes(moni)));
assert.deepEqual(selected("25At",4).find(g => g[0] === 3),[3,"rune",moni,tzic]);
const images = {
    "eternal-moni.png":"77ab5030c52414d250d058f880c647a475d437142cd5eb12f7a71a333daa8760",
    "eternal-sockets.png":"d833f02e580f3be43381dd9e4788009b6618e0e6cc3243b8088a9672c9c90879",
    "eternal-tzic.png":"d3ebf192b2f7f8dd6ec21ac138cf5e9ff2873cb49690feee1f9d4cf9d22b39ec",
    "eternal-yax.png":"038c3bc5619d46d5cb42e72e59ee8bef2f287efaf480606f0949f94af3651711",
};
if (process.argv[2]) for (const [file,hash] of Object.entries(images)) {
    const bytes = readFileSync(join(process.argv[2],file));
    assert.equal(createHash("sha256").update(bytes).digest("hex"),hash,file);
}
console.log("55 selections / Moni 12 / Yax 0 / Tzic 6",process.argv[2] ? "/ 4 matching WGC files" : "");

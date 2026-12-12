const { test } = require("node:test");
const assert = require("node:assert/strict");
const { importBuild, replay } = require("./import_fixture.cjs");

test("25BM variant 5 imports the leveling helm with both armor targets", async () => {
    const keys = ["S04_CoreStat_Strength", "S04_Armor", "S04_Life",
        "S04_Resistance_All", "Tempered_Generic_Armor_Tier3"];
    const templates = ["[{VALUE}|~|] 点力量", "+[{VALUE}] 护甲值", "+[{VALUE}] 生命上限",
        "+[{VALUE}] 点全元素抗性", "+[{VALUE}] 护甲值"];
    const values = [121, 1225, 1450, 400, 2000];
    const variants = ["《巨人旋风》", "《溶解旋风》", "《双重横扫》", "《狂乱》",
        "开荒《旋风斩》", "中期《旋风斩》"].map(name => ({name}));
    variants[4].gear = {0: {name: "主宰的威能", itemType: "Helm",
        mods: keys.map((name, i) => ({name, value: values[i]}))}};
    const nodes = Array.from({length: 6}, (_, i) => ({root: 1, pos: {x: i, y: 0}}));
    const store = {data: {
        d4_build_25BM: {data: {is_public:true, char: "Barbarian", variants}},
        zhCN_skilltree: {Barbarian: {nodes}}, zhCN_skills: [],
        zhCN_affix: {affix: keys.map((key, i) => ({key, descTpl: templates[i], tempered: i === 4}))}
    }};
    const result = await importBuild(store, "25BM", require("../src/catalog.json"));
    assert.equal(result.error, undefined);
    assert.deepEqual(result.build.variants[4].gearAffixes, [{
        slot: "头盔", name: "主宰的威能", unresolved: 0,
        labels: ["点力量", "护甲值", "生命上限", "点全元素抗性", "护甲值（回火）"]
    }]);
});

test("imports the level-zero hub first and joins rotated paragon gates", async () => {
    const name = "Barbarian";
    const tree = [19, 13, 8, 4, 3, undefined].map((requiredLevel, index) => ({
        root: 1, requiredLevel, pos: { x: index * 100, y: 0 }
    }));
    function board(gateRow, gateCol) {
        const cells = Array.from({ length: 21 }, () => Array(21).fill(""));
        cells[gateRow][gateCol] = "Generic_Gate";
        cells[10][10] = "Generic_Socket";
        return { name: "盘", data: cells.map(row => row.join(",")) };
    }
    const paragon = {
        start: { index: 0, data: ["0_10_Generic_Gate", "10_10_Generic_Socket"],
            glyph: { "10_10_Generic_Socket": "one" }, glyphRank: { "10_10_Generic_Socket": 150 } },
        next: { index: 1, y: -1, rotate: 1, data: ["10_20_Generic_Gate"] }
    };
    const store = { data: {
        d4_build_test: { data: { is_public:true, char: name, variants: [{ paragon }, { paragon: {
            ...paragon, next: { ...paragon.next, rotate: 0 }
        } }] } },
        zhCN_skilltree: { [name]: { nodes: tree } }, zhCN_skills: [], zhCN_affix: { affix: [] },
        zhCN_paragon: { [name]: { board: { start: board(0, 10), next: board(10, 20) },
            glyph: { one: { name: "利用" } } } }
    } };
    const result = await importBuild(store, "test", { icons: { [name]: [1,2,3,4,5,6] } });
    assert.equal(result.error, undefined);
    const { hubs, variants, paragonBoards, paragonCatalogComplete } = result.build;
    assert.equal(hubs[0].x, 1342.4);
    assert.equal(hubs[5].x, 1277.5);
    assert.equal(paragonCatalogComplete, true);
    assert.equal(paragonBoards.next.cells[10 * 21 + 20], 6);
    assert.equal(variants[0].paragonTopologyComplete, true);
    assert.deepEqual(variants[0].paragon[1].connection, { parent: "start", direction: [0,-1] });
    assert.deepEqual(variants[0].paragon[0].glyphs, [{ cell: [10,10], name: "利用", rank: 150 }]);
    assert.equal(variants[1].paragonTopologyComplete, false);
});

const catalogURL = kind => "https://cloudstorage.d2core.com/data/d4/74415/" + kind + "_zhCN.json?env=prod&v=2026120301";

function planner(variant) {
    const nodes = Array.from({length: 6}, (_, i) => ({root:1, pos:{x:i, y:0}}));
    nodes.push({id:10, pos:{x:1, y:2}, reward:{id:123, power:"BarbSkill", ranks:15}});
    const rows = Array.from({length:21}, () => Array(21).fill(""));
    rows[0][0] = "Generic_Socket";
    const board = {name:"盘", data:rows.map(row=>row.join(","))};
    return {
        dataUrls: {zhCN_skilltree:catalogURL("skilltree"), [catalogURL("paragon")]:catalogURL("paragon")},
        data: {
            d4_build_test: {data:{char:"Barbarian", is_public:true, season:16, d4DataChannel:"ptr",
                _updateTime:1797043679434, owner_nick:"private", variants:[variant]}},
            zhCN_skilltree: {Barbarian:{nodes}},
            zhCN_skills: [{id:123, char:"Barbarian", name:"旋风斩"}],
            zhCN_affix: [{key:"A", descTpl:"[{VALUE}] 护甲值"}, {key:"B", descTpl:"[{VALUE}] 护甲值"}],
            [catalogURL("paragon")]: {Barbarian:{board:{start:board}, glyph:{one:{name:"雕文"}}}}
        }
    };
}

function branch(key, name, label, ranks = 1) {
    return {key, name, rulesVersion:2, maxPoints:7, icon:17, rootIcon:18, nodes:[
        {id:550, type:"passive", name:label, ranks, pos:{x:-800,y:-720}, requiredLevel:2,
            icon:200, powerId:2664793, desc:"private"},
        {id:565, type:"root", pos:{x:0,y:-1200}},
        {id:764, type:"joint", pos:{x:-400,y:-960}, noCost:true},
    ], connections:[{node1:1,node2:2,corners:[]}, {node1:2,node2:0,corners:[]}]};
}

const warplanTrees = () => [
    branch("Warplans_Helltide", "地狱狂潮", "地狱奖赏"),
    branch("Warplans_BossLair", "巢穴首领", "炼狱欺诈"),
];

test("v1 preserves author choices, duplicates, grouping and unknowns without prose or personal metadata", async () => {
    const chosen = {
        gear: {8:{name:"太阳鸟颈饰", key:"Amulet_Unique_Spiritborn_100", core:false,
            mods:[{name:"A", value:0}, {name:"B", value:2, greater:true, critLevel:1}, {name:"A", value:3}],
            sockets:[{key:"trigger", type:"rune"}, {key:"effect", type:"rune"}],
            conditions:[{range:[1,3], required:false, options:["x","y"], count:2, priority:1}]}},
        charms: [{}, {key:"Talisman_Charm_Unique_Amulet_Unique_Spiritborn_100", type:"Charm"}],
        skill: {123:1, 456:0}, skillOrder:[{id:123, rank:1}, {id:123, rank:1, remove:true}],
        expertise:[["one","two"],["third"]], equipSkills:[{arsenal:null, arsenalOptions:["auto","dual"]}],
        warplan:{Warplans_Helltide:{550:1}, Warplans_BossLair:{550:1}}, seasonPower:{}, seasonpower:[{key:"old"}]
    };
    const store = planner({...chosen, desc:"private", guideSections:[{content:"private"}], video:"private",
        filters:[{title:"甲", config:"opaque", description:"private"}]});
    store.data.d4_build_test.data.variants.push({name:"方案 1", skillOrder:null});
    store.data.zhCN_warplan = warplanTrees();
    const {build} = await importBuild(store, "test");
    assert.equal(build.class, "Barbarian");
    assert.deepEqual(build.source, {version:1, revision:"1797043679434", season:16, channel:"ptr",
        catalogs:{skilltree:catalogURL("skilltree"), paragon:catalogURL("paragon")}, issues:[]});
    const [first, second] = build.variants;
    assert.deepEqual(first.source, {number:1, name:null, ...chosen, filters:[{title:"甲", config:"opaque"}]});
    assert.deepEqual(first.gearAffixes[0].labels, ["护甲值"]);
    assert.equal(first.name, second.name);
    assert.deepEqual(second.source, {number:2, name:"方案 1", skillOrder:null});
    assert.doesNotMatch(JSON.stringify(build), /private/);
});

test("one war plan catalog serves all variants, with branch-local IDs and no inferred order", async () => {
    const picks = {Warplans_Helltide:{550:1}, Warplans_BossLair:{550:1}};
    const store = planner({warplan:{}});
    store.data.d4_build_test.data.variants.push({warplan:picks}, {warplan:null});
    store.dataUrls.zhCN_warplan = catalogURL("warplan");
    store.data[catalogURL("warplan")] = warplanTrees();
    const {build} = await importBuild(store, "test");
    assert.deepEqual(build.source.issues, []);
    assert.equal(build.source.catalogs.warplan, catalogURL("warplan"));
    assert.deepEqual(build.variants.map(v => v.source.warplan), [{},picks,null]);
    assert.deepEqual(build.warplanCatalog.map(b => [b.key,b.nodes[0].id,b.nodes[0].name]), [
        ["Warplans_Helltide",550,"地狱奖赏"], ["Warplans_BossLair",550,"炼狱欺诈"]
    ]);
    assert.deepEqual(build.warplanCatalog[0].edges, [[565,764],[764,550]]);
    assert.equal(build.warplanCatalog[0].nodes[2].noCost, true);
    assert.equal(build.warplanCatalog[0].nodes[0].x, -800);
    assert.equal(build.warplanCatalog[0].nodes[0].y, -720);
    assert.doesNotMatch(JSON.stringify(build.variants), /warplanCatalog|warplanOrder/i);
    assert.doesNotMatch(JSON.stringify(build), /private/);
});

test("war plan failures preserve raw choices, skills and other branches", async () => {
    const warplan = {Warplans_Helltide:{550:1}, Warplans_BossLair:{550:1}, New:{999:1}};
    const store = planner({warplan, skill:{123:2}});
    const requests = [];
    const {build} = await importBuild(store, "test", undefined, async url => {
        requests.push(url);
        throw Error("offline");
    });
    assert.deepEqual(requests, [catalogURL("warplan")]);
    assert.equal(build.warplanCatalog, undefined);
    assert.deepEqual(build.variants[0].source.warplan, warplan);
    assert.equal(build.variants[0].totalPoints, 2);
    assert.deepEqual(build.source.issues, ["战争计划目录缺失或布局异常"]);
    for (const corrupt of [
        a => a.push(a[0]), a => a[0].nodes[0].id = 565, a => a[0].connections[1].node2 = 550,
        a => a[0].nodes[0].pos = null, a => a[0].connections.pop(), a => a[0].rulesVersion = 3
    ]) {
        const trees = warplanTrees();
        corrupt(trees);
        store.data.zhCN_warplan = trees;
        const {build} = await importBuild(store, "test");
        assert.deepEqual(build.warplanCatalog.map(b => b.key), ["Warplans_BossLair"]);
        assert.deepEqual(build.variants[0].source.warplan, warplan);
        assert.match(build.source.issues.join(" "), /战争计划目录/);
        assert.match(build.source.issues.join(" "), /分支未解析 · New/);
    }
});

test("unknown IDs, root picks and invalid ranks cannot silently produce a complete cache", async () => {
    for (const choice of [{999:1}, {565:1}, {550:2}, {550:0.5}, {550:"1"}, null]) {
        const warplan = {Warplans_Helltide:choice};
        const store = planner({warplan});
        store.data.zhCN_warplan = warplanTrees();
        const {build} = await importBuild(store, "test");
        assert.match(build.source.issues.join(" "), /方案 1 · 战争计划/);
        assert.deepEqual(build.variants[0].source.warplan, warplan);
    }
});

test("unknown slots cannot be inferred from a known weapon type, and unknown keys remain addressable", async () => {
    const gear = {99:{name:"未知", itemType:"Sword"}, 5:{name:"已知", itemType:"Sword", mods:[{name:"gone"}]}};
    const {build} = await importBuild(planner({gear}), "test");
    assert.deepEqual(build.variants[0].source.gear, gear);
    assert.deepEqual(build.variants[0].gearAffixes, [{slot:"剑", name:"已知", labels:[], unresolved:1}]);
    assert.match(build.source.issues.join(" "), /部位.*99/);
    assert.match(build.source.issues.join(" "), /词缀键.*5/);
});

const mixed = {
    gear: {0:{name:"主宰的威能", mods:[{name:"A", value:100}]}},
    skill: {123:2}, paragon: {start:{index:0, data:["0_0_Generic_Socket"], glyph:{"0_0_Generic_Socket":"one"}}}
};

test("a heading list replaced by the actual plan is never sent as a complete import", async () => {
    const ready = planner({...mixed, name:"就绪"});
    const heading = planner({name:"尚未加载"});
    const {build} = await importBuild(heading, "test", undefined, undefined,
        ms => ms < 500 ? heading : ready);
    assert.equal(build.variants[0].name, "就绪");
    assert.equal(build.variants[0].nodes.length, 1);
    assert.deepEqual(build.source.issues, []);
    for (const stub of [{}, {name:"仅标题"}, {skill:{}, gear:{}, paragon:{}}]) {
        assert.match((await importBuild(planner(stub), "test")).error, /变体/);
    }
});

test("WebView waits for delayed directories even if the plan is already populated", async () => {
    const ready = planner(mixed);
    const pending = {data: {d4_build_test:ready.data.d4_build_test, zhCN_skills:[], zhCN_skilltree:{}}};
    const {build} = await importBuild(pending, "test", undefined, undefined,
        ms => ms < 750 ? pending : ready);
    assert.deepEqual(build.source.issues, []);
    assert.deepEqual(build.variants[0].gearAffixes[0].labels, ["护甲值"]);
    assert.equal(build.variants[0].nodes.length, 1);
    assert.equal(build.variants[0].paragon.length, 1);
});

test("a slow page still leaves enough time for concurrent catalog requests and partial import", async () => {
    const ready = planner(mixed);
    delete ready.data.zhCN_affix;
    let elapsed = 0;
    const {build} = await importBuild({}, "test", undefined, undefined, ms => {
        elapsed = ms;
        return ms < 29500 ? {} : ready;
    });
    assert.equal(elapsed, 30000);
    assert.match(build.source.issues.join(" "), /词缀目录/);
    assert.equal(build.variants[0].totalPoints, 2);
    assert.equal(build.variants[0].paragon.length, 1);
});

for (const kind of ["skilltree", "skills", "affix", "paragon"]) {
    test("failure of " + kind + " leaves independent projections and source data available", async () => {
        const store = planner(mixed);
        delete store.data[kind === "paragon" ? catalogURL(kind) : "zhCN_" + kind];
        const requests = [];
        const {build} = await importBuild(store, "test", undefined, async (url, options) => {
            requests.push([url, options.credentials, options.redirect]);
            throw Error("offline");
        });
        assert.deepEqual(requests, [[catalogURL(kind), "omit", "error"]]);
        assert.equal(build.source.issues.length, 1);
        const [v] = build.variants;
        assert.deepEqual(v.source, {number:1, name:null, ...mixed});
        assert.equal(v.totalPoints, kind === "skilltree" ? 0 : 2);
        assert.equal(build.hubs.length, kind === "skilltree" ? 0 : 6);
        assert.equal(v.gearAffixes[0].unresolved, kind === "affix" ? 1 : 0);
        assert.equal(v.paragonTopologyComplete, kind !== "paragon");
        if (kind !== "paragon") assert.equal(v.paragon[0].glyphs[0].rank, null);
    });
}

test("bad cached layouts and untrusted URLs do not block valid equipment", async () => {
    const store = planner(mixed);
    store.data[catalogURL("paragon")].Barbarian.board.start.data.pop();
    delete store.data.zhCN_skills;
    store.dataUrls.zhCN_skills = "https://other.invalid/data/d4/1/skills_zhCN.json";
    let called = false;
    const {build} = await importBuild(store, "test", undefined, async () => { called = true; });
    assert.equal(called, false);
    assert.equal(build.paragonCatalogComplete, false);
    assert.equal(build.source.issues.length, 2);
    assert.deepEqual(build.variants[0].gearAffixes[0].labels, ["护甲值"]);
});

test("unknown class preserves the source without borrowing another class's skill templates", async () => {
    const store = planner(mixed);
    store.data.d4_build_test.data.char = "NewClass";
    const {build} = await importBuild(store, "test");
    assert.equal(build.class, "NewClass");
    assert.deepEqual(build.hubs, []);
    assert.ok(build.source.issues.length);
    assert.deepEqual(build.variants[0].source.skill, mixed.skill);
    assert.deepEqual(build.variants[0].gearAffixes[0].labels, ["护甲值"]);
});

test("legacy single plans import but a heading summary alone is not a plan", async () => {
    const store = planner({});
    const raw = store.data.d4_build_test.data;
    raw.variants = [];
    raw.equipSkills = [{key:"summary"}];
    assert.match((await importBuild(store, "test")).error, /变体/);
    Object.assign(raw, mixed);
    const {build} = await importBuild(store, "test");
    assert.equal(build.variants.length, 1);
    assert.deepEqual(build.variants[0].source.gear, mixed.gear);
    assert.doesNotMatch(JSON.stringify(build), /private/);
});

test("private, deleted and oversize imports fail explicitly", async () => {
    for (const overrides of [{deleted:true}, {is_public:false}, {is_public:undefined}]) {
        const store = planner({});
        Object.assign(store.data.d4_build_test.data, overrides);
        assert.match((await importBuild(store, "test")).error, /未公开/);
    }
    const store = planner({filters:[{config:"码".repeat(1_340_000)}]});
    assert.match((await importBuild(store, "test")).error, /大小限制/);
});

test("missing source revision uses the same content digest as the inventory", async () => {
    const store = planner(mixed);
    const raw = store.data.d4_build_test.data;
    delete raw._updateTime;
    delete raw.season;
    delete raw.d4DataChannel;
    const {build} = await importBuild(store, "test");
    const hash = require("node:crypto").createHash("sha256").update(JSON.stringify(raw.variants)).digest("hex");
    assert.equal(build.source.revision, hash.slice(0, 16));
    assert.equal(build.source.season, null);
    assert.equal(build.source.channel, null);
});

// Point this at the private 01 capture directory to check every original
// projection and source module without distributing the planner payloads.
if (process.env.HONGHUD_PLANNER_FIXTURES) {
    const {builds} = require("../../scripts/highlight-inventory.cjs");
    for (const id of builds) test("offline 01 capture " + id, async () => {
        const {sample, result} = await replay(process.env.HONGHUD_PLANNER_FIXTURES, id);
        assert.ok(Buffer.byteLength(JSON.stringify(result)) < 4_000_000);
        const {source, variants, warplanCatalog, ...build} = result.build;
        const hasPlan = sample.variants.some(v => Object.keys(v.warplan).length);
        if (hasPlan) {
            assert.equal(warplanCatalog.length, 9);
            assert.equal(warplanCatalog.flatMap(b => b.nodes).length, 157);
            assert.equal(warplanCatalog.flatMap(b => b.edges).length, 168);
            const city = warplanCatalog.find(b => b.key === "Warplans_Undercity");
            assert.equal(city.nodes.find(n => n.id === 551).name, "饰品日");
            assert.ok(city.edges.some(([a,b]) => a === 549 && b === 551));
        } else assert.equal(warplanCatalog, undefined);
        assert.equal(source.issues.length, ({"25GM":2, "26b0":1})[id] ?? 0);
        assert.equal(Object.keys(source.catalogs).length, 15);
        const projected = variants.map(({source, ...v}, index) => {
            const {desc, guideSections, video, filters, name, ...structured} = sample.variants[index];
            assert.deepEqual(source, {number:index+1, name:name ?? null, ...structured,
                filters:filters.map(({title, config}) => ({title, config}))});
            return v;
        });
        assert.deepEqual({...build, variants:projected}, sample.imported.build);
    });
}

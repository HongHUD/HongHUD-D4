const { test } = require("node:test");
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { runInNewContext } = require("node:vm");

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
        d4_build_test: { data: { char: name, variants: [{ paragon }, { paragon: {
            ...paragon, next: { ...paragon.next, rotate: 0 }
        } }] } },
        zhCN_skilltree: { [name]: { nodes: tree } }, zhCN_skills: [], zhCN_affix: { affix: [] },
        zhCN_paragon: { [name]: { board: { start: board(0, 10), next: board(10, 20) },
            glyph: { one: { name: "利用" } } } }
    } };
    let result;
    const context = {
        location: new URL("https://www.d2core.com/d4/planner?bd=test"), URL,
        setTimeout: resolve => resolve(),
        document: { querySelector: () => ({ __vue_app__: { config: {
            globalProperties: { $store: { state: { ssr: store } } }
        } } }) },
        window: { ipc: { postMessage: value => { result = JSON.parse(value); } } }
    };
    const importer = readFileSync(join(__dirname, "../src/read_build.js"), "utf8");
    await runInNewContext(importer, context)("test", { icons: { [name]: [1,2,3,4,5,6] } });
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

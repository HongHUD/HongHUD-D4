const test=require("node:test");
const assert=require("node:assert/strict");
const {readFileSync,existsSync,readdirSync}=require("node:fs");
const {join}=require("node:path");
const {gunzipSync}=require("node:zlib");
const {webcrypto}=require("node:crypto");
const {runInNewContext}=require("node:vm");
const data=JSON.parse(gunzipSync(readFileSync(join(__dirname,"../../data/import-catalog.json.gz"))));
const load=(name,scope={})=>runInNewContext(readFileSync(join(__dirname,"../../src/desktop/web",name+".js"),"utf8"),scope);
const url="https://infinitybuilds.gg/en/builds/barbarian-fL8P6vVSqI?variant=v-mx3ifexk-n0yux";
async function replay(variants,shareSlug="barbarian-fL8P6vVSqI",classId="barbarian") {
    const build={shareSlug,classId,season:"16",title:"S16 Whirlwind endgame",variants};
    const flight='a:{"variants":{"addVariant":"Add variant"}}\nb:'+JSON.stringify(["$",null,null,{data:{build}}])+"\n";
    const pieces=[flight.slice(0,68),flight.slice(68,130),flight.slice(130)];
    const ctx={url,data,doc:{querySelectorAll:()=>pieces.map(p=>({textContent:"self.__next_f.push("+JSON.stringify([1,p])+")"}))}};
    ctx.catalog=load("import/web_catalog")(ctx);
    return JSON.parse(JSON.stringify(await load("import/infinitybuilds",{URL})(ctx)));
}
// Reduced public variants with a three-step skill sequence for refund testing.
test("InfinityBuilds reads split Flight responses and projects confirmed items, skills, gates and mercenaries",async()=>{
    const id="barbarian::skill-396";
    const build=await replay([{id:"v-mx3ifexk-n0yux",name:"Paragon 100-200",
        gear:[{kind:"unique",slot:"helm",itemId:"item-helm-unique-barb-100-itm",masterworkLevel:25,
            masterworkFinalAffixId:"affix-s04-resource-max-allclasses",
            affixes:[{value:20,affixId:"affix-s04-resource-max-allclasses",greater:true,swapped:true},
                {value:1500,affixId:"affix-tempered-generic-lifemax-tier3",tempered:true}],
            sockets:["item-rune-condition-castrepeatskill-itm","item-rune-effect-critbuff-itm"]},
            {slot:"weapon",itemId:"item-2hmace-legendary-generic-006-itm",aspectId:"aspect-asp-legendary-generic-135-x2-asp"}],
        mechanic:{type:"barbarian-expertise",expertiseId:"Barbarian_WeaponExpertise_2HPolearm.pow"},
        skillIcons:["whirlwind"],skills:{skills:{[id]:1},levelingPath:[id,id,"-"+id]},
        mercenary:{hired:"subo",hiredNodes:[17,11,14,9],reinforcement:"raheir",reinforcementSkill:"Bastion",reinforcementTrigger:"Injured"},
        talisman:{seal:"item-talisman-seal-legendary-itm",charms:["Talisman_Charm_Set_Barb_01_01"],
            charmAffixes:[[null,"affix-talisman-charm-resistance-single-fire"]],charmAffixValues:[[null,null]]},
        paragon:{slots:[{boardId:"paragon-board::paragon-barb-02",rotation:0,selfGateId:"paragon-board::paragon-barb-02::430",parentGateId:"paragon-board::paragon-barb-00::10"}],
            glyphs:{"paragon-board::paragon-barb-00::136":"glyph::rare-016-dexterity-side"},
            activeNodes:["paragon-board::paragon-barb-00::304","paragon-board::paragon-barb-00::10","paragon-board::paragon-barb-02::430"]},
        warplan:{trees:{Whispers:[563,712,734,736,551,562,692],SeasonalGeneral:[839,817,840,841,838]}},notes:"do not import"}]);
    const v=build.variants[0];
    assert.equal(build.char,"Barbarian");
    assert.equal(v.variantId,"v-mx3ifexk-n0yux");
    assert.equal(v.gear[0].key,"Helm_Unique_Barb_100");
    assert.equal(v.gear[0].quality,25);
    assert.deepEqual(v.gear[0].mods[0],{name:"S04_Resource_Max_AllClasses",value:20,greater:true,critLevel:1});
    assert.equal(v.gear[0].sockets[0].key,"Rune_Condition_CastRepeatSkill");
    assert.equal(v.gear[5].itemType,"Mace2H");
    assert.equal(v.gear[5].key,"Affix_legendary_generic_135_x2");
    assert.equal(v.skill[206435],1);
    assert.equal(v.skillOrder[2].remove,true);
    assert.equal(v.paragon.Paragon_Barb_02.y,-1);
    assert.equal(v.paragon.Paragon_Barb_00.glyph["6_10_Generic_Socket"],"ParagonGlyph_016");
    assert.equal(v.warplan.Warplans_Whispers[563],1);
    assert.equal(v.warplan.Warplans_Seasonal_General[839],1);
    assert.equal(v.expertise[0],"Barbarian_WeaponExpertise_2HPolearm");
    assert.equal(v.charms[0].key,"Talisman_Seal_Legendary");
    assert.deepEqual(v.charms[1].mods,[{name:"Talisman_Charm_Resistance_Single_Fire"}]);
    assert.equal(v.mercenary.skill,"NPC_Mercenary_ShieldBearer_Bastion");
    assert.equal(v.raw.notes,undefined);
    let message;
    const project=load("read_build",{TextEncoder,crypto:webcrypto,window:{ipc:{postMessage:m=>{message=JSON.parse(m);}}}});
    await project("ib-test",require("../../src/shared/catalog.json"),false,{data,build,url,platform:"InfinityBuilds"});
    assert.ok(message.build,message.error);
    const plan=message.build.variants[0];
    assert.equal(plan.nodes[0].id,396);
    assert.equal(plan.source.raw.gear[0].affixes[0].swapped,true);
    assert.equal(plan.source.variantId,v.variantId);
    assert.deepEqual(plan.paragon[1].connection,{parent:"Paragon_Barb_00",direction:[0,-1]});
});
test("InfinityBuilds suppresses stale paths and keeps unrecognized values in raw",async()=>{
    const build=await replay([{id:"other",skills:{skills:{"barbarian::skill-396":2},levelingPath:["barbarian::skill-396"]},
        gear:[{slot:"unknown",itemId:"unknown"}]}]);
    assert.equal(build.variants[0].skill[206435],2);
    assert.equal(build.variants[0].skillOrder,undefined);
    assert.equal(build.variants[0].raw.gear[0].slot,"unknown");
    assert.ok(build.issues.length>=2);
});
test("InfinityBuilds excludes different share slug",async()=>{
    await assert.rejects(replay([{name:"other"}],"different"),/公开构筑/);
});
test("InfinityBuilds maps S16 class powers only within the active class",async()=>{
    const read=async(char,mechanic,paragon)=>(await replay([{mechanic,paragon}],undefined,char)).variants[0];
    const rogue=await read("Rogue",{type:"rogue-specialization",specId:"Rogue_Talent_Mechanic_T1_N2.pow"});
    assert.deepEqual(rogue.expertise,["Power_Rogue_Talent_Mechanic_T1_N2"]);
    const necro=await read("Necromancer",{type:"necromancer-book",
        warriors:"Necromancer_SkeletonWarrior_Reaper_Passive_Sacrifice.pow",
        mages:"Necromancer_SkeletonMage_Sacrifice_Passive_UpgradeA.pow",
        golem:"Necromancer_Golem_Iron_Passive_Sacrifice.pow"});
    assert.deepEqual(necro.expertise,["Necromancer_SkeletonWarrior_Reaper_Passive_Sacrifice",
        "Necromancer_SkeletonMage_Sacrifice_Passive_UpgradeA","Necromancer_Golem_Iron_Passive_Sacrifice"]);
    const druid=await read("Druid",{type:"druid-spirit-boons",bondedSpirit:"wolf",bondedBoon:null,
        deer:["Druid_Passive_Deer_03.pow"],eagle:["Druid_Passive_Eagle_02.pow"],
        snake:["Druid_Passive_Snake_04.pow"],wolf:["Druid_Passive_Wolf_03.pow","Druid_Passive_Wolf_04.pow"]},{
        activeNodes:["paragon-board::paragon-druid-00::10","paragon-board::paragon-druid-05::430",
            "paragon-board::paragon-druid-05::320"],
        slots:[{boardId:"paragon-board::paragon-druid-05",rotation:0,selfGateId:"paragon-board::paragon-druid-05::430",
            parentGateId:"paragon-board::paragon-druid-00::10"}],
        glyphs:{"paragon-board::paragon-druid-05::320":"glyph::rare-050-dexterity-side"}});
    assert.equal(druid.expertise.length,5);
    assert.equal(druid.paragon.Paragon_Druid_05.glyph["15_5_Generic_Socket"],"ParagonGlyph_050_Druid");
    const unknown=await read("Rogue",{type:"rogue-specialization",specId:"Druid_Passive_Wolf_04.pow"});
    assert.deepEqual(unknown.expertise,[]);
    assert.equal(unknown.raw.mechanic.specId,"Druid_Passive_Wolf_04.pow");
});
const latest=join(__dirname,"../../.local/s16-latest");
const samples=existsSync(latest)?readdirSync(latest).filter(f=>/^ib_\w+\.json$/.test(f)):[];
test("InfinityBuilds preserves all selected glyphs and class mechanics from local S16 records",{skip:!samples.length},async()=>{
    for(const file of samples) {
        const sample=JSON.parse(readFileSync(join(latest,file),"utf8"));
        const inputs=sample.variants.map(v=>v.source.raw);
        const result=await replay(inputs,undefined,sample.class);
        for(const [i,v] of result.variants.entries()){
            const m=inputs[i].mechanic;
            if(["sorcerer-enchantments","rogue-specialization","necromancer-book","druid-spirit-boons"].includes(m?.type)){
                const powers=Object.values(m).flat().filter(id=>typeof id==="string"&&id.endsWith(".pow"));
                assert.equal(v.expertise.length,powers.length);
            }
            assert.equal(Object.values(v.paragon).flatMap(b=>Object.values(b.glyph)).length,
                Object.values(inputs[i].paragon?.glyphs||{}).filter(Boolean).length);
        }
    }
});
test("InfinityBuilds rotates gate IDs back to local cells and scales display percentages",async()=>{
    const record={id:"v-mx3ifexk-n0yux",gear:[{slot:"helm",itemId:"item-helm-unique-barb-100-itm",kind:"mythic",
        affixes:[{affixId:"affix-s04-critchance",value:8.5},{affixId:"affix-s04-life",value:1450}],
        horadricAffix:{affixId:"affix-talisman-sealaffix-set-barbarian-01-damagereduction",value:15}}],
        paragon:{activeNodes:["paragon-board::paragon-barb-00::10","paragon-board::paragon-barb-04::430",
            "paragon-board::paragon-barb-04::211"],
            slots:[{boardId:"paragon-board::paragon-barb-04",rotation:3,
                selfGateId:"paragon-board::paragon-barb-04::430",parentGateId:"paragon-board::paragon-barb-00::10"}]}};
    const [v]=(await replay([record])).variants;
    const board=v.paragon.Paragon_Barb_04;
    assert.equal(board.y,-1);
    assert.ok(board.data.includes("10_0_Generic_Gate"));
    assert.ok(board.data.some(n=>n.startsWith("10_1_")));
    assert.equal(v.gear[0].mythic,true);
    assert.equal(v.gear[0].mods[0].value,0.085);
    assert.equal(v.raw.gear[0].affixes[0].value,8.5);
    assert.equal(v.gear[0].mods[1].value,1450);
    assert.equal(v.gear[0].horadric.rolls[0],0.15);
});

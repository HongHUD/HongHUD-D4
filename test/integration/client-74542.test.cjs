const test=require('node:test');
const assert=require('node:assert/strict');
const {readFileSync,readdirSync}=require('node:fs');
const {join}=require('node:path');
const {gunzipSync}=require('node:zlib');
const records=process.env.D4_CLIENT_74542;
const snapshots=process.env.D4_PLATFORM_REPLAY;
const catalog=JSON.parse(gunzipSync(readFileSync(join(__dirname,'../../data/import-catalog.json.gz'))));

test('3.3.1.74542 cross-group references preserve identity, including exceptions',()=>{
    assert.equal(catalog.build,74542);
    assert.equal(Object.keys(catalog.aspectAffixes).length,607);
    const targets=new Set(Object.values(catalog.aspectAffixes));
    for(const row of catalog.aspect){
        assert.ok(targets.has(row.id),row.key);
        assert.equal(catalog.group[row.id],104);
        assert.equal('Affix_'+catalog.sno[row.id],row.key);
    }
    assert.equal(catalog.aspectAffixes.Asp_Legendary_Druid_049,2542658);
    assert.equal(catalog.aspectAffixes.Asp_Legendary_Druid_114,2542976);
    assert.deepEqual(catalog.barbarianBodySlots[11],['Mace2H']);
    assert.deepEqual(catalog.barbarianBodySlots[12],['Axe2H','Polearm','Sword2H']);
    assert.equal(catalog.fakeGems.SoJ_FakeGem_Skull,2684015);
    for(const row of catalog.gem)assert.equal('Item_'+catalog.sno[row.id],row.key);
});

test('public builds vs 74542 raw Affix, Item, ItemType and English name records',{skip:!records||!snapshots},()=>{
    const toc=JSON.parse(readFileSync(join(records,'CoreTOC_flat.json')));
    function read(kind,key,ext,group){
        const prefix=kind==='StringList'?'enUS_Text':'base';
        const row=JSON.parse(readFileSync(join(records,'verify74542',prefix+'-meta-'+kind+'-'+key+'.'+ext+'.json')));
        assert.deepEqual(toc[row.__snoID__],[key,group]);
        return row;
    }
    const affix=key=>read('Affix',key,'aff',104);
    const counts={};
    for(const file of readdirSync(snapshots).filter(f=>/^(mo|ib|mr|db)_\w+\.json$/.test(f))){
        const b=JSON.parse(readFileSync(join(snapshots,file)));
        const totals={aspects:0,rolls:0,families:0,uniques:0};
        for(const v of b.variants)for(const g of Object.values(v.source.gear)){
            for(const key of [g.key,g.transfiguredAspect].filter(k=>k?.startsWith('Affix_'))){
                const a=affix(key.slice(6));
                assert.equal(b.gearEffects.aspect[key].id,a.__snoID__);
                const name=read('StringList',key,'stl',42).arStrings.find(s=>s.szLabel==='Name').szText;
                assert.ok(catalog.en.aspects[key].toLowerCase().includes(name.toLowerCase().replace(/^of (the )?/,'')),key);
                totals.aspects++;
            }
            if(g.type==='uniqueItem'){
                const item=read('Item',g.key,'itm',73);
                assert.equal(b.gearEffects.uniqueItem[g.key].id,item.__snoID__);
                assert.equal(read('ItemType',g.itemType,'itt',98).__snoID__,item.snoItemType.__raw__);
                totals.uniques++;
            }
            for(const m of g.mods){
                if(!m.name){
                    assert.ok(m.candidates.length>1);
                    for(const key of m.candidates)assert.equal(affix(key).gbidAffixFamily.__raw__,m.family);
                    totals.families++;
                    continue;
                }
                const record=affix(m.name);
                assert.equal(b.gearMods[m.name].snoAffix,record.__snoID__);
                assert.equal(b.gearMods[m.name].tempered,!!record.bIsTemperedAffix);
                totals.rolls++;
            }
        }
        counts[b.source.platform]=totals;
    }
    assert.equal(Object.keys(counts).length,4);
    assert.deepEqual(counts.Mobalytics,{aspects:36,rolls:239,families:1,uniques:16});
    console.log(counts);
});

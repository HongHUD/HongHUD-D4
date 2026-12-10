(async function readBuild(expected, catalog) {
    if (location.origin !== "https://www.d2core.com" || location.pathname !== "/d4/planner" ||
        new URL(location.href).searchParams.get("bd") !== expected) return;
    const post = value => window.ipc.postMessage(JSON.stringify(value));
    const deadline = Date.now() + 35000;
    try {
        let store, build, tree, skills;
        do {
            await new Promise(resolve => setTimeout(resolve, 250));
            store = document.querySelector("#app")?.__vue_app__?.config.globalProperties.$store?.state?.ssr;
            build = store?.data?.["d4_build_" + expected]?.data;
            if (!build) continue;
            if (build.deleted || build.is_public === false) throw Error("配装未公开或已删除");
            tree = store.data.zhCN_skilltree?.[build.char]?.nodes;
            skills = store.data.zhCN_skills;
            if (tree && skills) break;
            document.getElementById("variant-tab-skills")?.click();
        } while (Date.now() < deadline);
        if (!tree || !skills) throw Error("未能读取公开配装的技能目录");
        const icons = catalog.icons[build.char];
        if (!icons) throw Error("暂未支持这个职业");
        const hubs = tree.filter(n => n.root === 1 && !n.reward).sort((a,b) => (a.requiredLevel ?? 0)-(b.requiredLevel ?? 0));
        if (hubs.length !== 6) throw Error("技能树布局已变更");
        const xy = pos => ({x:Math.round((pos.x*0.1299629623+1277.46)*10)/10,y:Math.round((pos.y*0.2437424455+2558.42)*10)/10});
        const meta = new Map(skills.filter(s => s.char === build.char).map(s => [s.id,s]));
        const nodes = new Map();
        for (const n of tree) {
            const r=n.reward;
            if (!r?.id) continue;
            const k=r.mod == null ? String(r.id) : r.id+"_"+r.mod;
            nodes.set(k, {id:n.id, name:meta.get(r.id)?.name || r.power || k, kind:r.mod == null?"skill":r.mod>=2686060809?"major":"minor", maxRanks:r.ranks || 1, ...xy(n.pos)});
        }
        async function directory(kind, cached) {
            if (cached) return cached;
            const base=store.dataUrls?.zhCN_skilltree;
            if (!base) throw Error("缺少配装目录地址");
            const url=new URL(kind+"_zhCN.json",base);
            if (url.origin !== "https://cloudstorage.d2core.com" || !/^\/data\/d4\/\d+\/(affix|paragon)_zhCN\.json$/.test(url.pathname)) throw Error("配装目录地址无效");
            const response=await fetch(url, {credentials:"omit",signal:AbortSignal.timeout(12000)});
            if (!response.ok) throw Error("配装目录下载失败 · "+kind);
            return response.json();
        }
        const rawVariants=build.variants?.length ? build.variants : [build];
        const needsBoards=rawVariants.some(v=>Object.values(v.paragon ?? {}).some(b=>b && !b.deleted));
        const [affix, paragon]=await Promise.all([
            directory("affix",store.data.zhCN_affix?.affix && store.data.zhCN_affix),
            needsBoards ? directory("paragon",store.data.zhCN_paragon?.[build.char]?.board && store.data.zhCN_paragon) : null
        ]);
        const classData=paragon?.[build.char];
        if (needsBoards && !classData?.board) throw Error("未能读取职业巅峰盘目录");
        const definitions={}, boards=new Map();
        const nodeTypes={...paragon?.Generic?.node,...classData?.node};
        function cellType(key) {
            if (!key) return 0;
            if (key==="Generic_Socket") return 5;
            if (key==="Generic_Gate") return 6;
            if (key.startsWith("StartNode")) return 7;
            const rarity=nodeTypes[key]?.rarity;
            return [2,3,4].includes(rarity) ? rarity : 1;
        }
        for (const [id,def] of Object.entries(classData?.board ?? {})) {
            const grid=def.data.map(row=>row.split(","));
            if (grid.length!==21 || grid.some(row=>row.length!==21)) throw Error("巅峰盘布局已变更");
            boards.set(id,grid);
            definitions[id]={name:def.name,cells:grid.flat().map(cellType)};
        }
        function route(raw) {
            let complete=true;
            const placed=[];
            for (const [id,b] of Object.entries(raw ?? {}).filter(([,b])=>b && !b.deleted && Object.keys(b).length)
                    .sort((a,b)=>(a[1].index ?? 0)-(b[1].index ?? 0))) {
                const grid=boards.get(id);
                if (!grid) { complete=false; continue; }
                const rotation=((b.rotate ?? 0)%4+4)%4;
                function cell(key) {
                    const m=/^(\d{1,2})_(\d{1,2})_(.+)$/.exec(key);
                    if (m && grid[+m[1]]?.[+m[2]]===m[3]) return [+m[1],+m[2]];
                    complete=false;
                }
                const selected=[...new Set(b.data ?? [])].map(cell).filter(Boolean);
                const gates=new Set();
                for (let [r,c] of selected) {
                    if (grid[r][c]!=="Generic_Gate") continue;
                    for(let i=0;i<rotation;i++) [r,c]=[c,20-r];
                    gates.add(r+","+c);
                }
                const glyphs=[];
                for (const [key,glyph] of Object.entries(b.glyph ?? {})) {
                    const socket=cell(key);
                    if (socket) glyphs.push({cell:socket,name:classData.glyph?.[glyph]?.name ?? glyph,rank:b.glyphRank?.[key] ?? null});
                }
                const x=b.x ?? 0, y=b.y ?? 0;
                let connection=null;
                if(placed.length || b.parent) {
                    const candidates=[];
                    for(const p of placed) {
                        const dx=x-p.x,dy=y-p.y;
                        if(Math.abs(dx)+Math.abs(dy)!==1) continue;
                        if(p.gates.has([10+dy*10,10+dx*10].join(",")) && gates.has([10-dy*10,10-dx*10].join(",")))
                            candidates.push({parent:p.board.id,direction:[dx,dy]});
                    }
                    connection=candidates.find(c=>c.parent===b.parent) ?? (candidates.length===1 ? candidates[0] : null);
                    if(!connection) complete=false;
                }
                placed.push({x,y,gates,board:{id,rotation,selected,glyphs,connection}});
            }
            return {paragon:placed.map(p=>p.board),paragonTopologyComplete:complete && placed.length>0};
        }
        const entries=new Map(affix.affix.map(e=>[e.key,e]));
        const affixLabel = entry => (typeof entry?.descTpl === "string" ? entry.descTpl : "").replace(/\{\/?(?:c(?:_\w+)?|u|b|i)\}/g,"").replace(/\[[^\]\n]*\{VALUE\d*\}[^\]\n]*\]|\{VALUE\d*\}/gi,"").replace(/^[ +%x×\t-]+|[ +%x×\t-]+$/g,"");
        const affixVocabulary = [...new Set(affix.affix.map(affixLabel).filter(Boolean))];
        const targets = gear => Object.entries(gear || {}).flatMap(([slot,item])=>{
            const weapon=!catalog.slots[slot] && catalog.types[item?.itemType];
            const part=catalog.slots[slot] || weapon;
            if (!part || typeof item?.name !== "string") return [];
            const labels = new Set(); let unresolved=0;
            for (const key of new Set((item.mods || []).map(m=>m?.name).filter(k=>typeof k==="string"))) {
                const entry=entries.get(key);
                const label=affixLabel(entry);
                if (label) labels.add(entry.tempered ? label + "（回火）" : label); else unresolved++;
            }
            return weapon || labels.size || unresolved || item.name.endsWith("威能") ? [{slot:part,name:item.name,labels:[...labels],unresolved}] : [];
        });
        const variants=rawVariants.map((v,i)=>{
            const selected=[];let unmatched=0;
            for(const [key,points] of Object.entries(v.skill || {})){
                if(!Number.isInteger(points) || points<=0) continue;
                if(nodes.has(key)) selected.push({...nodes.get(key),points}); else unmatched++;
            }
            return {name:v.name || "方案 "+(i+1),nodes:selected,totalPoints:selected.reduce((n,s)=>n+s.points,0),unmatched,gearAffixes:targets(v.gear),...route(v.paragon)};
        });
        post({build:{bd:expected,title:build.title || expected,class:build.char,variants,affixVocabulary,paragonBoards:definitions,paragonCatalogComplete:boards.size>0,hubs:hubs.map((h,i)=>({...xy(h.pos),icon:icons[i],
          distinctive:Object.entries(catalog.icons).every(([k,v])=>k===build.char || v[i]!==icons[i]),unique_icon:Object.values(catalog.icons).flat().filter(id=>id===icons[i]).length===1}))}});
    } catch(error) {post({error:String(error.message || error)});}
})

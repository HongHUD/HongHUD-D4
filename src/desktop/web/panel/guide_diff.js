const guideChanges = (() => {
  function guideFields(b,v){
    const sections={装备:new Map(),技能树:new Map(),巅峰盘:new Map(),佣兵:new Map(),战争计划:new Map()};
    const put=(group,key,title,value)=>sections[group].set(key,{title,value:String(value)});
    const src=v.source||{};
    for(const [id,g] of Object.entries(src.gear||{})){
      if(!g?.name)continue;
      const slot=equipment.fixedSlots[id]||equipment.weaponLabels.get(g.itemType)||('武器 '+id);
      put('装备',id,slot,g.name);
      put('装备',id+'/quality',slot+' · 品质',[equipment.gradeNames[equipment.itemGrade(g,b)],g.itemPower&&'强度 '+g.itemPower,g.quality!=null&&'品质 '+g.quality,g.transfiguredAspectName].filter(Boolean).join(' · '));
      const state=equipment.itemEnhancement(g,equipment.gearList(g.mods).filter(Boolean));
      for(const [i,m] of equipment.gearList(g.mods).entries()){
        if(!m)continue;
        const def=b.gearMods?.[m.name],tpl=def?.descTpl||'';
        const value=m.value==null?'':equipment.numberText(m.value*(/\*\s*100/.test(tpl)?100:1))+(/%/.test(tpl)?'%':'');
        put('装备',id+'/mod'+i,slot+' · 词缀 '+(i+1),[m.greater===true&&'★',def?.label||m.name,value,state.master===m&&'精造'].filter(Boolean).join(' '));
      }
      for(const [i,s] of equipment.gearList(g.sockets).entries()){
        if(s)put('装备',id+'/socket'+i,slot+' · 插槽 '+(i+1),b.gearSockets?.[s.type==='rune'?'runes':'gems']?.find(x=>x.key===s.key)?.name||s.key);
      }
    }
    for(const [i,c] of Object.entries(src.charms||{})){
      if(!c?.key && !(c?.type==='Charm' && typeof c.name==='string'))continue;
      const def=[...b.charmCatalog?.charm||[],...b.charmCatalog?.seal||[]].find(x=>x.key===c.key);
      put('装备','charm'+i,'护身符 · '+(+i+1),[def?.name||c.key||c.name,...equipment.gearList(c.mods).map(m=>m?.name&&[(b.gearMods?.[m.name]?.label||m.name),m.value].join(' '))].filter(Boolean).join(' · '));
    }
    for(const [i,key] of Object.entries(src.expertise||{})){
      const match=b.classCatalog?.expertise?.find?.(x=>x.key===key);
      put('技能树','expertise'+i,'职业特性',match?.name||JSON.stringify(key));
    }
    if(!Object.keys(src.gear||{}).length)for(const item of v.gearAffixes||[])put('装备',item.slot,item.slot,[item.name,...item.labels||[]].join(' · '));
    for(const n of v.nodes||[])put('技能树',n.id,n.name||'节点 '+n.id,n.points+' 点');
    for(const [i,s] of (src.equipSkills||[]).entries()){
      if(!s?.key)continue;
      const skill=[...catalogs.skillBook.values()].find(x=>x.key===s.key);
      put('技能树','slot'+i,'技能栏 '+(i+1),[skill?.name||s.key,s.rank&&'等级 '+s.rank,s.arsenal].filter(Boolean).join(' · '));
    }
    for(const [i,p] of (v.paragon||[]).entries()){
      const title=b.paragonBoards?.[p.id]?.name||p.id;
      put('巅峰盘',p.id,title,['第 '+(i+1)+' 盘','旋转 '+p.rotation+' 次',...guideModel.boardLinks(p).flatMap(l=>[l.parent,l.direction.join(',')]),...(p.glyphs||[]).map(x=>x.name+' '+x.rank+' 级')].filter(Boolean).join(' · '));
      for(const cell of p.selected||[])put('巅峰盘',p.id+'/'+cell,title+' ('+cell.join(',')+')','已点亮');
    }
    const m=src.mercenary||{},cat=b.mercenaryCatalog||catalogs.artMeta.mercenaryCatalog||{};
    const names=new Map([...(cat.members||[]),...(cat.members||[]).flatMap(x=>x.nodes||[])].map(x=>[x.key,x.name]));
    for(const [k,label] of Object.entries({primary:'雇佣',reinforcement:'援兵',skill:'援兵技能',opportunity:'触发条件'})){
      if(m[k])put('佣兵',k,label,names.get(m[k])||m[k]);
    }
    for(const [key,val] of Object.entries(m.spentMap||{}))put('佣兵',key,names.get(key)||key,val);
    for(const [key,plan] of Object.entries(src.warplan||{})){
      const branch=b.warplanCatalog?.find(x=>x.key===key);
      for(const [id,val] of Object.entries(plan||{})){
        const name=branch?.nodes?.find(x=>String(x.id)===id)?.name;
        put('战争计划',key+'/'+id,(branch?.name||key)+' · '+(name||id),val+' 点');
      }
    }
    return sections;
  }
  function guideDiff(old,from,b,to){
    const a=guideFields(old,old.variants[from]),z=guideFields(b,b.variants[to]);
    return Object.entries(a).map(([title,items])=>{
      const next=z[title],changes=[];
      for(const k of new Set([...items.keys(),...next.keys()])){
        const before=items.get(k),after=next.get(k);
        if(before?.value!==after?.value||before?.title!==after?.title)
          changes.push([after?.title||before.title,before?.value??'未配置',after?.value??'未配置']);
      }
      return {title,changes};
    });
  }
  function renderDiff(offeredGuide, chosenPlan, selectOffer){
    const {previous,from,b,restore,refresh}=offeredGuide,box=$('diff-box');
    box.hidden=!previous||!refresh;
    box.replaceChildren();
    if(box.hidden)return;
    const left=node('select',''),right=node('select','');
    for(const [select,guide,i,label] of [[left,previous,from,'本机方案'],[right,b,chosenPlan,'目标方案']]){
      select.setAttribute('aria-label',label);
      select.append(...guide.variants.map((v,j)=>new Option((guide===b&&offeredGuide.changed.has(j)?'●  ':'')+planName(v.name,j),j)));
      if(i==null)select.prepend(new Option('请选择目标方案',''));
      select.value=i??'';
    }
    left.onchange=()=>{offeredGuide.from=Number(left.value);renderDiff(offeredGuide, chosenPlan, selectOffer);};
    right.onchange=()=>{
      const i=right.value===''?null:Number(right.value);
      if(i!=null&&offeredGuide.matches[i]>=0)offeredGuide.from=offeredGuide.matches[i];
      selectOffer(i);
    };
    const top=node('div','','diff-top');
    top.append(left,node('b','→'),right);
    box.append(node('small','本机修订 '+(previous.source?.revision||'未知')+'　→　'+(restore?'历史':'线上')+'修订 '+(b.source?.revision||'未知')),top);
    if(offeredGuide.changed.size)box.append(node('small','● 变动或待匹配方案　'+[...offeredGuide.changed].map(n=>'第 '+(n+1)+' 套').join('、')));
    if(chosenPlan!=null&&offeredGuide.matches[chosenPlan]!==from)box.append(node('p','两侧方案未自动匹配，请核对名称与序号。'));
    const oldNames=previous.variants.map(v=>v.name),newNames=b.variants.map(v=>v.name);
    const added=newNames.filter(x=>!oldNames.includes(x)),removed=oldNames.filter(x=>!newNames.includes(x));
    if(added.length||removed.length)box.append(node('p',[added.length&&'新增或改名 '+added.join('、'),removed.length&&'移除或改名 '+removed.join('、')].filter(Boolean).join('　')));
    if(chosenPlan==null)return;
    const groups=guideDiff(previous,from,b,chosenPlan);
    const list=node('div','','diff-list');
    let expanded=false;
    for(const {title,changes} of groups){
      const group=node('details','');
      group.append(node('summary',title+'　'+(changes.length?changes.length+' 处变化':'未发现变化')));
      for(const [name,before,after] of changes){
        const row=node('div','','diff-row');
        row.append(node('b',name),node('span',before),node('i','→'),node('span',after));
        group.append(row);
      }
      if(changes.length&&!expanded)group.open=expanded=true;
      list.append(group);
    }
    box.append(list);
    if(!expanded)box.append(node('small','当前方案的对比项相同，其他方案、目录或来源信息可能有变化。'));
  }

  return {
    renderDiff,
  };
})();

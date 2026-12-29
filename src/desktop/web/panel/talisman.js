const talisman = (() => {
  // Slot zero is the seal. Preserve empty sockets and source order around it.
  function talismanModel(v,guide) {
    const catalog=guide.charmCatalog,raw=v.source?.charms;
    const namedCharm=s=>s?.type==='Charm' && typeof s.name==='string' && !!s.name.trim();
    if(!Array.isArray(raw)||!raw.some(s=>s?.key||s?.type==='HoradricSeal'||namedCharm(s)))return null;
    const sets=new Map();
    function add(key,extra=false){
      const set=catalog?.itemSets?.[key];
      if(!set)return;
      if(!sets.has(key))sets.set(key,{...set,count:0,extra:0});
      sets.get(key)[extra?'extra':'count']++;
    }
    const slots=Array.from({length:7},(_,i)=>{
      const src=raw[i],kind=i?'charm':'seal';
      if(!i && !src?.key && src?.type==='HoradricSeal'){
        return {name:catalogs.gameText?'Unspecified seal':'封印型号未知',src,
          grade:src.itemQuality==='Legendary'?'legendary':'common',affixes:catalog?.affixes?.seal||[]};
      }
      if(i && !src?.key && namedCharm(src)){
        const quality=String(src.itemQuality||'').toLowerCase();
        return {name:src.name,src,grade:Object.hasOwn(equipment.gradeNames,quality)?quality:'common',
          affixes:catalog?.affixes?.charm||[]};
      }
      if(!src?.key)return null;
      const info=catalogs.localized('talisman',src.key,catalog?.[kind]?.find(x=>x.key===src.key&&x.icon===src.icon));
      if(!info)return {name:'未匹配的'+(i?'神符':'封印'),src,grade:'common'};
      const power=src.horadric?.key&&catalog.horadric?.find(x=>x.key===src.horadric.key);
      if(info.set)add(info.set);
      if(power?.kind==='setCount')add(power.setKey,true);
      const quality=src.key==='Talisman_Seal_Rare'?'rare':String(src.itemQuality||info.quality).toLowerCase();
      return {name:info.name,src,info,power,grade:Object.hasOwn(equipment.gradeNames,quality)?quality:'common',
        affixes:catalog.affixes?.[kind]||[]};
    });
    const extra=equipment.gearList(slots[0]?.src.mods).some(m=>m?.name==='Talisman_SealAffix_AdditionalCharmSlot')?1:0;
    const capacity=Math.min(6,(slots[0]?.info?.slots||6)+extra);
    return {slots,sets,capacity,reduction:slots[0]?.info?.key==='Talisman_Seal_MythicUnique_03'?1:0};
  }
  function talismanPanel(){
    const host=$('talisman');
    if(!host)return;
    host.replaceChildren();
    const model=session.category==='gear'&&talismanModel(session.variant(),session.build);
    host.hidden=!model;
    if(!model)return;
    const wheel=node('div','','relic-wheel');
    host.append(node('h3','护身符'),wheel);
    const offset=guideModel.items('gear').length;
    model.slots.forEach((part,i)=>{
      const mark=node(part?'button':'span','',i?'relic-socket':'relic-seal');
      if(i){
        const rad=(i-1)*Math.PI/3;
        mark.style.left=(50+34.5*Math.sin(rad))+'%';
        mark.style.top=(50-34.5*Math.cos(rad))+'%';
        if(!part&&i>model.capacity)mark.classList.add('locked');
      }
      if(part){
        mark.setAttribute('aria-label',part.name);
        mark.dataset.slot=String(i);
        if(part.info)mark.append(catalogs.art('talisman-'+part.info.icon,'relic-icon',part.name));
        else mark.textContent='?';
        equipment.wireGearTarget(mark,offset+i);
        mark.onfocus=()=>{if(mark.matches(':focus-visible')&&session.choices.gear<0)reader.renderDetail(offset+i);};
        mark.onblur=()=>{if(session.category==='gear'&&session.choices.gear<0)reader.renderDetail();};
      }
      wheel.append(mark);
    });
    for(const set of model.sets.values()){
      const max=Math.max(...set.bonuses.map(x=>x.required));
      host.append(node('div',set.name+'　'+(set.count+set.extra)+'/'+max,'relic-count'));
    }
  }
  function talismanCard(model,i,pinned){
    const {name,src,info,grade,affixes,power}=model.slots[i];
    const body=equipment.targetBody('card-body relic-body'),head=node('div','','item-head');
    detail.dataset.grade=grade;
    detail.dataset.pinned=String(pinned);
    detail.replaceChildren(body);
    if(info)head.append(catalogs.art('talisman-'+info.icon,'equipment-mark',name));
    head.append(node('h3',name),node('div',equipment.gradeName(grade)+(catalogs.gameText?(i?'Charm':'Seal'):(i?'神符':'封印')),'item-type'));
    if(Number.isFinite(src.itemPower))head.append(node('div',equipment.numberText(src.itemPower)+' 物品强度','item-power'));
    if(src.quality>0)head.append(node('div',src.quality+' 品质','item-quality'));
    body.append(head,node('div','','item-rule'));
    if(!info && !affixes){body.append(node('p',src.key));return;}
    for(const mod of Array.isArray(src.mods)?src.mods:[]){
      const def=catalogs.localized('talismanAffix',mod?.name,affixes.find(x=>x.key===mod?.name));
      const line=node('div','','relic-roll');
      if(def?.descTpl){
        const tpl=def.descTpl.replaceAll('{br}',' ').replace(/\[\{VALUE\}\s*\*\s*10\s*\|1%\|\]/gi,
          ()=>Number.isFinite(mod.value)?equipment.numberText(mod.value*10)+'%':'—');
        equipment.renderRoll(line,mod,{label:readable(def.desc||tpl).replaceAll('{br}',' '),descTpl:tpl,
          ranges:(def.effectList||[]).map(r=>[r.ipower,r.min,r.max])},src);
      }
      else line.textContent='词缀未匹配';
      body.append(line);
    }
    if(!info){
      body.append(node('p',i ? (catalogs.gameText?'Base item not uniquely identified':'同名神符，具体物品未确认') :
        (catalogs.gameText?'Equipped charms · ':'已装备神符 · ')+model.slots.slice(1).filter(Boolean).length));
      return;
    }
    for(const text of [...(info.affixesDesc||[]),power?.descTpl].filter(Boolean)){
      const line=node('div','','item-affect');
      equipment.richLine(line,text);
      body.append(line);
    }
    if(!i&&info.slots)body.append(node('p','神符插槽　'+model.slots.slice(1).filter(Boolean).length+' / '+model.capacity));
    for(const [key,set] of model.sets){
      if(i&&info.set!==key&&power?.setKey!==key)continue;
      const count=set.count+set.extra;
      body.append(node('h4',set.name+'　'+count+'/'+Math.max(...set.bonuses.map(x=>x.required))));
      if(set.extra)body.append(node('small','装备 '+set.count+' 件 · 套装计数 +'+set.extra));
      if(model.reduction)body.append(node('small','钻石之心封印 · 需求减少 1 件，最低 2 件'));
      for(const bonus of set.bonuses){
        const required=Math.max(2,bonus.required-model.reduction);
        const active=count>=required;
        const line=node('div','',active?'relic-bonus live':'relic-bonus');
        line.append(node('strong',bonus.required+' 件效果'+(required!==bonus.required?'（需 '+required+' 件）':'')+' · '+(active?'已激活':'未激活')));
        for(const text of bonus.affixesDesc||[]){
          const p=node('div','');equipment.richLine(p,text);line.append(p);
        }
        body.append(line);
      }
    }
    if(info.levelRequirement)body.append(node('div','需要等级: '+info.levelRequirement,'item-level'));
  }

  return {
    talismanCard, talismanModel, talismanPanel,
  };
})();

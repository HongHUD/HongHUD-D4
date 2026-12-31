const equipment = (() => {
  const gearTypes = {头盔:'Helm',胸甲:'ChestArmor',手套:'Gloves',裤子:'Legs',靴子:'Boots',护符:'Amulet',
    戒指一:'Ring',戒指二:'Ring',剑:'Sword',双手剑:'Sword2H',锤:'Mace',双手锤:'Mace2H',斧:'Axe',双手斧:'Axe2H',
    法杖:'Staff',魔杖:'Wand',弓:'Bow',弩:'Crossbow2H',匕首:'Dagger',长柄武器:'Polearm',长杖:'Quarterstaff',
    法器:'Focus',图腾:'DruidOffhand',镰刀:'Scythe',双手镰刀:'Scythe2H',连枷:'Flail',盾牌:'Shield',剑刃戟:'Glaive'};
  const fixedSlots = {0:'头盔',1:'胸甲',2:'手套',3:'裤子',4:'靴子',8:'护符',9:'戒指一',10:'戒指二'};
  const fixedIds = new Map(Object.entries(fixedSlots).map(([id,label])=>[label,id]));
  const weaponIds = ['5','6','12','13'];
  // The icon keys use the short names. Import snapshots also contain these aliases.
  const weaponLabels = new Map(Object.entries(gearTypes).filter(([label])=>!fixedIds.has(label))
    .map(([label,type])=>[type,label]));
  // Only importer aliases identify the same client type (see build_data/equipment.rs).
  const typeAliases = new Map(Object.entries({TwoHandedSword:'Sword2H',TwoHandedMace:'Mace2H',
    TwoHandedAxe:'Axe2H',Totem:'OffHandTotem',DruidOffhand:'OffHandTotem'}));
  function clientType(type) { return typeAliases.get(type) ?? type; }
  // Distinct client types can share a display label, e.g. both crossbows.
  for(const [alias,type] of Object.entries({Crossbow:'Crossbow2H',OffHandTotem:'DruidOffhand',
      FocusBookOffHand:'Focus',Sword_Phase_Blade:'Sword',Axe_Berserker_Axe:'Axe'})){
    weaponLabels.set(alias,weaponLabels.get(type));
  }
  for(const [alias,type] of typeAliases)weaponLabels.set(alias,weaponLabels.get(type));
  function gemGroup(slot,type) {
    if(fixedIds.has(slot)){
      if(type!==gearTypes[slot])return null;
      return type==='Ring'||type==='Amulet'?'首饰':'防具';
    }
    // Shield sockets have no verified host effect in gear_sockets.rs.
    return type!=='Shield'&&weaponLabels.get(type)===slot?'武器':null;
  }
  function sourceItem(item) { return planItem(item,session.variant()); }
  function planItem(item,v) {
    const gear=v.source?.gear;
    if(!gear || !item?.name)return null;
    if(weaponIds.includes(item.displaySlot) && gear[item.displaySlot]?.name===item.name)
      return gear[item.displaySlot];
    const id=fixedIds.get(item.slot);
    if(id!==undefined)return gear[id]?.name===item.name ? gear[id] : null;
    // read_build.js emits weapons in numeric slot order, skipping malformed mods.
    const candidates=weaponIds.map(key=>gear[key]).filter(g=>g?.name===item.name &&
      weaponLabels.get(g.itemType)===item.slot && (g.mods==null || Array.isArray(g.mods)));
    const rows=(v.gearAffixes||[]).filter(row=>row.slot===item.slot && row.name===item.name);
    if(!candidates.length || rows.length!==candidates.length)return null;
    return candidates[rows.indexOf(item)] ?? null;
  }
  function gearList(value) { return Array.isArray(value) ? value : []; }
  function itemGrade(source,guide=session.build) {
    if (!source) return 'common';
    if (source.mythic || guide.gearEffects?.uniqueItem?.[source.key]?.isMythic) return 'mythic';
    if (source.type === 'uniqueItem') return 'unique';
    return ['magic','rare','legendary','set','unique','mythic'].includes(source.type) ? source.type : 'common';
  }
  function equipmentMark(item,v=session.variant(),guide=session.build) {
    const source = planItem(item,v), icon = source?.type==='uniqueItem' && catalogs.artMeta.unique?.[source.key];
    const frame = node('span','','inventory');
    frame.dataset.grade = itemGrade(source,guide);
    frame.append(catalogs.art('inventory-'+frame.dataset.grade,'inventory-back'));
    const image = catalogs.art(icon ? 'uniqueItem-'+icon : 'item-'+gearTypes[item.slot],'equipment-mark');
    image.title = icon ? catalogs.itemName(item,source) : item.slot+' · 部位图标';
    frame.append(image);
    return frame;
  }
  function socketEntries(item,v=session.variant(),guide=session.build) {
    const list=[];
    for(const s of gearList(planItem(item,v)?.sockets)){
      if(s?.type!=='rune'&&s?.type!=='gem')continue;
      const rune=s.type==='rune';
      const info=guide.gearSockets?.[rune?'runes':'gems']?.find(g=>g.key===s.key&&g.icon===s.icon);
      if(!info?.name)continue;
      const quality=info.quality?.toLowerCase()||['magic','rare','legendary'][info.rarity];
      const grade=Object.hasOwn(gradeNames,quality)?quality:'common';
      list.push({info:catalogs.localized(s.type,s.key,info),rune,grade,icon:s.type+'-'+info.icon});
    }
    return list;
  }
  function targetBody(cls='card-body') {
    const body=node('div','',cls);
    body.dataset.heading=catalogs.gameText?'HongHUD Build Target':'HongHUD 攻略目标';
    return body;
  }
  function socketCard(entry,item,pinned) {
    const {info,rune,grade,icon}=entry;
    const body=targetBody();
    const head=node('div','','item-head');
    const type=catalogs.gameText?(rune?(info.type==='ConditionRune'?'Rune of Ritual':'Rune of Invocation'):'Gem'):
      rune?(info.type==='ConditionRune'?'仪式符文':'祈告符文'):'宝石';
    head.append(catalogs.art(icon,'equipment-mark'),node('h3',info.name),node('div',(grade==='common'?'':gradeName(grade))+type,'item-type'),
      node('div',catalogs.itemName(item,sourceItem(item)),'item-power'));
    body.append(head,node('div','','item-rule'));
    for(const effect of info.affixesDesc||[]){
      const line=node('div','','socket-effect');
      richLine(line,typeof effect==='string'?effect:effect.line);
      if(line.childNodes.length)body.append(line);
    }
    if(Number.isInteger(info.requireLv))body.append(node('div','需要等级: '+info.requireLv,'item-level'));
    detail.dataset.grade=grade;
    detail.dataset.pinned=String(pinned);
    detail.replaceChildren(body);
  }
  const gradeNames={common:'普通',magic:'魔法',rare:'稀有',legendary:'传奇',unique:'暗金',mythic:'神话暗金',set:'套装'};
  function gradeName(grade) {
    return catalogs.gameText?({common:'Common ',magic:'Magic ',rare:'Rare ',legendary:'Legendary ',
      unique:'Unique ',mythic:'Mythic Unique ',set:'Set '})[grade]:gradeNames[grade];
  }
  const numberText=n=>n.toLocaleString('zh-CN',{maximumFractionDigits:5});
  function richLine(parent,text) {
    const clean=readable(text).replace(/\{(?:\/?c\w*|icon:[^}]+)\}/g,'');
    if(!clean||/[{}]/.test(clean))return;
    for(const part of clean.split(/(\[[\d,.]+\s*[-–]\s*[\d,.]+\]|\d[\d,.]*%?(?:\[x\])?)/g)){
      if(part)parent.append(node('span',part,part.startsWith('[')?'interval':/^\d/.test(part)?'gold':''));
    }
  }
  // Display source rolls verbatim. Quality must never be applied to the number again.
  // Only reproduce colour combinations verified in the 74542 equipment captures.
  function itemEnhancement(src,mods) {
    const selected=mods.filter(m=>m.critLevel!=null && m.critLevel!==0);
    const master=selected.length===1 && selected[0].critLevel===1 ? selected[0] : null;
    const bonus=mods.filter(m=>['X2_Transfiguration_AddQuality','X2_Transfiguration_AddQuality_Lesser'].includes(m.name));
    const quality=Number.isInteger(src.quality)&&src.quality>=0 ? src.quality : null;
    // 74542 attribute 435. The two transfiguration rolls have different
    // RandomInt ranges in AttributeFormulas. Never infer a bonus from a total.
    const cap=25;
    const extra=bonus.length===1 ? bonus[0] : null;
    const range=extra && catalogs.artMeta.rolls?.[extra.name]?.ranges?.[0];
    const boosted=!!master && !!extra && master!==extra && !!range &&
      Number.isInteger(extra.value) && extra.value>=range[1] && extra.value<=range[2] &&
      quality===cap+extra.value;
    const standard=quality===cap && !bonus.length;
    return {master,quality,standard,boosted,ambiguous:selected.length>0&&!master};
  }
  function affixDisplay(state,mod,tempered) {
    if(!mod)return {icon:tempered?'temper':'bullet',tone:'roll'};
    const master=state.master===mod, greater=mod.greater===true;
    const changed=mod.name.startsWith('X2_Transfiguration_');
    const group=catalogs.artMeta.temperGroups?.[mod.name];
    const icon=changed?'transfiguration':master?(greater?'enhanced':'masterwork'):
      greater?(tempered?'temper-greater':'greater'):tempered?(typeof group==='string'?'temper-'+group:'temper'):'bullet';
    const tone=state.boosted?(master?'roll-lilac':'roll-yellow'):
      state.standard&&!state.ambiguous?(master?'roll-master':'roll-quality'):'roll';
    return {icon,tone,master,greater,changed};
  }
  function cardSymbol(line,icon) {
    if(!icon)return;
    line.dataset.icon='card-'+icon;
    line.style.setProperty('--symbol','url("'+catalogs.artUrl(line.dataset.icon)+'")');
  }
  function renderRoll(line,mod,entry,src,guide=session.build,tone="roll") {
    const tpl=readable(entry?.descTpl);
    // Parse only a single numeric placeholder, never evaluate imported code.
    const m=/([+x×]?)(?:\[\{value\d*\}(\s*\*\s*100)?(?:\|([~\d%x+.]+)\|)?\]|\{value\d*\})/i.exec(tpl);
    if(!m||/[{}]/.test(tpl.replace(m[0],''))){
      line.append(node('span',entry.label));
      return;
    }
    const percent=m[3]?.includes('%');
    const fmt=n=>numberText(n*(m[2]?100:1));
    const cached=catalogs.artMeta.affixSource && guide.source?.catalogs?.affix===catalogs.artMeta.affixSource && catalogs.artMeta.rolls?.[mod.name];
    const ranges=entry.ranges??(cached?.tpl===entry.descTpl?cached.ranges:null);
    const tier=Array.isArray(ranges)&&ranges.filter(r=>Array.isArray(r)&&r.length===3&&r.every(Number.isFinite)
      &&r[0]<=src.itemPower&&r[1]<=r[2]).sort((a,b)=>b[0]-a[0])[0];
    const val=Number.isFinite(mod.value);
    const range=tier?'['+fmt(tier[1])+' - '+fmt(tier[2])+']':'';
    const value=val?fmt(mod.value):range;
    const prefix=m[1]||(m[3]?.includes('x')?'x':m[3]?.includes('~')&&mod.value>=0?'+':'');
    line.append(tpl.slice(0,m.index));
    if(val){
      const roll=node('span','','roll');
      if(prefix)roll.append(node('span',prefix,'roll-prefix'));
      roll.append(node('span',value+(percent?'%':''),tone==='roll'?'roll-neutral':tone));
      line.append(roll);
    }else if(value)line.append(node('span',prefix+value+(percent?'%':''),'interval'));
    const suffix=tpl.slice(m.index+m[0].length).trim();
    if(suffix)line.append(' '+suffix);
    if(val&&range&&tier[1]!==tier[2]){
      const outside=mod.value<tier[1]||mod.value>tier[2];
      const hint=node('span',' '+(outside?'基础 ':'')+range,'interval');
      hint.title='词缀基础范围';
      line.append(hint);
    }
  }
  function appendPrisms(line,name,makeArt=catalogs.art) {
    const pool=catalogs.prismPools.get(name.replace(/（回火）$/, '').replace(/[^\p{L}]/gu,''));
    if(!pool)return;
    const badges=node('span','','prism-icons');
    for(const prism of pool){
      const img=makeArt(prism.key,'prism-icon',prism.name);
      img.title=prism.name;
      badges.append(img);
    }
    line.append(badges);
  }
  function itemCard(item,pinned,guide=session.build,v=session.variant(),target=detail,makeArt=catalogs.art) {
    const source=planItem(item,v),src=source||{},grade=itemGrade(source,guide);
    const displayName=catalogs.itemName(item,source);
    const effects=guide.gearEffects||{};
    const unique=src.type==='uniqueItem'&&effects.uniqueItem?.[src.key];
    const base=unique?.name===item.name&&typeof src.itemType==='string'&&clientType(unique.equipType)===clientType(src.itemType)?unique:null;
    const body=targetBody();
    const hero=node('div','','item-head');
    const icon=src.type==='uniqueItem' && catalogs.artMeta.unique?.[src.key];
    const image=makeArt(icon?'uniqueItem-'+icon:'item-'+gearTypes[item.slot],'equipment-mark');
    image.dataset.cell=gearTypes[item.slot]||'';
    image.alt=icon?displayName:item.slot+'部位图标';
    hero.append(image);
    const title=node('h3',displayName);
    const mods=gearList(src.mods).filter(mod=>typeof mod?.name==='string');
    const state=itemEnhancement(src,gearList(src.mods).filter(Boolean));
    const greater=mods.filter(m=>m?.greater===true);
    if(greater.length){
      const end=node('span',displayName.slice(-1),'star-end');
      end.append(makeArt('card-greater','greater-star',catalogs.gameText?'Greater affix':'强效词缀'));
      title.replaceChildren(displayName.slice(0,-1),end);
    }
    const uniqueText=catalogs.localized('uniqueItem',src.key,base);
    const place=uniqueText?.equipTypeName||catalogs.slotName(item.slot).replace(/^戒指[一二]$/,'戒指');
    const gear=v.source?.gear;
    const twoWeapons=guide.class==='Barbarian'||guide.class==='Rogue';
    const main=guide.class==='Barbarian'?'6':'12';
    let position='';
    if(item.slot==='戒指一')position=catalogs.gameText?'Upper':'上槽';
    else if(item.slot==='戒指二')position=catalogs.gameText?'Lower':'下槽';
    else if(source&&twoWeapons&&gear[main]===source)position=catalogs.gameText?'Main hand':'主手';
    else if(source&&twoWeapons&&gear[13]===source)position=catalogs.gameText?'Off hand':'副手';
    const ancestral=src.ancestral===true||greater.length>0;
    hero.append(title,node('div',(ancestral?(catalogs.gameText?'Ancestral ':'先祖 '):'')+(source?gradeName(grade):'')+place+(position?' · '+position:''),'item-type'));
    if(Number.isFinite(src.itemPower))hero.append(node('div',numberText(src.itemPower)+(catalogs.gameText?' Item Power':' 物品强度'),'item-power'));
    if(state.quality!=null)hero.append(node('div',state.quality+(catalogs.gameText?' Quality':' 品质'),'item-quality'));
    if(src.transfiguredAspect||mods.some(m=>m?.name?.startsWith('X2_Transfiguration_'))){
      const badge=node('div','','item-change');
      badge.append(makeArt('card-transfiguration','change-icon'),'已嬗变');
      hero.append(badge);
    }
    body.append(hero,node('div','','item-rule'));
    if(!src.itemType && Array.isArray(src.itemTypes)){
      const types=[...new Set(src.itemTypes.map(t=>t==='DaggerOffHand'?'匕首':weaponLabels.get(t)).filter(Boolean).map(catalogs.slotName))];
      if(types.length)body.append(node('div',(catalogs.gameText?'Type unspecified · ':'来源未指定类型 · ')+types.join(' / '),'item-base'));
    }else if(src.itemType===null)body.append(node('div',catalogs.gameText?'Weapon type not set':'武器类型未配置','item-base'));
    const gemNames={Ruby:'红宝石',Topaz:'黄宝石',Sapphire:'蓝宝石',Emerald:'绿宝石',Amethyst:'紫宝石',Diamond:'钻石',Skull:'头骨宝石'};
    for(const [i,type] of gearList(src.gemTypes).entries()){
      const splinter=typeof type==='string' && /^splinter-of-[a-z-]{1,40}$/.test(type);
      if(!Object.hasOwn(gemNames,type)&&!splinter)continue;
      const label=splinter?type.replaceAll('-',' '):catalogs.gameText?type:gemNames[type];
      body.append(node('div',catalogs.gameText?'Socket '+(i+1)+' · '+label+' · Rank not set':
        '插孔 '+(i+1)+' · '+label+' · 等级未配置','item-base'));
    }
    for(const m of gearList(src.mods)){
      if(!m?.label||m.name||!Array.isArray(m.candidates))continue;
      if(m.tempered && m.labelKey){
        const label=catalogs.localizedRoll({label:m.label},m.labelKey,'affix',true).label;
        body.append(node('div',label+(catalogs.gameText?' · Temper tier unspecified':' · 回火等级未配置'),'item-base'));
        continue;
      }
      const labels=new Set(m.candidates.map(k=>catalogs.localizedRoll({label:m.label},k).label));
      const label=labels.size===1?[...labels][0]:m.label;
      body.append(node('div',label+(catalogs.gameText?' · Affix family only':' · 仅确认词缀族'),'item-base'));
    }
    for(const value of [uniqueText?.armor,uniqueText?.damage,...(uniqueText?.damageDetails||[]),...(uniqueText?.implict||[])]){
      if(typeof value==='string')body.append(node('div',readable(value),'item-base'));
    }
    const seen=new Set();
    function affix(name,mod,entry){
      entry=catalogs.localizedRoll(entry,mod?.name);
      const display=entry?.label||name;
      const line=affixBox(name,guide,target!==detail),box=line.firstElementChild;
      line.dataset.stat=name;
      const text=node('span','','stat-copy');
      const tempered=entry?.tempered===true || name.endsWith('（回火）');
      const mark=affixDisplay(state,mod,tempered);
      cardSymbol(line,mark.icon);
      if(entry)renderRoll(text,mod,entry,src,guide,mark.tone);
      else text.textContent=name;
      line.replaceChildren(box,text);
      appendPrisms(line,name,makeArt);
      if(tempered)text.append(node('small',catalogs.gameText?' Tempered':' 回火','temper-label'));
      const labels=[display,mark.greater&&(catalogs.gameText?'Greater affix':'强效词缀'),
        mark.master&&(catalogs.gameText?'Masterworked':'精造词缀'),mark.changed&&(catalogs.gameText?'Transfigured':'嬗变')].filter(Boolean);
      line.title=labels.join(' · ')+(catalogs.gameText?' · Select core affix':' · 点击标记核心词条');
      box.setAttribute('aria-label',(catalogs.gameText?'Select core affix ':'标记核心词条 ')+display);
      body.append(line);
      seen.add(name);
    }
    for(const m of mods){
      const entry=guide.gearMods?.[m?.name];
      if(!entry?.label)continue;
      const label=entry.label+(entry.tempered?'（回火）':'');
      if(item.labels?.includes(label))affix(label,m,entry);
    }
    for(const name of item.labels||[])if(!seen.has(name))affix(name);
    if(item.unresolved){
      const unknown=mods.filter(m=>m?.name&&!guide.gearMods?.[m.name]?.label);
      for(const m of unknown)body.append(node('div',m.name+(Number.isFinite(m.value)?' · 原值 '+numberText(m.value):''),'unknown-roll'));
      body.append(node('small',item.unresolved+' 条词缀未匹配','interval'));
    }
    function power(value,kind=''){
      if(!value)return;
      const line=node('div','','item-affect '+kind);
      const symbol=kind==='changed'?'transfiguration':kind==='seal-line'?'':grade;
      if(['transfiguration','legendary','unique','mythic'].includes(symbol))cardSymbol(line,symbol);
      richLine(line,value);
      if(line.childNodes.length)body.append(line);
    }
    // The catalog also lists possible ordinary affixes. They are not author choices.
    for(const line of uniqueText?.affixesDesc||[]){
      if(typeof line==='string'&&/\{c_(unique|mythic|legendary|set)\}/.test(line))power(line);
    }
    const aspect=effects.aspect?.[src.key];
    if(src.type==='legendary'&&aspect?.name===item.name)power(catalogs.localized('aspect',src.key,aspect).affixesDesc);
    const extra=effects.aspect?.[src.transfiguredAspect];
    if(src.transfiguredAspectName){
      const text=catalogs.localized('aspect',src.transfiguredAspect,extra);
      power(text?.name||src.transfiguredAspectName,'changed');
      if(extra?.name===src.transfiguredAspectName)power(text.affixesDesc,'changed');
    }
    const seal=effects.horadric?.[src.horadric?.key];
    if(seal?.descTpl)power(seal.descTpl.replace(/\+?\{c_number\}\{h\d+\}\{\/c\}/g,'').replace(/\s+/g,' '),'seal-line');
    for(const {info,rune,icon} of socketEntries(item,v,guide)){
      const row=node('div','','socket'),copy=node('div','','socket-copy');
      row.append(makeArt(icon,'socket-art',info.name),copy);
      if(rune){
        copy.append(node('span',info.name+'　','rune-name'));
        richLine(copy,(info.affixesDesc||[]).map(x=>x.line).join(' '));
      }else{
        const group=gemGroup(item.slot,src.itemType);
        const english={武器:'Weapon:',首饰:'Jewelry:',防具:'Armor:'}[group];
        const effect=group && gearList(info.affixesDesc).find(t=>typeof t==='string'&&
          (t.startsWith(group)||catalogs.gameText&&t.startsWith(english)));
        copy.textContent=effect?effect.replace(/^.*?[:：]\s*/,''):info.name;
      }
      row.title=info.name;
      body.append(row);
    }
    const lore=catalogs.artMeta.itemLore?.[src.key]||catalogs.artMeta.itemLore?.[base?.oldKey];
    const story=catalogs.gameText?.uniqueItem?.[src.key]?.flavor || (lore?.name===item.name&&lore.flavor);
    if(story)body.append(node('div',readable(story),'item-lore'));
    if(Number.isInteger(src.requireLv))body.append(node('div','需要等级: '+src.requireLv,'item-level'));
    const origin=catalogs.acquisition(source, src.type==='uniqueItem' ? base : aspect, v.source?.gear);
    if(origin)body.append(node('div','','item-rule'),node('div',origin,'item-source'));
    target.dataset.grade=grade;
    target.dataset.pinned=String(pinned);
    target.replaceChildren(body);
  }
  function placeItem(button,target=detail) {
    const a=button.getBoundingClientRect(),w=target.offsetWidth,h=target.offsetHeight;
    const x=a.right+10+w<=innerWidth-8?a.right+10:a.left-w-10;
    target.style.left=Math.max(8,Math.min(innerWidth-w-8,x))+'px';
    target.style.top=Math.max(8,Math.min(innerHeight-h-8,a.top+a.height/2-h*.37))+'px';
  }
  function affixBox(name,guide=session.build,preview=false,display=name) {
    const key = name.replace(/（回火）$/, '');
    const label = node('label','','core-affix'+(key===name?'':' temper'));
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = (guide.coreAffixes || []).includes(key);
    const bd = guide.bd, build_key = session.buildKey;
    if(preview)box.disabled=true;
    else
    box.onchange = () => send({core_affix:key,checked:box.checked,bd,build_key});
    label.append(box,document.createTextNode(display));
    return label;
  }
  // Keep the source order for comparison, sockets and OCR. Only the overview
  // grid groups the Barbarian's two-handed weapons above main hand and offhand.
  function placeWeapons(rows,entries) {
    const gear=session.variant().source?.gear;
    const hands=session.build.class==='Barbarian' && gear ? ['5','12','6','13'].map(id=>gear[id]) : [];
    const pending=[], used=new Set();
    rows.forEach((row,index)=>{
      if(row.className!=='piece weapon')return;
      const src=hands.length && sourceItem(entries[index]);
      const hand=src ? hands.indexOf(src) : -1;
      if(hand<0 || used.has(hand))pending.push(row);
      else {
        used.add(hand);
        row.dataset.hand=String(hand);
      }
    });
    // Legacy rows without a source must not displace a known slot.
    let hand=0;
    for(const row of pending){
      while(used.has(hand))hand++;
      row.dataset.hand=String(hand++);
    }
  }
  function gearCard(row,button,item,index,wireGearTarget) {
    const column = ['头盔','胸甲','手套','裤子'].includes(item.slot) ? 'armor' :
      ['靴子','护符','戒指一','戒指二'].includes(item.slot) ? 'jewel' : 'weapon';
    row.className = 'piece '+column;
    const mark = equipmentMark(item);
    row.dataset.grade = mark.dataset.grade;
    row.dataset.place = item.slot;
    const src=sourceItem(item);
    button.append(mark,node('span',catalogs.slotName(item.slot),'slot-place'),node('span',catalogs.itemName(item,src),'slot-name'));
    row.append(button);
    wireGearTarget(button,index);
    const entries=socketEntries(item);
    if(entries.length){
      const strip=node('div','','inlays');
      entries.forEach(({info,grade,icon},i)=>{
        const target=node('button','','inlay');
        target.dataset.grade=grade;
        const badge=node('span','','socket-badge');
        badge.append(catalogs.art(icon,'inlay-icon'));
        target.append(badge,node('span',info.name,'inlay-name'));
        wireGearTarget(target,index,i);
        strip.append(target);
      });
      row.append(strip);
    }
    for (const name of item.labels||[]) {
      const translated=new Set();
      if(catalogs.gameText)for(const mod of gearList(src?.mods)){
        const entry=session.build.gearMods?.[mod?.name];
        if(entry?.label && entry.label+(entry.tempered?'（回火）':'')===name){
          translated.add(catalogs.localizedRoll(entry,mod.name).label+(entry.tempered?' (Tempered)':''));
        }
      }
      const line=affixBox(name,session.build,false,translated.size?[...translated].join(' / '):name);
      appendPrisms(line,name);
      row.append(line);
    }
    if (item.unresolved) row.append(node('small',item.unresolved+' 条待确认'));
  }

  // Older imports kept only weapons and affix targets in gearAffixes.
  // Restore named slots in the reader without adding synthetic affix targets to the overlay.
  function gearRows(v) {
    const rows=v.gearAffixes||[];
    const missing=[];
    for(const [id,slot] of Object.entries(fixedSlots)){
      const src=v.source?.gear?.[id];
      if(typeof src?.name==='string' && src.name && !rows.some(row=>row.slot===slot))
        missing.push({slot,name:src.name,labels:[]});
    }
    for(const id of weaponIds){
      const src=v.source?.gear?.[id];
      if(!src?.name || weaponLabels.has(src.itemType))continue;
      const labels=gearList(src.mods).map(m=>session.build.gearMods?.[m?.name]).filter(m=>m?.label)
        .map(m=>m.label+(m.tempered?'（回火）':''));
      missing.push({slot:'武器 '+id,displaySlot:id,name:src.name,labels});
    }
    return missing.length ? [...missing,...rows] : rows;
  }

  function syncCoreChoices(keys) {
    for (const label of $('reader').querySelectorAll('.core-affix')) {
      const checkbox = label.querySelector('input');
      if (checkbox) checkbox.checked = keys.includes((label.getAttribute('data-stat')||label.textContent).replace(/（回火）$/, ''));
    }
  }

  return {
    affixBox, appendPrisms, equipmentMark, fixedSlots, gearCard, gearList, syncCoreChoices,
    gearRows, gradeName, gradeNames, itemCard, itemEnhancement, itemGrade, numberText,
    placeItem, placeWeapons, planItem, renderRoll, richLine, socketCard, socketEntries,
    sourceItem, targetBody, weaponLabels,
  };
})();

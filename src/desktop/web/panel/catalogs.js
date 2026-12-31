const catalogs = (() => {
  // The host loads the local catalogs once, before restoring a saved build.
  let artMeta = {}, trees = {}, skillBook = new Map();
  let prismPools = new Map();
  let sources = [];
  function loadCatalogs(meta, catalogs, skills, prisms, equipmentSources) {
    sources = equipmentSources?.sources || [];
    const names = new Map(prisms?.items.map(item=>[item.snoItem,item.name]));
    prismPools = new Map(prisms?.entries.map(entry=>[entry.label,
      entry.snoItem.map(id=>({key:'prism-'+id,name:names.get(id)}))]));
    artMeta = meta;
    trees = catalogs;
    skillBook = new Map(skills.map(skill=>[skill.id,skill]));
  }
  // Localization is a read-only view. Do not translate persisted targets, the
  // original author text, OCR strings, or labels sent back to the native host.
  let englishPack = null, gameText = null;
  // A slot placeholder is a generic item, never an Item or Affix SNO.
  function acquisition(source, effect, gear) {
    if (!source) return '';
    const {key,type} = source;
    if (['legendary','rare','magic','common'].includes(type) && /^\d+$/.test(key) && gear?.[key] === source) {
      return gameText ? 'World drop' : '世界掉落';
    }
    if (typeof key !== 'string' || !effect || effect.key !== key || effect.name !== source.name || !Number.isInteger(effect.id)) return '';
    const unique = type === 'uniqueItem';
    if (!unique && (type !== 'legendary' || !key.startsWith('Affix_'))) return '';
    const row = sources.find(s => (unique ? s.Item?.[key] : s.Affix?.[key.slice(6)]) === effect.id);
    const text=row?.[gameText ? 'enUS' : 'zhCN'] || '';
    if (text && unique && source.mythic === true && effect.isMythic === false) {
      return (gameText ? 'Before upgrade · ' : '升级前 · ') + text;
    }
    return text;
  }
  function decodePack(encoded) {
    // Newer WebView2 builds can decode directly into the byte buffer.
    // Keep the bundled runtime and older system runtimes on the same pack.
    if ('fromBase64' in Uint8Array && typeof Uint8Array.fromBase64 === 'function') {
      return Uint8Array.fromBase64(encoded);
    }
    const raw=atob(encoded), bytes=new Uint8Array(raw.length);
    for(let i=0;i<raw.length;i++)bytes[i]=raw.charCodeAt(i);
    return bytes;
  }
  async function loadLanguagePack(encoded,english,refresh) {
    const select=$('game-language');
    if(!select)return;
    try {
      const bytes=decodePack(encoded);
      const stream=new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
      const pack=await new Response(stream).json();
      if(!pack?.skills || !pack.affix)throw Error('missing catalogs');
      englishPack=pack;
    } catch {
      if(!englishPack)$('game-language-help').textContent='英文游戏数据不可用，继续显示原文。';
      return;
    }
    select.disabled=false;
    select.onchange=()=>{
      if(select.value!=='enUS' && select.value!=='zhCN')return;
      if(typeof english==='boolean')send({gameLanguage:select.value});
      else try { localStorage.setItem('honghud-game-language',select.value); } catch {}
      gameText=select.value==='enUS'?englishPack:null;
      if(session.build)refresh();
    };
    if(typeof english==='boolean')select.value=english?'enUS':'zhCN';
    else try { if(localStorage.getItem('honghud-game-language')==='enUS')select.value='enUS'; } catch {}
    if(select.value==='enUS'){
      gameText=englishPack;
      if(session.build)refresh();
    }
  }
  function localized(kind,key,row) {
    const entry=gameText?.[kind]?.[key];
    return row&&entry?{...row,...entry}:row;
  }
  function itemName(item,src) {
    return gameText?.[src?.type==='uniqueItem'?'uniqueItem':'aspect']?.[src?.key]?.name || item.name;
  }
  function slotName(slot) {
    if(!gameText)return slot;
    if(/^武器 \d+$/.test(slot))return slot.replace('武器','Weapon');
    return ({头盔:'Helm',胸甲:'Chest Armor',手套:'Gloves',裤子:'Pants',靴子:'Boots',护符:'Amulet',
      戒指一:'Ring 1',戒指二:'Ring 2',剑:'Sword',双手剑:'Two-Handed Sword',锤:'Mace',双手锤:'Two-Handed Mace',
      斧:'Axe',双手斧:'Two-Handed Axe',法杖:'Staff',魔杖:'Wand',弓:'Bow',弩:'Crossbow',匕首:'Dagger',
      长柄武器:'Polearm',长杖:'Quarterstaff',法器:'Focus',图腾:'Totem',镰刀:'Scythe',双手镰刀:'Two-Handed Scythe',
      连枷:'Flail',盾牌:'Shield',剑刃戟:'Glaive'})[slot] || slot;
  }
  function skillText(base,mod) {
    const row=mod==null?base:base?.mods?.find(m=>m.id===mod);
    if(!row || !gameText)return row;
    const entry=gameText.skills[base.key||gameText.skillIds?.[base.id]];
    const text=mod==null?entry:entry?.mods?.find(m=>m.id===mod);
    if(!text)return row;
    const view={...row,...text};
    // Ranked templates and their parameters must travel together.
    if(text.desc && !text.rankedDesc)delete view.rankedDesc;
    return view;
  }
  function localizedRoll(entry,key,kind='affix',unranked=false) {
    const row=localized(kind,key,entry);
    if(row===entry || !row?.descTpl)return entry;
    const template=unranked?row.descTpl.replace(/\[\{VALUE\d*\}\]/gi,'—'):row.descTpl;
    const label=readable(template).replace(/\[[^\]\n]*\{VALUE\d*\}[^\]\n]*\]|\{VALUE\d*\}/gi,'')
      .replace(/^[ +%x×\t-]+|[ +%x×\t-]+$/g,'');
    return {...row,label:label||entry.label};
  }
  function artUrl(key) {
    return /^[a-zA-Z0-9-]+$/.test(key) ? 'http://hudart.localhost/'+key : '';
  }
  function art(key,cls,alt='') {
    const img = node('img','',cls);
    img.alt = alt;
    img.draggable = false;
    img.onerror = ()=>{img.hidden = true;};
    img.src = artUrl(key);
    return img;
  }
  $('boss-icon').src=artUrl('world-boss');
  const classColors={Barbarian:'#B85C42',Druid:'#72966A',Necromancer:'#61AAA5',Rogue:'#9C739F',Sorcerer:'#6F9FCB',Spiritborn:'#59A98D',Paladin:'#D8B873',Warlock:'#9665C9'};
  function tint(el,key){el.style?.setProperty('--class-color',classColors[key]||'#bd9460');}
  function seal(key) {
    const badge=node('span','','seal');
    tint(badge,key);
    badge.append(art('class-'+key,'class-mark',classes[key]||key));
    return badge;
  }

  return {
    acquisition, art, artUrl, itemName, loadCatalogs, loadLanguagePack, localized, localizedRoll,
    seal, skillText, slotName, tint,
    get artMeta() { return artMeta; },
    get gameText() { return gameText; },
    get prismPools() { return prismPools; },
    get skillBook() { return skillBook; },
    get trees() { return trees; },
  };
})();

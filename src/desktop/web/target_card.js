// Render the same read-only preview as the import dialog. SVG images cannot
// fetch subresources, so embed only artwork from the local packed atlas.
let cardGeneration=0;
const cardAssets=new Map();
async function embeddedArt(url){
  if(!/^http:\/\/hudart\.localhost\/[\w-]+$/.test(url))return '';
  if(!cardAssets.has(url)){
    if(cardAssets.size>=96)cardAssets.delete(cardAssets.keys().next().value);
    cardAssets.set(url,fetch(url).then(response=>{
      if(!response.ok)throw Error('Missing card asset '+url);
      return response.blob();
    }).then(blob=>new Promise((resolve,reject)=>{
      const reader=new FileReader();
      reader.onload=()=>resolve(reader.result);
      reader.onerror=()=>reject(reader.error);
      reader.readAsDataURL(blob);
    })).catch(error=>{cardAssets.delete(url);throw error;}));
  }
  return cardAssets.get(url);
}
async function targetStyles(grade){
  const css=Array.from(document.styleSheets[0].cssRules)
    .filter(rule=>rule.selectorText||rule.type===CSSRule.FONT_FACE_RULE)
    .map(rule=>rule.cssText).join('\n');
  const assets=new Map();
  const pattern=/url\(["']?([^"')]+)["']?\)/g;
  for(const [,url] of css.matchAll(pattern)){
    const key=url.split('/').pop();
    if(/^(card-|font-(body|title)$|inventory-socket$)/.test(key)||key==='tooltip-'+grade)
      assets.set(url,embeddedArt(url));
  }
  await Promise.all([...assets].map(async ([url,data])=>assets.set(url,await data)));
  return css.replace(pattern,(_,url)=>assets.has(url)?'url("'+assets.get(url)+'")':'none')+
    '#import-dialog{all:initial!important;display:block!important;width:436px!important;padding:3px!important;box-sizing:border-box!important}'+
    '#import-dialog .preview-item[data-grade]{display:block!important;position:relative!important;width:430px!important;max-height:none!important;box-shadow:none!important;font-size:19px!important}'+
    '#import-dialog .card-body{overflow:visible!important;max-height:none!important;padding:18px 19px 24px!important}'+
    '#import-dialog .item-lore{display:none}';
}
async function targetPreview(item,guide,v){
  const card=node('aside','','gear-detail preview-item');
  itemCard(item,false,guide,v,card);
  for(const box of card.querySelectorAll('input'))box.toggleAttribute('checked',box.checked);
  const style=node('style','');
  await Promise.all([targetStyles(card.dataset.grade).then(css=>style.textContent=css),
    ...Array.from(card.querySelectorAll('img'),async img=>{
      img.removeAttribute('loading');
      img.src=await embeddedArt(img.src);
    })]);
  const wrap=node('div','');
  wrap.id='import-dialog';
  wrap.append(style,card);
  const host=node('div','');
  host.style.cssText='position:fixed;left:-5000px;top:0;pointer-events:none;visibility:hidden';
  host.attachShadow({mode:'closed'}).append(wrap);
  document.body.append(host);
  let rows,height;
  try{
    wrap.getBoundingClientRect();
    await document.fonts.ready;
    const rect=wrap.getBoundingClientRect();
    height=Math.ceil(rect.height);
    if(height<60||height>1600)throw Error('Invalid target card size '+height);
    rows=Array.from(card.querySelectorAll('[data-stat]'),line=>{
      const r=line.getBoundingClientRect();
      return {label:line.dataset.stat,y:Math.round(r.top-rect.top),h:Math.round(r.height),
        roll:line.querySelector('.roll')?.textContent||''};
    });
  }finally{host.remove();}
  const xml=new XMLSerializer().serializeToString(wrap);
  const img=new Image();
  img.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="436" height="'+height+'">'+
    '<foreignObject width="100%" height="100%">'+xml+'</foreignObject></svg>');
  await img.decode();
  const canvas=document.createElement('canvas');
  canvas.width=436;
  canvas.height=height;
  const context=canvas.getContext('2d');
  context.drawImage(img,0,0);
  return {rows,jpeg:canvas.toDataURL('image/jpeg',.95).split(',')[1]};
}
async function cacheTargetCards(revision){
  targetRevision=revision;
  const generation=++cardGeneration,guide=build,v=variant(),selectedIndex=variantIndex;
  const equipment=v.gearAffixes||[];
  for(let index=0;index<Math.min(equipment.length,32);index++){
    await new Promise(resolve=>setTimeout(resolve,35));
    if(generation!==cardGeneration)return;
    try{
      const preview=await targetPreview(equipment[index],guide,v);
      if(generation!==cardGeneration)return;
      send({targetCard:revision,variant:selectedIndex,index,...preview});
    }catch(error){console.warn('Target preview unavailable',index,error);}
  }
}

/**
 * @template Guide, Item
 * @template {{gearAffixes?: Item[]}} Variant
 * @param {() => {guide: Guide, variant: Variant, index: number}} selection
 * @param {(item: Item, guide: Guide, variant: Variant, card: HTMLElement,
 *   icon: (key:string, cls:string) => HTMLImageElement) => void} renderCard
 */
function createTargetCards(selection, renderCard) {
  let targetRevision=0;
  function refreshTargetCards(){
    if(targetRevision)cacheTargetCards(targetRevision);
  }
  // Share the same localized strings and source identifiers as the item preview.
  // No layout, image fetch, canvas or rasterized card crosses IPC.
  /** @param {Item} item @param {Guide} guide @param {Variant} v @returns {CardPreview} */
  function targetPreview(item,guide,v){
    const card=node('aside','','gear-detail preview-item');
    renderCard(item,guide,v,card,(key,cls)=>{
      const marker=node('img','',cls);
      marker.dataset.art=key||'';
      return marker;
    });
    /** @param {Element | null} img */
    const artKey=img=>img?.getAttribute('data-art')||'';
    /** @type {CardRow[]} */
    const rows=[];
    /** @param {Element} line */
    function emit(line){
      /** @param {string} cls */
      const has=cls=>line.classList.contains(cls);
      if(line.tagName==='IMG'||has('item-lore'))return;
      if(has('item-head')){
        for(const child of line.children)emit(child);
        return;
      }
      const kind=line.tagName==='H3'?'title':line.classList[0]||'item-base';
      let icon=artKey(line.querySelector('img'));
      if(has('core-affix')||has('item-affect'))icon=line.getAttribute('data-icon')||'';
      /** @type {[string, string][]} */
      const runs=[];
      /** @param {Node} n */
      function walk(n,tone=''){
        if(n.nodeType===3){if(n.nodeValue)runs.push([tone,n.nodeValue]);return;}
        if(!(n instanceof Element))return;
        const color=Array.from(n.classList).find(c=>['roll-prefix','roll-neutral','roll-quality','roll-master','roll-yellow','roll-lilac','interval','temper-label','gold','rune-name'].includes(c));
        for(const part of n.childNodes)walk(part,color||tone);
      }
      walk(line);
      rows.push({kind,icon,runs,label:line.getAttribute('data-stat')||'',roll:line.querySelector('.roll')?.textContent||'',
        core:!!line.querySelector('input')?.checked,seal:has('seal-line')});
    }
    if (!card.firstElementChild || !card.dataset.grade) throw Error('Incomplete target card');
    for(const line of card.firstElementChild.children)emit(line);
    return {grade:card.dataset.grade,art:artKey(card.querySelector('.equipment-mark')),rows};
  }
  let cardGeneration=0;
  /** @param {number} revision */
  async function cacheTargetCards(revision){
    targetRevision=revision;
    const generation=++cardGeneration;
    const {guide, variant:v, index:selectedIndex} = selection();
    const equipment=v.gearAffixes||[];
    await Promise.resolve();
    for(let index=0;index<Math.min(equipment.length,32);index++){
      if(generation!==cardGeneration)return;
      try{
        const preview=targetPreview(equipment[index],guide,v);
        send({targetCard:revision,variant:selectedIndex,index,...preview});
      }catch(error){console.warn('Target preview unavailable',index,error);}
    }
  }

  return {
    cacheTargetCards, refreshTargetCards, targetPreview,
  };
}

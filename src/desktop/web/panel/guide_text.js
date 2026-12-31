/** @param {string} raw */
function parseGuideText(raw){
  const text=raw.trim().replace(/[\u200b\ufeff]/g,'');
  /** @type {Map<string, {id: string, input: string, n?: string | null}>} */
  const found=new Map();
  /** @param {string} id @param {string | null} [n] */
  function add(id,n){
    const url='https://www.d2core.com/d4/planner?bd='+id+(n?'&var='+n:'');
    found.set(url,{id,n,input:n?url:id});
  }
  if(/^[\w-]{1,32}$/.test(text))add(text);
  const cleaned=text.replace(/\s*([?=&])\s*/g,'$1').replace(/&amp;/g,'&');
  for(const [url] of cleaned.matchAll(/https?:\/\/[^\s<>"'，。！？、【】（）\u4e00-\u9fff]+/gi)){
    let u;
    try{u=new URL(url.replace(/[.,;!)}\]]+$/,''));}catch{continue;}
    if(u.protocol==='https:'&&!u.port&&!u.username&&!u.password&&u.href.length<=2048){
      const host=u.hostname.replace(/^www\./,'');
      const page=host+u.pathname;
      if(/^(maxroll\.gg\/d4\/(?:planner|build-guides)\/[\w-]+|d4builds\.gg\/builds\/[\w-]+|mobalytics\.gg\/diablo-4\/(?:(?:profile\/[\w-]+\/|planner\/)?builds|guides|news)\/[\w-]+|infinitybuilds\.gg\/[\w-]{1,5}\/(?:builds|guides|news)\/[\w-]+)\/?$/.test(page)){
        const label=host+' · '+u.pathname.split('/').filter(Boolean).pop();
        const selector=u.searchParams.get('var')??u.searchParams.get('variant')??u.hash;
        found.set(u.href,{id:label+(selector?' · '+selector:''),input:u.href});
        continue;
      }
    }
    if(!['www.d2core.com','d2core.com'].includes(u.hostname)||u.username||u.password||u.port||!/^\/d4\/planner\/?$/.test(u.pathname))continue;
    const id=u.searchParams.get('bd'), n=u.searchParams.get('var');
    if(!id||!/^[\w-]{1,32}$/.test(id))continue;
    if(n!==null&&(!/^[1-9]\d*$/.test(n)||!Number.isSafeInteger(+n)))continue;
    add(id,n);
  }
  if(!found.size&&!/https?:/i.test(text)){
    for(const [,id] of text.matchAll(/(?:暗黑核(?:攻略|配装)?(?:编号|ID)?|攻略编号|配装编号)\s*[:：#]?\s*([\w-]{1,32})(?![\w-])/gi))add(id);
  }
  return [...found.values()];
}

const importFlow = (() => {
  let offerTicket = null;

  const importDialog=$('import-dialog');
  const importHint='点击平台名在浏览器中查找攻略，复制链接后回到这里按 Ctrl + V。';
  $('guide-sites').onclick=e=>{
    const target = /** @type {Element} */ (e.target);
    const link=/** @type {HTMLAnchorElement | null} */ (target.closest('a[href]'));
    if(!link)return;
    e.preventDefault();
    send({guideSite:link.href});
  };
  let offeredGuide=null, chosenPlan=null, onlineRead=false;
  const offerCard=node('aside','','gear-detail preview-item');
  function editor(open,focus=false){
    $('replace').setAttribute('aria-expanded',String(open));
    if(open){
      setShelfOpen(false);
      if(!importDialog.open)importDialog.showModal?.();
      if(focus)$('entry').focus();
    }else{
      importDialog.close?.();
      $('offer').hidden=true;
      $('importer').hidden=false;
      $('diff-box').hidden=true;
      $('import-title').textContent='导入攻略';
      $('offer-options').replaceChildren();
      $('paste-list').hidden=true;
      offerCard.remove();
      mapView.popover.remove();
      offeredGuide=null;
      offerTicket=null;
      if(focus)$('replace').focus();
    }
  }
  function feedback(text,busy,error=false){
    $('form').setAttribute('aria-busy',String(busy));
    $('form').dataset.result=error?'error':'';
    $('go').disabled=$('paste-guide').disabled=$('entry').readOnly=busy;
    $('go').textContent=busy?'读取中…':error?'重试':'读取攻略';
    $('abort-guide').textContent=busy?'取消读取':'取消';
    $('entry').setAttribute('aria-invalid',String(error));
    $('variants').disabled=$('refresh').disabled=$('restore').disabled=$('replace').disabled=busy;
    $('feedback').textContent=text;
    if(error||busy){
      $('offer').hidden=true;
      $('importer').hidden=false;
      editor(true);
    }
  }
  function importDone(note){
    feedback(importHint,false);
    editor(false,true);
    const toast=$('import-toast');
    toast.textContent=note;
    showToast(toast, 3500);
  }
  function dismissOffer(){
    $('import-title').textContent='导入攻略';
    offerTicket=null;
    offeredGuide=null;
    $('offer').hidden=true;
    $('importer').hidden=false;
    $('offer-options').replaceChildren();
    offerCard.remove();
    mapView.popover.remove();
    feedback(importHint,false);
    editor(true,true);
  }
  function cancelGuide(){
    send({cancel_import:true});
    feedback(importHint,false);
    editor(false,true);
  }
  $('abort-guide').onclick=$('cancel-import').onclick=cancelGuide;
  importDialog.oncancel=e=>{e.preventDefault();cancelGuide();};

  function articleLinks(links,articleUrl){
    feedback(importHint,false);
    pasteGuide(links.join('\n'),true,articleUrl);
  }
  function readGuide(input,online=false,articleUrl){
    offerCard.remove();
    mapView.popover.remove();
    onlineRead=online;
    $('paste-list').hidden=true;
    $('entry').value=input;
    feedback(online?'正在联网读取攻略与词条目录…':'正在检查本机攻略库…',true);
    send({import:input,online,articleUrl});
  }
  function pasteGuide(raw,online=false,articleUrl){
    if(!importDialog.open||$('go').disabled||!$('offer').hidden)return;
    if(!online)onlineRead=false;
    const links=parseGuideText(raw);
    if(links.length)$('entry').value=raw.slice(0,16384);
    const list=$('paste-list');
    list.hidden=true;
    if(!links.length){
      feedback('未识别到构筑。请使用支持平台的公开链接或暗黑核编号。',false,true);
      $('entry').focus();
    }else if(links.length===1)readGuide(links[0].input,online,articleUrl);
    else{
      list.hidden=false;
      list.replaceChildren(...links.map(l=>{
        const button=action(l.id+(l.n?' · 第 '+l.n+' 套':''),()=>readGuide(l.input,online,articleUrl),'secondary');
        button.type='button';
        return button;
      }));
      feedback('识别到 '+links.length+' 条攻略，请选择要读取的链接。',false);
    }
  }
  function beginGuide(){
    onlineRead=false;
    $('entry').value='';
    $('paste-list').hidden=true;
    dismissOffer();
  }
  $('replace').onclick=$('first-import').onclick=beginGuide;
  $('open-source').onclick=()=>{if(session.build)send({guide:session.build.bd,action:'source'});};
  $('open-article').onclick=()=>{if(session.build)send({guide:session.build.bd,action:'article'});};
  $('entry').oninput=()=>{onlineRead=false;$('paste-list').hidden=true;feedback(importHint,false);};
  $('paste-guide').onclick=async()=>{
    if(location.protocol!=='http:'||!navigator.clipboard?.readText)return send({paste_guide:true});
    try{pasteGuide(await navigator.clipboard.readText());}
    catch{feedback('无法访问剪贴板，请在输入框按 Ctrl + V。',false,true);}
  };
  document.addEventListener?.('paste',e=>{
    const target = /** @type {HTMLElement} */ (e.target);
    if(target!==$('entry')&&(target.isContentEditable||target.closest?.('input,textarea,select,dialog')||document.querySelector('dialog[open]')))return;
    if($('go').disabled)return;
    const raw=e.clipboardData?.getData('text/plain');
    if(!raw)return;
    e.preventDefault();
    if(!importDialog.open)beginGuide();
    $('entry').value=raw.slice(0,16384);
    pasteGuide(raw.slice(0,16384));
  });
  $('form').onsubmit=e=>{e.preventDefault();if(!$('go').disabled)pasteGuide($('entry').value,onlineRead);};
  $('refresh').onclick=()=>{
    onlineRead=true;
    $('entry').value=session.build.source?.url||session.build.bd;
    feedback('正在检查攻略更新，当前配装仍然可用。',true);
    send({refresh:true,build_key:session.buildKey});
  };
  $('restore').onclick=()=>send({restore:true,build_key:session.buildKey});
  function offerError(text){
    $('offer-note').textContent=text;
    $('offer-use').disabled=$('offer-save').disabled=false;
  }
  function selectOffer(i){
    chosenPlan=i;
    guideChanges.renderDiff(offeredGuide, chosenPlan, selectOffer);
    [...$('offer-options').children].forEach((el,j)=>el.setAttribute('aria-pressed',String(i===j)));
    $('offer-use').disabled=i==null;
    $('offer-save').disabled=offeredGuide.refresh&&i==null;
    const same=offeredGuide.local&&session.build?.bd===offeredGuide.b.bd&&session.variantIndex===i&&
      session.build.source?.revision===offeredGuide.b.source?.revision;
    $('offer-use').textContent=offeredGuide.local?(same?'当前使用中':'打开方案'):offeredGuide.restore?'恢复并使用':offeredGuide.refresh?'更新并使用':'导入并使用';
  }
  function previewGuide(ticket,b,index,local,refresh,previous=null,from=0,restore=false){
    offerTicket=ticket;
    const changed=new Set(),matches=[];
    if(previous&&refresh){
      const unique=new Map();
      for(const [j,v] of previous.variants.entries())unique.set(v.name,unique.has(v.name)?-1:j);
      for(const [j,v] of b.variants.entries()){
        const k=v.name&&b.variants.filter(s=>s.name===v.name).length===1?unique.get(v.name)??-1:-1;
        matches.push(k);
        if(k<0||JSON.stringify(previous.variants[k].source)!==JSON.stringify(v.source))changed.add(j);
      }
      if(index!=null&&matches[index]>=0)from=matches[index];
    }
    offeredGuide={b,local,refresh,previous,from,restore,changed,matches};
    $('import-title').textContent=restore?'恢复历史版本':refresh?'攻略更新对比':'导入攻略';
    feedback('',false);
    $('importer').hidden=true;
    $('offer').hidden=false;
    $('paste-list').hidden=true;
    $('variants').disabled=$('refresh').disabled=$('restore').disabled=$('replace').disabled=true;
    $('offer-online').hidden=!local;
    if(local&&!parseGuideText($('entry').value||'').some(l=>l.id===b.bd||l.input===b.source?.url))$('entry').value=b.source?.url||b.bd;
    $('offer-save').hidden=refresh&&(!previous||b.bd===session.build?.bd);
    $('offer-save').textContent=refresh?(restore?'仅恢复':'仅更新'):'仅收藏';
    $('offer-back').textContent=refresh?'取消':'返回';
    const {heading,credit}=splitTitle(b.title||b.bd);
    $('offer-seal').replaceChildren(catalogs.seal(b.class));
    $('offer-title').textContent=heading;
    $('offer-source').textContent=[classes[b.class]||b.class,credit,b.source?.season!=null?'S'+b.source.season:'',b.source?.channel,!b.source?.url&&b.bd,b.variants.length+' 套方案'].filter(Boolean).join('  ·  ');
    const related=Array.isArray(b.source?.related)?parseGuideText(b.source.related.join('\n')):[];
    $('related-builds').hidden=!related.length;
    $('related-builds').replaceChildren(...related.map(l=>action('文内构筑 · '+l.id,()=>{dismissOffer();readGuide(l.input);},'secondary')));
    const issues=b.source?.issues||[];
    $('offer-note').textContent=(issues.length?'部分导入 · '+issues[0]+' 等 '+issues.length+' 项。':'')+
      (restore?'确认后将恢复整份攻略并启用所选方案。':refresh?'攻略内容或顺序有变化，请重新确认使用的方案。':local?'已在本机攻略库，可直接打开或联网读取最新版本。':'全部方案将保存到本机。仅收藏不会切换当前配装。');
    const skills=[...catalogs.skillBook.values()].filter(s=>s.char===b.class);
    $('offer-options').replaceChildren(...b.variants.map((v,i)=>{
      const row=node('button','','plan-option');
      row.onclick=()=>selectOffer(i);
      const label=node('span','','plan-label');
      label.append(node('small',String(i+1).padStart(2,'0')),node('b',v.name||'方案 '+(i+1)));
      row.append(label);
      const bar=node('span','','plan-skills');
      const equipped=v.source?.equipSkills;
      for(const skill of Array.isArray(equipped)?equipped:[]){
        if(!skill)continue;
        const info=skills.find(s=>s.key&&s.key===skill.key)||skills.find(s=>s.icon&&s.icon===skill.icon);
        if(!info)continue;
        const icon='skill-'+(skill.icon||info.icon);
        const img=catalogs.art(icon,'loadout-icon',info.name);
        mapView.hoverCard(img,info.name,skill.rank?'等级 '+skill.rank:'主动技能',skillView.skillDescription(info,skill.rank||1),icon);
        // Opening the modal under a stationary pointer should not cover the choices.
        img.onpointermove=e=>{if(!mapView.popover.isConnected)img.onfocus(e);};
        img.onpointerenter=null;
        bar.append(img);
      }
      if(!bar.children.length)bar.textContent='未提供技能栏';
      row.append(bar);
      const gear=node('span','','plan-gear');
      let count=0;
      for(const item of equipment.gearRows(v)){
        const src=equipment.planItem(item,v), grade=equipment.itemGrade(src,b);
        if(!['mythic','unique'].includes(grade))continue;
        if(grade==='mythic')count++;
        const mark=equipment.equipmentMark(item,v,b);
        mark.setAttribute('aria-label',item.name);
        mark.onpointermove=()=>{
          if(offerCard.isConnected)return;
          equipment.itemCard(item,false,b,v,offerCard);
          importDialog.append(offerCard);
          equipment.placeItem(mark,offerCard);
        };
        mark.onpointerleave=mark.onpointerdown=()=>offerCard.remove();
        gear.append(mark);
      }
      if(count)gear.prepend(node('small','神话 × '+count));
      if(!gear.children.length)gear.textContent='无暗金装备记录';
      row.append(gear,node('span','✓','plan-check'));
      return row;
    }));
    selectOffer(index);
    editor(true);
    $('offer-title').focus();
    $('offer-options').scrollTop=0;
    if(index!=null)$('offer-options').children[index]?.scrollIntoView?.({block:'nearest'});
  }
  $('offer-options').onscroll=()=>{mapView.popover.remove();offerCard.remove();};
  $('offer-back').onclick=()=>offeredGuide?.previous&&offeredGuide.refresh?cancelGuide():send({offer_ticket:offerTicket});
  $('offer-online').onclick=()=>readGuide($('entry').value||offeredGuide.b.bd,true);
  function acceptOffer(save){
    if(offerTicket==null||(!save&&chosenPlan==null))return;
    $('offer-save').disabled=$('offer-use').disabled=true;
    if(save&&offeredGuide?.refresh)send({offer_ticket:offerTicket,choose_index:chosenPlan,save_update:true});
    else send({offer_ticket:offerTicket,choose_index:chosenPlan??0,favorite_only:save});
  }
  $('offer-use').onclick=()=>acceptOffer(false);
  $('offer-save').onclick=()=>acceptOffer(true);

  return {
    articleLinks, beginGuide, cancelGuide, dismissOffer, editor, feedback,
    importDone, offerError, pasteGuide, previewGuide,
    readGuide,
    get preview() { return offeredGuide?.b; },
  };
})();

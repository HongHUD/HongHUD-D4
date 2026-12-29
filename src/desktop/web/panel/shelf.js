const shelf = (() => {
  // The shelf carries summaries only. Opening a guide goes back through
  // native snapshot validation and the same overlay handoff as a new import.
  let cards = [], onlyStars = false, managing = false, openingId = null;

  function drawer(open) {
    $('shelf').dataset.open = String(open);
    $('scrim').hidden = !open;
    $('shelf-toggle').setAttribute('aria-expanded',String(open));
    if (open) $('guide-search').focus();
  }
  function guideCommand(card, action) {
    const cmd = {guide:card.id, action, build_key:session.buildKey ?? 0};
    if (action==='star') cmd.on = !card.starred;
    send(cmd);
  }

  // The host revalidates a stored guide before showing it. Mark the row until
  // the shelf comes back so the click is not silent.
  function opening(card) {
    openingId = card.id;
    drawer(false);
    guidance.setGuidance('正在打开「' + (card.title || card.id) + '」…');
    drawShelf();
  }
  const updates=new Set();
  function updateBadge(id,changed){
    if(changed)updates.add(id);else updates.delete(id);
    drawShelf();
  }
  function guideTools(title){
    const modal=$('guide-tools'),body=$('tools-content');
    $('tools-title').textContent=title;
    body.replaceChildren();
    if(!modal.open)modal.showModal();
    return body;
  }
  $('tools-close').onclick=()=>$('guide-tools').close();
  function historyList(id,rows){
    const body=guideTools('历史版本 · '+id);
    body.append(node('p',rows.length?'选择版本查看差异，恢复前会保留当前版本。':'暂无历史版本。更新后最多保留最近 10 版。'));
    for(const row of rows){
      const button=action('',()=>{
        $('guide-tools').close();
        send({guide:id,action:'version',stamp:row.stamp});
      },'version-row');
      button.append(node('b',planName(row.name,row.variant)),node('small',new Date(row.stamp).toLocaleString('zh-CN')+' 归档 · 修订 '+(row.revision||'未知')));
      body.append(button);
    }
  }
  $('versions').onclick=()=>send({guide:session.build.bd,action:'history'});
  function removedGuide(id){
    const toast=$('import-toast');
    toast.replaceChildren('已移除 '+id,action('撤销',()=>{
      toast.hidden=true;
      send({guide:id,action:'undo'});
    },'quiet'));
    showToast(toast, 10000);
  }
  function guideMenu(c){
    const body=guideTools(c.title||c.id);
    const link=c.url||'https://www.d2core.com/d4/planner?bd='+c.id;
    const input=node('input','');
    input.maxLength=160;input.placeholder='添加本机备注';input.value=c.note||'';
    input.setAttribute('aria-label','攻略备注');
    const close=()=>$('guide-tools').close();
    const run=(action,extra={})=>{close();send({guide:c.id,action,...extra});};
    function copy(value){
      const field=node('input','');
      field.value=value;field.readOnly=true;body.append(field);field.select();
      if(document.execCommand('copy')){close();importFlow.importDone('已复制到剪贴板');}
      else field.title='按 Ctrl + C 复制';
    }
    body.append(node('p',(c.platform||c.id)+' · '+planName(c.name,c.variant)),input,
      action('保存备注',()=>run('note',{text:input.value.trim()}),'primary'),
      action('检查更新',()=>{close();importFlow.beginGuide();importFlow.readGuide(c.url||c.id,true);},'secondary'),
      action('历史版本',()=>run('history'),'secondary'),
      action('打开原始页面 ↗',()=>run('source'),'secondary'),
      action('复制攻略链接',()=>copy(link),'secondary'));
    if(!c.url)body.append(action('复制编号',()=>copy(c.id),'secondary'));
  }

  let cancelShelfDrag;
  function startShelfDrag(e,row,card) {
    if(e.button!==0 || !e.isPrimary || e.target.closest('.shelf-action,.guide-more') || openingId)return;
    cancelShelfDrag?.();
    const list=$('guide-list'), rect=row.getBoundingClientRect();
    const rows=/** @type {HTMLElement[]} */ (Array.from(list.querySelectorAll('.shelf-row')));
    const groups=[true,false].map(on=>rows.filter(r=>r.dataset.starred===String(on)));
    let ghost,marker,zone,frame,drop,point=e;
    function start(){
      row.setPointerCapture(e.pointerId);
      ghost=row.cloneNode(true);
      ghost.classList.add('shelf-ghost');
      ghost.inert=true;
      ghost.style.width=rect.width+'px';
      marker=node('div','','shelf-marker');
      document.body.append(ghost,marker);
      row.classList.add('shelf-moving');
      if(!groups[0].length || !groups[1].length){
        zone=node('div',groups[0].length?'拖到这里取消收藏':'★ 拖到这里收藏','shelf-drop');
        if(groups[0].length)list.append(zone);
        else list.prepend(zone);
      }
    }
    function locate(){
      const {clientX:x,clientY:y}=point, box=list.getBoundingClientRect();
      ghost.style.left=rect.left+x-e.clientX+'px';
      ghost.style.top=rect.top+y-e.clientY+'px';
      marker.hidden=true;
      drop=null;
      zone?.classList.remove('over');
      if(x<box.left || x>box.right || y<box.top || y>box.bottom)return;
      const divider=list.querySelector('.shelf-divider')?.getBoundingClientRect();
      const on=divider?y<(divider.top+divider.bottom)/2:
        !groups[0].length?y<zone.getBoundingClientRect().bottom:
        !zone || y<zone.getBoundingClientRect().top;
      const targets=groups[on?0:1];
      if(!targets.length){
        zone.classList.add('over');
        drop={on,anchor:null,after:false};
        return;
      }
      // Use a neighbor ID, never a filtered index in the persisted list.
      const target=targets.find(r=>y<=r.getBoundingClientRect().bottom) || targets.at(-1);
      if(target===row)return;
      const bounds=target.getBoundingClientRect(), after=y>(bounds.top+bounds.bottom)/2;
      drop={on,anchor:target.dataset.id,after};
      marker.style.left=bounds.left+'px';
      marker.style.width=bounds.width+'px';
      marker.style.top=Math.max(box.top,Math.min(box.bottom-2,after?bounds.bottom:bounds.top))+'px';
      marker.hidden=false;
    }
    function scroll(){
      const box=list.getBoundingClientRect(), {clientX:x,clientY:y}=point;
      if(x>=box.left && x<=box.right && y>=box.top && y<=box.bottom){
        const prev=list.scrollTop;
        list.scrollTop+=y<box.top+24?-7:y>box.bottom-24?7:0;
        if(prev!==list.scrollTop)locate();
      }
      frame=requestAnimationFrame(scroll);
    }
    function move(event){
      if(event.pointerId!==e.pointerId)return;
      if(!ghost){
        if(Math.hypot(event.clientX-e.clientX,event.clientY-e.clientY)<6)return;
        start();
        scroll();
      }
      point=event;
      locate();
    }
    function finish(event){
      if(event.pointerId!==e.pointerId)return;
      if(ghost){point=event;locate();}
      cancel();
      if(drop)send({guide:card.id,action:'move',build_key:session.buildKey??0,...drop});
    }
    function key(event){if(event.key==='Escape')cancel();}
    function cancel(){
      cancelShelfDrag=null;
      window.removeEventListener('pointermove',move);
      window.removeEventListener('pointerup',finish);
      window.removeEventListener('pointercancel',cancel);
      window.removeEventListener('blur',cancel);
      window.removeEventListener('keydown',key);
      if(!ghost)return;
      cancelAnimationFrame(frame);
      ghost.remove();marker.remove();zone?.remove();
      row.classList.remove('shelf-moving');
      // Keep capture through pointerup even after Escape so the button won't receive a click.
    }
    cancelShelfDrag=cancel;
    window.addEventListener('pointermove',move);
    window.addEventListener('pointerup',finish);
    window.addEventListener('pointercancel',cancel);
    window.addEventListener('blur',cancel);
    window.addEventListener('keydown',key);
  }
  function drawShelf() {
    cancelShelfDrag?.();
    const klass = $('guide-class').value;
    const query = $('guide-search').value.trim().toLowerCase();
    const list = $('guide-list');
    const season=$('guide-season').value;
    const shown = cards.filter(c=>(!season||String(c.season)===season)&&(!klass || c.class===klass) && (!onlyStars || c.starred) &&
      [c.title,c.note,c.id,c.name,c.url,c.platform,c.season && 'S'+c.season,classes[c.class],c.class].some(v=>String(v||'').toLowerCase().includes(query)));
    $('shelf-count').textContent = String(shown.length);
    $('shelf-empty').hidden = Boolean(shown.length);
    $('empty-shelf-text').textContent = !cards.length ? '导入后自动保存到本机' :
      onlyStars && !cards.some(c=>c.starred) ? '点击星标，收藏常用攻略' : '没有匹配的攻略';
    $('clear-filters').hidden = !cards.length;
    $('only-stars').setAttribute('aria-pressed',String(onlyStars));
    $('manage').setAttribute('aria-pressed',String(managing));
    $('manage').textContent = managing ? '完成' : '管理';
    $('manage').disabled = !cards.some(c=>c.id!==session.build?.bd);
    const rows = [];
    for (const starred of [true,false]) {
      const group = shown.filter(c=>Boolean(c.starred)===starred);
      if (!group.length) continue;
      if(!starred && rows.length)rows.push(node('div','','shelf-divider'));
      for (const c of group) {
        const active = c.id === session.build?.bd;
        const row = node('div','','shelf-row');
        row.dataset.id=c.id;
        row.dataset.starred=String(starred);
        row.onpointerdown=e=>startShelfDrag(e,row,c);
        row.ondragstart=e=>e.preventDefault();
        const open = node('button','','guide-open');
        const title = c.title || c.id;
        const label = classes[c.class] || c.class || '未知职业';
        row.dataset.active = String(active);
        row.dataset.pending = String(c.id === openingId);
        open.title = title+' · '+(c.platform||c.id)+' · '+planName(c.name||'',c.variant);
        if (active) open.setAttribute('aria-current','true');
        const info = node('span','','guide-info');
        const {heading,credit} = splitTitle(title);
        const meta = [label,c.season&&'S'+c.season,credit,c.platform||c.id,!c.complete&&'部分'];
        open.setAttribute('aria-label',open.title);
        info.append(node('b',heading),node('small',meta.filter(Boolean).join(' · ')));
        const status=[active&&'使用中',updates.has(c.id)&&'有更新',c.note].filter(Boolean).join(' · ');
        if(status)info.append(node('small',status,'guide-status'));
        catalogs.tint(open,c.class);
        open.append(catalogs.seal(c.class),info);
        open.onclick = ()=>{
          if (!active) { opening(c); guideCommand(c,'open'); }
          else { drawer(false); $('reading').scrollTop = 0; }
        };
        const remove = managing && !active;
        const action = node('button',remove?'×':c.starred?'★':'☆','shelf-action');
        action.title = remove ? '移除本机副本' : c.starred ? '取消收藏' : '收藏攻略';
        action.setAttribute('aria-label',action.title+' '+title);
        if (!remove) action.setAttribute('aria-pressed',String(c.starred));
        action.onclick = ()=>{
          if (!remove) return guideCommand(c,'star');
          $('forget-description').textContent = title+' · '+c.id;
          $('confirm-forget').onclick = ()=>guideCommand(c,'forget');
          $('forget-guide').showModal();
        };
        const more=node('button','⋯','guide-more');
        more.setAttribute('aria-label','攻略操作 '+c.id);
        more.onclick=()=>guideMenu(c);
        row.oncontextmenu=e=>{e.preventDefault();guideMenu(c);};
        row.append(open,action,more);
        rows.push(row);
      }
    }
    list.replaceChildren(...rows);
    if (openingId) rows.find(r => r.dataset.pending === 'true')?.querySelector('button').focus();
    const current = cards.find(c=>c.id===session.build?.bd);
    const star = $('star-current');
    star.hidden = !current;
    if (current) {
      star.textContent = current.starred ? '★ 已收藏' : '☆ 收藏';
      star.setAttribute('aria-pressed',String(current.starred));
      star.onclick = ()=>guideCommand(current,'star');
    }
  }
  function setShelf(entries,error) {
    if (openingId) { if (error) drawer(true); openingId = null; if (session.build) guidance.updateGuidance(); else guidance.setGuidance(''); }
    cards = entries;
    const season=$('guide-season'),last=season.value;
    const seasons=[...new Set(cards.map(c=>c.season).filter(Boolean).map(String))].sort((a,b)=>b-a);
    season.replaceChildren(new Option('全部赛季',''),...seasons.map(n=>new Option('S'+n,n)));
    if(seasons.includes(last))season.value=last;
    if (!cards.some(c=>c.id!==session.build?.bd)) managing = false;
    const select = $('guide-class'), previous = select.value;
    const keys = [...new Set(cards.map(c=>c.class).filter(Boolean))];
    select.replaceChildren(new Option('全部职业',''),...keys.map(k=>new Option(classes[k] || k,k)));
    if (keys.includes(previous)) select.value = previous;
    $('shelf-error').textContent = error || '';
    $('shelf-error').hidden = !error;
    drawShelf();
  }
  $('guide-search').oninput = $('guide-class').onchange = $('guide-season').onchange = drawShelf;
  $('only-stars').onclick = ()=>{onlyStars = !onlyStars; drawShelf();};
  $('manage').onclick = ()=>{managing = !managing; drawShelf();};
  $('clear-filters').onclick = ()=>{
    onlyStars = false;
    $('guide-season').value = $('guide-class').value = $('guide-search').value = '';
    drawShelf();
  };
  $('shelf-toggle').onclick = ()=>drawer(true);
  $('shelf-close').onclick = $('scrim').onclick = ()=>drawer(false);
  $('shelf').onkeydown = e=>{if (e.key==='Escape') {drawer(false);$('shelf-toggle').focus();}};

  function rememberVariant(i) {
    const card = cards.find(c=>c.id===session.build.bd);
    if (card && (session.build.source?.issues?.length===0 || !card.complete)) {
      card.variant = i;
      card.name = session.variant().name;
      drawShelf();
    }
  }

  return {
    drawer, historyList, rememberVariant, removedGuide, setShelf, updateBadge,
  };
})();

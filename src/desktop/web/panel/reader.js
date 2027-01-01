/** @param {() => string} gearHint @param {() => void} refreshTargetCards */
function createReader(gearHint, refreshTargetCards) {
  const tabs = /** @type {HTMLButtonElement[]} */ ([...document.querySelectorAll('[role=tab]')]);
  let classHints = [];

  // Keep the selected index, pinning and keyboard focus in the reader.
  // Item renderers only associate their actual buttons with a slot.
  function wireGearTarget(target,index,inlay) {
    target.onpointerenter=e=>{
      if(e.pointerType==='mouse'&&wide.matches&&!(session.choices.gear>=0))renderDetail(index,inlay);
    };
    target.onpointerleave=()=>{
      if(session.category==='gear'&&wide.matches&&!(session.choices.gear>=0))renderDetail();
    };
    target.onclick=()=>{
      session.choices.gear=session.choices.gear===index&&session.choices.inlay===inlay?-1:index;
      session.choices.inlay=session.choices.gear<0?undefined:inlay;
      renderDetail();
    };
  }
  function wireTalismanTarget(mark,index) {
    wireGearTarget(mark,index);
    mark.onfocus=()=>{if(mark.matches(':focus-visible')&&session.choices.gear<0)renderDetail(index);};
    mark.onblur=()=>{if(session.category==='gear'&&session.choices.gear<0)renderDetail();};
  }
  function chooseSkill(index) {
    if (index !== undefined) session.choices.skills=index;
    guidance.updateGuidance();
  }

  function renderDetail(hoverIndex,inlay=Number.isInteger(hoverIndex)?undefined:session.choices.inlay) {
    guidance.updateGuidance();
    const index = Number.isInteger(hoverIndex) ? hoverIndex : session.choices[session.category];
    const item = guideModel.items(session.category)[index];
    detail.remove();
    const rows = $('slots').children;
    for (let i=0; i<rows.length; i++) {
      const targets=[rows[i].firstElementChild,...(rows[i].querySelectorAll?.('.inlay')||[])];
      targets.forEach((button,j)=>{
        const expanded=i===index && j===(inlay==null?0:inlay+1);
        button.setAttribute('aria-expanded',String(expanded));
        if(expanded)button.setAttribute('aria-controls',detail.id);
        else button.removeAttribute('aria-controls');
      });
    }
    detail.removeAttribute('popover');
    delete detail.dataset.grade;
    if(session.category==='gear'){
      const host=$('detail-host');
      if(rows.length && !host.firstElementChild)host.append(skillView.emblem());
      const socket=index-rows.length;
      let button;
      for(const mark of $('talisman')?.querySelectorAll?.('button')||[]){
        const expanded=Number(mark.dataset.slot)===socket;
        mark.setAttribute('aria-expanded',String(expanded));
        if(expanded)button=mark;
      }
      const pinned=!Number.isInteger(hoverIndex);
      if(button)talisman.talismanCard(talisman.talismanModel(session.variant(),session.build),socket,pinned);
      else if(!item)return;
      else if(inlay==null)equipment.itemCard(item,pinned);
      else equipment.socketCard(equipment.socketEntries(item)[inlay],item,pinned);
      button??=inlay==null?rows[index].firstElementChild:rows[index].querySelectorAll('.inlay')[inlay];
      if(pinned){
        const close=node('button','×','dismiss-piece');
        close.setAttribute('aria-label','关闭装备详情');
        close.onclick=()=>{session.choices.gear=-1;session.choices.inlay=undefined;renderDetail();button.focus({preventScroll:true});};
        detail.append(close);
      }
      detail.setAttribute('popover','manual');
      $('reader').append(detail);
      detail.showPopover?.();
      equipment.placeItem(button);
      document.fonts?.ready.then(()=>{
        if(detail.isConnected&&button.isConnected&&button.getAttribute('aria-expanded')==='true')equipment.placeItem(button);
      });
      return;
    }
    if (!item) return;
    const [label,name] = guideModel.rowText(item,index);
    detail.replaceChildren();
    if(session.category!=='warplan')detail.append(node('span',pages[session.category].title,'detail-label'));
    detail.append(node('h3',name));
    if (session.category==='skills') {
      addFacts('攻略投入',[item.points + ' 点']);
      if (item.maxRanks != null) detail.append(node('p','节点等级上限：' + item.maxRanks));
    } else if (session.category==='warplan') warplan.warDetail(item);
    else boardView.boardDetail(item,index);
    // The detail pane scrolls on its own, so a new item starts at its top.
    if (wide.matches) $('detail-host').scrollTop = 0;
    (wide.matches ? $('detail-host') : rows[index]).append(detail);
    if (session.category==='warplan' && wide.matches) detail.scrollIntoView({block:'nearest'});
  }

  let comparing = false;
  function gearMode(compare) {
    if(detail.dataset.grade){detail.remove();session.choices.gear=-1;session.choices.inlay=undefined;}
    comparing = compare;
    $('reader').dataset.mode = compare ? 'compare' : 'overview';
    $('overview').setAttribute('aria-pressed',String(!compare));
    $('compare').setAttribute('aria-pressed',String(compare));
  }
  $('overview').onclick = ()=>gearMode(false);
  $('compare').onclick = ()=>{
    if (!comparing && session.build) send({usage_tab:'compare',build_key:session.buildKey});
    gearMode(true);
  };
  function openTab(page) {
    const changed = page !== session.category;
    browse(page);
    if (changed && session.build) send({usage_tab:page,build_key:session.buildKey});
  }
  function browse(page) {
    detail.remove();
    mapView.popover.remove();
    session.category = page;
    if(page!=='gear'&&$('talisman'))$('talisman').hidden=true;
    const entries = guideModel.items(page);
    $('gear-modes').hidden = page!=='gear' || !entries.length;
    gearMode(page==='gear' && !entries.length ? false : comparing);
    for (const tab of tabs) {
      const active = tab.dataset.page === page;
      tab.setAttribute('aria-selected',String(active));
      tab.tabIndex = active ? 0 : -1;
    }
    $('reader').setAttribute('aria-labelledby','tab-' + page);
    $('list-title').textContent = pages[page].title;
    const hint = page === 'skills' && classHints[session.variantIndex];
    $('class-hint').hidden = !hint;
    $('class-hint').textContent = hint ? '攻略目标 · ' + hint : '';
    $('context-hint').textContent = {gear:gearHint(),skills:'金框 · 技能　青色或绿色轮廓 · 分支',boards:'金色 · 节点　紫色 · 雕文　青色 · 接门',warplan:'与游戏右侧页签顺序一致 · 图中为最终目标点数'}[page];
    $('empty').hidden = entries.length > 0;
    $('empty').textContent = entries.length ? '' : guideModel.emptyText(page);
    if (!entries.length) $('context-hint').textContent='';
    if (page==='boards' && session.variant().paragonPartial) $('context-hint').textContent=boardView.partialBoardText();
    if (page === 'skills' && session.variant().unmatched) $('context-hint').textContent += ' · ' + session.variant().unmatched + ' 个节点未匹配';
    skillView.disconnect();
    $('atlas').hidden=true;
    $('atlas').replaceChildren();
    if ($('slots').parentElement) $('slots').parentElement.hidden=!entries.length && !(page==='gear' && talisman.talismanModel(session.variant(),session.build));
    if(page==='merc'){
      mercenaries.mercenaryAtlas();
      guidance.updateGuidance();
      return;
    }
    if(page==='boards'&&boardView.boardAtlas(entries)){
      $('list-title').textContent='巅峰盘';
      $('context-hint').textContent='攻略路线 · '+entries.reduce((n,b)=>n+b.selected.length,0)+' 个节点　选择盘名放大';
      return;
    }
    if (page==='skills' && skillView.skillTree(entries, chooseSkill)) {
      $('list-title').textContent='技能树';
      $('context-hint').textContent='攻略目标 · '+entries.length+' 个节点　滚轮缩放，拖动平移'+(session.variant().unmatched?'　'+session.variant().unmatched+' 未匹配':'');
      return;
    }
    const rows = entries.map((item,index)=>{
      const row = document.createElement('div'), button = document.createElement('button');
      const [label,name] = guideModel.rowText(item,index);
      button.className = 'slot';
      if (page==='warplan' && warplan.warPlan(item)) button.className += ' has-plan';
      if (page==='gear') {
        equipment.gearCard(row,button,item,index,wireGearTarget);
      }
      else if(page==='warplan'){
        const heading=node('span','','war-heading');
        heading.append(catalogs.art('war-'+item.icon,'branch-icon'),node('span',name,'slot-name'),node('span',label,'slot-place'));
        button.append(heading);
        warplan.warMap(item,warplan.warPlan(item)||{},button,true);
      }
      else button.append(node('span',label,'slot-place'),node('span',name,'slot-name'),document.createElement('i'));
      if(page!=='gear')button.onclick = () => {
        session.choices[page] = index === session.choices[page] && (page==='gear'||!wide.matches) ? -1 : index;
        renderDetail();
      };
      button.onkeydown = event => {
        const step = page==='warplan' && wide.matches ?
          {ArrowUp:-3,ArrowDown:3,ArrowLeft:-1,ArrowRight:1}[event.key] : {ArrowUp:-1,ArrowDown:1}[event.key];
        if (!step) return;
        event.preventDefault();
        session.choices.inlay=undefined;
        session.choices[page] = (index + step + entries.length) % entries.length;
        $('slots').children[session.choices[page]].querySelector('button').focus();
        renderDetail();
      };
      if (page!=='gear') row.append(button);
      return row;
    });
    $('detail-host').replaceChildren();
    if(page==='gear')equipment.placeWeapons(rows,entries);
    $('slots').replaceChildren(...rows);
    talisman.talismanPanel(entries.length,wireTalismanTarget);
    $('slots').scrollTop = 0;
    renderDetail();
  }
  function coreUpdated(bd, keys) {
    if (session.build?.bd !== bd) return;
    session.build.coreAffixes = keys;
    equipment.syncCoreChoices(keys);
  }
  function selected(i) {
    if (!session.build.variants[i]) return;
    session.variantIndex = i;
    refreshTargetCards();
    shelf.rememberVariant(i);
    session.choices = {gear:-1,skills:0,boards:0,warplan:session.category==='warplan' ? session.choices.warplan ?? 0 : Math.max(0,warplan.warBranches.findIndex(b=>warplan.warPlan(b)))};
    $('variants').value = String(i);
    for (const tab of tabs) {
      const page = tab.dataset.page;
      const count=page==='warplan'?warplan.warBranches.filter(b=>warplan.warPlan(b)).length:guideModel.items(page).length;
      const empty=count===0 && guideModel.emptyText(page)===pages[page].empty;
      tab.querySelector('small').textContent = empty ? '未配置' :
        page==='gear' && !count && talisman.talismanModel(session.variant(),session.build) ? '护身符栏' :
        page==='warplan' && warplan.warBranches.length ? count+' / '+warplan.warBranches.length : count+' '+pages[page].unit;
    }
    browse(session.category);
  }
  function show(b,i,key,cached,backup,hints=[],plans={}) {
    classHints = hints;
    $('reading').scrollTop = 0;
    setShelfOpen(false);
    const moveFocus = $('importer').contains(document.activeElement) || $('offer').contains(document.activeElement);
    $('offer').hidden = true;
    session.build = b;
    catalogs.tint($('reading'),b.class);
    $('reader').style?.setProperty('--portrait','url("'+catalogs.artUrl('portrait-'+b.class)+'")');
    $('reader').style?.setProperty('--class-bg','url("'+catalogs.artUrl('bg-'+b.class)+'")');
    session.buildKey = key;
    warplan.setBranches(b, plans);
    session.choices = {};
    session.category = Object.keys(pages).find(page => page==='gear' ? equipment.gearRows(b.variants[i]).length : page==='merc' ? b.variants[i].source?.mercenary?.primary : page==='warplan' ?
      warplan.warBranches.some(branch=>warplan.warPlan(branch,i)) : b.variants[i][pages[page].key]?.length) || 'gear';
    $('active').hidden = $('library').hidden = $('history').hidden = $('highlight').hidden = false;
    $('welcome').hidden = true;
    $('entry').value = b.source?.url||b.bd;
    const source = b.source;
    $('open-source').hidden=false;
    $('open-article').hidden=!source?.articleUrl;
    $('source').textContent = [classes[b.class] || b.class,!source?.url&&b.bd,source?.season != null ? 'S' + source.season : '',source?.channel].filter(Boolean).join(' · ');
    $('snapshot').hidden = false;
    $('snapshot-info').textContent = source ? (cached ? '本机缓存' : source.platform||'暗黑核') + ' · 修订 ' + source.revision : '旧版缓存 · 来源修订未知';
    const issues = source?.issues || [];
    $('import-issues').hidden = !issues.length;
    $('import-issues').open = false;
    $('issue-count').textContent = '部分导入 · 查看 ' + issues.length + ' 项未确认内容';
    $('issue-list').replaceChildren(...issues.map(issue => node('li',issue)));
    const canRestore = !!b.bd && backup === b.bd;
    $('restore').hidden = !canRestore;
    $('restore').textContent = canRestore ? '恢复本攻略完整版本' : '';
    const title = b.title || b.bd;
    const {heading,credit} = splitTitle(title);
    $('headline').textContent = heading;
    if (credit) $('source').textContent += '  /  ' + credit;
    $('refresh').title = $('snapshot-info').textContent;
    guidance.beginConnection();
    $('variants').replaceChildren(...b.variants.map((v,index)=>new Option(planName(v.name,index),index)));
    importFlow.feedback('导入后自动保存到本机，可随时切回其他攻略。',false);
    selected(i);
    importFlow.editor(false);
    guidance.connecting();
    if (moveFocus) $('variants').focus();
  }
  function closeItem(){
    if(session.category!=='gear'||!detail.isConnected)return;
    const close=/** @type {HTMLButtonElement} */ (detail.querySelector('.dismiss-piece'));
    if(close)close.click();else renderDetail();
  }
  document.addEventListener?.('keydown',e=>{if(e.key==='Escape')closeItem();});
  document.addEventListener?.('pointerdown',e=>{
    if(e.target instanceof Element && session.category==='gear'&&detail.isConnected&&!detail.contains(e.target)&&!e.target.closest('.piece .slot,.piece .inlay,#talisman button')){
      session.choices.gear=-1;session.choices.inlay=undefined;
      renderDetail();
    }
  });
  window.addEventListener?.('resize',closeItem);
  tabs.forEach((tab,index)=>{
    tab.onclick = ()=>openTab(tab.dataset.page);
    tab.onkeydown = event => {
      let next = {ArrowLeft:(index+tabs.length-1)%tabs.length,ArrowRight:(index+1)%tabs.length,Home:0,End:tabs.length-1}[event.key];
      if (next == null) return;
      event.preventDefault();
      tabs[next].focus();
      openTab(tabs[next].dataset.page);
    };
  });
  wide.addEventListener('change',()=>{
    if (!session.build || !$('atlas').hidden) return;
    if (session.category!=='gear' && wide.matches && session.choices[session.category] < 0) session.choices[session.category] = 0;
    renderDetail();
  });
  $('variants').onchange = event => {
    const requested = Number(/** @type {HTMLSelectElement} */ (event.target).value);
    $('variants').value = String(session.variantIndex);
    send({variant:requested,build_key:session.buildKey});
  };
  $('recover').onclick = () => send({variant:session.variantIndex,build_key:session.buildKey});

  return {
    browse, coreUpdated, renderDetail, selected, show,
  };
}

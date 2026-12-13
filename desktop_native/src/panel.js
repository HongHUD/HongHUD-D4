'use strict';
/* OVERLAY_STATES */
const $ = id => document.getElementById(id);
const send = message => window.ipc.postMessage(JSON.stringify(message));
const wide = window.matchMedia('(min-width:760px)');
const classes = {Barbarian:'野蛮人', Druid:'德鲁伊', Necromancer:'死灵法师', Rogue:'游侠', Sorcerer:'巫师', Spiritborn:'灵巫', Paladin:'圣骑士', Warlock:'术士'};
const stateId = Object.fromEntries(Object.entries(overlayStates).map(([name, [id]]) => [name, id]));
const states = Object.fromEntries(Object.values(overlayStates).map(([id, tone, label]) => [id, [tone, label]]));
let build = null;
let buildKey = null;
let classHints = [];
let variantIndex = 0;
let offerTicket = null;
let category = 'gear';
let guidanceStatus = '';
let choices = {};
const tabs = [...document.querySelectorAll('[role=tab]')];
const pages = {
  gear: {key:'gearAffixes', title:'目标装备', unit:'件', empty:'此方案没有列出目标装备。'},
  skills: {key:'nodes', title:'技能节点', unit:'个节点', empty:'此方案没有可显示的技能节点。'},
  boards: {key:'paragon', title:'巅峰盘顺序', unit:'块', empty:'此方案没有可显示的巅峰盘。'},
  warplan: {title:'战争计划分支',unit:'个分支',empty:'这份攻略未提供战争计划加点。'}
};
const detail = document.createElement('section');
detail.className = 'gear-detail';
detail.id = 'target-detail';

function node(tag, text, cls) {
  const el = document.createElement(tag);
  el.textContent = text;
  if (cls) el.className = cls;
  return el;
}
// The shelf carries summaries only. Opening a guide goes back through
// native snapshot validation and the same overlay handoff as a new import.
let cards = [], onlyStars = false, managing = false, openingId = null;
const seals = {
  Barbarian:'M3 4L8 8L12 5L16 8L21 4L19 12L16 11L15 18L12 22L9 18L8 11L5 12Z M9 12L12 14L15 12 M12 14V18',
  Rogue:'M3 14L6 7L12 2L18 7L21 14L12 22Z M5 14L12 10L19 14 M8 14L12 17L16 14',
  Druid:'M2 4Q2 11 9 10L12 6L15 10Q22 11 22 4 M6 3L6 8 M18 3L18 8 M5 12L9 14L12 21L15 14L19 12 M12 10V15',
  Necromancer:'M7 17L4 14L5 7L12 3L19 7L20 14L17 17H15V21H9V17Z M8 11L10 13H8Z M16 11L14 13H16Z M12 17V21',
  Sorcerer:'M12 2L16 9L22 12L16 15L12 22L8 15L2 12L8 9Z M12 8L14 12L12 16L10 12Z',
  Spiritborn:'M3 5L9 7L12 3L15 7L21 5L17 15L12 21L7 15Z M7 10L10 12L12 9L14 12L17 10 M10 15H14',
  Paladin:'M12 2L21 6L19 15L12 22L5 15L3 6Z M12 6V18 M7 10H17',
  Warlock:'M3 3L7 13L12 21L17 13L21 3L14 9L12 4L10 9Z M9 12L12 15L15 12'
};
// Shared 24-unit linework for the equipment index and detail crest.
const equipmentMarks = {
  头盔:'M3 11Q3 4 10 3L12 1L14 3Q21 4 21 11L19 18L14 21V13L19 10L12 12L5 10L10 13V21L5 18Z M10 3L12 9L14 3 M6 13L7 17 M18 13L17 17',
  胸甲:'M3 5L8 2Q12 8 16 2L21 5L18 10V19L12 22L6 19V10Z M6 10L12 13L18 10 M6 15L12 18L18 15 M12 13V18',
  手套:'M6 19L3 12Q2 9 5 10L7 12V5Q8 2 10 5V8V3Q12 1 13 3V8V4Q15 2 16 5V9V6Q19 4 19 8L18 15L16 19V22H7Z M7 18H16 M10 12L13 10L16 12L13 15Z',
  裤子:'M6 3H18L20 20L15 21L12 10L9 21L4 20Z M6 7H18 M5 16L10 17 M14 17L19 16',
  靴子:'M8 3H20L18 10L19 20H14L13 18L11 20H3Q2 17 7 15L10 12Z M9 7H19 M9 13L13 16 M3 18H10',
  护符:'M2 3L9 12 M22 3L15 12 M12 9L18 15L12 22L6 15Z M12 13L14 15L12 18L10 15Z',
  戒指:'M7 8L5 5L8 2H16L19 5L17 8 M5 5H19 M9 5L12 10L15 5 M12 8A7 7 0 1 1 11.99 8 M12 11A4 4 0 1 1 11.99 11',
  锤:'M3 6L7 2L18 13L14 17Z M3 6L2 9L4 11L8 7 M13 13L9 16L11 19L14 17 M14 9L20 3L22 5L16 11 M9 12L3 19L5 21L11 15',
  剑:'M8 13L16 4L22 2L20 8L11 16 M5 11L13 19 M3 19L8 14L10 16L5 21Z M10 14L18 6',
  法器:'M12 2L15 8L21 12L15 16L12 22L9 16L3 12L9 8Z M12 8L15 12L12 16L9 12Z'
};
function equipmentMark(label) {
  const key = Object.keys(equipmentMarks).find(k=>label.includes(k)) || '法器';
  return lineMark(equipmentMarks[key],'equipment-mark');
}
function lineMark(d,cls) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
  const path = document.createElementNS(svg.namespaceURI,'path');
  svg.setAttribute('viewBox','0 0 24 24');
  svg.setAttribute('aria-hidden','true');
  path.setAttribute('d',d);
  svg.append(path);
  const badge = node('span','',cls);
  badge.append(svg);
  return badge;
}
function seal(key) {
  const badge = lineMark(seals[key] || seals.Sorcerer,'seal');
  badge.dataset.hero = key;
  return badge;
}
function drawer(open) {
  $('shelf').dataset.open = String(open);
  $('scrim').hidden = !open;
  $('shelf-toggle').setAttribute('aria-expanded',String(open));
  if (open) $('guide-search').focus();
}
function guideCommand(card, action) {
  const cmd = {guide:card.id, action, build_key:buildKey ?? 0};
  if (action==='star') cmd.on = !card.starred;
  send(cmd);
}
function splitTitle(title) {
  const prefix = title.match(/^【([^】]{1,24})】\s*(?=\S)/);
  return {heading:prefix ? title.slice(prefix[0].length) : title, credit:prefix?.[1]};
}
// The host revalidates a stored guide before showing it. Mark the row until
// the shelf comes back so the click is not silent.
function opening(card) {
  openingId = card.id;
  drawer(false);
  setGuidance('正在打开「' + (card.title || card.id) + '」…');
  drawShelf();
}
function drawShelf() {
  const klass = $('guide-class').value;
  const query = $('guide-search').value.trim().toLowerCase();
  const list = $('guide-list');
  const shown = cards.filter(c=>(!klass || c.class===klass) && (!onlyStars || c.starred) &&
    [c.title,c.id,c.name,c.season && 'S'+c.season,classes[c.class],c.class].some(v=>String(v||'').toLowerCase().includes(query)));
  $('shelf-count').textContent = shown.length;
  $('shelf-empty').hidden = Boolean(shown.length);
  $('empty-shelf-text').textContent = !cards.length ? '导入后自动保存到本机' :
    onlyStars && !cards.some(c=>c.starred) ? '点击星标，收藏常用攻略' : '没有匹配的攻略';
  $('clear-filters').hidden = !cards.length;
  $('only-stars').setAttribute('aria-pressed',String(onlyStars));
  $('manage').setAttribute('aria-pressed',String(managing));
  $('manage').textContent = managing ? '完成' : '管理';
  $('manage').disabled = !cards.some(c=>c.id!==build?.bd);
  const rows = [];
  for (const starred of [true,false]) {
    const group = shown.filter(c=>Boolean(c.starred)===starred);
    if (!group.length) continue;
    // Group headings only earn their space once the list is long enough to scan.
    if (shown.length > 3) rows.push(node('h3',(starred?'我的收藏':'最近使用')+'  ·  '+group.length));
    for (const c of group) {
      const active = c.id === build?.bd;
      const row = node('div','','shelf-row');
      const open = node('button','','guide-open');
      const title = c.title || c.id;
      const label = classes[c.class] || c.class || '未知职业';
      row.dataset.active = String(active);
      row.dataset.pending = String(c.id === openingId);
      open.title = title+' · '+c.id+' · '+planName(c.name||'',c.variant);
      if (active) open.setAttribute('aria-current','true');
      const info = node('span','','guide-info');
      const {heading,credit} = splitTitle(title);
      const meta = [label, c.id, '第 '+(c.variant+1)+' 套', !c.complete && '部分', credit];
      open.setAttribute('aria-label',open.title);
      info.append(node('b',heading),node('small',meta.filter(Boolean).join(' · ')));
      open.append(seal(c.class),info);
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
      row.append(open,action);
      rows.push(row);
    }
  }
  list.replaceChildren(...rows);
  if (openingId) rows.find(r => r.dataset.pending === 'true')?.firstElementChild.focus();
  const current = cards.find(c=>c.id===build?.bd);
  const star = $('star-current');
  star.hidden = !current;
  if (current) {
    star.textContent = current.starred ? '★ 已收藏' : '☆ 收藏';
    star.setAttribute('aria-pressed',String(current.starred));
    star.onclick = ()=>guideCommand(current,'star');
  }
}
function setShelf(entries,error) {
  if (openingId) { openingId = null; if (build) updateGuidance(); else setGuidance(''); }
  cards = entries;
  if (!cards.some(c=>c.id!==build?.bd)) managing = false;
  const select = $('guide-class'), previous = select.value;
  const keys = [...new Set(cards.map(c=>c.class).filter(Boolean))];
  select.replaceChildren(new Option('全部职业',''),...keys.map(k=>new Option(classes[k] || k,k)));
  if (keys.includes(previous)) select.value = previous;
  $('shelf-error').textContent = error || '';
  $('shelf-error').hidden = !error;
  drawShelf();
}
$('guide-search').oninput = $('guide-class').onchange = drawShelf;
$('only-stars').onclick = ()=>{onlyStars = !onlyStars; drawShelf();};
$('manage').onclick = ()=>{managing = !managing; drawShelf();};
$('clear-filters').onclick = ()=>{
  onlyStars = false;
  $('guide-class').value = $('guide-search').value = '';
  drawShelf();
};
$('shelf-toggle').onclick = ()=>drawer(true);
$('shelf-close').onclick = $('scrim').onclick = ()=>drawer(false);
$('shelf').onkeydown = e=>{if (e.key==='Escape') {drawer(false);$('shelf-toggle').focus();}};
$('cancel-import').onclick = ()=>editor(false);

function setEngine(tone, label) {
  $('state').dataset.tone = tone;
  if ($('engine').textContent !== label) $('engine').textContent = label;
}
// The status bar carries the next step next to the engine state. A sentence
// that only repeats the state label adds nothing, so it stays hidden.
function setGuidance(text) {
  const next = text && text !== $('engine').textContent ? text : '';
  $('byline').textContent = next;
  $('byline').hidden = !next;
}
function updateGuidance() {
  if (!build) return;
  const item = items(category)[choices[category]];
  let next = guidanceStatus;
  if (!next && !item && !items(category).length) next = emptyText(category);
  if (!next && !item) next = '在游戏中打开对应面板，助手会自动识别。';
  if (!next && category === 'gear') next = '切回游戏，悬停' + item.slot + '，对照装备卡上的青色词条长条。';
  if (!next && category === 'skills') {
    next = '切回游戏，打开技能树，将「' + item.name + '」移入视野，' +
      (item.kind === 'skill' ? '核对金框标注的攻略点数。' : '核对对应分支的高亮轮廓。');
  }
  if (!next && category === 'boards') next = '切回游戏，打开巅峰盘并移到「' + boardName(item.id) + '」，核对节点、雕文和接门。';
  if (!next && category === 'warplan') next = '游戏左侧活动路线会变化。按右侧分支核对攻略，手柄移动后请露出多个节点。';
  setGuidance(next);
}
function connecting() {
  guidanceStatus = '配装已载入，正在连接识别引擎…';
  $('recover').hidden = true;
  $('visibility').textContent = '高亮状态待确认';
  $('highlight').dataset.on = 'false';
  $('last-match').textContent = '等待首次游戏内识别';
  $('history').hidden = true;
  setEngine('neutral','正在连接识别引擎…');
  updateGuidance();
}
function runtime(s) {
  if (!build) return;
  if (build.variants[s.variant] && variantIndex !== s.variant) selected(s.variant);
  $('recover').hidden = true;
  $('visibility').textContent = s.visible ? '高亮已开启' : '高亮已隐藏';
  $('highlight').dataset.on = String(s.visible === true);
  $('last-match').textContent = states[s.last_match]?.[1] || '等待首次游戏内识别';
  let [tone, label] = states[s.state] || ['neutral','等待识别游戏画面'];
  if (s.state === stateId.ClassMismatch) {
    tone = 'error';
    label = '职业不符 · 当前' + (classes[s.game_class] || '角色') + ' / 配装' + (classes[build.class] || build.class);
  } else if (!s.visible && s.state === stateId.Idle) {
    label = '识别已暂停 · 按 F9 恢复';
  }
  if (s.state === stateId.WaitingGame && s.last_problem) label += ' · 刚才在游戏中：' + s.last_problem;
  if (s.error || (s.state !== stateId.WaitingGame && s.visible && s.affix_issue)) {
    tone = 'error';
    label = s.error || s.affix_issue;
  }
  guidanceStatus = !s.visible ? '高亮已隐藏，按 F9 恢复。' : tone === 'error' ? label : '';
  if (s.state === stateId.WaitingParagonClass) guidanceStatus = label;
  // The footer only adds the previous match when it says something new.
  $('history').hidden = !states[s.last_match] || states[s.last_match][1] === label;
  setEngine(tone,label);
  updateGuidance();
}
function stopped(reason) {
  guidanceStatus = '识别引擎已停止。点击「重新启动」恢复游戏内高亮。';
  $('visibility').textContent = '高亮不可用';
  $('highlight').dataset.on = 'false';
  setEngine('error',reason);
  $('recover').hidden = !build;
  updateGuidance();
}
function editor(open, focus = false) {
  $('importer').hidden = !open;
  $('replace').setAttribute('aria-expanded', String(open));
  $('cancel-import').hidden = !build;
  if (open) {drawer(false); $('reading').scrollTop = 0;}
  if (focus) (open ? $('entry') : $('replace')).focus();
}
function feedback(text, busy, error = false) {
  $('form').setAttribute('aria-busy', String(busy));
  $('form').dataset.result = error ? 'error' : '';
  $('go').disabled = busy;
  $('go').textContent = busy ? '正在导入…' : '读取攻略';
  $('cancel-import').disabled = busy;
  $('entry').readOnly = busy;
  $('entry').setAttribute('aria-invalid', String(error));
  $('variants').disabled = busy;
  $('refresh').disabled = $('restore').disabled = $('replace').disabled = busy;
  $('feedback').textContent = text;
  if (error || busy) editor(true);
}
function dismissOffer() {
  offerTicket = null;
  $('offer').hidden = true;
  $('offer-options').replaceChildren();
  $('welcome').hidden = Boolean(build);
  if (!build) {
    $('source').textContent = '暗黑核配装';
    $('headline').textContent = '导入你的配装';
    setEngine('neutral','等待导入配装');
    $('byline').hidden = true;
  }
  feedback('输入暗黑核编号或公开分享链接。',false);
  editor(true,true);
}
function offerPlans(ticket,id,title,names,issues,refresh) {
  offerTicket = ticket;
  feedback('',false);
  $('importer').hidden = true;
  $('offer').hidden = false;
  $('welcome').hidden = true;
  $('refresh').disabled = $('restore').disabled = $('replace').disabled = $('variants').disabled = true;
  if (!build) {
    $('source').textContent = '暗黑核配装 / ' + id;
    $('headline').textContent = title || id;
    setEngine('neutral','等待选择方案');
    $('byline').textContent = '配装已读取，选择方案后开始游戏内高亮。';
  }
  $('offer-title').textContent = id + ' · 选择要使用的方案';
  let note = build ? '选定后替换当前配装，返回可继续使用原方案。' : '这份攻略包含 ' + names.length + ' 套方案。按角色的养成阶段选择，之后可随时切换。';
  if (refresh) note = '刷新后方案内容或顺序可能变化，请重新确认。' + note;
  if (issues.length) note = '部分导入 · ' + issues[0] + (issues.length > 1 ? ' 等 ' + issues.length + ' 项' : '') + '。' + note;
  $('offer-note').textContent = note;
  $('offer-options').replaceChildren(...names.map((name,i)=>{
    const button = node('button',planName(name,i));
    button.onclick = ()=>send({offer_ticket:ticket,choose_index:i});
    return button;
  }));
  $('offer-title').focus();
}
$('offer-back').onclick = ()=>send({offer_ticket:offerTicket});
$('offer').onkeydown = e=>{if(e.key==='Escape') $('offer-back').click();};
function variant() { return build.variants[variantIndex]; }
function planName(name,index) {
  return name === '方案 ' + (index + 1) ? name : '第 ' + (index + 1) + ' 套 · ' + name;
}
function emptyText(page) {
  if (page==='warplan' && (Object.keys(variant().source?.warplan || {}).length || build.warplanCatalog?.length) && !warBranches.length)
    return '战争计划目录未能读取，请刷新配装。';
  if (!build.source || build.source.issues?.length) return '本次未读到可展示的' + pages[page].title + '，请核对攻略或刷新配装。';
  return pages[page].empty;
}
// Match the nine game tabs by key even if the imported catalog is shuffled.
const warOrder = ['General','Whispers','NightmareDungeons','Helltide','Undercity',
  'BossLair','InfernalHordes','Pit','Seasonal_General'].map(k=>'Warplans_'+k);
let warBranches = [];
function warPlan(item, i = variantIndex) { return item.plans[i]; }
function warTotal(plan) { return Object.values(plan).reduce((a,b)=>a+b,0); }
function warMap(branch, plan, host) {
  const svg = (tag, attrs) => {
    const el = document.createElementNS('http://www.w3.org/2000/svg',tag);
    for (const [key,value] of Object.entries(attrs)) el.setAttribute(key,String(value));
    return el;
  };
  const nodes = [...branch.nodes].sort((a,b)=>a.y-b.y || a.x-b.x);
  const positions = new Map(nodes.map(n=>[n.id,{x:n.x*.1,y:n.y*.1875}]));
  const axis = key => {
    const values = [...positions.values()].map(p=>p[key]);
    return [Math.min(...values)-42,Math.max(...values)+42];
  };
  const [l,r] = axis('x'), [t,b] = axis('y');
  const chart = svg('svg',{viewBox:[l,t,r-l,b-t].join(' '),role:'group','aria-label':branch.name+'攻略加点图'});
  const grid = node('div','','plan-grid'), list = node('div','','plan-list');
  const info = node('p','金色数字为攻略目标点数，菱形为选择节点。','plan-caption');
  info.setAttribute('aria-live','polite');
  const parts = new Map();
  function highlight(n) {
    for (const [id,els] of parts) for (const el of els) el.classList.toggle('pointed',id===n.id);
    info.textContent = n.name+' · '+(plan[n.id] ? '攻略 '+plan[n.id]+' 点' : '攻略未选')+
      ' · 上限 '+n.ranks+' 点'+(n.type==='choice' ? ' · 选择节点' : '');
  }
  for (const [a,b] of branch.edges) {
    const u=positions.get(a), v=positions.get(b);
    chart.append(svg('line',{x1:u.x,y1:u.y,x2:v.x,y2:v.y}));
  }
  for (const n of nodes) {
    const {x,y} = positions.get(n.id);
    const rank = plan[n.id];
    const group = svg('g',{transform:'translate('+x+' '+y+')',class:rank?'planned':n.type});
    chart.append(group);
    if (n.type==='joint') { group.append(svg('circle',{r:8})); continue; }
    const diamond = n.type==='choice' || n.type==='root';
    group.append(diamond ? svg('path',{d:'M0 -36 L36 0 L0 36 L-36 0 Z'}) : svg('circle',{r:28}));
    const text = svg('text',{y:1,'text-anchor':'middle','dominant-baseline':'central'});
    text.textContent = n.type==='root' ? '起' : rank || '';
    group.append(text);
    if (n.type==='root') continue;
    const title = svg('title',{});
    title.textContent = n.name+(rank ? ' · '+rank+' 点' : ' · 攻略未选');
    group.append(title);
    group.onpointerenter = group.onclick = ()=>highlight(n);
    parts.set(n.id,[group]);
    if (!rank) continue;
    const button = node('button','','plan-node');
    button.append(node('span',n.name),node('strong',rank+' 点'));
    button.onpointerenter = button.onfocus = button.onclick = ()=>highlight(n);
    parts.get(n.id).push(button);
    list.append(button);
  }
  grid.append(chart,list);
  host.append(grid,info);
}
function warDetail(item) {
  const active = warPlan(item);
  if (!active) detail.append(node('p',active===false ?
    '此分支数据未通过校验，请刷新配装。' : '当前方案未提供此分支加点，游戏内不显示目标。','plan-notice'));
  const alternatives = item.plans.flatMap((plan,i)=>plan && i!==variantIndex ? [i] : []);
  const body = node('div','');
  function preview(i) {
    body.replaceChildren();
    const plan = warPlan(item,i);
    if (!plan) return;
    const summary = Object.keys(plan).length+' 个节点 · '+warTotal(plan)+' 点';
    body.append(node('h4',(i===variantIndex?'当前方案':'仅预览第 '+(i+1)+' 套，不改变游戏高亮')+'　'+summary));
    warMap(item,plan,body);
  }
  if (alternatives.length) {
    const select = document.createElement('select');
    select.id = 'plan-preview';
    select.setAttribute('aria-label','预览分支加点方案');
    select.append(new Option(active ? '当前方案 · 第 '+(variantIndex+1)+' 套' : '选择其他方案查看加点',variantIndex));
    for (const i of alternatives) select.append(new Option(planName(build.variants[i].name,i),i));
    select.onchange = ()=>{
      preview(Number(select.value));
      if (wide.matches) detail.scrollIntoView({block:'nearest'});
    };
    const label = node('label','分支预览','plan-switch');
    label.append(select);
    detail.append(label);
  }
  detail.append(body);
  preview(variantIndex);
}

function items(page) { return page==='warplan' ? warBranches : variant()[pages[page].key] || []; }
function boardName(id) { return build.paragonBoards?.[id]?.name || id; }
function skillName(item) {
  if (item.kind !== 'minor' && item.kind !== 'major') return item.name;
  const base = items('skills').find(n => n.kind === 'skill' && n.name === item.name);
  const kind = item.kind === 'minor' ? '次级分支' : '主要分支';
  const dx = item.x - base?.x, dy = item.y - base?.y;
  if (!Number.isFinite(dx + dy) || (!dx && !dy)) return item.name + ' · ' + kind + ' #' + item.id;
  const direction = ['右','右下','下','左下','左','左上','上','右上'][(Math.round(Math.atan2(dy,dx) / (Math.PI/4)) + 8) % 8];
  return item.name + ' · ' + direction + '侧' + kind;
}
function rowText(item, index) {
  if (category === 'gear') return [item.slot, item.name];
  if (category === 'skills') return [item.points + (item.maxRanks ? ' / ' + item.maxRanks : ' 点'), skillName(item)];
  if (category === 'warplan') {
    const plan = warPlan(item);
    return [plan ? warTotal(plan)+' 点' : plan===false ? '待核对' : '未提供',item.name];
  }
  return ['盘 ' + (index + 1), boardName(item.id)];
}

function boardMap(board) {
  const cells = build.paragonBoards?.[board.id]?.cells;
  if (cells?.length !== 441) return;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 252;
  canvas.setAttribute('role','img');
  canvas.setAttribute('aria-label',boardName(board.id) + '选点示意图，按攻略方向显示');
  const ctx = canvas.getContext('2d');
  const selected = new Set((board.selected || []).map(cell=>cell.join(',')));
  const sockets = new Set((board.glyphs || []).map(g=>g.cell?.join(',')));
  cells.forEach((type, i) => {
    if (!type) return;
    let r = Math.floor(i / 21), c = i % 21;
    const key = [r,c].join(',');
    const picked = selected.has(key), socket = sockets.has(key), gate = type === 6 && picked;
    for (let turn=0; turn<(board.rotation || 0)%4; turn++) [r,c] = [c,20-r];
    const x = 6+c*12, y = 6+r*12;
    ctx.fillStyle = socket ? '#bf9bee' : gate ? '#60c9ce' : picked ? '#ecc37f' : '#504a43';
    const radius = socket || gate ? 5 : picked ? 3.8 : 2;
    ctx.fillRect(x-radius,y-radius,radius*2,radius*2);
  });
  const figure = document.createElement('figure');
  figure.append(canvas,node('figcaption','金色 · 选点　紫色 · 雕文　青色 · 接门'));
  detail.append(figure);
}
const gates = {'0,-1':'上门','1,0':'右门','0,1':'下门','-1,0':'左门'};
function addFacts(title, entries) {
  detail.append(node('h4',title));
  const list = document.createElement('ul');
  for (const entry of entries) list.append(node('li',entry));
  detail.append(list);
}
function coreUpdated(bd, keys) {
  if (build?.bd !== bd) return;
  build.coreAffixes = keys;
  for (const label of detail.querySelectorAll('.core-affix')) {
    label.firstElementChild.checked = keys.includes(label.textContent.replace(/（回火）$/, ''));
  }
}
function boardDetail(board, index) {
  const boards = items('boards');
  const links = [];
  const line = (from, to, dir) => {
    if (!Array.isArray(dir) || !gates[dir.join(',')]) return;
    const opposite = dir.map(n=>-n);
    links.push(boardName(from) + ' ' + gates[dir.join(',')] + ' → ' + boardName(to) + ' ' + gates[opposite.join(',')]);
  };
  if (board.connection) line(board.connection.parent,board.id,board.connection.direction);
  for (const child of boards) {
    if (child.connection?.parent === board.id) line(board.id,child.id,child.connection.direction);
  }
  const glyphs = (board.glyphs || []).map(g=>g.name + (g.rank == null ? '' : ' · 等级 ' + g.rank));
  detail.append(node('p',(board.selected?.length || 0) + ' 个已选节点' + (index === 0 && variant().paragonTopologyComplete ? ' · 起始盘' : '')));
  boardMap(board);
  addFacts('雕文',glyphs.length ? glyphs : ['攻略未标注雕文']);
  addFacts('接门',links.length ? links : ['暂无已确认的连接']);
  if (variant().paragonTopologyComplete === false) detail.append(node('p','部分盘面连接尚未确认。'));
}
function renderDetail() {
  updateGuidance();
  const index = choices[category];
  const item = items(category)[index];
  detail.remove();
  const rows = $('slots').children;
  for (let i=0; i<rows.length; i++) {
    const button = rows[i].firstElementChild;
    button.setAttribute('aria-expanded', String(i === index));
    if (i === index) button.setAttribute('aria-controls',detail.id);
    else button.removeAttribute('aria-controls');
  }
  if (!item) return;
  const [label,name] = rowText(item,index);
  detail.replaceChildren();
  if (category==='gear') detail.append(equipmentMark(label));
  if (category!=='warplan') detail.append(node('span',category === 'gear' ? label : pages[category].title,'detail-label'));
  detail.append(node('h3',name));
  if (category === 'gear') {
    if (item.labels?.length) {
      detail.append(node('h4','目标词条'),node('p','勾选后，整套配装中的同名词条将以金色高亮。'));
      for (const name of item.labels) {
        const key = name.replace(/（回火）$/, '');
        const label = node('label','','core-affix');
        const box = document.createElement('input');
        box.type = 'checkbox';
        box.checked = (build.coreAffixes || []).includes(key);
        const bd = build.bd, build_key = buildKey;
        box.onchange = () => send({core_affix:key,checked:box.checked,bd,build_key});
        label.append(box,document.createTextNode(name));
        detail.append(label);
      }
    }
    else if (!item.unresolved) detail.append(node('p',build.source?.issues.length === 0 ? '攻略未列出目标词条。' : '本次未读到目标词条。'));
    if (item.unresolved) detail.append(node('p','另有 ' + item.unresolved + ' 条词条尚未解析。'));
  } else if (category === 'skills') {
    addFacts('攻略投入',[item.points + ' 点']);
    if (item.maxRanks != null) detail.append(node('p','节点等级上限：' + item.maxRanks));
  } else if (category==='warplan') warDetail(item);
  else boardDetail(item,index);
  // The detail pane scrolls on its own, so a new item starts at its top.
  if (wide.matches) $('detail-host').scrollTop = 0;
  (wide.matches ? $('detail-host') : rows[index]).append(detail);
  if (category==='warplan' && wide.matches) detail.scrollIntoView({block:'nearest'});
}
function browse(page) {
  category = page;
  const entries = items(page);
  for (const tab of tabs) {
    const active = tab.dataset.page === page;
    tab.setAttribute('aria-selected',String(active));
    tab.tabIndex = active ? 0 : -1;
  }
  $('reader').setAttribute('aria-labelledby','tab-' + page);
  $('list-title').textContent = pages[page].title;
  const hint = page === 'skills' && classHints[variantIndex];
  $('class-hint').hidden = !hint;
  $('class-hint').textContent = hint ? '攻略目标 · ' + hint : '';
  $('context-hint').textContent = {gear:gearHint(),skills:'金框 · 技能　青色或绿色轮廓 · 分支',boards:'金色 · 节点　紫色 · 雕文　青色 · 接门',warplan:'与游戏右侧页签顺序一致 · 图中为最终目标点数'}[page];
  $('empty').hidden = entries.length > 0;
  $('empty').textContent = emptyText(page);
  if (page === 'skills' && variant().unmatched) $('context-hint').textContent += ' · ' + variant().unmatched + ' 个节点未匹配';
  const rows = entries.map((item,index)=>{
    const row = document.createElement('div'), button = document.createElement('button');
    const [label,name] = rowText(item,index);
    button.className = 'slot';
    if (page==='warplan' && warPlan(item)) button.className += ' has-plan';
    if (page==='gear') button.append(equipmentMark(label));
    button.append(node('span',label,'slot-place'),node('span',name,'slot-name'),document.createElement('i'));
    button.onclick = () => {
      choices[page] = index === choices[page] && !wide.matches ? -1 : index;
      renderDetail();
    };
    button.onkeydown = event => {
      const step = {ArrowUp:-1,ArrowDown:1}[event.key];
      if (!step) return;
      event.preventDefault();
      choices[page] = (index + step + entries.length) % entries.length;
      $('slots').children[choices[page]].firstElementChild.focus();
      renderDetail();
    };
    row.append(button);
    return row;
  });
  $('slots').replaceChildren(...rows);
  $('slots').scrollTop = 0;
  renderDetail();
}
function selected(i) {
  if (!build.variants[i]) return;
  variantIndex = i;
  const card = cards.find(c=>c.id===build.bd);
  if (card && (build.source?.issues?.length===0 || !card.complete)) {
    card.variant = i;
    card.name = variant().name;
    drawShelf();
  }
  choices = {gear:0,skills:0,boards:0,warplan:category==='warplan' ? choices.warplan ?? 0 : 0};
  $('variants').value = String(i);
  for (const tab of tabs) {
    const page = tab.dataset.page;
    tab.querySelector('small').textContent = page==='warplan' && warBranches.length ?
      warBranches.filter(b=>warPlan(b)).length+' / '+warBranches.length : items(page).length+' '+pages[page].unit;
  }
  browse(category);
}
function show(b,i,key,cached,backup,hints=[],plans={}) {
  classHints = hints;
  $('reading').scrollTop = 0;
  drawer(false);
  const moveFocus = $('importer').contains(document.activeElement) || $('offer').contains(document.activeElement);
  $('offer').hidden = true;
  offerTicket = null;
  build = b;
  buildKey = key;
  warBranches = warOrder.flatMap(key=>{
    const branch = b.warplanCatalog?.find?.(entry=>entry?.key===key);
    return branch && Array.isArray(plans[key]) ? [{...branch,plans:plans[key]}] : [];
  });
  choices = {};
  category = Object.keys(pages).find(page => page==='warplan' ?
    warBranches.some(branch=>warPlan(branch,i)) : b.variants[i][pages[page].key]?.length) || 'gear';
  $('active').hidden = $('library').hidden = $('history').hidden = $('highlight').hidden = false;
  $('welcome').hidden = true;
  $('entry').value = b.bd;
  const source = b.source;
  $('source').textContent = [classes[b.class] || b.class,b.bd,source?.season != null ? 'S' + source.season : '',source?.channel].filter(Boolean).join(' · ');
  $('snapshot').hidden = false;
  $('snapshot-info').textContent = source ? (cached ? '本机缓存' : '暗黑核') + ' · 修订 ' + source.revision : '旧版缓存 · 来源修订未知';
  const issues = source?.issues || [];
  $('import-issues').hidden = !issues.length;
  $('import-issues').open = false;
  $('issue-count').textContent = '部分导入 · 查看 ' + issues.length + ' 项未确认内容';
  $('issue-list').replaceChildren(...issues.map(issue => node('li',issue)));
  $('restore').hidden = !backup;
  $('restore').textContent = backup ? '恢复完整缓存 · ' + backup : '';
  const title = b.title || b.bd;
  const {heading,credit} = splitTitle(title);
  $('headline').textContent = heading;
  if (credit) $('source').textContent += '  /  ' + credit;
  $('refresh').title = $('snapshot-info').textContent;
  guidanceStatus = '配装已载入，正在连接识别引擎…';
  $('variants').replaceChildren(...b.variants.map((v,index)=>new Option(planName(v.name,index),index)));
  feedback('导入后自动保存到本机，可随时切回其他攻略。',false);
  selected(i);
  editor(false);
  connecting();
  if (moveFocus) $('variants').focus();
}
tabs.forEach((tab,index)=>{
  tab.onclick = ()=>browse(tab.dataset.page);
  tab.onkeydown = event => {
    let next = {ArrowLeft:(index+tabs.length-1)%tabs.length,ArrowRight:(index+1)%tabs.length,Home:0,End:tabs.length-1}[event.key];
    if (next == null) return;
    event.preventDefault();
    tabs[next].focus();
    browse(tabs[next].dataset.page);
  };
});
wide.addEventListener('change',()=>{
  if (!build) return;
  if (wide.matches && choices[category] < 0) choices[category] = 0;
  renderDetail();
});
$('replace').onclick = () => {
  if ($('importer').hidden) $('entry').value = '';
  editor(true,true);
};
$('refresh').onclick = () => {
  $('entry').value = build.bd;
  feedback('刷新中，当前配装仍然可用。',true);
  send({refresh:true,build_key:buildKey});
};
$('restore').onclick = () => send({restore:true,build_key:buildKey});
$('form').onsubmit = event => {
  event.preventDefault();
  if ($('go').disabled) return;
  const input = $('entry').value.trim();
  if (!input) {feedback('请输入配装编号或公开分享链接。', false, true); $('entry').focus(); return;}
  feedback('正在读取公开配装与词条目录…', true);
  send({import:input});
};
$('importer').onkeydown = event => {
  if (event.key === 'Escape' && build && !$('go').disabled) editor(false, true);
};
$('variants').onchange = event => {
  const requested = Number(event.target.value);
  $('variants').value = String(variantIndex);
  send({variant:requested,build_key:buildKey});
};
$('recover').onclick = () => send({variant:variantIndex,build_key:buildKey});
let updateAction = 'check';
function updateStatus({state,message}) {
  const button = $('update-btn'), status = $('update-message');
  button.hidden = state === 'disabled';
  button.disabled = state === 'progress';
  updateAction = state === 'available' ? 'install' : 'check';
  button.textContent = state === 'available' ? '更新并重启' : state === 'progress' ? '正在更新' : '检查更新';
  status.hidden = state === 'disabled';
  status.textContent = ({available:'发现新版 ' + message, current:'已是最新版本 ' + message,
    progress:'正在下载并验证更新 ' + message, error:'更新失败，可重新检查。' + message})[state] || '';
}
$('update-btn').onclick = () => {
  $('update-btn').disabled = true;
  $('update-message').hidden = false;
  $('update-message').textContent = updateAction === 'install' ? '正在准备更新…' : '正在检查更新…';
  send({update:updateAction});
};
$('settings-btn').onclick = () => $('settings').showModal();
const detailsCheck = $('always-show-details');
function gearHint() {
  return detailsCheck.checked ? 'Alt 切换同部位目标，装备词条对照自动展开' : 'Alt 切换同部位目标，F8 展开装备词条对照';
}
const diagnosticsCheck = $('diagnostics-enabled');
const diagnosticsLimit = $('diagnostics-max-mb');
function diagnosticsSettings({enabled, maxMb, path, error, alwaysShowDetails = false}) {
  detailsCheck.checked = alwaysShowDetails;
  if (category === 'gear') $('context-hint').textContent = gearHint();
  const feedback = $('settings-feedback');
  diagnosticsCheck.checked = enabled;
  diagnosticsLimit.value = String(maxMb);
  detailsCheck.disabled = diagnosticsCheck.disabled = diagnosticsLimit.disabled = false;
  $('diagnostics-log-path').textContent = path;
  feedback.textContent = error || '';
  feedback.hidden = !error;
}
function saveSettings(change) {
  detailsCheck.disabled = diagnosticsCheck.disabled = diagnosticsLimit.disabled = true;
  send(change);
}
detailsCheck.onchange = () => saveSettings({always_show_affix_details:detailsCheck.checked});
diagnosticsCheck.onchange = () => saveSettings({perf_telemetry:diagnosticsCheck.checked});
diagnosticsLimit.onchange = () => saveSettings({diagnostics_max_mb:Number(diagnosticsLimit.value)});
send({ready:true});

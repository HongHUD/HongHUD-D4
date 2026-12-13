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
  boards: {key:'paragon', title:'巅峰盘顺序', unit:'块', empty:'此方案没有可显示的巅峰盘。'}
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
function setEngine(tone, label) {
  $('state').dataset.tone = tone;
  if ($('engine').textContent !== label) $('engine').textContent = label;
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
  if ($('byline').textContent !== next) $('byline').textContent = next;
}
function connecting() {
  guidanceStatus = '配装已载入，正在连接识别引擎…';
  updateGuidance();
  $('recover').hidden = true;
  $('visibility').textContent = '高亮状态待确认';
  $('highlight').dataset.on = 'false';
  $('last-match').textContent = '等待首次游戏内识别';
  setEngine('neutral','正在连接识别引擎…');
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
  updateGuidance();
  setEngine(tone,label);
}
function stopped(reason) {
  guidanceStatus = '识别引擎已停止。点击下方「重新启动」恢复游戏内高亮。';
  updateGuidance();
  $('visibility').textContent = '高亮不可用';
  $('highlight').dataset.on = 'false';
  setEngine('error',reason);
  $('recover').hidden = !build;
}
function editor(open, focus = false) {
  $('importer').hidden = !open;
  $('replace').setAttribute('aria-expanded', String(open));
  $('replace').textContent = open ? '收起导入' : '更换配装';
  if (focus) (open ? $('entry') : $('replace')).focus();
}
function feedback(text, busy, error = false) {
  $('form').setAttribute('aria-busy', String(busy));
  $('form').dataset.result = error ? 'error' : '';
  $('go').disabled = busy;
  $('go').textContent = busy ? '正在导入…' : '导入配装';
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
    $('byline').textContent = '输入公开攻略的编号或分享链接，即可在游戏中查看目标高亮。';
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
  if (!build.source || build.source.issues.length) return '本次未读到可展示的' + pages[page].title + '，请核对攻略或刷新配装。';
  return pages[page].empty;
}
function items(page) { return variant()[pages[page].key] || []; }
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
  if (category === 'skills') return [item.points + ' 点', skillName(item)];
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
  detail.replaceChildren(node('span',category === 'gear' ? label : pages[category].title,'detail-label'),node('h3',name));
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
  } else boardDetail(item,index);
  (wide.matches ? $('detail-host') : rows[index]).append(detail);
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
  $('context-hint').textContent = {gear:gearHint(),skills:'金框 · 技能　青色或绿色轮廓 · 分支',boards:'金色 · 节点　紫色 · 雕文　青色 · 接门'}[page];
  $('empty').hidden = entries.length > 0;
  $('empty').textContent = emptyText(page);
  if (page === 'skills' && variant().unmatched) $('context-hint').textContent += ' · ' + variant().unmatched + ' 个节点未匹配';
  const rows = entries.map((item,index)=>{
    const row = document.createElement('div'), button = document.createElement('button');
    const [label,name] = rowText(item,index);
    button.className = 'slot';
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
  choices = {gear:0,skills:0,boards:0};
  $('variants').value = String(i);
  for (const tab of tabs) {
    const page = tab.dataset.page;
    tab.querySelector('small').textContent = items(page).length + ' ' + pages[page].unit;
  }
  browse(category);
}
function show(b,i,key,cached,backup,hints=[]) {
  classHints = hints;
  const moveFocus = $('importer').contains(document.activeElement) || $('offer').contains(document.activeElement);
  $('offer').hidden = true;
  offerTicket = null;
  build = b;
  buildKey = key;
  category = Object.keys(pages).find(page => b.variants[i][pages[page].key]?.length) || 'gear';
  $('active').hidden = $('library').hidden = $('history').hidden = $('highlight').hidden = false;
  $('welcome').hidden = true;
  $('entry').value = b.bd;
  const source = b.source;
  $('source').textContent = [classes[b.class] || b.class,b.bd,source?.season != null ? 'S' + source.season : '',source?.channel].filter(Boolean).join('  /  ');
  $('snapshot').hidden = false;
  $('snapshot-info').textContent = source ? (cached ? '本机缓存' : '暗黑核') + ' · 修订 ' + source.revision : '旧版缓存 · 来源修订未知';
  const issues = source?.issues || [];
  $('import-issues').hidden = !issues.length;
  $('import-issues').open = false;
  $('issue-count').textContent = '部分导入 · 查看 ' + issues.length + ' 项未确认内容';
  $('issue-list').replaceChildren(...issues.map(issue => node('li',issue)));
  $('restore').hidden = !backup;
  $('restore').textContent = backup ? '恢复完整缓存 · ' + backup : '';
  $('headline').textContent = b.title || b.bd;
  guidanceStatus = '配装已载入，正在连接识别引擎…';
  $('variants').replaceChildren(...b.variants.map((v,index)=>new Option(planName(v.name,index),index)));
  feedback('输入另一个编号或链接，可以更换当前配装。',false);
  selected(i);
  editor(false);
  connecting();
  if (moveFocus) $('variants').focus();
}
tabs.forEach((tab,index)=>{
  tab.onclick = ()=>browse(tab.dataset.page);
  tab.onkeydown = event => {
    let next = {ArrowLeft:(index+2)%3,ArrowRight:(index+1)%3,Home:0,End:2}[event.key];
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
$('replace').onclick = () => editor($('importer').hidden, true);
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

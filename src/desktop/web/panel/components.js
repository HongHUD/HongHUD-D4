// Only the reader selects a guide or variant. Hover/keyboard actions update choices.
const session = {
  build: null,
  buildKey: null,
  variantIndex: 0,
  category: 'gear',
  choices: {},
  variant() { return this.build.variants[this.variantIndex]; }
};

const wide = window.matchMedia('(min-width:760px)');
const classes = {Barbarian:'野蛮人', Druid:'德鲁伊', Necromancer:'死灵法师', Rogue:'游侠', Sorcerer:'巫师', Spiritborn:'灵巫', Paladin:'圣骑士', Warlock:'术士'};

const pages = {
  gear: {key:'gearAffixes', title:'目标装备', unit:'件', empty:'此方案未配置目标装备。'},
  skills: {key:'nodes', title:'技能节点', unit:'个节点', empty:'此方案未配置技能加点。'},
  boards: {key:'paragon', title:'巅峰盘顺序', unit:'块', empty:'此方案未配置巅峰盘。'},
  merc: {title:'佣兵',unit:'人',empty:'此方案未配置佣兵。'},
  warplan: {title:'战争计划分支',unit:'个分支',empty:'此方案未配置战争计划。'}
};
const detail = document.createElement('section');
detail.className = 'gear-detail';
detail.id = 'target-detail';

function addFacts(title, entries) {
  detail.append(node('h4',title));
  const list = document.createElement('ul');
  for (const entry of entries) list.append(node('li',entry));
  detail.append(list);
}

// The library and importer share the same drawer and focus controls.
function setShelfOpen(open) {
  $('shelf').dataset.open = String(open);
  $('scrim').hidden = !open;
  $('shelf-toggle').setAttribute('aria-expanded',String(open));
  if (open) $('guide-search').focus();
}

function readable(text) {
  return String(text||'').replace(/\{icon:bullet[^}]*\}/g,'• ').replace(/\{\/?(?:c(?:_\w+)?|u|b|i)\}/g,'').trim();
}

function splitTitle(title) {
  const prefix = title.match(/^【([^】]{1,24})】\s*(?=\S)/);
  return {heading:prefix ? title.slice(prefix[0].length) : title, credit:prefix?.[1]};
}

function planName(name,index) {
  return name === '方案 ' + (index + 1) ? name : '第 ' + (index + 1) + ' 套 · ' + name;
}

function action(text,handler,cls='map-action') {
  const b=node('button',text,cls);
  b.onclick=handler;
  return b;
}

const showToast = (() => {
  let timer;
  return (toast, duration) => {
    toast.hidden = false;
    clearTimeout(timer);
    timer = setTimeout(() => toast.hidden = true, duration);
  };
})();

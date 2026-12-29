const warplan = (() => {
  // Match the nine game tabs by key even if the imported catalog is shuffled.
  const warOrder = ['General','Whispers','NightmareDungeons','Helltide','Undercity',
    'BossLair','InfernalHordes','Pit','Seasonal_General'].map(k=>'Warplans_'+k);
  let warBranches = [];
  function warPlan(item, i = session.variantIndex) { return item.plans[i]; }
  function warTotal(plan) { return Object.values(plan).reduce((a,b)=>a+b,0); }
  function warMap(branch, plan, host, mini=false) {
    const svg=mapView.vector;
    function warText(n) {
      const key=branch.key+'/'+n.id, meta=catalogs.artMeta.war?.[key];
      const desc=meta?.name===n.name && meta.icon===n.icon ? meta.desc : '';
      return catalogs.localized('war',key,{name:n.name,desc});
    }
    const nodes = [...branch.nodes].sort((a,b)=>a.y-b.y || a.x-b.x);
    const positions = new Map(nodes.map(n=>[n.id,{x:n.x*.1,y:n.y*.1875}]));
    const axis = key => {
      const values = [...positions.values()].map(p=>p[key]);
      return [Math.min(...values)-42,Math.max(...values)+42];
    };
    const [l,r] = axis('x'), [t,b] = axis('y');
    const chart = svg('svg',{viewBox:[l,t,r-l,b-t].join(' '),class:'war-chart',role:'group','aria-label':branch.name+'攻略加点图'});
    const grid = node('div','','plan-grid'), list = node('div','','plan-list');
    const info = node('p','金色数字为攻略目标点数，菱形为选择节点。','plan-caption');
    info.setAttribute('aria-live','polite');
    const parts = new Map();
    function highlight(n) {
      for (const [id,els] of parts) for (const el of els) el.classList.toggle('pointed',id===n.id);
      const meta=warText(n);
      info.textContent = meta.name+' · '+(plan[n.id] ? '攻略 '+plan[n.id]+' 点' : '攻略未选')+
        ' · 上限 '+n.ranks+' 点'+(n.type==='choice' ? ' · 选择节点' : '')+
        (meta.desc?'\n'+readable(meta.desc):'');
    }
    const lit=new Set(nodes.filter(n=>plan[n.id]||n.type==='root').map(n=>n.id));
    const joints=new Set(nodes.filter(n=>n.type==='joint').map(n=>n.id));
    for(const [a,b] of branch.edges){
      if(lit.has(a)&&joints.has(b))lit.add(b);
      if(lit.has(b)&&joints.has(a))lit.add(a);
    }
    for (const [a,b] of branch.edges) {
      const u=positions.get(a), v=positions.get(b);
      chart.append(svg('line',{x1:u.x,y1:u.y,x2:v.x,y2:v.y,class:lit.has(a)&&lit.has(b)?'lit':''}));
    }
    for (const n of nodes) {
      const {x,y} = positions.get(n.id);
      const rank = plan[n.id];
      const group = svg('g',{transform:'translate('+x+' '+y+')',class:rank?'planned':n.type});
      chart.append(group);
      if (n.type==='joint') { group.append(svg('circle',{r:8})); continue; }
      const diamond = n.type==='choice' || n.type==='root';
      group.append(diamond ? svg('path',{d:'M0 -36 L36 0 L0 36 L-36 0 Z'}) : svg('circle',{r:28}));
      const root=n.type==='root',choice=n.type==='choice',icon=root?branch.rootIcon:n.icon;
      if(icon){
        group.append(mapView.sprite('rim-'+(root?'root':(choice?'choice':'war')+(rank?'On':'')),diamond?78:67));
        group.append(mapView.sprite('war-'+icon,diamond?36:42));
      }
      if(rank){
        group.append(svg('rect',{x:3,y:6,width:37,height:36,rx:6}),mapView.vtext(21,23,rank));
      }else if(root&&!icon)group.append(mapView.vtext(0,0,'起'));
      if (root) continue;
      const meta=warText(n);
      mapView.hoverCard(group,meta.name,(rank||0)+' / '+n.ranks+' 点',
        readable(meta.desc),icon?'war-'+icon:null);
      if (mini) continue;
      const showCard=group.onpointerenter;
      group.onpointerenter=e=>{highlight(n);showCard(e);};
      group.onclick = ()=>highlight(n);
      parts.set(n.id,[group]);
      if (!rank) continue;
      const button = node('button','','plan-node');
      const label=node('span',meta.name);
      if(icon)label.prepend(catalogs.art('war-'+icon,'ability'));
      button.append(label,node('strong',rank+' 点'));
      button.onpointerenter = button.onfocus = button.onclick = ()=>highlight(n);
      parts.get(n.id).push(button);
      list.append(button);
    }
    if(mini){host.append(chart);return;}
    grid.append(chart,list);
    host.append(grid,info);
  }
  function warDetail(item) {
    const active = warPlan(item);
    if (!active) detail.append(node('p',active===false ?
      '此分支数据未通过校验，请刷新配装。' : '当前方案未提供此分支加点，游戏内不显示目标。','plan-notice'));
    const alternatives = item.plans.flatMap((plan,i)=>plan && i!==session.variantIndex ? [i] : []);
    const body = node('div','');
    function preview(i) {
      body.replaceChildren();
      const plan = warPlan(item,i);
      if (!plan) return;
      const summary = Object.keys(plan).length+' 个节点 · '+warTotal(plan)+' 点';
      body.append(node('h4',(i===session.variantIndex?'当前方案':'仅预览第 '+(i+1)+' 套，不改变游戏高亮')+'　'+summary));
      body.append(action('放大路线',()=>{
        const dialog=node('dialog','','war-zoom');
        dialog.append(action('关闭',()=>dialog.close()),node('h3',item.name+' · 第 '+(i+1)+' 套'));
        warMap(item,plan,dialog);
        dialog.onclose=()=>dialog.remove();
        document.body.append(dialog);
        dialog.showModal();
      }));
      warMap(item,plan,body);
    }
    if (alternatives.length) {
      const select = document.createElement('select');
      select.id = 'plan-preview';
      select.setAttribute('aria-label','预览分支加点方案');
      select.append(new Option(active ? '当前方案 · 第 '+(session.variantIndex+1)+' 套' : '选择其他方案查看加点',String(session.variantIndex)));
      for (const i of alternatives) select.append(new Option(planName(session.build.variants[i].name,i),i));
      select.onchange = ()=>{
        preview(Number(select.value));
        if (wide.matches) detail.scrollIntoView({block:'nearest'});
      };
      const label = node('label','分支预览','plan-switch');
      label.append(select);
      detail.append(label);
    }
    detail.append(body);
    preview(session.variantIndex);
  }

  function setBranches(b, plans) {
    warBranches = warOrder.flatMap(key=>{
      const branch = b.warplanCatalog?.find?.(entry=>entry?.key===key);
      return branch && Array.isArray(plans[key]) ? [{...branch,plans:plans[key]}] : [];
    });
  }

  return {
    setBranches, warDetail, warMap, warPlan, warTotal,
    get warBranches() { return warBranches; },
  };
})();

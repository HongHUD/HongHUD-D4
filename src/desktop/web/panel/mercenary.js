const mercenaries = (() => {
  function mercenaryAtlas() {
    const plan=session.variant().source?.mercenary, catalog=session.build.mercenaryCatalog??catalogs.artMeta.mercenaryCatalog;
    const member=key=>{
      const row=catalog?.members?.find(m=>m.key===key);
      if(!catalogs.gameText || !row)return row;
      return {...catalogs.localized('mercenary',key,row),
        nodes:row.nodes?.map(n=>({...n,skill:catalogs.localized('mercenary',n.key,n.skill)}))};
    };
    const hired=member(plan?.primary);
    $('slots').replaceChildren();
    $('detail-host').replaceChildren();
    $('slots').parentElement.hidden=true;
    $('context-hint').textContent='';
    if(!hired?.nodes?.length){
      $('empty').hidden=false;
      const support=member(plan?.reinforcement);
      $('empty').textContent=plan?.primary?'当前佣兵未匹配到技能目录，请刷新攻略。':
        support?'未配置雇佣兵，已配置援军「'+support.name+'」。':guideModel.emptyText('merc');
      guidance.updateGuidance();
      return;
    }
    const nodes=hired.nodes;
    const spent=Object.entries(plan.spentMap||{}).filter(([,v])=>v!==0);
    const picks=nodes.filter(n=>plan.spentMap?.[n.key]>0);
    const valid=spent.length===picks.length && picks.every(n=>{
      const rank=plan.spentMap[n.key];
      const before=picks.reduce((sum,p)=>sum+(!p.no_interact&&p.section<n.section?plan.spentMap[p.key]:0),0);
      return Number.isInteger(rank) && rank<=n.total_rank && before>=n.global_req &&
        (!n.pre_req?.length||picks.some(p=>n.pre_req.includes(p.id))) &&
        !picks.some(p=>n.choice?.includes(p.id));
    });
    const on=n=>valid&&picks.includes(n);
    const points=nodes.map(n=>[n.left,n.top]);
    const map={frame:node('div','','atlas-view merc-field'),plane:mapView.vector('g')};
    const svg=mapView.vector('svg',{'aria-label':hired.name+' · 佣兵技能树',
      viewBox:mapView.pointBounds(points,72).join(' '),preserveAspectRatio:'xMidYMid meet'});
    svg.append(map.plane);
    map.frame.append(svg);
    const rail=node('div','','atlas-side'),focus=node('div','','merc-detail');
    function portrait(m,role){
      const head=node('div','','art-heading');
      head.append(catalogs.art('merc-'+m.key.replace(/^Mercenary_/,''),'ability'),node('h3',m.name));
      rail.append(node('small',role+' · '+m.typeName),head);
    }
    portrait(hired,'雇佣');
    if(!session.build.mercenaryCatalog)rail.append(node('small','使用内置佣兵目录'));
    $('context-hint').textContent=valid?hired.name+' · 已选 '+picks.length+' 个节点':'佣兵加点存在冲突，已隐藏路线';
    const support=member(plan.reinforcement);
    const assist=support?.nodes.find(n=>n.key===plan.skill && n.skill.active && !n.no_interact);
    const description=n=>{
      if(n.skill.desc)return readable([].concat(n.skill.desc).join('\n'));
      const meta=catalogs.artMeta.merc?.[n.key];
      return meta?.id===n.skill.id ? meta.desc : '';
    };
    if(assist && support!==hired){
      portrait(support,'援军');
      const trigger=catalogs.localized('mercenary',plan.opportunity,catalog.opportunities.find(o=>o.key===plan.opportunity));
      const help=action(assist.skill.name,()=>inspect(assist,'援军技能'),'board-jump');
      help.prepend(catalogs.art('merc-'+assist.skill.icon,'ability'));
      mapView.hoverCard(help,assist.skill.name,'援军技能',description(assist),'merc-'+assist.skill.icon);
      rail.append(help,node('p',trigger?readable(trigger.desc):plan.opportunity?'触发条件未匹配':'攻略未指定触发条件'));
    }else rail.append(node('p',plan.reinforcement||plan.skill?'援军配置未匹配':'攻略未配置援军'));
    rail.append(focus);
    const marks=new Map();
    function inspect(n,status){
      for(const [id,el] of marks)el.classList.toggle('focused',id===n.key);
      focus.replaceChildren(node('h4',status),node('h3',n.skill.name),node('p',description(n)));
    }
    const root=nodes.find(n=>n.no_interact);
    for(const n of nodes){
      const parents=n.pre_req?.length?n.pre_req:n.section===1 && root?[root.id]:[];
      for(const id of parents){
        const p=nodes.find(v=>v.id===id);
        if(p)map.plane.append(mapView.vector('line',{x1:p.left,y1:p.top,x2:n.left,y2:n.top,class:on(n)&&on(p)?'route':'merc-wire'}));
      }
    }
    for(const n of nodes){
      const status=on(n)?'攻略等级 '+plan.spentMap[n.key]+' / '+n.total_rank:valid?'攻略未选':'未确认';
      const mark=mapView.vector('g',{class:'talent merc-node'+(on(n)?' chosen':''),transform:'translate('+n.left+' '+n.top+')'});
      mark.setAttribute('data-key',n.key);
      const rim=n.no_interact?'mercHub':(n.skill.active?'merc':'round')+(on(n)?'On':'');
      const side=n.no_interact?106:n.skill.active?86:64;
      const icon='merc-'+n.skill.icon;
      mark.append(mapView.sprite('rim-'+rim,side),mapView.sprite(icon,side*.64));
      mapView.interactiveMark(mark,n.skill.name+' · '+status,()=>inspect(n,status));
      mapView.hoverCard(mark,n.skill.name,status,description(n),icon);
      marks.set(n.key,mark);
      map.plane.append(mark);
    }
    mapView.mountAtlas(map,rail);
    marks.get((picks.find(n=>n.skill.active)||root||nodes[0]).key).onclick();
    guidance.updateGuidance();
  }

  return {
    mercenaryAtlas,
  };
})();

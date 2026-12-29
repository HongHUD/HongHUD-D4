const skillView = (() => {
  function skillInfo(n) {
    const r=n.reward,base=catalogs.skillBook.get(r?.id);
    if(!base||base.char!==session.build.class)return null;
    return catalogs.skillText(base,r.mod);
  }
  function skillIcon(info,selected) {
    if(info.icon!==3271654496)return info.icon;
    return ['Werewolf','Werebear','Human'].includes(info.engName)
      ? info.engName+(selected?'On':'') : null;
  }
  function skillDescription(info,rank) {
    const def=info?.rankedDesc||info;
    const text=Array.isArray(def?.desc)?def.desc.join('\n'):def?.desc;
    return readable(text).replace(/\{(val\d+)\}/g,(_,key)=>(def?.vals||def)?.[key]?.[rank-1]??'—');
  }
  let treeResize;
  function skillTree(entries) {
    const tree=catalogs.trees[session.build.class];
    if(!tree?.nodes?.length || !entries.length)return false;
    const {nodes,connections}=tree;
    const xy=p=>[p.x*.1299629623,p.y*.2437424455];
    const positions=nodes.map(n=>xy(n.pos));
    const selected=new Map(entries.map((n,i)=>[n.id,i]));
    const indexes=new Map(nodes.map((n,i)=>[n.id,i]));
    // A changed source can re-use a node ID. Keep the list if positions or ownership drift.
    for(const n of entries) {
      const i=indexes.get(n.id);
      if(i==null || !skillInfo(nodes[i]) || Math.abs(positions[i][0]+1277.46-n.x)>.2 ||
         Math.abs(positions[i][1]+2558.42-n.y)>.2)return false;
    }
    const map=mapView.viewport([-1300,-2370,2600,4590],'技能树 · 拖动平移，滚轮缩放',true);
    const background=mapView.sprite('bg-'+session.build.class,4600);
    background.setAttribute('class','tree-backdrop');
    background.setAttribute('y',-2440);
    map.plane.append(background);
    const rail=node('div','','atlas-side'),nav=node('div','','skill-nav');
    const marks=new Map(),buttons=new Map();
    const hubs=nodes.filter(n=>n.root===1).sort((a,b)=>a.requiredLevel-b.requiredLevel);
    const hot=new Set(nodes.flatMap((n,i)=>selected.has(n.id)||n.root===1?[i]:[]));
    for(const {node1:a,node2:b} of connections) {
      if(selected.has(nodes[a].id)&&nodes[b].root===2)hot.add(b);
      if(selected.has(nodes[b].id)&&nodes[a].root===2)hot.add(a);
    }
    const wires=mapView.vector('g',{class:'wires'}),lit=mapView.vector('g',{class:'wires lit'});
    map.plane.append(wires,lit);
    for(const {node1:a,node2:b,corners} of connections){
      const points=[positions[a],...(corners||[]).map(xy),positions[b]];
      (hot.has(a)&&hot.has(b)?lit:wires).append(mapView.vector('polyline',{points:points.join(' ')}));
    }
    function pick(n,center=true) {
      const item=entries[selected.get(n.id)],info=skillInfo(n);
      if(!info)return;
      for(const [id,g] of marks)g.classList.toggle('focused',id===n.id);
      for(const [id,b] of buttons)b.setAttribute('aria-pressed',String(id===n.reward.id));
      if(center)map.focus(...positions[indexes.get(n.id)],740);
      const base=catalogs.skillText(catalogs.skillBook.get(n.reward.id));
      const head=node('div','','art-heading');
      if(skillIcon(info,item))head.append(catalogs.art('skill-'+skillIcon(info,item),'ability'));
      head.append(node('h3',info.name));
      rail.replaceChildren(head,node('small',n.reward.mod!=null?base.name+' · 分支':'主动技能'),
        node('h4',item?'攻略等级　'+item.points+' / '+item.maxRanks:'攻略未选'));
      const description=skillDescription(info,item?.points||1);
      if(description)rail.append(node('p',description));
      const related=entries.map(v=>nodes[indexes.get(v.id)]).filter(m=>m.reward.id===n.reward.id);
      if(related.length)rail.append(node('h4','本组攻略目标'));
      for(const m of related){
        const target=entries[selected.get(m.id)],meta=skillInfo(m);
        const b=action('',()=>pick(m),'target-row');
        b.title=guideModel.skillName(target);
        if(skillIcon(meta,true))b.append(catalogs.art('skill-'+skillIcon(meta,true),'ability'));
        b.append(node('span',meta.name),node('strong',target.points+' / '+target.maxRanks));
        rail.append(b);
      }
      rail.scrollTop=0;
      if(item)session.choices.skills=selected.get(n.id);
      guidance.updateGuidance();
    }
    const front=mapView.vector('g');
    nodes.forEach((n,i)=>{
      const [x,y]=positions[i],item=entries[selected.get(n.id)],meta=skillInfo(n);
      const hub=n.root===1,active=n.reward?.mod==null,major=n.reward?.mod>=2686060809;
      const size=hub?88:active?(item?95:76):major?58:46,r=size/2;
      const g=mapView.vector('g',{transform:'translate('+x+' '+y+')',class:'talent'+(item?' chosen':'')+(hub?' hub':'')});
      if(!hub&&!meta){
        g.append(mapView.vector('circle',{r:7,class:hot.has(i)?'spark':'junction'}));
      }else{
        const icon=hub?session.build.hubs?.[hubs.indexOf(n)]?.icon:skillIcon(meta,item);
        const shape=active||major?mapView.vector('rect',{x:-r,y:-r,width:size,height:size,rx:7,transform:major?'rotate(45)':''}):mapView.vector('circle',{r});
        const rim=hub?'hub':active?(item?'lit':'base'):(item?'modOn':'mod');
        g.append(shape,mapView.sprite('rim-'+rim,size*1.12));
        if(icon){
          const image=mapView.sprite((hub?'hub-':'skill-')+icon,size*(hub ? .61 : major ? .76 : .80));
          if(major)image.style.clipPath='polygon(50% 0,100% 50%,50% 100%,0 50%)';
          g.append(image);
        }
        if(meta)mapView.interactiveMark(g,meta.name+' · '+(item?item.points+'/'+item.maxRanks:'攻略未选')+'\n'+
          skillDescription(meta,item?.points||1),()=>pick(n,false));
        if(meta)mapView.hoverCard(g,meta.name,item?'攻略等级 '+item.points+' / '+item.maxRanks:'攻略未选',
          skillDescription(meta,item?.points||1),icon?'skill-'+icon:null);
        if(item){
          const label=item.points+'/'+item.maxRanks;
          g.append(mapView.vector('rect',{x:-31,y:r-5,width:62,height:30,rx:5,class:'rank-bg'}),mapView.vtext(0,r+10,label,'rank'));
          if(active)g.append(mapView.vtext(0,r+46,meta?.name||item.name,'skill-name'));
        }
        marks.set(n.id,g);
      }
      (item?front:map.plane).append(g);
    });
    map.plane.append(front);
    for(const item of entries.filter(n=>n.kind==='skill')){
      const n=nodes[indexes.get(item.id)],info=skillInfo(n);
      const b=action('',()=>pick(n),'skill-jump');
      if(info.icon)b.append(catalogs.art('skill-'+info.icon,'ability'));
      b.append(node('span',info.name),node('small',item.points+'/'+item.maxRanks));
      nav.append(b);buttons.set(n.reward.id,b);
    }
    mapView.mountAtlas(map,rail,nav);
    map.reset();
    treeResize?.disconnect();
    treeResize=new ResizeObserver(map.resizeMap);
    treeResize.observe(map.frame);
    const first=entries.find(n=>n.kind==='skill' && n.points===n.maxRanks)||entries[0];
    pick(nodes[indexes.get(first.id)],false);
    return true;
  }

  function emblem() {
    const badge = node('div','','emblem');
    badge.append(catalogs.seal(session.build.class),node('h3',classes[session.build.class]||session.build.class),node('p','选择装备查看详情'));
    const bar = node('div','','loadout');
    const equipped = session.variant().source?.equipSkills;
    const skills = [...catalogs.skillBook.values()];
    if(Array.isArray(equipped)&&equipped.some(Boolean)){
      for(const [i,key] of ['1','2','3','4','L','R'].entries()){
        const skill=equipped[i];
        const base=catalogs.skillText(skill&&skills.find(s=>s.key&&s.key===skill.key)||skill&&skills.find(s=>s.icon&&s.icon===skill.icon));
        const frame=node('div','','loadout-frame');
        if(base){
          const icon='skill-'+(skill.icon||base.icon);
          frame.tabIndex=0;
          frame.append(catalogs.art(icon,'loadout-icon',base.name));
          mapView.hoverCard(frame,base.name,skill.rank?'等级 '+skill.rank:'主动技能',skillDescription(base,skill.rank||1),icon);
        }
        frame.append(node('kbd',key));
        bar.append(frame);
      }
      badge.append(bar);
    }
    return badge;
  }

  return {
    emblem, skillDescription, skillInfo, skillTree,
    disconnect() { treeResize?.disconnect(); },
  };
})();

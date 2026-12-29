const boardView = (() => {
  function boardMap(board) {
    const cells = session.build.paragonBoards?.[board.id]?.cells;
    if (cells?.length !== 441) return;
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 252;
    canvas.setAttribute('role','img');
    canvas.setAttribute('aria-label',guideModel.boardName(board.id) + '选点示意图，按攻略方向显示');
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

  function partialBoardText() {
    const first=session.variant().paragon?.[0];
    return session.build.paragonBoards?.[first?.id]?.cells?.includes(7)
      ? '部分巅峰盘未配置接门，按单盘展示。' : '起始盘未配置，仅展示已配置的巅峰盘。';
  }
  function boardDetail(board, index) {
    const boards = guideModel.items('boards');
    const links = [];
    const line = (from, to, dir) => {
      if (!Array.isArray(dir) || !gates[dir.join(',')]) return;
      const opposite = dir.map(n=>-n);
      links.push(guideModel.boardName(from) + ' ' + gates[dir.join(',')] + ' → ' + guideModel.boardName(to) + ' ' + gates[opposite.join(',')]);
    };
    for (const link of guideModel.boardLinks(board)) line(link.parent,board.id,link.direction);
    for (const child of boards) {
      for (const link of guideModel.boardLinks(child)) if (link.parent === board.id) line(board.id,child.id,link.direction);
    }
    const glyphs = (board.glyphs || []).map(g=>guideModel.glyphName(g) + (g.rank == null ? '' : ' · 等级 ' + g.rank));
    detail.append(node('p',(board.selected?.length || 0) + ' 个已选节点' + (index === 0 && session.variant().paragonTopologyComplete ? ' · 起始盘' : '')));
    boardMap(board);
    reader.addFacts('雕文',glyphs.length ? glyphs : ['攻略未标注雕文']);
    reader.addFacts('接门',links.length ? links : ['暂无已确认的连接']);
    if (session.variant().paragonPartial) detail.append(node('p',partialBoardText()));
    else if (session.variant().paragonTopologyComplete === false) detail.append(node('p','部分盘面连接尚未确认。'));
  }

  function boardAtlas(boards) {
    if(!boards.length||!session.variant().paragonTopologyComplete||!catalogs.artMeta.boards)return false;
    const centers=new Map();
    for(const board of boards){
      if(!session.build.paragonBoards?.[board.id]?.cells)return false;
      let center;
      for(const link of guideModel.boardLinks(board)){
        const origin=centers.get(link.parent);
        if(!origin)return false;
        const point=origin.map((x,i)=>x+460*link.direction[i]);
        if(center && center.some((x,i)=>x!==point[i]))return false;
        center=point;
      }
      centers.set(board.id,center||[0,0]);
    }
    const map=mapView.viewport(mapView.pointBounds([...centers.values()],246),'巅峰盘完整连接路线');
    map.frame.classList.add('board-field');
    const rail=node('div','','atlas-side'),info=node('div','','cell-info');
    const spent=boards.reduce((sum,b)=>sum+b.selected.length,0);
    rail.append(node('h3','巅峰等级 300'),node('small','已花费 '+spent+' 点　可用 '+Math.max(0,342-spent)+' 点'));
    /** @returns {[number,number]} */
    const coords=([x,y],r,c,turns)=>{
      for(let i=0;i<turns;i++)[r,c]=[c,20-r];
      return [x+(c-10)*20,y+(r-10)*20];
    };
    function edge([x1,y1],[x2,y2],cls){
      map.plane.append(mapView.vector('line',{x1,y1,x2,y2,class:cls}));
    }
    function select(board){
      for(const b of rail.querySelectorAll('button'))b.setAttribute('aria-pressed',String(b.dataset.id===board.id));
      info.replaceChildren(node('h4',guideModel.boardName(board.id)+' · '+board.selected.length+' 个目标节点'));
    }
    boards.forEach((board,i)=>{
      const center=centers.get(board.id),[x,y]=center;
      const cells=session.build.paragonBoards[board.id].cells,def=catalogs.artMeta.boards[board.id];
      const pos=k=>coords(center,Math.floor(k/21),k%21,board.rotation);
      const selected=new Set(board.selected.map(([r,c])=>r*21+c));
      for(const link of guideModel.boardLinks(board)){
        const [dx,dy]=link.direction;
        edge([x-260*dx,y-260*dy],[x-200*dx,y-200*dy],'gate-link');
      }
      const name=(i+1)+' · '+guideModel.boardName(board.id);
      const jump=action('',()=>{select(board);map.focus(x,y,490);},'board-jump');
      jump.dataset.id=board.id;
      jump.append(node('strong',name),node('small',(board.rotation||0)*90+'°'));
      for(const g of board.glyphs||[]){
        const id=catalogs.artMeta.glyphs[session.build.class]?.[g.name];
        if(id)jump.append(catalogs.art('glyph-'+id,'rune'));
        jump.append(node('span',guideModel.glyphName(g)+(g.rank==null?'':' · Lv.'+g.rank)));
      }
      rail.append(jump);
      const plate=mapView.vector('rect',{x:x-210,y:y-210,width:420,height:420,class:'board-plate'});
      map.plane.prepend(plate);
      map.plane.append(mapView.vtext(x-208,y-218,name+' · 旋转 '+(board.rotation||0)+' 次','board-label'));
      for(const k of selected){
        if(k%21<20&&selected.has(k+1))edge(pos(k),pos(k+1),'route');
        if(selected.has(k+21))edge(pos(k),pos(k+21),'route');
      }
      cells.forEach((type,k)=>{
        if(!type)return;
        const [cx,cy]=pos(k),on=selected.has(k);
        const g=board.glyphs?.find(a=>a.cell[0]*21+a.cell[1]===k);
        const icon=g&&catalogs.artMeta.glyphs[session.build.class]?.[g.name];
        const data=def?.name===session.build.paragonBoards?.[board.id]?.name&&catalogs.artMeta.cells[def.cells[k]];
        const [column,title,desc]=data||[];
        const label=(g&&guideModel.glyphName(g))||(title&&!title.includes('_')?title:['','普通节点','魔法节点','稀有节点','传奇节点','雕文插槽','接门','起点'][type]);
        const mark=mapView.vector('g',{transform:'translate('+cx+' '+cy+')',class:'cell kind-'+type+(on?' chosen':'')});
        const size=type>=4?21:type===3?17:14;
        const rim=['','plain','blue','rare','legend','socket','plain','plain'][type];
        mark.append(mapView.vector('circle',{r:size/2}),mapView.sprite('rim-'+rim+(on?'On':''),20));
        const symbol=icon?'glyph-'+icon:column>=0?'cell-'+def.cells[k]:null;
        if(symbol)mark.append(mapView.sprite(symbol,icon?30:size*.78));
        mapView.hoverCard(mark,label,(g?.rank?'等级 '+g.rank+' · ':'')+(on?'攻略目标':'攻略未选'),readable(desc),symbol);
        const show=()=>{
          select(board);
          info.append(node('strong',label+(g?.rank!=null?' · Lv.'+g.rank:'')),node('p',readable(desc||'')),node('small',on?'攻略目标':'攻略未选'));
        };
        mapView.interactiveMark(mark,label+' '+readable(desc||''),show);
        if(!on)mark.setAttribute('tabindex','-1');
        map.plane.append(mark);
      });
    });
    rail.append(info);
    select(boards[0]);
    mapView.mountAtlas(map,rail);
    return true;
  }

  return {
    boardAtlas, boardDetail, partialBoardText,
  };
})();

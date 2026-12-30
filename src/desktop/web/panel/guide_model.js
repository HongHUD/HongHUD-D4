const guideModel = (() => {
  function emptyText(page) {
    const v=session.variant(),src=v.source;
    if (page==='warplan' && Object.keys(src?.warplan || {}).length && !warplan.warBranches.length)
      return '战争计划目录未能读取，请刷新配装。';
    if (page==='gear' && talisman.talismanModel(v,session.build)) return '此方案仅配置了护身符栏。';
    // A warning in a different variant or module says nothing about this tab.
    const key={gear:'gear',skills:'skill',boards:'paragon',merc:'mercenary',warplan:'warplan'}[page];
    const supplied=Object.values(src?.[key]??{}).some(x=>x && !x.deleted);
    if (!src || supplied || (page==='skills' && v.unmatched)) return '本次未读到可展示的' + pages[page].title + '，请核对攻略或刷新配装。';
    return pages[page].empty;
  }

  function items(page) {
    if(page==='gear')return equipment.gearRows(session.variant());
    if(page==='merc') {
      const plan=session.variant().source?.mercenary;
      return [plan?.primary,plan?.reinforcement].filter(Boolean);
    }
    if(page==='warplan')return catalogs.gameText?warplan.warBranches.map(b=>({...b,name:catalogs.gameText.branches?.[b.key]||b.name})):warplan.warBranches;
    return session.variant()[pages[page].key] || [];
  }
  function boardName(id) { return catalogs.gameText?.boards?.[id] || session.build.paragonBoards?.[id]?.name || id; }
  function glyphName(g) {
    const key=catalogs.gameText?.glyphKeys?.[session.build.class]?.[g.name];
    return catalogs.gameText?.glyphsByClass?.[session.build.class]?.[key] || catalogs.gameText?.glyphs?.[key] || g.name;
  }
  function skillInfo(n) {
    const r=n.reward,base=catalogs.skillBook.get(r?.id);
    if(!base||base.char!==session.build.class)return null;
    return catalogs.skillText(base,r.mod);
  }
  function skillName(item) {
    const n=catalogs.gameText&&catalogs.trees[session.build.class]?.nodes?.find(node=>node.id===item.id);
    const localized=n&&skillInfo(n);
    if(localized?.name)return localized.name;
    if (item.kind !== 'minor' && item.kind !== 'major') return item.name;
    const base = items('skills').find(n => n.kind === 'skill' && n.name === item.name);
    const kind = item.kind === 'minor' ? '次级分支' : '主要分支';
    const dx = item.x - base?.x, dy = item.y - base?.y;
    if (!Number.isFinite(dx + dy) || (!dx && !dy)) return item.name + ' · ' + kind + ' #' + item.id;
    const direction = ['右','右下','下','左下','左','左上','上','右上'][(Math.round(Math.atan2(dy,dx) / (Math.PI/4)) + 8) % 8];
    return item.name + ' · ' + direction + '侧' + kind;
  }
  function rowText(item, index) {
    if (session.category === 'gear') return [catalogs.slotName(item.slot), catalogs.itemName(item,equipment.sourceItem(item))];
    if (session.category === 'skills') return [item.points + (item.maxRanks ? ' / ' + item.maxRanks : ' 点'), skillName(item)];
    if (session.category === 'warplan') {
      const plan = warplan.warPlan(item);
      return [plan ? warplan.warTotal(plan)+' 点' : plan===false ? '待核对' : '未提供',item.name];
    }
    return ['盘 ' + (index + 1), boardName(item.id)];
  }

  function boardLinks(board) {
    return board.connections ?? (board.connection ? [board.connection] : []);
  }

  return {
    boardLinks, boardName, emptyText, glyphName, items, rowText, skillInfo, skillName,
  };
})();

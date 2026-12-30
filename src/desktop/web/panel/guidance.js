const guidance = (() => {
  let guidanceStatus = '';
  let noticeTimer;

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
    if (!session.build) return;
    const item = guideModel.items(session.category)[session.choices[session.category]];
    let next = guidanceStatus;
    if (!next && !item && !guideModel.items(session.category).length) next = guideModel.emptyText(session.category);
    if (!next && session.category==='boards' && session.variant().paragonPartial) next = boardView.partialBoardText();
    if (!next && !item) next = '在游戏中打开对应面板，助手会自动识别。';
    if (!next && session.category === 'gear') next = '切回游戏，悬停' + item.slot + '，对照装备卡上的青色词条长条。';
    if (!next && session.category === 'skills') {
      next = '切回游戏，打开技能树，将「' + item.name + '」移入视野，' +
        (item.kind === 'skill' ? '核对金框标注的攻略点数。' : '核对对应分支的高亮轮廓。');
    }
    if (!next && session.category === 'boards') next = '切回游戏，打开巅峰盘并移到「' + guideModel.boardName(item.id) + '」，核对节点、雕文和接门。';
    if (!next && session.category === 'warplan') next = '游戏左侧活动路线会变化。按右侧分支核对攻略，手柄移动后请露出多个节点。';
    setGuidance(next);
  }
  const heroRealms = {
    Seasonal:'赛季', SeasonalHardcore:'赛季专家模式', SeasonalSoloSelfFound:'赛季独狼',
    SeasonalSoloSelfFoundHardcore:'赛季专家模式独狼', Eternal:'永恒', EternalHardcore:'永恒专家模式'
  };
  function heroNotice(text) {
    const notice = $('hero-notice');
    notice.textContent = text;
    notice.hidden = !text;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => { notice.hidden = true; }, 4500);
  }
  function renderHero(s) {
    const hero = s.hero || s.previous_hero;
    const badge = $('selected-hero'), link = $('link-hero');
    if (!badge || !link) return;
    badge.hidden = link.hidden = true;
    badge.textContent = '';
    link.onclick = null;
    if (!hero || !classes[hero.class] || !heroRealms[hero.realm]) return;
    const prefix = s.previous_hero ? (hero.confirmed ? '上次确认' : '上次选中') : hero.confirmed ? '已确认' : '当前选中';
    const parts = [prefix + ' ' + hero.name, classes[hero.class], heroRealms[hero.realm]];
    if (hero.level != null) parts.push('等级 ' + hero.level);
    if (hero.paragon != null) parts.push('巅峰 ' + hero.paragon);
    badge.textContent = parts.join(' · ');
    badge.hidden = false;
    if (hero.confirmed && session.build?.class === hero.class && session.build.source?.issues?.length === 0) {
      link.hidden = false;
      link.title = '将当前攻略和方案关联到 ' + hero.name + '，下次进游戏核对职业后自动恢复';
      link.onclick = () => send({linkHero:hero.visit, build_key:session.buildKey, variant:session.variantIndex});
    }
  }
  function beginConnection() {
    guidanceStatus = '配装已载入，正在连接识别引擎…';
  }
  function connecting() {
    renderHero({});
    beginConnection();
    $('recover').hidden = true;
    $('visibility').textContent = '高亮状态待确认';
    $('highlight').dataset.on = 'false';
    $('last-match').textContent = '等待首次游戏内识别';
    $('history').hidden = true;
    setEngine('neutral','正在连接识别引擎…');
    updateGuidance();
  }
  function runtime(s, selectVariant) {
    if (!session.build) return;
    renderHero(s);
    if (session.build.variants[s.variant] && session.variantIndex !== s.variant) selectVariant(s.variant);
    $('recover').hidden = true;
    const {visibility, previous, tone, label, hint} = describeOverlay(s, session.build.class, classes);
    $('visibility').textContent = visibility;
    $('highlight').dataset.on = String(s.visible === true);
    $('last-match').textContent = previous || '等待首次游戏内识别';
    guidanceStatus = hint;
    // The footer only adds the previous match when it says something new.
    $('history').hidden = !previous || previous === label;
    setEngine(tone,label);
    updateGuidance();
  }
  function stopped(reason) {
    renderHero({});
    guidanceStatus = '识别引擎已停止。点击「重新启动」恢复游戏内高亮。';
    $('visibility').textContent = '高亮不可用';
    $('highlight').dataset.on = 'false';
    setEngine('error',reason);
    $('recover').hidden = !session.build;
    updateGuidance();
  }

  return {
    beginConnection, connecting, heroNotice, renderHero, runtime, setEngine,
    setGuidance, stopped, updateGuidance,
  };
})();

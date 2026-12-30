(() => {
  // Client UIFontIcons names map to the same packed artwork as equipment cards.
  // Number colours below are visual examples, never predicates for item state.
  function openGearLegend() {
    const text=(zh,en)=>catalogs.gameText?en:zh;
    const groups=[
      ['词缀标记','Affix icons',[
        ['bullet','普通词缀','Regular affix','空心菱形'],
        ['greater','强效词缀','Greater affix','太古 红白星 GA'],
        ['masterwork','精造词缀','Masterworked affix','蓝紫菱形'],
        ['enhanced','精造＋强效','Masterworked greater affix','太古 橙星 GA'],
        ['temper-greater','回火＋强效','Tempered greater affix','太古 红白星 GA'],
        ['reroll','附魔重洗','Enchanted affix','蓝色循环箭头 reroll'],
        ['transfiguration','嬗变词缀','Transfigured affix','骰子'],
        ['temper','回火标记','Tempered affix'],
      ]],
      ['回火类别','Tempering categories',[
        ['temper-offensive','进攻回火','Offensive temper','攻击 斧头'],
        ['temper-defensive','防御回火','Defensive temper','盾牌'],
        ['temper-resource','资源回火','Resource temper','火焰'],
        ['temper-mobility','移动回火','Mobility temper','机动 翅膀'],
        ['temper-utility','通用回火','Utility temper','辅助'],
        ['temper-weapon','武器回火','Weapon temper','双剑'],
      ]],
      ['威能标记','Power icons',[
        ['legendary','传奇威能','Legendary power','金星'],
        ['unique','暗金威能','Unique power','星形'],
        ['mythic','神话威能','Mythic power','紫星'],
      ]],
      ['数值颜色 · 游戏截图示例','Value colours · observed examples',[
        ['#e1dfda','灰白 · 基础或未确认','Off-white · base or unknown'],
        ['#8b8bf6','蓝紫 · 品质 25','Blue-violet · quality 25'],
        ['#f98f0a','橙色 · 品质 25 的精造词缀','Orange · quality 25, masterworked'],
        ['#edef13','黄色 · 嬗变加品质的普通数值','Yellow · quality bonus','金色 品质 25 嬗变 quality transfigured'],
        ['#e0a8f0','浅紫 · 嬗变加品质的精造目标','Lilac · quality bonus, masterworked','紫色 精造 品质 25 嬗变 quality transfigured'],
      ]],
    ];
    const search=$('legend-search'), results=$('legend-results');
    $('legend-title').textContent=text('装备图标与颜色','Item icons and colours');
    $('legend-close').textContent=text('关闭','Close');
    search.placeholder=text('搜索名称、颜色或形状，如「太古」「盾牌」「紫色」','Search in English or Chinese, e.g. greater, temper, orange');
    search.setAttribute('aria-label',text('查询装备标记','Search item markings'));
    $('legend-note').textContent=text(
      '图标取自游戏客户端。强效与强效回火的星形图标相似，需结合回火信息判断。总品质与精造 25 加嬗变品质相符，且精造目标明确时，目标数值显示浅紫，其余强化数值显示黄色。仅凭品质无法确认，资料不全时保留中性色。',
      'Icons come from the game client. Greater and tempered greater stars look alike. Check tempering details. When total quality matches 25 plus a valid transfiguration bonus, the identified masterworked roll is lilac and other enhanced rolls are yellow. Total quality alone is insufficient. Missing data stays neutral.');
    function render() {
      const terms=search.value.toLowerCase().replace(/([红黄蓝紫白橙])色/g,'$1').trim().split(/[\s＋+]+/);
      results.replaceChildren();
      for(const [zh,en,rows] of groups) {
        const list=node('ul','');
        for(const [key,cn,name,aliases=''] of rows) {
          const keywords=[zh,en,cn.replace('＋',''),name,aliases].join(' ').toLowerCase();
          if(!terms.every(term=>keywords.includes(term)))continue;
          const entry=node('li','');
          if(key.startsWith('#')) {
            const sample=node('strong','12','legend-sample');
            sample.style.color=key;
            entry.append(sample);
          } else entry.append(catalogs.art('card-'+key,'legend-icon'));
          entry.append(node('span',text(cn,name)));
          list.append(entry);
        }
        if(list.childElementCount)results.append(node('h3',text(zh,en)),list);
      }
      if(!results.childElementCount)results.append(node('p',text('未找到匹配的标记，请换个关键词。','No matches. Try a different term.')));
      results.scrollTop=0;
    }
    search.value='';
    search.oninput=render;
    render();
    $('gear-legend').showModal();
  }
  $('gear-key').onclick=$('settings-gear-key').onclick=openGearLegend;
})();

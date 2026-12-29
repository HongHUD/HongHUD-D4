const bossClock = (() => {
  const bossLead = $('boss-lead'), bossSound = $('boss-sound'), bossPinned = $('boss-pinned');
  let bossScheduleKey = '';
  /** @param {number} lead @param {boolean} sound @param {boolean} error @param {boolean} [pinned] */
  function bossSettings(lead, sound, error, pinned = false) {
    bossLead.value = String(lead);
    bossSound.checked = sound;
    bossPinned.checked = pinned;
    bossLead.disabled = bossPinned.disabled = false;
    bossSound.disabled = !lead;
    $('boss-error').hidden = !error;
  }
  /**
   * @param {number} now
   * @param {number} next
   * @param {number} period
   * @param {number | null} target
   * @param {boolean} preview
   */
  function bossTick(now, next, period, target, preview) {
    /** @param {number} n */
    const pad = n => String(n).padStart(2,'0');
    const left = next - now;
    const clock = [Math.floor(left/3600),Math.floor(left/60)%60,left%60].map(pad).join(':');
    const alert = preview ? '提醒预览' : target && target <= now ? '预计已刷新' : '';
    $('boss-btn').dataset.alert = String(Boolean(preview || target));
    $('boss-clock').textContent = alert || clock;
    $('boss-time').textContent = clock;
    const lead = Number(bossLead.value);
    const advance = lead === 60 ? '1 小时' : lead + ' 分钟';
    const status = alert || (target ? '即将刷新，请查看游戏地图' :
      lead ? '提前 ' + advance + '提醒' : '提前提醒已关闭');
    if ($('boss-status').textContent !== status) $('boss-status').textContent = status;
    const local = new Date(now*1000);
    const key = [next, local.toDateString(), local.getTimezoneOffset()].join('/');
    if (key === bossScheduleKey) return;
    bossScheduleKey = key;
    const days = [];
    for (let i=0;i<4;i++) {
      const date = new Date((next+i*period)*1000);
      const day = date.toDateString() === local.toDateString() ? '今天' : '明天';
      const time = pad(date.getHours()) + ':' + pad(date.getMinutes());
      if (!i) $('boss-next').textContent = '下场预计 · ' + day + ' ' + time;
      else {
        const item = node('span',day);
        item.append(node('strong',time));
        days.push(item);
      }
    }
    $('boss-list').replaceChildren(...days);
  }
  $('boss-btn').onclick = () => $('boss-dialog').showModal();
  bossLead.onchange = bossSound.onchange = bossPinned.onchange = () => {
    bossLead.disabled = bossSound.disabled = bossPinned.disabled = true;
    send({boss:{lead:Number(bossLead.value),sound:bossSound.checked,pinned:bossPinned.checked}});
  };
  $('boss-preview').onclick = () => send({boss:'preview'});

  return {
    bossSettings, bossTick,
  };
})();

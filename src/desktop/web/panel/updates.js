// One owner for the header and settings dialog. Receiving an update offer
// only changes the view. Only explicit buttons can request a version switch.
function createUpdater() {
  const dialog = $('portable-versions'), badge = $('update-btn'), pin = $('version-pin');
  const restore = $('version-data'), notice = $('version-notice');
  const header = $('update-message'), back = $('version-rollback');
  const details = $('version-details'), review = $('version-confirmation');
  let disabled = false, pinned = false, savingPin = false, retry = false, offered = '', pinError = '';
  /** @type {'auto' | 'check' | 'install' | 'rollback' | 'restart' | null} */
  let task = null;
  /** @type {Extract<PanelCommand,{update:'rollback'}> | null} */
  let confirmation = null;
  /** @type {UpdateStatus['previous']} */
  let previous;
  /** @param {UpdateStatus} event */
  function failure({code, http, wait}) {
    const messages = {
      limited: '更新源暂时限流，请稍后再试。', missing: '更新包尚未就绪，请稍后重新检查。',
      network:'连接中断，请稍后重试。已有的下载进度会保留。',
      timeout:'连接超时，请检查网络后重试。', tls:'无法建立安全连接，请检查系统时间和网络。',
      http:'更新源暂时不可用，请稍后重试。', response:'更新源返回的文件不完整，请稍后重试。',
      checksum:'安装包校验失败，文件已丢弃，请重新下载。', signature:'无法验证版本签名，已停止更新。',
      busy:'请等当前版本切换完成，或关闭其他助手窗口后重试。', write:'无法写入文件，请检查可用空间和目录权限。',
      locked:'下载文件正被其他程序占用。请稍后再试，已有的下载进度会保留。',
      package:'安装包无法解压或缺少文件，请检查目录权限与磁盘空间。',
      launcher:'无法启动更新程序，请检查 Windows PowerShell 和本机文件权限。',
      version:'可用版本已变化或当前版本已固定，请重新检查。',
      confirmation:'未确认本次版本切换，已停止。请重新选择版本。',
      importing:'请先完成或取消本次攻略导入，再切换版本。',
      unsaved:'当前配装未能保存，已取消版本切换。请检查磁盘空间和写入权限后重试。',
      previous:'找不到完整的旧版本，或旧程序已变化。已取消回退。',
      changed:'当前程序文件与安装记录不符，切换已停止。请保留原目录和备份，完整解压官方安装包到空目录。',
      backup:'无法备份或还原数据，已停止切换。请检查磁盘空间、备份和文件占用。',
      recovery:'自动恢复未完成，请保留备份并联系支持。',
      interrupted:'上次版本切换意外中断，已恢复切换前的数据。',
      startup:'新版本启动失败，已返回切换前的版本和数据。',
      restart:'无法重新启动，请关闭其他助手窗口后重试。'
    };
    const reason = messages[/** @type {keyof typeof messages} */ (code)] || '版本切换失败，请重新检查。';
    return reason + (http ? ' HTTP ' + http : '') + (wait ? ' · 建议等待 ' + wait + ' 秒' : '');
  }
  /** @param {UpdateStatus} e */
  function progress(e) {
    if (e.message === 'retry') {
      const reason = e.http === 429 ? '更新源限流' : e.http === 404 ? '更新包暂未就绪' :
        e.code === 'timeout' ? '连接超时' : '连接暂时中断';
      return reason + '，' + e.wait + ' 秒后' + (e.switching ? '切换到 GitHub' : '重试') + '（' + e.attempt + '/3）';
    }
    if (e.stage === 'download') return (e.source === 'github' ? 'GitHub 备用下载 ' : '正在下载 ') + e.message;
    if (e.stage === 'manifest') return '正在检查更新…';
    if (e.stage === 'rollback') return '正在核对上个版本和备份…';
    return '正在准备更新，请勿退出…';
  }
  const blocked = () => disabled || savingPin || task !== null;
  const optionsOpen = () => dialog.open && !dialog.hidden && !disabled && !confirmation && !details.hidden;
  function resetChoice() {
    confirmation = null;
    restore.checked = false;
  }
  function render() {
    const busy = blocked();
    badge.disabled = busy;
    badge.textContent = pinned ? '版本已固定' : task === 'auto' || task === 'check' ? '检查中' :
      busy ? '处理中' : offered ? '查看新版' : '检查更新';
    $('version-check').disabled = busy;
    $('version-install').disabled = busy || !offered || pinned;
    back.disabled = busy || !previous;
    $('version-confirm').disabled = busy || !confirmation;
    pin.disabled = disabled || savingPin || (task !== null && task !== 'auto');
    if (!savingPin) pin.checked = pinned;
    $('version-offer').hidden = !offered || pinned;
    $('version-new').textContent = '可更新至 ' + offered;
    $('version-install').textContent = retry ? '重试更新并重启' : '更新并重启';
    $('version-options').hidden = !previous;
    $('version-previous').textContent = previous ? (previous.undo ? '切回 ' : '回退到 ') + previous.version : '回退版本';
    $('version-description').textContent = previous
      ? (previous.backupBytes ? '已保留上次切换前的数据，备份大小 ' +
        Math.ceil(previous.backupBytes / 1024).toLocaleString() + ' KiB。' : '没有可用的数据备份，只能切换程序。')
      : '还没有可回退的版本。首次在此更新后，会保留上一个版本和更新前的数据。';
    restore.disabled = busy || !previous?.backupBytes;
    if (!previous?.backupBytes) restore.checked = false;
    $('version-impact').textContent = restore.checked
      ? '攻略库、收藏、备注和设置会恢复到上次切换前。当前数据将先备份，联网统计选择不变。'
      : '只切换程序，保留当前攻略和设置。切换后自动固定版本。';
    $('version-impact').dataset.replace = String(restore.checked);
    back.textContent = previous?.undo ? '切回上一版…' : '回退到上一版…';
    details.hidden = !!confirmation;
    review.hidden = !confirmation;
    if (confirmation) {
      $('version-confirm-title').textContent = '确认切换至 ' + confirmation.version + '？';
      $('version-confirm-impact').textContent = confirmation.data
        ? '现有的攻略库、收藏、备注和设置会被上次切换前的数据替换。联网统计选择不变。'
        : '只切换程序，你当前的攻略、收藏、备注和设置都会保留。';
    }
  }
  function open() {
    if (disabled || dialog.open) return;
    resetChoice();
    render();
    dialog.showModal();
  }
  // Dismissing the dialog only discards the unsubmitted choice. The native
  // task still owns the controls until a terminal result arrives.
  dialog.oncancel = resetChoice;
  dialog.onclose = () => { if (!dialog.open) resetChoice(); };
  /** @param {Extract<PanelCommand,{update:'check'|'install'|'rollback'}>} request */
  function start(request) {
    if (blocked()) return;
    task = request.update;
    if (task !== 'install') offered = '';
    pinError = '';
    retry = false;
    resetChoice();
    render();
    send(request);
  }
  $('version-open').onclick = open;
  badge.onclick = () => {
    if (blocked() || dialog.open) return;
    if (pinned || offered) open();
    else start({update:'check'});
  };
  $('version-check').onclick = () => {
    if (optionsOpen()) start({update:'check'});
  };
  pin.onchange = () => {
    if (!optionsOpen() || pin.disabled || savingPin) return;
    savingPin = true;
    render();
    send({update:'pin',fixed:pin.checked});
  };
  $('version-install').onclick = () => {
    if (optionsOpen() && offered && !pinned && !$('version-offer').hidden) {
      start({update:'install',version:offered});
    }
  };
  restore.onchange = () => { confirmation = null; render(); };
  $('version-cancel').onclick = () => {
    if (!dialog.open || !confirmation) return;
    resetChoice();
    render();
    back.focus();
  };
  back.onclick = () => {
    if (!optionsOpen() || blocked() || !previous) return;
    // The command and the warning must refer to exactly the same selection.
    confirmation = {update:'rollback',version:previous.version,data:restore.checked && !!previous.backupBytes};
    render();
    $('version-cancel').focus();
  };
  $('version-confirm').onclick = () => {
    if (dialog.open && !dialog.hidden && !review.hidden && confirmation) start(confirmation);
  };
  /** @param {UpdateStatus} e */
  return function updateStatus(e) {
    const {state,message} = e;
    if (disabled && state !== 'preferences') return;
    disabled = state === 'disabled';
    badge.hidden = $('version-open').hidden = disabled;
    resetChoice();
    const automatic = task === 'auto' || !!e.checking;
    let text = '';
    if (disabled) {
      if (dialog.open) dialog.close();
      offered = pinError = '';
      previous = null;
      pinned = savingPin = retry = false;
      task = null;
    } else if (state === 'preferences') {
      previous = e.previous;
      pinned = !!e.fixed;
      $('version-current').textContent = e.version || '';
      if (e.stage === 'pin') {
        savingPin = false;
        pinError = e.code ? '未能保存版本固定设置。' + failure(e) : '';
      }
      // A preferences refresh never completes a user-initiated transfer.
      if (e.checking) task = 'auto';
      else if (task === 'auto') task = null;
      if (pinned) text = '已固定当前版本，自动检查已关闭。';
      else if (task === 'auto') text = '正在检查更新…';
    } else if (state === 'progress') {
      task ??= e.checking ? 'auto' : e.stage === 'manifest' ? 'check' : e.stage === 'rollback' ? 'rollback' : 'install';
      text = progress(e);
    } else if (state === 'restart') {
      task = 'restart';
      text = '正在重启助手…';
    } else {
      if (state === 'available') {
        offered = message || '';
        retry = false;
        text = '发现新版 ' + offered + (pinned ? '，解除固定后可更新。' : '，可继续使用当前版本。');
      } else if (state === 'current') {
        offered = '';
        text = '已是最新版本 ' + message;
      } else {
        if (e.code === 'version') offered = '';
        retry = task === 'install' && !!offered;
        text = failure(e);
      }
      task = null;
    }
    render();
    const error = state === 'error' || !!pinError;
    notice.dataset.error = String(error);
    notice.textContent = header.textContent = [pinError,text].filter(Boolean).join(' ');
    notice.hidden = !notice.textContent;
    header.hidden = notice.hidden || (!error && (state === 'preferences' ||
      (automatic && (state === 'current' || state === 'progress'))));
  };
}

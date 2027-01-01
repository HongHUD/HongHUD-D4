// One owner for the header and settings dialog. Receiving an update offer
// only changes the view. Only explicit buttons can request a version switch.
function createUpdater() {
  const dialog = $('portable-versions'), badge = $('update-btn'), pin = $('version-pin');
  const restore = $('version-data'), notice = $('version-notice');
  const header = $('update-message'), back = $('version-rollback');
  let busy = false, pinned = false, offered = '', confirm = false, manual = false, checking = false;
  let installing = false, retry = false;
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
      busy:'已有更新任务或另一个助手正在运行。', write:'无法写入文件，请检查可用空间和目录权限。',
      package:'安装包无法解压或缺少文件，请检查目录权限与磁盘空间。',
      launcher:'无法启动更新程序，请检查 Windows PowerShell 和本机文件权限。',
      version:'可用版本已变化或当前版本已固定，请重新检查。',
      previous:'找不到完整的旧版本，或旧程序已变化。已取消回退。',
      backup:'无法备份或还原数据，已停止切换。请检查磁盘空间、备份和文件占用。',
      recovery:'自动恢复未完成，请保留备份并联系支持。',
      startup:'新版本启动失败，已返回切换前的版本和数据。',
      restart:'无法重新启动，请关闭其他助手窗口后重试。'
    };
    const reason = messages[/** @type {keyof typeof messages} */ (code)] || '版本切换失败，请重新检查。';
    return reason + (http ? ' HTTP ' + http : '') + (wait ? ' · 建议等待 ' + wait + ' 秒' : '');
  }
  /** @param {UpdateStatus} e */
  function progress(e) {
    if (e.message === 'retry') {
      const reason = e.http === 429 ? '更新源限流' : '连接暂时中断';
      return reason + '，' + e.wait + ' 秒后' + (e.switching ? '切换到 GitHub' : '重试') + '（' + e.attempt + '/3）';
    }
    if (e.stage === 'download') return (e.source === 'github' ? 'GitHub 备用下载 ' : '正在下载 ') + e.message;
    if (e.stage === 'manifest') return '正在检查更新…';
    if (e.stage === 'rollback') return '正在核对上个版本和备份…';
    return '正在准备更新，请勿退出…';
  }
  function render() {
    badge.disabled = busy;
    badge.textContent = pinned ? '版本已固定' : checking ? '检查中' : busy ? '处理中' : offered ? '查看新版' : '检查更新';
    $('version-check').disabled = $('version-install').disabled = back.disabled = busy;
    pin.disabled = busy && !checking;
    pin.checked = pinned;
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
    $('version-details').hidden = confirm;
    $('version-confirmation').hidden = !confirm;
    if (confirm && previous) {
      $('version-confirm-title').textContent = '确认切换至 ' + previous.version + '？';
      $('version-confirm-impact').textContent = restore.checked
        ? '现有的攻略库、收藏、备注和设置会被上次切换前的数据替换。联网统计选择不变。'
        : '只切换程序，你当前的攻略、收藏、备注和设置都会保留。';
    }
  }
  function open() {
    confirm = false;
    restore.checked = false;
    render();
    if (!dialog.open) dialog.showModal();
  }
  /** @param {PanelCommand} request */
  function start(request) {
    if (busy) return;
    busy = true;
    confirm = false;
    render();
    send(request);
  }
  function check() {
    if (busy) return;
    manual = true;
    retry = false;
    offered = '';
    start({update:'check'});
  }
  $('version-open').onclick = open;
  badge.onclick = () => {
    if (pinned || offered) open();
    else check();
  };
  $('version-check').onclick = check;
  pin.onchange = () => {
    if (busy && !checking) return;
    pin.disabled = true;
    send({update:'pin',fixed:pin.checked});
  };
  $('version-install').onclick = () => {
    if (!busy && offered && !pinned) {
      installing = true;
      start({update:'install',version:offered});
    }
  };
  restore.onchange = () => { confirm = false; render(); };
  $('version-cancel').onclick = () => { confirm = false; render(); back.focus(); };
  back.onclick = () => {
    if (!previous || busy) return;
    confirm = true;
    render();
    $('version-cancel').focus();
  };
  $('version-confirm').onclick = () => {
    if (!previous || busy || !confirm || !dialog.open) return;
    offered = '';
    start({update:'rollback',version:previous.version,data:restore.checked && !!previous.backupBytes});
  };
  /** @param {UpdateStatus} e */
  return function updateStatus(e) {
    const {state,message} = e;
    badge.hidden = $('version-open').hidden = state === 'disabled';
    if (state === 'disabled') { header.hidden = true; return; }
    checking = !!e.checking || (state === 'progress' && e.stage === 'manifest' && !manual && !installing);
    busy = state === 'progress' || state === 'restart' || checking;
    confirm = false;
    let text = '';
    if (state === 'preferences') {
      previous = e.previous;
      pinned = !!e.fixed;
      $('version-current').textContent = e.version || '';
      if (pinned) text = '已固定当前版本，自动检查已关闭。';
    } else if (state === 'available') {
      offered = message || '';
      retry = false;
      text = '发现新版 ' + offered + (pinned ? '，解除固定后可更新。' : '，可继续使用当前版本。');
    } else if (state === 'current') {
      offered = '';
      text = '已是最新版本 ' + message;
    } else if (state === 'error') {
      if (e.code === 'version') offered = '';
      retry = installing && !!offered;
      text = failure(e);
    } else if (state === 'progress') {
      text = progress(e);
    }
    render();
    notice.dataset.error = String(state === 'error');
    notice.textContent = header.textContent = text;
    notice.hidden = !text;
    header.hidden = !text || state === 'preferences' || (!manual && (state === 'current' || (busy && e.stage === 'manifest')));
    if (!busy) { manual = false; installing = false; }
  };
}

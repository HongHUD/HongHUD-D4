/** @param {(hint: string) => void} updateGearHint */
function createSettings(updateGearHint) {
  /** @type {'check' | 'install'} */
  let updateAction = 'check';
  /** @param {UpdateStatus} status */
  function updateStatus({state,message}) {
    const button = $('update-btn'), status = $('update-message');
    button.hidden = state === 'disabled';
    button.disabled = state === 'progress';
    updateAction = state === 'available' ? 'install' : 'check';
    button.textContent = state === 'available' ? '更新并重启' : state === 'progress' ? '正在更新' : '检查更新';
    status.hidden = state === 'disabled';
    status.textContent = ({available:'发现新版 ' + message, current:'已是最新版本 ' + message,
      progress:'正在下载并验证更新 ' + message, error:'更新失败，可重新检查。' + message,
      disabled:'', restart:''})[state] || '';
  }
  $('update-btn').onclick = () => {
    $('update-btn').disabled = true;
    $('update-message').hidden = false;
    $('update-message').textContent = updateAction === 'install' ? '正在准备更新…' : '正在检查更新…';
    send({update:updateAction});
  };
  $('settings-btn').onclick = () => $('settings').showModal();
  const detailsCheck = $('always-show-details');
  function gearHint() {
    const hint = '按住 Alt 或手柄 Y 比较另一枚戒指或双持武器。';
    return hint + (detailsCheck.checked ? '装备词条对照自动展开' : 'F8 展开装备词条对照');
  }
  const diagnosticsCheck = $('diagnostics-enabled');
  const diagnosticsLimit = $('diagnostics-max-mb');
  const miniMapCheck = $('hellwyrm-minimap');
  const worldMapCheck = $('hellwyrm-world');
  const snapshotHotkey = $('snapshot-hotkey'), gameplayOnly = $('boss-gameplay-only');
  snapshotHotkey.onchange = () => saveSettings({snapshot_hotkey:Number(snapshotHotkey.value)});
  gameplayOnly.onchange = () => saveSettings({boss_gameplay_only:gameplayOnly.checked});
  $('open-scene-reports').onclick = () => send({open_scene_reports:true});
  $('open-log-directory').onclick = () => send({open_log_directory:true});
  const dialog = $('quality-dialog');
  let offered = false, choicePending = false;
  /** @param {boolean} accepted */
  function chooseQuality(accepted) {
    if (choicePending) return;
    choicePending = true;
    if (dialog.open) dialog.close();
    saveSettings({quality_sharing:accepted});
  }
  $('quality-review').onclick = () => dialog.showModal();
  $('quality-privacy').onclick = () => send({open_privacy:true});
  $('quality-stop').onclick = $('quality-decline').onclick = () => chooseQuality(false);
  $('quality-agree').onclick = () => chooseQuality(true);
  dialog.oncancel = event => {
    event.preventDefault();
    chooseQuality(false);
  };
  const settingsInputs = [snapshotHotkey, gameplayOnly, detailsCheck, miniMapCheck, worldMapCheck,
    diagnosticsCheck, diagnosticsLimit, $('quality-review'), $('quality-stop')];
  /** @param {PanelSettings} settings */
  function diagnosticsSettings({enabled, maxMb, path, error, qualityNotice, qualityChoice, snapshotKey = 7, bossGameplayOnly = false, alwaysShowDetails = true, hellwyrmAvailable = false, hellwyrmMinimap = true, hellwyrmWorld = true}) {
    $('hellwyrm-options').disabled = !hellwyrmAvailable;
    $('hellwyrm-unavailable').hidden = hellwyrmAvailable;
    $('hellwyrm-help').hidden = !hellwyrmAvailable;
    miniMapCheck.checked = hellwyrmMinimap;
    worldMapCheck.checked = hellwyrmWorld;
    snapshotHotkey.value = String(snapshotKey);
    gameplayOnly.checked = bossGameplayOnly;
    detailsCheck.checked = alwaysShowDetails;
    updateGearHint(gearHint());
    const feedback = $('settings-feedback');
    diagnosticsCheck.checked = enabled;
    diagnosticsLimit.value = String(maxMb);
    for (const input of settingsInputs) input.disabled = false;
    $('quality-review').hidden = !qualityNotice;
    $('quality-stop').hidden = !qualityNotice || qualityChoice !== true;
    $('quality-state').textContent = !qualityNotice ? '此版本未接入统计服务，不会发送数据。' :
      qualityChoice === true ? '已参与，可随时停止。' : '未参与。此选择与本地日志相互独立。';
    if (qualityNotice) {
      const {recipient, host, region} = qualityNotice;
      $('quality-destination').textContent =
        '接收方为' + recipient + '（' + host + '）。数据经 Cloudflare 网络传输，涉及跨境处理。处理地区为' + region + '。' +
        (dialog.open && error ? error : '');
      if (qualityChoice == null && !offered) {
        offered = true;
        dialog.showModal();
      }
    }
    $('diagnostics-log-path').textContent = path;
    feedback.textContent = error || '';
    feedback.hidden = !error;
    if (choicePending && error) {
      // The first choice is made before the settings dialog has ever opened.
      if (!$('settings').open) $('settings').showModal();
      feedback.scrollIntoView?.({block:'nearest'});
    }
    choicePending = false;
  }
  /** @param {SettingChange} change */
  function saveSettings(change) {
    for (const input of settingsInputs) input.disabled = true;
    send(change);
  }
  miniMapCheck.onchange = () => saveSettings({hellwyrm_minimap:miniMapCheck.checked});
  worldMapCheck.onchange = () => saveSettings({hellwyrm_world:worldMapCheck.checked});
  detailsCheck.onchange = () => saveSettings({always_show_affix_details:detailsCheck.checked});
  diagnosticsCheck.onchange = () => saveSettings({perf_telemetry:diagnosticsCheck.checked});
  diagnosticsLimit.onchange = () => saveSettings({diagnostics_max_mb:Number(diagnosticsLimit.value)});

  return {
    diagnosticsSettings, gearHint, updateStatus,
  };
}

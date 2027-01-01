/** @param {(hint: string) => void} updateGearHint */
function createSettings(updateGearHint) {
  const updateStatus = createUpdater();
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
  const qualityCheck = $('quality-enabled'), qualityDetails = $('quality-details');
  const banner = $('quality-banner'), stop = $('quality-stop'), retry = $('quality-retry');
  let dismissed = false, choicePending = false;
  /** @param {boolean} enabled */
  function chooseQuality(enabled) {
    if (qualityCheck.disabled) return;
    choicePending = true;
    saveSettings({quality_sharing:enabled});
  }
  qualityCheck.onchange = () => chooseQuality(qualityCheck.checked);
  stop.onclick = retry.onclick = () => chooseQuality(false);
  $('quality-dismiss').onclick = () => {
    dismissed = true;
    banner.hidden = true;
  };
  $('quality-review').onclick = () => {
    $('settings').showModal();
    qualityDetails.open = true;
    qualityCheck.focus();
    $('quality-option').scrollIntoView({block:'start'});
  };
  $('quality-privacy').onclick = () => send({open_privacy:true});
  const settingsInputs = [snapshotHotkey, gameplayOnly, detailsCheck, miniMapCheck, worldMapCheck,
    diagnosticsCheck, diagnosticsLimit, qualityCheck, stop, retry];
  /** @param {PanelSettings} settings */
  function diagnosticsSettings({enabled, maxMb, path, error, qualityNotice, qualityChoice, qualityStarted = false, qualityStopUnsaved = false, snapshotKey = 7, bossGameplayOnly = false, alwaysShowDetails = true, hellwyrmAvailable = false, hellwyrmMinimap = true, hellwyrmWorld = true}) {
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
    retry.hidden = !qualityStopUnsaved;
    qualityCheck.disabled = !qualityNotice;
    qualityCheck.checked = !!qualityNotice && qualityChoice === true;
    $('quality-option').hidden = qualityDetails.hidden = !qualityNotice;
    banner.hidden = dismissed || !qualityStarted || !qualityCheck.checked;
    $('quality-state').textContent = !qualityNotice ? '此版本未接入统计服务，不会发送数据。' :
      qualityCheck.checked ? '默认开启，可随时关闭。不会上传截图、攻略或本地日志。' :
      qualityStopUnsaved ? '本次已关闭，重启前请重新保存。' :
      qualityChoice === false ? '已关闭。不会发送统计，不影响本地日志或其他功能。' :
      '统计未开启。请核对接收方和隐私说明后再开启。';
    $('quality-destination').textContent = qualityNotice
      ? '由' + qualityNotice.recipient + '（' + qualityNotice.host + '）接收，经 Cloudflare 跨境传输，在' + qualityNotice.region + '处理。'
      : '';
    $('diagnostics-log-path').textContent = path;
    feedback.textContent = error || '';
    feedback.hidden = !error;
    if (error && (choicePending || $('settings').open)) {
      // The banner can switch off reporting without opening Settings.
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

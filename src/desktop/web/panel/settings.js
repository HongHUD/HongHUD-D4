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
  const settingsInputs = [snapshotHotkey, gameplayOnly, detailsCheck, miniMapCheck, worldMapCheck, diagnosticsCheck, diagnosticsLimit];
  /** @param {PanelSettings} settings */
  function diagnosticsSettings({enabled, maxMb, path, error, snapshotKey = 7, bossGameplayOnly = false, alwaysShowDetails = true, hellwyrmAvailable = false, hellwyrmMinimap = true, hellwyrmWorld = true}) {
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
    $('diagnostics-log-path').textContent = path;
    feedback.textContent = error || '';
    feedback.hidden = !error;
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

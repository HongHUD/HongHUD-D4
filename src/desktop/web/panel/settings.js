/** @param {(hint: string) => void} updateGearHint */
function createSettings(updateGearHint) {
  const updateStatus = createUpdater();
  $('settings-btn').onclick = () => $('settings').showModal();
  const detailsCheck = $('always-show-details');
  function gearHint() {
    return detailsCheck.checked ? '按住 Alt 查看另一枚戒指或双持武器，松开恢复。装备词条对照自动展开' : '按住 Alt 查看另一枚戒指或双持武器，松开恢复。F8 展开装备词条对照';
  }
  const diagnosticsCheck = $('diagnostics-enabled');
  const diagnosticsLimit = $('diagnostics-max-mb');
  const miniMapCheck = $('hellwyrm-minimap');
  const worldMapCheck = $('hellwyrm-world');
  const snapshotHotkey = $('snapshot-hotkey'), gameplayOnly = $('boss-gameplay-only');
  snapshotHotkey.onchange = () => saveSettings({snapshot_hotkey:Number(snapshotHotkey.value)});
  gameplayOnly.onchange = () => saveSettings({boss_gameplay_only:gameplayOnly.checked});
  $('open-scene-reports').onclick = () => send({open_scene_reports:true});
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

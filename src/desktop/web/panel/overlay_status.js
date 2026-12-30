// The requested F9 state, effective visibility and last published match are
// independent. Compute all labels from a single host snapshot before painting.
const describeOverlay = (() => {
  const stateId = Object.fromEntries(Object.entries(overlayStates).map(([name, [id]]) => [name, id]));
  const states = Object.fromEntries(Object.values(overlayStates).map(([id, tone, label]) => [id, [tone, label]]));

  /**
   * @param {OverlayStatus} status
   * @param {string} activeClass
   * @param {Record<string,string>} classNames
   */
  return (status, activeClass, classNames) => {
    const unavailable = !status.visible && status.visibility_requested === true;
    const tooSmall = status.state === stateId.ResolutionTooLow;
    const visibility = tooSmall ? '识别已暂停' : status.visible ? '高亮已开启' : unavailable ? '高亮暂不可用' : '高亮已隐藏';
    const previous = states[status.last_match ?? '']?.[1];
    let [tone, label] = states[status.state] || ['neutral','等待识别游戏画面'];
    if (status.state === stateId.ClassMismatch) {
      tone = 'error';
      label = '职业不符 · 当前' + (classNames[status.game_class ?? ''] || '角色') + ' / 配装' + (classNames[activeClass] || activeClass);
    } else if (unavailable && !tooSmall) {
      label = '当前方案没有可用指引，请切换方案';
    } else if (!status.visible && status.state === stateId.Idle) {
      label = '识别已暂停 · 按 F9 恢复';
    }
    if (!unavailable && status.state === stateId.WaitingGame && status.last_problem) {
      label += ' · 刚才在游戏中：' + status.last_problem;
    }
    const error = status.error || (status.state !== stateId.WaitingGame && status.visible && status.affix_issue);
    if (error) {
      tone = 'error';
      label = error;
    }
    const showReason = tone === 'error' || unavailable || tooSmall || status.state === stateId.WaitingParagonClass;
    const hint = showReason ? label : !status.visible ? '高亮已隐藏，按 F9 恢复。' : '';
    return {visibility, previous, tone, label, hint};
  };
})();

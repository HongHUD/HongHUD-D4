// Shared by the offline dashboard and its integration tests. All boundaries are UTC.
function createOperationsModel(limits) {
  'use strict';
  const DAY = 86400000;
  const offset = (day, n) => new Date(Date.parse(day + 'T00:00:00Z') + n * DAY).toISOString().slice(0, 10);
  const today = () => new Date().toISOString().slice(0, 10);
  const range = (end, n) => Array.from({ length: n }, (_, i) => offset(end, i + 1 - n));
  const ratio = (num, den) => (den > 0 ? num / den : null);
  const sum = (row, keys) => keys.reduce((s, key) => s + (row[key] || 0), 0);
  const div = (a, b) => (b && a <= b ? a / b : null);
  const platforms = ['d2core', 'maxroll', 'd4builds', 'mobalytics', 'infinity'];
  const classes = [
    'barbarian',
    'druid',
    'necromancer',
    'rogue',
    'sorcerer',
    'spiritborn',
    'paladin',
    'warlock',
    'unknown',
  ];
  const features = [
    'gear',
    'skills',
    'paragon',
    'warplan',
    'mercenary',
    'temper',
    'mechanic',
    'talisman',
    'hellwyrm',
  ];
  const completed = ['end_browse', 'end_guide', 'end_game', 'end_shown'];
  const keys = Object.keys(limits);
  const stable = (v) =>
    typeof v === 'string' &&
    /^v\d{1,5}\.\d{1,5}\.\d{1,5}$/.test(v) &&
    v
      .slice(1)
      .split('.')
      .every((t) => +t <= 65535 && String(+t) === t);
  const validDay = (d) =>
    typeof d === 'string' && /^20\d\d-\d\d-\d\d$/.test(d) && Number.isFinite(Date.parse(d)) && offset(d, 0) === d;
  const gaps = Array.from({ length: 30 }, (_, i) => 'gap_' + (i + 1));
  const metrics = (row, prefix) =>
    sum(
      row,
      keys.filter((k) => k.startsWith(prefix))
    );
  function validate(input) {
    if (Array.isArray(input) && input.length === 1 && Array.isArray(input[0]?.results)) {
      if (input[0].success === false) throw Error('D1 查询失败，不能作为报表。');
      input = input[0].results;
    }
    if (!Array.isArray(input) || !input.length || input.length > 4096)
      throw Error('需要 operations_report 的 JSON 数组，最多 4,096 条。');
    const seen = new Set();
    const rows = input.map((r, i) => {
      const error = () => {
        throw Error('第 ' + (i + 1) + ' 条记录无效。请导出未修改的 operations_report 汇总。');
      };
      if (
        !r ||
        typeof r !== 'object' ||
        Object.keys(r).length !== 5 ||
        !['day', 'version', 'channel', 'batches', 'counts'].every((k) => Object.hasOwn(r, k)) ||
        !validDay(r.day) ||
        !stable(r.version) ||
        !['portable', 'store'].includes(r.channel) ||
        !Number.isSafeInteger(r.batches) ||
        r.batches < 1 ||
        r.batches > 100000000
      )
        error();
      const key = [r.day, r.version, r.channel].join('/');
      if (seen.has(key)) throw Error('发现重复的日期、版本和渠道，已停止导入以防重复计算。');
      seen.add(key);
      let data = r.counts;
      if (typeof data === 'string') {
        try {
          data = JSON.parse(data);
        } catch {
          error();
        }
      }
      if (!data || typeof data !== 'object' || Array.isArray(data) || !Object.keys(data).length) error();
      const counts = {};
      for (const [k, v] of Object.entries(data)) {
        if (!Object.hasOwn(limits, k) || !Number.isSafeInteger(v) || v < 0 || v > limits[k] * r.batches) error();
        if (v) counts[k] = v;
      }
      if (
        !Object.keys(counts).length ||
        (counts.active || 0) > r.batches ||
        (counts.previous_session || 0) > (counts.sessions || 0) ||
        (counts.shown_seconds || 0) > (counts.foreground_seconds || 0) ||
        (counts.initial_empty || 0) + (counts.initial_existing || 0) > (counts.sessions || 0) ||
        (counts.activity_unconfirmed || 0) > (counts.active || 0) - (counts.first_seen || 0) ||
        sum(counts, ['first_seen', 'gap_older', ...gaps]) !== (counts.active || 0) ||
        [1, 7, 30].some(
          (age) =>
            sum(
              counts,
              [1, 7, 30].filter((d) => d <= age).map((d) => 'return_d' + d)
            ) > sum(counts, gaps.slice(0, age))
        ) ||
        sum(counts, completed) !== metrics(counts, 'duration_') ||
        sum(counts, completed) > r.batches ||
        (counts.previous_unclean || 0) > (counts.previous_session || 0)
      )
        error();
      const before = { day: r.day, version: r.version, channel: r.channel, batches: r.batches };
      return { ...before, counts };
    });
    return rows.sort(
      (a, b) =>
        a.day.localeCompare(b.day) ||
        a.version.localeCompare(b.version, 'en', { numeric: true }) ||
        a.channel.localeCompare(b.channel)
    );
  }
  function totals(rows) {
    if (!rows.length) return null;
    const t = Object.fromEntries(keys.map((k) => [k, 0]));
    t.batches = 0;
    for (const row of rows) {
      t.batches += row.batches;
      for (const [key, value] of Object.entries(row.counts)) {
        t[key] += value;
        if (!Number.isSafeInteger(t[key])) throw Error('计数超过可精确计算的范围。');
      }
    }
    t.closed = sum(t, completed);
    t.withGuide = t.closed - t.end_browse;
    t.inGame = t.end_game + t.end_shown;
    t.activation = div(t.end_shown, t.closed);
    t.meanSeconds = ratio(t.closed_seconds, t.closed);
    t.previewDecisions = sum(t, ['preview_apply', 'preview_star', 'preview_save', 'preview_cancel']);
    t.applyRate = div(t.preview_apply, t.previewDecisions);
    t.onlineOK = sum(
      t,
      platforms.map((p) => p + '_ok')
    );
    t.onlineErrors = sum(
      t,
      platforms.map((p) => p + '_failed')
    );
    t.online = t.onlineOK + t.onlineErrors;
    t.importRate = div(t.onlineOK, t.online);
    t.importFailure = div(t.onlineErrors, t.online);
    t.slowImport = div(t.import_10_plus, t.onlineOK);
    t.checkFailure = div(t.update_check_error, t.update_ok + t.update_check_error);
    t.updated = t.update_ready + t.update_install_error;
    t.handoff = div(t.update_ready, t.updated);
    t.ocrRead = t.ocr_fast + t.ocr_medium + t.ocr_slow;
    t.ocrTasks = t.ocrRead + t.ocr_error;
    t.ocrFailure = div(t.ocr_error, t.ocrTasks);
    t.ocrSlow = div(t.ocr_slow, t.ocrRead);
    t.polls = t.fresh + t.unchanged + t.invalid + t.capture_error;
    t.captureFailure = div(t.invalid + t.capture_error, t.polls);
    t.inputKnown = t.input_keyboard + t.input_controller;
    t.controller = div(t.input_controller, t.inputKnown);
    t.inputCoverage = div(t.inputKnown, t.inputKnown + t.input_unknown);
    t.knownGear = t.gear_hit + t.gear_miss;
    t.gearShare = div(t.gear_hit, t.knownGear);
    t.foregroundHours = t.foreground_seconds / 3600;
    t.showRate = div(t.shown_seconds, t.foreground_seconds);
    t.crashProxy = div(t.previous_unclean, t.previous_session);
    t.showCount = sum(
      t,
      features.map((f) => 'show_' + f)
    );
    t.receipts = metrics(t, 'delivery_');
    t.receiptRate = div(t.delivery_ok, t.receipts);
    return t;
  }
  function calendar(rows) {
    const byDay = new Map();
    for (const row of rows) {
      if (!byDay.has(row.day)) byDay.set(row.day, []);
      byDay.get(row.day).push(row);
    }
    return new Map(Array.from(byDay, ([day, rs]) => [day, totals(rs)]));
  }
  // A profile is counted at its first activity inside the window. An earlier
  // activity within the same window is already counted, even across upgrades.
  function reach(all, end, length) {
    if (!Number.isInteger(length) || length < 1 || length > 30) throw Error('活跃窗口应为 1 至 30 天。');
    let value = 0,
      unconfirmed = 0,
      suppressed = 0,
      missing = 0;
    for (const [i, d] of range(end, length).entries()) {
      const t = all.get(d);
      if (!t) {
        missing++;
        continue;
      }
      value += t.active;
      for (let k = 1; k <= i; k++) value -= t['gap_' + k];
      unconfirmed += t.activity_unconfirmed;
      suppressed += t.activity_suppressed + t.discarded_day;
    }
    return { value: missing ? null : value, missing, unconfirmed, suppressed };
  }
  function cohort(all, day, age, cut) {
    const maturity = offset(day, age),
      first = all.get(day),
      final = all.get(maturity);
    const denominator = first?.first_seen ?? null;
    const raw = final?.['return_d' + age] ?? null;
    const state =
      maturity > cut
        ? 'pending'
        : !first || !final
          ? 'missing'
          : raw > denominator
            ? 'invalid'
            : !denominator
              ? 'empty'
              : denominator < 20
                ? 'small'
                : 'ok';
    return {
      day,
      age,
      maturity,
      base: denominator,
      returns: state === 'pending' ? null : raw,
      state,
      rate: state === 'ok' ? raw / denominator : null,
    };
  }
  // Compare cohorts whose return day lands inside the selected period.
  function retention(all, end, span, age, cut) {
    let base = 0,
      returns = 0,
      eligible = 0,
      invalid = 0,
      missing = 0;
    for (const d of range(end, span)) {
      const c = cohort(all, offset(d, -age), age, cut);
      if (c.state === 'invalid') {
        invalid++;
        continue;
      }
      if (c.state === 'missing') {
        missing++;
        continue;
      }
      if (c.state === 'pending') continue;
      eligible++;
      base += c.base;
      returns += c.returns;
    }
    return {
      age,
      base,
      returns,
      eligible,
      invalid,
      missing,
      rate: base >= 20 && !invalid && !missing && eligible === span ? returns / base : null,
    };
  }
  function summarize(rows, { end, span = 14, version = '', channel = '', cut = offset(today(), -1) } = {}) {
    if (!validDay(end) || !validDay(cut) || end > cut || ![7, 14, 30].includes(span))
      throw Error('请选择有效的日期范围。');
    const periods = range(end, span),
      prior = range(offset(end, -span), span);
    const filtered = rows.filter((r) => (!version || r.version === version) && (!channel || r.channel === channel));
    const within = (items, ds) => items.filter((r) => r.day >= ds[0] && r.day <= ds.at(-1));
    const current = within(filtered, periods),
      before = within(filtered, prior);
    const all = calendar(rows),
      days = calendar(filtered);
    const list = (ds) => ds.map((day) => ({ day, global: all.get(day) || null, t: days.get(day) || null }));
    const series = list(periods),
      baseline = list(prior);
    const byVersion = Array.from(new Set(current.map((r) => r.version)), (key) => ({
      key,
      ...totals(current.filter((r) => r.version === key)),
    })).sort((a, b) => b.sessions - a.sessions);
    const byChannel = ['portable', 'store']
      .map((key) => ({
        key,
        ...totals(current.filter((r) => r.channel === key)),
      }))
      .filter((r) => r.batches);
    const coverage = series.filter((d) => d.t).length;
    const history = baseline.filter((d) => d.t).length;
    const total = totals(current),
      previous = totals(before);
    const comparable = history === span && coverage === span && !total?.truncated && !previous?.truncated;
    const imports = platforms.map((key, index) => {
      const failures = total?.[key + '_failed'] ?? 0;
      const requests = failures + (total?.[key + '_ok'] ?? 0);
      const oldFailed = previous?.[key + '_failed'] ?? 0;
      const oldRequests = oldFailed + (previous?.[key + '_ok'] ?? 0);
      const rate = div(failures, requests),
        oldRate = div(oldFailed, oldRequests);
      // Suppress comparisons for tiny samples, missing dates and saturated counts.
      const points =
        comparable && requests >= 20 && oldRequests >= 20 ? Math.round((rate - oldRate) * 10000) / 100 : null;
      return { index, requests, failures, rate, oldRequests, oldRate, points };
    });
    return {
      series,
      baseline,
      current,
      before,
      all,
      days,
      byVersion,
      byChannel,
      coverage,
      history,
      span,
      end,
      cut,
      version,
      channel,
      total,
      previous,
      imports,
      comparable,
      global: totals(within(rows, periods)),
      reach: [1, 7, 30].map((n) => reach(all, end, n)),
      previousReach: [1, 7, 30].map((n) => reach(all, offset(end, -span), n)),
      retention: [1, 7, 30].map((age) => retention(all, end, span, age, cut)),
      cohorts: range(end, span)
        .reverse()
        .map((d) => [1, 7, 30].map((n) => cohort(all, d, n, cut))),
    };
  }
  return {
    limits,
    keys,
    validate,
    totals,
    calendar,
    reach,
    cohort,
    retention,
    summarize,
    today,
    offset,
    range,
    ratio,
    div,
    sum,
    platforms,
    classes,
    features,
  };
}
if (typeof module !== 'undefined') module.exports = createOperationsModel;

// No storage or network. File input is parsed into a strict numeric model before rendering.
function mountDashboard(model, exampleRows) {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const names = ['运营概览', '活跃与留存', '攻略与指引', '设备与性能', '版本与质量'];
  const labels = ['暗黑核', 'Maxroll', 'D4Builds', 'Mobalytics', 'InfinityBuilds'];
  const colors = ['#008776', '#647cc9', '#d29138', '#9c71be', '#68899c'];
  const channels = { portable: '便携版', store: '商店版' };
  const { offset, div, sum } = model;
  const num = (x) => (x == null ? '—' : x.toLocaleString('zh-CN', { maximumFractionDigits: 1 }));
  const pct = (x) => (x == null ? '—' : (x * 100).toFixed(1) + '%');
  const fine = (x) => (x == null ? '—' : (x * 100).toFixed(2) + '%');
  const min = (x) => (x == null ? '—' : num(x / 60) + ' 分');
  const compact = (n) => (n >= 10000 ? num(n / 10000) + '万' : num(n));
  const title = (name, sub = '') => '<div><h2>' + name + '</h2><div class="sub">' + sub + '</div></div>';
  const panel = (name, sub, body, extra = '', foot = '') =>
    '<section class="card"><div class="panelHead">' +
    title(name, sub) +
    extra +
    '</div>' +
    body +
    (foot ? '<p class="foot">' + foot + '</p>' : '') +
    '</section>';
  const grid = (kind, ...items) => '<div class="grid ' + kind + '">' + items.join('') + '</div>';
  const empty = '<div class="empty">所选范围暂无数据</div>';
  const row = (a, b) => '<div class="row"><span>' + a + '</span><b>' + b + '</b></div>';
  const jump = (tab, label = '查看详情') => '<button data-page="' + tab + '">' + label + ' →</button>';
  const track = (ratio, color) =>
    '<div class="track"><div class="fill" style="width:' +
    (ratio ?? 0) * 100 +
    '%;background:' +
    color +
    '"></div></div>';
  const table = (headers, body) =>
    body.length
      ? '<div class="scroll"><table><thead><tr>' +
        headers.map((h) => '<th>' + h + '</th>').join('') +
        '</tr></thead><tbody>' +
        body.map((r) => '<tr>' + r.map((v) => '<td>' + v + '</td>').join('') + '</tr>').join('') +
        '</tbody></table></div>'
      : empty;
  const dist = (t, fields, names, fmt = num) => {
    if (!t) return empty;
    const total = sum(t, fields);
    return (
      '<div class="breakdown">' +
      fields
        .map((key, i) => {
          const share = div(t[key], total);
          return (
            '<div class="bar"><span>' +
            names[i] +
            '</span>' +
            track(share, colors[i % colors.length]) +
            '<b>' +
            fmt(t[key]) +
            '</b><small>' +
            pct(share) +
            '</small></div>'
          );
        })
        .join('') +
      '</div>'
    );
  };
  const lines = (entries) =>
    entries.map(([name, n]) => '<div class="statline">' + row(name, n) + '</div>').join('');
  let data = [],
    span = 14,
    page = 0,
    isDemo = false,
    lastDay,
    report,
    chartMode = 'active',
    pendingFile = 0;
  const global = '<span class="tag">全局</span>';
  const legend = (list) =>
    '<div class="legend">' +
    list.map((n, i) => '<span><i style="background:' + colors[i] + '"></i>' + n + '</span>').join('') +
    '</div>';
  const spark = (values) => {
    const actual = values.filter(Number.isFinite);
    if (actual.length < 2) return '';
    const low = Math.min(...actual),
      diff = Math.max(...actual) - low;
    const d = values
      .map((v, i) =>
        v == null
          ? ''
          : (values[i - 1] == null ? 'M' : 'L') +
            (i * 98) / (values.length - 1) +
            ' ' +
            (diff ? 31 - (27 * (v - low)) / diff : 17)
      )
      .join(' ');
    return (
      '<svg aria-hidden="true" viewBox="0 0 98 35" preserveAspectRatio="none"><path d="' +
      d +
      '" fill="none" stroke="#169383" stroke-linejoin="round" stroke-linecap="round" stroke-width="2"/></svg>'
    );
  };
  const kpi = (label, value, foot, series = [], tag = '') =>
    '<section class="card kpi"><div class="key">' +
    label +
    tag +
    '</div><div class="values"><b>' +
    value +
    '</b>' +
    spark(series) +
    '</div><small>' +
    foot +
    '</small></section>';
  function change(value, previous) {
    if (previous == null || value == null || !previous) return '上期 ' + num(previous);
    const d = (value / previous - 1) * 100;
    return (
      '<span class="delta ' +
      (d >= 0 ? 'up' : 'down') +
      '">' +
      (d > 0 ? '+' : '') +
      d.toFixed(1) +
      '%</span>较上期末'
    );
  }
  function reachCards(r) {
    const cards = r.reach.map((a, i) => {
      const prior = r.previousReach[i];
      const sparkline = r.series.map((d) => model.reach(r.all, d.day, [1, 7, 30][i]).value);
      const foot = a.missing ? '缺少 ' + a.missing + ' 天汇总' : change(a.value, prior.value);
      return kpi(['日活 · DAU', '周活 · WAU', '月活 · MAU'][i], num(a.value), foot, sparkline, global);
    });
    const first = r.series.at(-1).global?.first_seen;
    return grid(
      'four',
      ...cards,
      kpi(
        '当日首次观测',
        num(first),
        change(first, r.baseline.at(-1).global?.first_seen),
        r.series.map((d) => d.global?.first_seen),
        global
      )
    );
  }
  function retentionPanel(r) {
    const items = r.retention.map((a, i) => {
      const hint = a.invalid
        ? '数据异常'
        : a.missing
          ? '缺 ' + a.missing + ' 天'
          : a.base < 20
            ? '样本不足'
            : num(a.returns) + ' / ' + num(a.base);
      return (
        '<div class="statline">' +
        row(['次日', '第 7 日', '第 30 日'][i] + ' <small> · ' + hint + '</small>', pct(a.rate)) +
        track(a.rate, colors[i]) +
        '</div>'
      );
    });
    return panel(
      '回访留存',
      '按回访日汇总 · 全部版本与渠道',
      items.join(''),
      page === 0 ? jump(1, '分组明细') : global,
      '回访量 ÷ 对应首日首次观测量。首日合计不足 20、缺日或数据异常时隐藏比例。'
    );
  }
  const trends = {
    active: { label: '活跃资料', read: (d) => d.global?.active, global: true },
    new: { label: '首次观测', read: (d) => d.global?.first_seen, global: true },
    sessions: { label: '会话次数', read: (d) => d.t?.sessions },
    imports: { label: '在线导入', read: (d) => d.t?.online },
    shown: { label: '展示次数', read: (d) => d.t?.showCount },
  };
  function trend() {
    const options = Object.entries(trends)
      .map(
        ([key, v]) =>
          '<option value="' + key + '" ' + (chartMode === key ? 'selected' : '') + '>' + v.label + '</option>'
      )
      .join('');
    return panel(
      '每日趋势',
      trends[chartMode].global ? '全部版本与渠道 · 同一资料每日去重' : '按当前版本和渠道筛选',
      '<div id="plot" class="plot" tabindex="0" role="group" aria-label="每日趋势，左右方向键查看每日数据"></div>',
      legend(['本期', '上期']) + '<select aria-label="趋势指标" id="trend">' + options + '</select>'
    );
  }
  // Draw disconnected paths for missing data and explicitly show isolated points.
  function drawTrend() {
    const el = $('plot');
    if (!el || !el.clientWidth) return;
    const read = trends[chartMode].read;
    if (!report.series.some((d) => read(d) != null) && !report.baseline.some((d) => read(d) != null)) {
      el.innerHTML = empty;
      el.onkeydown = el.onfocus = el.onpointermove = el.onblur = el.onpointerleave = null;
      return;
    }
    const sets = [report.series, report.baseline];
    const values = sets.map((s) => s.map(read));
    const max = Math.max(1, ...values.flat().filter(Number.isFinite));
    const interval = Math.pow(10, Math.floor(Math.log10(max / 4)));
    const step = Math.max(1, Math.ceil(max / (4 * interval)) * interval);
    const w = el.clientWidth,
      h = window.innerWidth <= 580 ? 205 : 247,
      left = 51,
      base = h - 29,
      n = values[0].length;
    const x = (i) => left + ((w - left - 20) * i) / (n - 1),
      y = (v) => base - ((base - 17) * v) / (step * 4);
    let svg =
      '<defs><linearGradient id="area" x2="0" y2="1"><stop stop-color="#13b19b" stop-opacity=".18"/><stop offset="1" stop-color="#13b19b" stop-opacity=".01"/></linearGradient></defs>';
    for (let i = 0; i <= 4; i++) {
      const line = y(step * i);
      svg +=
        '<path d="M' +
        left +
        ' ' +
        line +
        'H' +
        (w - 12) +
        '" stroke="#e4ebee" stroke-dasharray="4 4"/><text x="' +
        (left - 9) +
        '" y="' +
        (line + 4) +
        '" text-anchor="end">' +
        compact(step * i) +
        '</text>';
    }
    const ticks = Math.min(n, Math.max(2, Math.floor((w - left) / 65)));
    for (let j = 0; j < ticks; j++) {
      const i = Math.round((j * (n - 1)) / (ticks - 1));
      svg +=
        '<text x="' +
        x(i) +
        '" y="' +
        (h - 5) +
        '" text-anchor="middle">' +
        sets[0][i].day.slice(5).replace('-', '/') +
        '</text>';
    }
    for (const k of [1, 0]) {
      let path = '',
        start = 0;
      values[k].forEach((v, i) => {
        if (v == null) return;
        if (!path) start = i;
        path += (path ? 'L' : 'M') + x(i) + ' ' + y(v);
        if (values[k][i + 1] == null) {
          if (!k)
            svg +=
              '<path d="' +
              path +
              'L' +
              x(i) +
              ' ' +
              base +
              ' L' +
              x(start) +
              ' ' +
              base +
              'Z" fill="url(#area)"/>';
          svg +=
            '<path d="' +
            path +
            '" fill="none" stroke="' +
            colors[k] +
            '" stroke-width="' +
            (k ? 2 : 2.8) +
            '" stroke-linejoin="round" ' +
            (k ? 'stroke-dasharray="5 5"' : '') +
            '/>';
          path = '';
        }
      });
      values[k].forEach((v, i) => {
        if (v != null && (!k || (values[k][i - 1] == null && values[k][i + 1] == null)))
          svg +=
            '<circle cx="' +
            x(i) +
            '" cy="' +
            y(v) +
            '" r="3.4" stroke="' +
            colors[k] +
            '" fill="white" stroke-width="2"/>';
      });
    }
    el.innerHTML =
      '<svg aria-hidden="true">' +
      svg +
      '<path id="cursor" stroke="#6a7a8b" stroke-dasharray="3 3"/></svg><div class="pop" role="status" hidden></div>';
    const pop = el.querySelector('.pop');
    let pos = n - 1;
    function show(i) {
      pos = Math.max(0, Math.min(i, n - 1));
      $('cursor').setAttribute('d', 'M' + x(pos) + ' 12V' + base);
      pop.innerHTML = trends[chartMode].label + sets.map((s, k) => row(s[pos].day, num(values[k][pos]))).join('');
      pop.hidden = false;
      pop.style.left = Math.min(w - 169, Math.max(0, x(pos) + (x(pos) > w / 2 ? -180 : 12))) + 'px';
    }
    el.onpointermove = (ev) =>
      show(Math.round(((ev.clientX - el.getBoundingClientRect().left - left) / (w - left - 20)) * (n - 1)));
    el.onfocus = () => show(pos);
    el.onpointerleave = el.onblur = () => {
      pop.hidden = true;
      $('cursor').removeAttribute('d');
    };
    el.onkeydown = (e) => {
      if (e.key === 'Escape') el.onblur();
      if (['ArrowRight', 'ArrowLeft'].includes(e.key)) {
        e.preventDefault();
        show(pos + (e.key === 'ArrowRight' ? 1 : -1));
      }
    };
  }
  function stages(t) {
    return panel(
      '指引触达漏斗',
      '按已结束会话达到的最高阶段累计',
      !t?.closed
        ? empty
        : '<div class="breakdown">' +
            ['已结束会话', '载入攻略', '进入游戏前台', '显示游戏指引']
              .map((name, i) => {
                const n = [t.closed, t.withGuide, t.inGame, t.end_shown][i],
                  share = div(n, t.closed);
                return (
                  '<div>' +
                  row(name, num(n) + '　<small>' + pct(share) + '</small>') +
                  track(share, colors[0]) +
                  '</div>'
                );
              })
              .join('') +
            '</div>',
      page === 0 ? jump(2) : '',
      '含恢复的攻略。各阶段表示会话所达进度，无法追踪单次导入的后续行为。'
    );
  }
  function sources(r) {
    const { total: t, imports } = r;
    const top = imports.filter((item) => item.points > 0).sort((a, b) => b.points - a.points)[0];
    const note = top
      ? '<b class="down">' +
        labels[top.index] +
        ' 失败率升幅最大</b>，从 ' +
        fine(top.oldRate) +
        ' 升至 ' +
        fine(top.rate) +
        '，增加 ' +
        numPoints(top.points) +
        ' 个百分点。上期 ' +
        num(top.oldRequests) +
        ' 次，本期 ' +
        num(top.requests) +
        ' 次。'
      : imports.some((item) => item.points != null)
        ? '可比较的平台中，失败率均未上升。'
        : '';
    function numPoints(n) {
      return Math.abs(n).toFixed(2);
    }
    return panel(
      '攻略平台',
      '在线导入 · 对比前 ' + r.span + ' 天',
      !t
        ? empty
        : table(
            ['平台', '请求', '失败', '成功率', '失败率变化'],
            imports.map((item) => {
              const p = item.points;
              const delta =
                p == null
                  ? '—'
                  : p === 0
                    ? '持平'
                    : '<span class="' +
                      (p > 0 ? 'down' : 'up') +
                      '">' +
                      (p > 0 ? '↑ ' : '↓ ') +
                      numPoints(p) +
                      '</span>';
              return [
                labels[item.index],
                num(item.requests),
                num(item.failures),
                item.rate == null ? '—' : pct(1 - item.rate),
                delta,
              ];
            })
          ),
      t ? '<span class="tag">总成功率 ' + pct(t.importRate) + '</span>' : '',
      (note ? note + '<br>' : '') + '变化单位为百分点。两期各至少 20 次请求、日期完整且计数未截断时比较。'
    );
  }
  function comparison(r, channel = false) {
    const items = channel ? r.byChannel : r.byVersion;
    const rows = items.map((t) => [
      '<button title="仅看该组" data-filter="' +
        (channel ? 'channel' : 'version') +
        '" value="' +
        t.key +
        '">' +
        (channel ? channels[t.key] : t.key) +
        '</button>',
      num(t.sessions),
      pct(div(t.sessions, r.total.sessions)),
      min(t.meanSeconds),
      pct(t.activation),
      pct(t.importRate),
      fine(t.captureFailure),
      fine(t.ocrFailure),
      num(t.overlay_error),
    ]);
    return panel(
      channel ? '渠道对比' : '版本对比',
      '点名称筛选 · 占比以当前筛选内会话为分母',
      table(
        [
          channel ? '渠道' : '版本',
          '会话',
          '占比',
          '平均时长',
          '指引触达',
          '导入成功',
          '捕获失败',
          'OCR 失败',
          '悬浮层异常',
        ],
        rows
      ),
      page === 0 ? jump(4) : ''
    );
  }
  function overview(r, t) {
    return (
      reachCards(r) + grid('wide', trend(), retentionPanel(r)) + grid('two', stages(t), sources(r)) + comparison(r)
    );
  }
  function activity(r, t) {
    const cell = (c) => {
      if (c.state !== 'ok')
        return (
          '<small>' +
          { pending: '未到期', missing: '缺数据', small: '样本少', empty: '—', invalid: '异常' }[c.state] +
          '</small>'
        );
      return (
        '<span class="mark" style="--heat:' +
        (0.07 + c.rate * 0.55) +
        '" title="' +
        num(c.returns) +
        ' / ' +
        num(c.base) +
        '">' +
        pct(c.rate) +
        '</span>'
      );
    };
    const body = r.cohorts.map((cs) => [cs[0].day, num(cs[0].base), ...cs.map(cell)]);
    const total = r.global;
    return (
      reachCards(r) +
      grid('wide', trend(), retentionPanel(r)) +
      panel(
        '首次观测分组',
        '按首次观测日查看后续回访，悬停比例可查看分子和分母',
        table(['首次观测日 · UTC', '首次观测', '次日', '第 7 日', '第 30 日'], body),
        global,
        '仅展示截至报表最后完整日已到期、首日样本至少 20 份的分组。回访留存卡片按回访日统计，两者的日期范围不同。'
      ) +
      grid(
        'two',
        panel(
          '会话时长',
          '已结束会话 · 当前筛选',
          dist(
            t,
            ['duration_lt5', 'duration_5_30', 'duration_30_120', 'duration_120_plus'],
            ['< 5 分钟', '5–29 分钟', '30–119 分钟', '≥ 2 小时']
          )
        ),
        panel(
          '活跃数据完整性',
          '本期 · 全部版本与渠道',
          total
            ? lines([
                ['前次活跃未确认', num(total.activity_unconfirmed)],
                ['本机跳过活跃', num(total.activity_suppressed)],
                ['丢弃过期批次', num(total.discarded_day)],
              ])
            : empty,
          global,
          '回执丢失会影响去重和留存，以上计数不能反推全部丢包。'
        )
      )
    );
  }
  function guides(r, t) {
    if (!t) return panel('攻略与指引', '', empty);
    return (
      grid(
        'four',
        kpi(
          '在线导入',
          num(t.online),
          '成功 ' + pct(t.importRate),
          r.series.map((d) => d.t?.online)
        ),
        kpi('打开预览', num(t.preview_open), '含缓存 ' + num(t.import_cached) + ' 次'),
        kpi('预览后应用', num(t.preview_apply), '占已完成选择的预览 ' + pct(t.applyRate)),
        kpi('指引触达', pct(t.activation), '占已结束会话 ' + num(t.closed) + ' 次')
      ) +
      grid('two', stages(t), sources(r)) +
      grid(
        'two',
        panel(
          '在线读取耗时',
          '成功读取的攻略',
          dist(t, ['import_lt2', 'import_2_10', 'import_10_plus'], ['< 2 秒', '2–9 秒', '≥ 10 秒']),
          '',
          '失败中超时 ' +
            num(t.import_timeout) +
            ' 次，页面错误 ' +
            num(t.import_view) +
            ' 次，数据错误 ' +
            num(t.import_data) +
            ' 次。'
        ),
        panel(
          '预览选择',
          '含缓存 · 仅统计已作决定的预览',
          dist(
            t,
            ['preview_apply', 'preview_star', 'preview_save', 'preview_cancel'],
            ['应用', '仅收藏', '保存更新', '取消']
          ),
          '',
          '操作失败 ' + num(t.preview_error) + ' 次。失败后可以重试，未计入分母。'
        )
      ) +
      grid(
        'two',
        panel(
          '攻略职业',
          '按攻略载入和恢复次数统计',
          dist(
            t,
            model.classes.map((k) => 'class_' + k),
            ['野蛮人', '德鲁伊', '死灵法师', '游侠', '巫师', '灵巫', '圣骑士', '术士', '未知']
          ),
          '',
          '显示所选攻略的职业，无法据此确认玩家的游戏角色。'
        ),
        panel(
          '游戏内指引',
          '按连续展示片段计次',
          dist(
            t,
            model.features.map((k) => 'show_' + k),
            ['装备', '技能', '巅峰', '战争计划', '佣兵', '回火', '职业机制', '护身符', '蠕虫地图']
          ),
          '',
          '同一指引连续显示只计一次。不同类型可以同时展示。'
        )
      ) +
      grid(
        'two',
        panel(
          '攻略页切换',
          '按主动操作次数统计',
          dist(
            t,
            ['tab_gear', 'tab_skills', 'tab_boards', 'tab_merc', 'tab_warplan'],
            ['装备', '技能', '巅峰', '佣兵', '战争计划']
          )
        ),
        panel(
          '攻略管理',
          '本期操作次数',
          dist(
            t,
            ['variant_switch', 'variant_tray', 'library_star', 'gear_compare', 'core_edit'],
            ['面板切方案', '托盘切方案', '收藏操作', '词条对照', '核心词条']
          )
        )
      )
    );
  }
  function performanceView(r, t) {
    if (!t) return panel('设备与性能', '', empty);
    const seconds = (s) => num(s / 3600) + ' h';
    const mem = ['< 128 MiB', '128–255 MiB', '256–511 MiB', '≥ 512 MiB'];
    const memory = (key, label) =>
      panel(
        label,
        '悬浮层进程 · 有效样本数',
        dist(
          t,
          ['lt128', '128_256', '256_512', '512_plus'].map((s) => key + '_' + s),
          mem
        )
      );
    return (
      grid(
        'four',
        kpi(
          '游戏前台',
          num(t.foregroundHours) + ' h',
          '支持范围内的采样',
          r.series.map((d) => d.t?.foregroundHours)
        ),
        kpi('指引显示占比', pct(t.showRate), seconds(t.shown_seconds) + ' 前台显示'),
        kpi('手柄时长占比', pct(t.controller), '已知输入 ' + seconds(t.inputKnown)),
        kpi('装备对照命中占比', pct(t.gearShare), '仅计命中与未命中时长')
      ) +
      grid(
        'two',
        panel(
          '游戏客户区高度',
          '按前台时长 · 实际像素',
          dist(t, ['height_1080', 'height_1440', 'height_2160'], ['1080–1439', '1440–2159', '≥ 2160'], seconds)
        ),
        panel(
          '游戏宽高比',
          '按前台时长',
          dist(t, ['aspect_standard', 'aspect_wide', 'aspect_other'], ['1.7 至 <1.9', '≥ 2.0', '其他'], seconds)
        )
      ) +
      grid(
        'two',
        panel(
          '输入方式',
          '按前台时长 · 手柄占比只计算已知模式',
          dist(
            t,
            ['input_keyboard', 'input_controller', 'input_unknown', 'input_outside'],
            ['键鼠', '手柄', '模式未知', '界面外'],
            seconds
          ),
          '',
          '可判定范围内输入识别覆盖率 ' + pct(t.inputCoverage)
        ),
        panel(
          '装备对照状态',
          '按采样时长 · 各状态互斥',
          dist(
            t,
            ['gear_hit', 'gear_miss', 'gear_no_target', 'gear_unknown', 'gear_reading'],
            ['命中', '未命中', '无目标', '未确认', '读取中'],
            seconds
          ),
          '',
          '词条与攻略的匹配情况无法衡量 OCR 识别准确率。'
        )
      ) +
      grid(
        'two',
        panel(
          'CPU 使用率',
          '悬浮层进程 · 以一个逻辑核心为 100%',
          dist(t, ['cpu_lt5', 'cpu_5_20', 'cpu_20_50', 'cpu_50_plus'], ['< 5%', '5 至 <20%', '20 至 <50%', '≥ 50%'])
        ),
        panel(
          '新帧捕获耗时',
          '仅计返回新帧的捕获调用',
          dist(
            t,
            ['grab_lt4', 'grab_4_16', 'grab_16_33', 'grab_33_plus'],
            ['< 4 ms', '4–15 ms', '16–32 ms', '≥ 33 ms']
          )
        )
      ) +
      grid('two', memory('mem', '工作集内存'), memory('gpu', '本地显存用量'))
    );
  }
  function health(r, t) {
    if (!t) return panel('版本与质量', '', empty);
    return (
      grid(
        'four',
        kpi('检查更新失败率', fine(t.checkFailure), num(t.update_check_error) + ' 次检查失败'),
        kpi('进入更新重启', pct(t.handoff), num(t.updated) + ' 次有结果的请求'),
        kpi('OCR 任务失败率', fine(t.ocrFailure), '共 ' + num(t.ocrTasks) + ' 次任务'),
        kpi('上次未正常结束', fine(t.crashProxy), '含强制关闭、断电等')
      ) +
      comparison(r) +
      comparison(r, true) +
      grid(
        'two',
        panel(
          '更新失败原因',
          '检查和安装请求合计',
          dist(
            t,
            [
              'fail_network',
              'fail_timeout',
              'fail_limited',
              'fail_http',
              'fail_integrity',
              'fail_storage',
              'fail_other',
            ],
            ['网络或 TLS', '超时', '限流', '响应异常', '校验失败', '写入或占用', '其他']
          )
        ),
        panel(
          '更新进度',
          '按操作计次',
          lines([
            ['检查成功 / 发现新版', num(t.update_ok) + ' / ' + num(t.update_available)],
            ['请求安装 / 准备重启', num(t.update_install) + ' / ' + num(t.update_ready)],
            ['请求重试 / 切换下载源', num(t.update_retry) + ' / ' + num(t.update_mirror)],
            ['安装请求失败', num(t.update_install_error)],
          ]),
          '',
          '准备重启表示已交给更新程序，无法确认新版本是否安装成功。'
        )
      ) +
      grid(
        'two',
        panel(
          '画面捕获',
          '失败率 ' + fine(t.captureFailure) + ' · 无效帧与错误合计',
          dist(t, ['fresh', 'unchanged', 'invalid', 'capture_error'], ['新帧', '没有变化', '无效帧', '捕获错误'])
        ),
        panel(
          'OCR 任务耗时',
          '只含成功任务 · 慢任务占比 ' + pct(t.ocrSlow),
          dist(t, ['ocr_fast', 'ocr_medium', 'ocr_slow'], ['< 50 ms', '50–149 ms', '≥ 150 ms']),
          '',
          '任务执行失败 ' + num(t.ocr_error) + ' 次。识别文本不会上传。'
        )
      ) +
      grid(
        'two',
        panel(
          '悬浮层异常',
          '按事件计次',
          lines([
            ['启动失败', num(t.overlay_start_error)],
            ['异常退出', num(t.overlay_exit_error)],
            ['渲染错误片段', num(t.render_failed)],
          ])
        ),
        panel(
          '统计发送结果',
          '仅含后续批次带回的结果',
          dist(
            t,
            ['delivery_ok', 'delivery_network', 'delivery_limited', 'delivery_rejected', 'delivery_unavailable'],
            ['已接收', '网络异常', '限流', '拒收', '服务异常']
          ),
          '',
          '退出时最后一次请求可能没有后续回执，无法代表全量送达率。'
        )
      )
    );
  }
  function render() {
    $('error').hidden = true;
    if (!data.length) return;
    const cut = lastDay;
    const end = $('end').value;
    if (!$('end').validity.valid || !end || end > cut) {
      $('end').value = report?.end || lastDay;
      return fail('请在报表日期范围内选择已结束的 UTC 日。');
    }
    report = model.summarize(data, { end, span, version: $('version').value, channel: $('channel').value, cut });
    const r = report;
    $('heading').textContent = names[page];
    $('period').textContent =
      r.series[0].day + ' 至 ' + end + '  ·  UTC  ·  当前筛选有数据 ' + r.coverage + ' / ' + span + ' 天';
    $('scope').textContent =
      (isDemo ? '演示数据' : '本地报表') +
      '  ·  ' +
      num(r.total?.batches ?? 0) +
      ' 个已送达批次  ·  ' +
      (r.version || '全部版本') +
      '  /  ' +
      (channels[r.channel] || '全部渠道');
    $('nav')
      .querySelectorAll('button')
      .forEach((b, i) => {
        if (i === page) b.setAttribute('aria-current', 'page');
        else b.removeAttribute('aria-current');
      });
    $('spans')
      .querySelectorAll('button')
      .forEach((b) => b.setAttribute('aria-pressed', String(+b.value === span)));
    const notes = [];
    if (r.coverage < span) notes.push('当前筛选缺少 ' + (span - r.coverage) + ' 天，合计只覆盖有数据的日期。');
    if (!isDemo && lastDay < offset(model.today(), -1))
      notes.push('报表最近的完整日为 ' + lastDay + '，此后无数据。');
    if (page < 2 && (r.channel || r.version)) notes.push('活跃和留存使用全量数据去重，版本和渠道只筛选其他指标。');
    if (page < 2 && (r.reach[2].unconfirmed || r.reach[2].suppressed))
      notes.push('近 30 天有记录缺失或未确认，活跃量为估算值。');
    if (r.total?.truncated) notes.push(num(r.total.truncated) + ' 个批次的部分计数达到上限。');
    $('notice').textContent = notes.join(' ');
    $('notice').hidden = !notes.length;
    $('content').innerHTML = [overview, activity, guides, performanceView, health][page](r, r.total);
    if ($('trend')) {
      $('trend').onchange = (e) => {
        chartMode = e.target.value;
        render();
        $('trend').focus();
      };
      drawTrend();
    }
  }
  function reset() {
    span = 14;
    chartMode = 'active';
    $('end').value = lastDay;
    $('version').value = '';
    $('channel').value = '';
    render();
  }
  function load(input, demo) {
    const next = model.validate(input);
    const today = model.today(),
      yesterday = offset(today, -1);
    if (next.at(-1).day > today) throw Error('存在未来日期，请检查设备时钟和导出文件。');
    // Never infer complete totals from the current UTC day.
    const last = next.findLast((r) => r.day <= yesterday);
    if (!last) throw Error('报表尚无完整 UTC 日，请次日重新导出。');
    // Validate sums before replacing a working report.
    model.totals(next);
    data = next;
    lastDay = last.day;
    isDemo = demo;
    page = 0;
    $('end').min = data[0].day;
    $('end').max = lastDay;
    $('version').replaceChildren(new Option('全部版本', ''));
    const versions = Array.from(new Set(data.filter((r) => r.day < today).map((r) => r.version)));
    for (const v of versions.sort((a, b) => b.localeCompare(a, 'en', { numeric: true })))
      $('version').add(new Option(v, v));
    $('source').textContent = demo ? '演示数据 · 非线上' : '已导入 · 本地报表';
    $('source').classList.toggle('demo', demo);
    document.title = (demo ? '演示数据' : '本地报表') + ' · HongHUD 运营看板';
    $('demo').hidden = !exampleRows || demo;
    $('app').hidden = $('nav').hidden = false;
    $('welcome').hidden = true;
    reset();
  }
  function fail(message) {
    $('error').textContent = message + (data.length ? ' 当前报表保持不变。' : '');
    $('error').hidden = false;
  }
  async function read(file) {
    const token = ++pendingFile;
    if (file.size > 24 * 1024 * 1024) return fail('文件超过 24 MiB，请使用汇总导出。');
    let json;
    try {
      json = JSON.parse((await file.text()).replace(/^\uFEFF/, ''));
    } catch {
      if (token === pendingFile) fail('无法读取 JSON，请检查文件格式。');
      return;
    }
    if (token === pendingFile)
      try {
        load(json, false);
      } catch (e) {
        fail(e.message);
      }
  }
  function download() {
    const r = report;
    const out = [
      [
        '数据来源',
        'UTC 日期',
        '版本',
        '渠道',
        '全局日活估算',
        '全局首次观测',
        '有数据',
        '批次',
        '会话',
        '结束会话',
        '指引触达会话',
        '在线导入成功',
        '在线导入失败',
        '前台秒',
        '指引展示秒',
        'OCR 失败',
        '更新失败',
        '悬浮层异常',
      ],
    ];
    for (const { day, global: g, t } of r.series) {
      out.push([
        isDemo ? '演示数据' : '本地报表',
        day,
        r.version || '全部',
        channels[r.channel] || '全部',
        g?.active,
        g?.first_seen,
        t ? '是' : '否',
        t?.batches,
        t?.sessions,
        t?.closed,
        t?.end_shown,
        t?.onlineOK,
        t?.onlineErrors,
        t?.foreground_seconds,
        t?.shown_seconds,
        t?.ocr_error,
        t?.update_failed,
        t?.overlay_error,
      ]);
    }
    // All values are constants, validated dates/versions, or non-negative numbers.
    const link = document.createElement('a');
    const csv = '\uFEFF' + out.map((line) => line.join(',')).join('\r\n') + '\r\n';
    link.href = URL.createObjectURL(new Blob([csv], { type: 'text/csv;charset=utf-8' }));
    link.download = 'HongHUD-' + (isDemo ? 'DEMO-' : '') + r.end + '-' + r.span + 'd.csv';
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
  $('nav').innerHTML = names.map((name, i) => '<button data-page="' + i + '">' + name + '</button>').join('');
  $('nav').hidden = true;
  $('explain').onclick = () => $('help').showModal();
  $('load').onclick = () => $('file').click();
  $('file').onchange = (e) => {
    const file = e.target.files[0];
    if (file) read(file);
    e.target.value = '';
  };
  $('demo').onclick = () => {
    pendingFile++;
    load(exampleRows(model.today()), true);
  };
  $('spans').onclick = (e) => {
    if (e.target.value) {
      span = Number(e.target.value);
      render();
    }
  };
  $('reset').onclick = reset;
  $('end').onchange = $('version').onchange = $('channel').onchange = render;
  $('download').onclick = download;
  document.addEventListener('click', (e) => {
    const button = e.target.closest('button');
    if (!button) return;
    if (button.dataset.page != null) {
      page = Number(button.dataset.page);
      render();
      $('nav').children[page].scrollIntoView({ block: 'nearest', inline: 'nearest' });
      window.scrollTo(0, 0);
    }
    if (button.dataset.filter) {
      $(button.dataset.filter).value = button.value;
      render();
      window.scrollTo(0, 0);
    }
  });
  window.addEventListener('resize', drawTrend);
  if (exampleRows) $('demo').click();
}

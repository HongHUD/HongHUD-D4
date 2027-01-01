'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { pathToFileURL } = require('node:url');
const { build } = require('../../scripts/maintenance/operations/build.cjs');
const { exampleRows } = require('../../scripts/maintenance/operations/demo.cjs');
const model = require('../../scripts/maintenance/operations/model.cjs')(
  require('../../src/shared/diagnostics/metrics.json')
);
const fixture = require('../fixtures/operations-v2.json');
const schema = fs.readFileSync(path.resolve(__dirname, '../../src/telemetry/schema.sql'), 'utf8');
const versions = ['v1.2.3', 'v1.2.4'];
const endpoint = 'https://example.invalid/v2/quality';
const dayMs = 86400000;
const day = (n) => new Date(n * dayMs).toISOString().slice(0, 10);
const today = () => Math.floor(Date.now() / dayMs);
const row = (n, counts, version = versions[0], channel = 'portable', batches = 100) => ({
  day: day(n),
  counts,
  version,
  channel,
  batches,
});

// Early Node 22 builds shipped without node:sqlite. Keep pure model tests available there.
const databaseTest = (() => {
  try {
    require('node:sqlite');
    return test;
  } catch (error) {
    if (error.code !== 'ERR_UNKNOWN_BUILTIN_MODULE') throw error;
    return (name, fn) => test(name, { skip: 'Requires node:sqlite' }, fn);
  }
})();

async function receiver(t) {
  const { DatabaseSync } = require('node:sqlite');
  const { default: worker } = await import('../../src/telemetry/worker.mjs');
  const db = new DatabaseSync(':memory:');
  t.after(() => db.close());
  db.exec(schema);
  db.exec(schema);
  const env = {
    DB: {
      prepare(sql) {
        const stmt = db.prepare(sql);
        return {
          bind(...args) {
            return { run: async () => ({ success: stmt.run(...args).changes === 1 }) };
          },
          run: () => stmt.run(),
        };
      },
      batch: async (list) => list.map((item) => item.run()),
    },
    RATE_LIMIT: {
      limit: async ({ key }) => {
        assert.equal(key, 'operations');
        return { success: true };
      },
    },
    OPERATIONS_RELEASES: versions.join(','),
  };
  async function post(input, overrides = {}, url = endpoint) {
    const body = typeof input === 'string' ? input : JSON.stringify(input);
    const req = new Request(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body });
    return (await worker.fetch(req, { ...env, ...overrides })).status;
  }
  const rows = () => db.prepare('SELECT * FROM operations_report ORDER BY day,version,channel').all();
  return { db, env, worker, post, rows };
}

databaseTest('Rust V2 contract reaches the isolated D1 view, model and version/channel groups', async (t) => {
  const { post, db, rows } = await receiver(t);
  const n = today();
  const input = { ...fixture, day: n };
  assert.equal(await post(input), 204);
  assert.equal(await post({ ...input, counts: { sessions: 1, previous_session: 1 } }), 204);
  assert.equal(await post({ ...input, version: versions[1], counts: { active: 1, gap_1: 1, return_d1: 1 } }), 204);
  assert.equal(await post({ ...input, channel: 'store', counts: { sessions: 1 } }), 204);
  assert.equal(rows().length, 3);
  assert.equal(db.prepare('SELECT count(*) n FROM daily').get().n, 0);
  const result = model.validate([{ success: true, results: rows() }]);
  const all = model.summarize(result, { end: day(n), cut: day(n) });
  assert.equal(all.total.batches, 4);
  assert.equal(all.total.sessions, 3);
  assert.equal(all.total.closed, 1);
  assert.equal(all.total.activation, 1);
  assert.equal(all.total.meanSeconds, 315);
  assert.equal(all.total.controller, 1);
  assert.equal(all.total.inputCoverage, 50 / 60);
  assert.equal(all.total.ocrFailure, 1 / 3);
  assert.equal(all.total.onlineOK, 1);
  assert.equal(all.total.checkFailure, 1);
  assert.equal(all.total.showCount, 3);
  assert.equal(all.byVersion.length, 2);
  assert.equal(all.byChannel.length, 2);
  assert.equal(all.reach[0].value, 2);
  assert.equal(all.reach[1].value, null);
  assert.deepEqual(Object.keys(result[0]).sort(), ['batches', 'channel', 'counts', 'day', 'version']);
});

databaseTest('V2 fails closed and rejects unexpected, oversized or inconsistent reports before writing', async (t) => {
  const { post, rows } = await receiver(t);
  const input = { ...fixture, day: today() };
  for (const patch of [
    { schema: 1 },
    { channel: 'debug' },
    { version: 'v1.2.5' },
    { day: input.day + 1 },
    { day: input.day - 2 },
    { header: 'private' },
    { counts: { device_id: 1 } },
    { counts: { ...input.counts, ocr_fast: 0 } },
    { counts: { sessions: 2 } },
    { counts: { sessions: '1' } },
    { counts: { fresh: 2 } },
    { counts: { active: 1 } },
    { counts: { active: 1, first_seen: 1, return_d1: 1 } },
    { counts: { active: 1, gap_7: 1, return_d1: 1 } },
    { counts: { active: 1, gap_1: 1, return_d1: 1, return_d7: 1 } },
    { counts: { end_game: 1 } },
    { counts: { end_guide: 1, duration_lt5: 1, closed_seconds: 300 } },
    { counts: { guide_activate: 1 } },
    { counts: { truncated: 1, active: 1, first_seen: 1 } },
    { counts: { truncated: 1, ocr_error: 100000, fresh: 1 } },
    { counts: { update_failed: 1, update_install_error: 1 } },
    { counts: { shown_seconds: 1 } },
    { counts: { previous_unclean: 1 } },
    { counts: { ...input.counts, overlay_error: 2 } },
  ]) {
    assert.equal(await post({ ...input, ...patch }), 400, JSON.stringify(patch));
  }
  assert.equal(await post(' '.repeat(4096) + JSON.stringify(input)), 400);
  assert.equal(await post(input, {}, endpoint + '?user=1'), 404);
  assert.equal(await post(input, { OPERATIONS_RELEASES: '', ALLOWED_RELEASES: versions[0] }), 503);
  assert.equal(await post(input, { OPERATIONS_RELEASES: 'v1.2.3-dev' }), 503);
  assert.equal(await post(input, { RATE_LIMIT: { limit: async () => ({ success: false }) } }), 429);
  assert.equal(rows().length, 0);
  assert.equal(
    await post({
      ...input,
      counts: { overlay_error: 100, overlay_start_error: 100, overlay_exit_error: 75, truncated: 1 },
    }),
    204
  );
});

databaseTest('UTC boundary and scheduled cleanup retain 60 complete days plus today', async (t) => {
  const { worker, db, env, rows } = await receiver(t);
  const { validOperations } = await import('../../src/telemetry/operations.mjs');
  const clock = (fixture.day + 1) * dayMs;
  assert.equal(validOperations(fixture, versions, clock + 299999), true);
  assert.equal(validOperations(fixture, versions, clock + 300000), false);
  assert.equal(validOperations(fixture, versions, clock - dayMs - 1), false);
  for (const age of [0, 60, 61]) {
    db.prepare("INSERT INTO operations_daily VALUES(date('now',?),?,?,1,?)").run(
      '-' + age + ' days',
      fixture.version,
      fixture.channel,
      '{"sessions":1}'
    );
  }
  assert.equal(rows().length, 2);
  db.exec("UPDATE operations_daily SET day=date('now','-61 days') WHERE day=date('now')");
  await worker.scheduled({}, env);
  assert.equal(db.prepare('SELECT count(*) AS n FROM operations_daily').get().n, 1);
  assert.equal(rows()[0].day, day(today() - 60));
});

test('rolling activity counts first observations in the window across upgrade and channel filters', () => {
  const end = 21003;
  const source = model.range(day(end), 30).map((_, i) => {
    const first = i === 0;
    // One daily profile and one profile active exactly seven days apart.
    const counts = first ? { active: 1, first_seen: 1 } : { active: 1, gap_1: 1 };
    if (i === 22) {
      counts.active++;
      counts.first_seen = 1;
    }
    if (i === 29) {
      counts.active++;
      counts.gap_7 = 1;
      counts.return_d7 = 1;
    }
    return row(end + i - 29, { ...counts, sessions: counts.active }, i === 29 ? versions[1] : versions[0]);
  });
  const summary = (rows) =>
    model.summarize(model.validate(rows), { end: day(end), cut: day(end), span: 7, version: versions[1] });
  const r = summary(source);
  assert.deepEqual(
    r.reach.map((a) => a.value),
    [2, 2, 2]
  );
  assert.equal(r.coverage, 1);
  assert.equal(r.total.sessions, 2);
  assert.equal(r.comparable, false);
  assert.equal(summary(source.slice(1)).reach[2].value, null);
  assert.equal(summary(source.slice(0, -1)).total, null);
  assert.equal(r.series[0].t, null);
  assert.throws(() => model.summarize([], { end: day(end), cut: day(end - 1) }));
});

test('platform comparisons use request-weighted rates and suppress incomplete windows and small samples', () => {
  const end = 21003;
  const rows = Array.from({ length: 14 }, (_, i) =>
    row(end - 13 + i, {
      maxroll_ok: i < 7 ? 95 : 90,
      maxroll_failed: i < 7 ? 5 : 10,
      d2core_ok: 1,
      d2core_failed: 1,
    })
  );
  const summary = (rs) => model.summarize(model.validate(rs), { end: day(end), cut: day(end), span: 7 });
  assert.equal(summary(rows).imports[1].points, 5);
  assert.equal(summary(rows).imports[0].points, null);
  assert.equal(summary(rows.slice(1)).imports[1].points, null);
  rows[0].counts.truncated = 1;
  assert.equal(summary(rows).imports[1].points, null);
});

test('D30 uses mature cohorts, weighted counts and gaps instead of a mean of percentages', () => {
  const end = 21003;
  const rows = Array.from({ length: 60 }, (_, i) => {
    const base = i % 2 === 0 ? 20 : 60,
      back = i % 2 === 0 ? 10 : 15;
    return row(end + i - 59, { active: base + back, first_seen: base, gap_1: back, return_d30: back });
  });
  const summary = (rs) => model.summarize(model.validate(rs), { end: day(end), cut: day(end), span: 30 });
  const r = summary(rows);
  assert.equal(r.retention[2].rate, 25 / 80);
  assert.equal(summary(rows.slice(1)).retention[2].rate, null);
  assert.equal(r.cohorts[0][2].state, 'pending');
  rows[0].counts = { active: 5, first_seen: 5 };
  assert.equal(summary(rows).retention[2].invalid, 1);
  assert.equal(summary(rows).retention[2].rate, null);
  assert.equal(model.cohort(summary(rows).all, rows[0].day, 1, day(end)).state, 'small');
});

test('malformed imports never become dashboard data and the blank HTML contains no seed', () => {
  const valid = row(21003, { sessions: 1 });
  for (const value of [
    [],
    null,
    [null],
    [valid, valid],
    [{ success: false, results: [valid] }],
    [{ ...valid, version: '<img>' }],
    [{ ...valid, channel: 'unknown' }],
    [{ ...valid, day: '2026-02-30' }],
    [{ ...valid, counts: 'broken' }],
    [{ ...valid, counts: { sessions: -1 } }],
    [{ ...valid, counts: { sessions: 101 } }],
    [{ ...valid, counts: { sessions: 1, token: 1 } }],
    [{ ...valid, counts: { first_seen: 1 } }],
    [{ ...valid, counts: { active: 1, gap_7: 1, return_d1: 1 } }],
    [{ ...valid, counts: { previous_session: 1 } }],
    [{ ...valid, counts: { end_browse: 1 } }],
  ]) {
    assert.throws(() => model.validate(value));
  }
  const html = build(),
    demo = build(true);
  assert.doesNotMatch(html, /function exampleRows|Math\.imul/);
  assert.match(demo, /function exampleRows/);
  for (const page of [html, demo]) {
    assert.match(page, /connect-src 'none'/);
    const hash = createHash('sha256')
      .update(page.match(/<script>([\s\S]+)<\/script>/)[1])
      .digest('base64');
    assert.ok(page.includes("script-src 'sha256-" + hash + "'"));
    assert.doesNotMatch(page, /\b(?:fetch|XMLHttpRequest|WebSocket|localStorage|sessionStorage)\b/);
  }
  const rows = model.validate(exampleRows('2027-01-01'));
  for (const span of [7, 14, 30]) {
    const r = model.summarize(rows, { end: '2026-12-31', cut: '2026-12-31', span });
    assert.equal(r.coverage, span);
    assert.ok(r.retention.every((c) => c.rate > 0 && c.rate < 1));
  }
});

if (process.env.D4_OPERATIONS_BROWSER)
  databaseTest('offline Chromium renders the worker export, filters, validates and downloads matching CSV', async (t) => {
    const { launchPanelBrowser } = require('../desktop/panel-harness.cjs');
    const { db, post, rows } = await receiver(t);
    const n = today();
    const input = { ...fixture, day: n };
    assert.equal(await post(input), 204);
    assert.equal(await post({ ...input, counts: { sessions: 1, previous_session: 1 } }), 204);
    assert.equal(await post({ ...input, version: versions[1], channel: 'store' }), 204);
    // A completed day in a disposable DB. Production exports are never re-dated.
    db.exec("UPDATE operations_daily SET day=date(day,'-1 day')");
    const raw = [{ success: true, results: rows() }];
    const expected = model.summarize(model.validate(raw), { end: day(n - 1) });
    const dir = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'honghud-ops-'));
    const files = ['blank', 'demo'].map((name, i) => {
      const file = path.join(dir, name + '.html');
      fs.writeFileSync(file, build(i === 1));
      return file;
    });
    t.after(() => {
      for (const f of files) fs.unlinkSync(f);
      fs.rmdirSync(dir);
    });
    const browser = await launchPanelBrowser();
    t.after(() => browser.close());
    const p = await browser.newPage({ viewport: { width: 1360, height: 920 } });
    p.setDefaultTimeout(4500);
    const errors = [];
    p.on('pageerror', (e) => errors.push(e.message));
    p.on('request', (req) => {
      if (/^https?:/.test(req.url())) errors.push(req.url());
    });
    p.on('console', (m) => {
      if (m.type() === 'error') errors.push(m.text());
    });
    await p.context().setOffline(true);
    await p.goto(pathToFileURL(files[0]).href);
    assert.ok(await p.isVisible('#welcome'));
    assert.ok(await p.isHidden('#demo'));
    const upload = async (input) =>
      p.setInputFiles('#file', {
        name: 'operations.json',
        mimeType: 'application/json',
        buffer: Buffer.from(JSON.stringify(input)),
      });
    await upload(raw);
    await p.waitForSelector('#app');
    assert.equal(await p.inputValue('#end'), day(n - 1));
    assert.equal(await p.locator('.values b').first().textContent(), String(expected.reach[0].value));
    assert.match(await p.innerText('#scope'), /3 个已送达批次/);
    await p.selectOption('#trend', 'sessions');
    await p.focus('#plot');
    assert.match(await p.innerText('#plot .pop'), /本期|会话次数/);
    assert.equal(await p.locator('#plot .pop b').first().textContent(), String(expected.total.sessions));
    await p.keyboard.press('ArrowLeft');
    assert.equal(await p.locator('#plot .pop b').first().textContent(), '—');
    await p.selectOption('#channel', 'store');
    await p.selectOption('#version', versions[1]);
    await p.click('#spans [value="7"]');
    assert.equal(await p.locator('.values b').first().textContent(), '2');
    assert.match(await p.innerText('#notice'), /全量/);
    assert.match(await p.innerText('#scope'), /1 个已送达批次/);
    const save = async () => {
      const dl = p.waitForEvent('download');
      await p.click('#download');
      const file = await dl;
      return [
        file.suggestedFilename(),
        fs
          .readFileSync(await file.path(), 'utf8')
          .trim()
          .split(/\r?\n/),
      ];
    };
    const [name, lines] = await save();
    assert.ok(!name.includes('DEMO'));
    assert.equal(lines.length, 8);
    assert.deepEqual(lines.at(-1).split(',').slice(4), [
      '2',
      '2',
      '是',
      '1',
      '1',
      '1',
      '1',
      '1',
      '0',
      '60',
      '15',
      '1',
      '1',
      '1',
    ]);
    assert.equal(lines[1].split(',')[6], '否');
    await upload([raw[0].results[0], raw[0].results[0]]);
    await p.waitForSelector('#error');
    assert.match(await p.innerText('#error'), /重复/);
    assert.equal(await p.inputValue('#channel'), 'store');
    await p.click('#reset');
    await p.click('#explain');
    assert.ok(await p.isVisible('#help'));
    await p.keyboard.press('Escape');
    await p.reload();
    assert.ok(await p.isVisible('#welcome'));
    await p.goto(pathToFileURL(files[1]).href);
    assert.match(await p.innerText('#source'), /演示数据/);
    assert.match(await p.innerText('#content'), /Maxroll 失败率升幅最大/);
    const yesterday = day(n - 1);
    await p.fill('#end', day(n - 7));
    assert.match(await p.innerText('#period'), new RegExp(day(n - 7)));
    await p.click('#reset');
    assert.equal(await p.inputValue('#end'), yesterday);
    for (const width of [1440, 1024, 390, 360]) {
      await p.setViewportSize({ width, height: 890 });
      for (let page = 0; page < 5; page++) {
        await p.click('#nav [data-page="' + page + '"]');
        assert.equal(await p.locator('#nav [aria-current]').innerText(), await p.innerText('#heading'));
        assert.doesNotMatch(await p.innerText('#content'), /undefined|NaN|Infinity%/);
        assert.ok(
          await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
          width + ' px page ' + page
        );
      }
    }
    await p.click('#spans [value="30"]');
    const [demoName, demoData] = await save();
    assert.match(demoName, /DEMO/);
    assert.equal(demoData.length, 31);
    assert.ok(demoData.slice(1).every((line) => line.startsWith('演示数据,')));
    await upload(raw);
    await p.waitForSelector('#demo');
    await p.click('#demo');
    assert.match(await p.innerText('#source'), /演示数据/);
    assert.deepEqual(errors, []);
  });

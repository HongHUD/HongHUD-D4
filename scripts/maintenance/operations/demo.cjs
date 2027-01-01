// Standalone demonstration only. These seeded aggregates never enter the
// release package, production receiver, real export, or game image tests.
function exampleRows(asOf) {
  const rows = [],
    N = 61;
  const iso = (i) => new Date(Date.parse(asOf + 'T00:00:00Z') + (i - N) * 86400000).toISOString().slice(0, 10);
  let seed = 9173;
  const random = () => (seed = (Math.imul(1664525, seed) + 1013904223) >>> 0) / 4294967296;
  const bin = (total, weights) => {
    const n = weights.reduce((s, v) => s + v, 0);
    let sum = 0,
      prev = 0;
    return weights.map((v) => {
      sum += v;
      const next = Math.round((total * sum) / n),
        count = next - prev;
      prev = next;
      return count;
    });
  };
  const profiles = [];
  for (let i = -75; i < N; i++) {
    const day = iso(i);
    const weekday = new Date(day + 'T00:00:00Z').getUTCDay();
    const weekend = [0, 6].includes(weekday);
    const influx = Math.round(
      (202 + Math.max(0, i) * 3.15 + (i > 48 ? 102 : 0) + (i >= 49 && i <= 51 ? 95 : 0)) *
        (weekend ? 1.25 : 1) *
        (0.85 + 0.3 * random())
    );
    for (let j = 0; j < influx; j++)
      profiles.push({
        first: i,
        last: null,
        adopt: random(),
        channel: random() < 0.88 ? 'portable' : 'store',
        weight: random(),
      });
    const segments = new Map();
    for (const p of profiles) {
      const age = i - p.first;
      const pUse =
        (0.49 / (1 + 0.27 * age) + 0.075) * (weekend ? 1.2 : 1) * (0.5 + p.weight) * (1 + 0.05 * Math.sin(i));
      if (age && random() > pUse) continue;
      const v = i < 14 || p.adopt < 0.04 ? 'v1.4.0' : i < 48 || p.adopt < 0.16 ? 'v1.5.0' : 'v1.6.0';
      const key = p.channel + '/' + v;
      if (!segments.has(key)) segments.set(key, { day, version: v, channel: p.channel, counts: {} });
      const { counts: c } = segments.get(key);
      const add = (k) => (c[k] = (c[k] || 0) + 1);
      add('active');
      if (!age) add('first_seen');
      else {
        const gap = i - p.last;
        add(gap > 30 ? 'gap_older' : 'gap_' + gap);
        if ([1, 7, 30].includes(age)) add('return_d' + age);
        if (random() < 0.004) add('activity_unconfirmed');
      }
      p.last = i;
    }
    if (i < 0) continue;
    for (const segment of segments.values()) {
      const { counts: c, version, channel } = segment;
      const portable = channel === 'portable';
      const next = version === 'v1.6.0',
        prior = version === 'v1.4.0';
      const n = c.active,
        round = Math.round,
        noise = () => 0.88 + 0.24 * random();
      const set = (names, total, weights) => {
        const values = bin(total, weights);
        names.split(' ').forEach((k, j) => {
          if (values[j]) c[k] = values[j];
        });
      };
      const s = (c.sessions = round(n * (1.32 + 0.18 * random())));
      segment.batches = round(s * (2.09 + 0.6 * random()));
      const closed = round(s * (0.88 + 0.07 * random()));
      c.previous_session = s - (c.first_seen || 0);
      c.previous_unclean = round(c.previous_session * (prior ? 0.041 : 0.012) * noise());
      c.initial_empty = round((c.first_seen || 0) * 0.8);
      c.initial_existing = s - c.initial_empty;
      c.guide_restore = c.initial_existing;
      c.guide_activate = round(n * 0.57 * noise());
      const engaged = next ? 0.724 : prior ? 0.591 : 0.664;
      const shown = round(closed * engaged * noise());
      c.end_shown = shown;
      set('end_browse end_guide end_game', closed - shown, [27, 40, 33]);
      set('duration_lt5 duration_5_30 duration_30_120 duration_120_plus', closed, [13, 23, 51, 13]);
      c.closed_seconds = round(closed * 60 * (next ? 56 : 49) * noise());
      c.runtime_seconds = round(c.closed_seconds * 1.11);
      set(
        'class_barbarian class_druid class_necromancer class_rogue class_sorcerer class_spiritborn class_paladin class_warlock class_unknown',
        c.guide_activate + c.guide_restore,
        [22, 6, 15, 10, 14, 9, 12, 11, 1]
      );
      set('tab_gear tab_skills tab_boards tab_merc tab_warplan', round(n * 4.75 * noise()), [34, 26, 25, 6, 9]);
      c.gear_compare = round(n * 0.37 * noise());
      c.variant_switch = round(n * 0.73 * noise());
      c.variant_tray = round(n * 0.15 * noise());
      c.library_star = round(n * 0.21 * noise());
      c.core_edit = round(n * 0.32 * noise());
      let ok = 0,
        fail = 0;
      for (const [j, p] of ['d2core', 'maxroll', 'd4builds', 'mobalytics', 'infinity'].entries()) {
        const total = round(n * [0.383, 0.248, 0.118, 0.084, 0.041][j] * noise());
        const errors = round(
          total * ([0.017, i > 55 ? 0.115 : 0.039, 0.037, 0.051, 0.023][j] + (prior ? 0.03 : 0)) * noise()
        );
        ok += total - errors;
        fail += errors;
        c[p + '_ok'] = total - errors;
        c[p + '_failed'] = errors;
      }
      set('import_timeout import_view import_data', fail, [58, 15, 27]);
      set('import_lt2 import_2_10 import_10_plus', ok, [62, 31, 7]);
      c.import_cancel = round(n * 0.05);
      c.import_invalid = round(n * 0.02);
      c.import_cached = round(n * 0.23);
      c.preview_open = round(ok * 0.74) + c.import_cached;
      set('preview_apply preview_star preview_save preview_cancel', c.preview_open, [53, 16, 12, 19]);
      c.preview_error = round(c.preview_open * 0.012);
      if (portable) {
        c.update_ok = round(s * 0.8 * noise());
        c.update_available = next ? 0 : round(c.update_ok * 0.72);
        c.update_install = round(c.update_available * 0.29);
        c.update_install_error = round(c.update_install * 0.042);
        c.update_ready = c.update_install - c.update_install_error;
        c.update_check_error = round(c.update_ok * 0.018 * noise());
        c.update_failed = c.update_check_error + c.update_install_error;
        c.update_retry = round(c.update_ok * 0.061 * noise());
        c.update_mirror = round(c.update_retry * 0.4);
        set(
          'fail_network fail_timeout fail_limited fail_http fail_integrity fail_storage fail_other',
          c.update_failed,
          [36, 31, 9, 8, 3, 10, 3]
        );
      }
      c.overlay_error = round(n * (prior ? 0.014 : 0.005));
      set('overlay_start_error overlay_exit_error', c.overlay_error, [28, 72]);
      const seconds = (c.foreground_seconds = round(c.closed_seconds * 0.71 * noise()));
      c.shown_seconds = round(seconds * 0.18 * noise());
      set('height_1080 height_1440 height_2160', seconds, [28, 54, 18]);
      set('aspect_standard aspect_wide aspect_other', seconds, [76, 16, 8]);
      set('input_keyboard input_controller input_unknown input_outside', seconds, [242, 98, 9, 651]);
      set('gear_hit gear_miss gear_unknown gear_no_target gear_reading', round(seconds * 0.104), [55, 23, 5, 9, 8]);
      set(
        'show_gear show_skills show_paragon show_warplan show_mercenary show_temper show_mechanic show_talisman show_hellwyrm',
        round(shown * 73 * noise()),
        [46, 12, 17, 4, 2, 4, 3, 3, 9]
      );
      c.render_failed = round(n * 0.026);
      const polls = round(seconds * 7);
      set('fresh unchanged invalid capture_error', polls, [7440, 2540, 12, 8]);
      set('grab_lt4 grab_4_16 grab_16_33 grab_33_plus', c.fresh, [67, 28, 4, 1]);
      set(
        'ocr_fast ocr_medium ocr_slow ocr_error',
        round(n * 117 * noise()),
        next ? [507, 417, 67, 9] : [430, 443, 109, 18]
      );
      const samples = round(seconds / 30);
      set('cpu_lt5 cpu_5_20 cpu_20_50 cpu_50_plus', samples, [37, 40, 17, 6]);
      set('mem_lt128 mem_128_256 mem_256_512 mem_512_plus', samples, [19, 48, 29, 4]);
      set('gpu_lt128 gpu_128_256 gpu_256_512 gpu_512_plus', round(samples * 0.87), [43, 39, 16, 2]);
      set(
        'delivery_ok delivery_network delivery_limited delivery_rejected delivery_unavailable',
        round(segment.batches * 0.53),
        [983, 12, 1, 1, 3]
      );
      for (const k of Object.keys(c)) if (!c[k]) delete c[k];
      rows.push(segment);
    }
  }
  return rows.slice(-4096);
}
module.exports = { exampleRows };

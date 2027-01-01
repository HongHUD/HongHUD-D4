// The same allowlist is compiled into the Windows reporter. Only numeric
// increments survive validation. No raw reports, headers or stable identifiers.
import limits from '../shared/diagnostics/metrics.json' with { type: 'json' };

const gaps = Array.from({ length: 30 }, (_, i) => 'gap_' + (i + 1));
const platforms = ['d2core', 'maxroll', 'd4builds', 'mobalytics', 'infinity'];
const dayMs = 86_400_000;
const byPrefix = (prefix) => Object.keys(limits).filter((k) => k.startsWith(prefix));
const classes = byPrefix('class_'),
  durations = byPrefix('duration_'),
  endings = byPrefix('end_');
const failureGroups = byPrefix('fail_');

// One row per UTC day, version and channel. A single atomic statement also
// works when parallel reports reach different Worker locations. Only two
// small JSON maps (one existing aggregate and one checked increment) are read.
export const upsert = `INSERT INTO operations_daily(day,version,channel,batches,counts)
 VALUES(?,?,?,1,?)
 ON CONFLICT(day,version,channel) DO UPDATE SET
   batches=operations_daily.batches+1,
   counts=(SELECT json_group_object(metric,total) FROM (
      SELECT metric,sum(delta) AS total FROM (
        SELECT key AS metric,value AS delta FROM json_each(operations_daily.counts)
        UNION ALL SELECT key,value FROM json_each(excluded.counts)
      ) GROUP BY metric
   ))`;

export function validOperations(report, allowed, now = Date.now()) {
  if (
    !report ||
    Object.keys(report).length !== 5 ||
    !['channel', 'counts', 'day', 'schema', 'version'].every((k) => Object.hasOwn(report, k))
  )
    return false;
  const { schema, version, channel, day, counts: c } = report;
  const today = Math.floor(now / dayMs);
  // Allow a short transit across midnight. Never accept arbitrary backfills.
  if (
    schema !== 2 ||
    !['portable', 'store'].includes(channel) ||
    !allowed.includes(version) ||
    !Number.isSafeInteger(day) ||
    (day !== today && !(day === today - 1 && now % dayMs < 300_000)) ||
    !c ||
    Array.isArray(c) ||
    typeof c !== 'object' ||
    !Object.keys(c).length ||
    !Object.entries(c).every(
      ([k, v]) => Object.hasOwn(limits, k) && Number.isSafeInteger(v) && v > 0 && v <= limits[k]
    )
  )
    return false;

  const n = (key) => c[key] || 0;
  const sum = (keys) => keys.reduce((total, k) => total + n(k), 0);
  const ages = [1, 7, 30];
  const returns = ages.map((age) => 'return_d' + age);
  // Each active contribution has exactly one origin. Returning on D7 does
  // not imply the previous visit was seven days ago.
  if (
    returns.some((key, i) => n(key) && !sum(gaps.slice(0, ages[i]))) ||
    n('first_seen') + n('gap_older') + sum(gaps) !== n('active') ||
    sum(returns) > 1 ||
    n('activity_unconfirmed') > sum(gaps) + n('gap_older') ||
    n('active') + n('activity_suppressed') > 1 ||
    n('previous_unclean') > n('previous_session') ||
    n('previous_session') > n('sessions') ||
    n('initial_empty') + n('initial_existing') > n('sessions')
  )
    return false;
  const closed = sum(endings),
    elapsed = n('closed_seconds');
  if (
    closed > 1 ||
    closed !== sum(durations) ||
    (!closed && elapsed) ||
    (closed &&
      !n(
        elapsed < 300
          ? 'duration_lt5'
          : elapsed < 1800
            ? 'duration_5_30'
            : elapsed < 7200
              ? 'duration_30_120'
              : 'duration_120_plus'
      ))
  )
    return false;
  // A saturated counter may break one partition. It must not relax any
  // unrelated check. A single true/false flag is never evidence of clipping.
  const capped = (keys) => c.truncated && keys.some((k) => n(k) === limits[k] && limits[k] > 1);
  if (c.truncated && !capped(Object.keys(c))) return false;
  const equal = (a, b) => sum(a) === sum(b) || capped([...a, ...b]);
  const fg = ['foreground_seconds'];
  return (
    n('shown_seconds') <= n('foreground_seconds') &&
    equal(['height_1080', 'height_1440', 'height_2160'], fg) &&
    equal(['aspect_standard', 'aspect_wide', 'aspect_other'], fg) &&
    equal(['input_keyboard', 'input_controller', 'input_unknown', 'input_outside'], fg) &&
    (sum(['gear_hit', 'gear_miss', 'gear_no_target', 'gear_unknown', 'gear_reading']) <= n('foreground_seconds') ||
      capped(fg)) &&
    equal(['grab_lt4', 'grab_4_16', 'grab_16_33', 'grab_33_plus'], ['fresh']) &&
    equal(classes, ['guide_activate', 'guide_restore']) &&
    equal(
      platforms.map((p) => p + '_failed'),
      ['import_view', 'import_data', 'import_timeout']
    ) &&
    equal(
      platforms.map((p) => p + '_ok'),
      ['import_lt2', 'import_2_10', 'import_10_plus']
    ) &&
    equal(['overlay_error'], ['overlay_start_error', 'overlay_exit_error']) &&
    n('update_available') <= n('update_ok') &&
    n('update_mirror') <= n('update_retry') &&
    equal(['update_failed'], ['update_check_error', 'update_install_error']) &&
    equal(['update_failed'], failureGroups)
  );
}

export async function recordOperations(db, report) {
  const day = new Date(report.day * dayMs).toISOString().slice(0, 10);
  return db.prepare(upsert).bind(day, report.version, report.channel, JSON.stringify(report.counts)).run();
}

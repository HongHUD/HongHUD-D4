// Cloudflare Worker, independent of the website and updater. No public reads.
import {validOperations,recordOperations} from './operations.mjs';

const limits = Object.freeze({
  sessions: 1, overlay_error: 100, update_ok: 100, update_failed: 100,
  d2core_ok: 500, d2core_failed: 500, maxroll_ok: 500, maxroll_failed: 500,
  d4builds_ok: 500, d4builds_failed: 500, mobalytics_ok: 500, mobalytics_failed: 500,
  infinity_ok: 500, infinity_failed: 500,
  fresh: 1_000_000, unchanged: 1_000_000, invalid: 1_000_000, capture_error: 1_000_000,
  ocr_fast: 100_000, ocr_medium: 100_000, ocr_slow: 100_000, ocr_error: 100_000,
});
const keys = Object.keys(limits);
// Match the desktop and release tooling, including Windows' version range.
function stable(version) {
  return /^v\d{1,5}\.\d{1,5}\.\d{1,5}$/.test(version) &&
    version.slice(1).split('.').every(s => String(Number(s)) === s && Number(s) <= 65535);
}
// Column names come solely from the fixed schema above.
const upsert = `INSERT INTO daily(day, version, channel, batches, ${keys.join(',')})
 VALUES(date('now'), ?, ?, 1, ${keys.map(() => '?').join(',')})
 ON CONFLICT(day,version,channel) DO UPDATE SET batches=batches+1,
 ${keys.map(k => k + '=' + k + '+excluded.' + k).join(',')}`;

function valid(report, allowed) {
  if (!report || Object.keys(report).sort().join() !== 'channel,counts,schema,version') return false;
  const {schema, version, channel, counts} = report;
  if (schema !== 1 || !['portable','store'].includes(channel) || !allowed.includes(version)) return false;
  return counts && typeof counts === 'object' && !Array.isArray(counts) &&
    Object.keys(counts).length > 0 && Object.entries(counts).every(([k,n]) =>
      Object.hasOwn(limits,k) && Number.isSafeInteger(n) && n > 0 && n <= limits[k]);
}

async function readBody(request, limit) {
  const reader = request.body?.getReader();
  if (!reader) return null;
  const bytes = new Uint8Array(limit);
  let n = 0;
  try {
    for (;;) {
      const {done,value} = await reader.read();
      if (done) break;
      if (n + value.length > bytes.length) { await reader.cancel(); return null; }
      bytes.set(value,n);
      n += value.length;
    }
    return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes.subarray(0,n)));
  } catch { return null; }
}

const reply = status => new Response(null,{status,headers:{'Cache-Control':'no-store'}});

export default {
  async scheduled(_event, env) {
    await env.DB.batch([
      env.DB.prepare("DELETE FROM daily WHERE day < date('now','-29 days')"),
      env.DB.prepare("DELETE FROM operations_daily WHERE day < date('now','-60 days')"),
    ]);
  },
  async fetch(request, env) {
    const url = new URL(request.url);
    const operations = url.pathname === '/v2/quality';
    if (url.protocol !== 'https:' || (!operations && url.pathname !== '/v1/quality') || url.search) return reply(404);
    if (request.method !== 'POST') return reply(405);
    if (request.headers.get('Content-Type') !== 'application/json' ||
        request.headers.has('Content-Encoding') || request.headers.has('Cookie') ||
        request.headers.has('Authorization')) return reply(415);
    const list = operations ? env.OPERATIONS_RELEASES : env.ALLOWED_RELEASES;
    const allowed = typeof list === 'string' ? list.split(',').map(v=>v.trim()).filter(Boolean) : [];
    if (!env.DB || !env.RATE_LIMIT || !allowed.length || allowed.length > 16 ||
        !allowed.every(stable)) return reply(503);
    try {
      // A per-location brake, not an identity, authentication or global billing cap.
      if (!(await env.RATE_LIMIT.limit({key:operations ? 'operations' : 'quality'})).success) return reply(429);
      const report = await readBody(request,operations ? 4096 : 2048);
      if (operations) {
        if (!validOperations(report,allowed)) return reply(400);
        const result = await recordOperations(env.DB,report);
        return reply(result.success ? 204 : 503);
      }
      if (!valid(report,allowed)) return reply(400);
      const {version,channel,counts} = report;
      const result = await env.DB.prepare(upsert).bind(version,channel,...keys.map(k => counts[k] ?? 0)).run();
      return reply(result.success ? 204 : 503);
    } catch { return reply(503); }
  },
};

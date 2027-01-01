// Read an authorized D1 export of SELECT * FROM report. No network access.
const fs = require('node:fs');
const groups = ['d2core','d4builds','maxroll','mobalytics','infinity'];

function summarize(input) {
  const rows = input[0]?.results || input;
  if (!Array.isArray(rows)) throw Error('需要 D1 的 report 查询结果');
  const versions = new Map();
  for (const row of rows) {
    if (!/^v\d+\.\d+\.\d+$/.test(row.version) || !['portable','store'].includes(row.channel))
      throw Error('无法识别版本或渠道');
    const key = row.version + ' ' + row.channel;
    if (!versions.has(key)) versions.set(key, {});
    const totals = versions.get(key);
    for (const name of ['sessions','import_ok','import_failed','fresh','unchanged','invalid','capture_error',
      'ocr_completed','ocr_error','ocr_slow','update_ok','update_failed','overlay_error',
      ...groups.flatMap(g => [g+'_ok',g+'_failed'])]) {
      const n = row[name];
      if (!Number.isSafeInteger(n) || n < 0) throw Error('缺少有效计数 ' + name);
      totals[name]=(totals[name]||0)+n;
    }
  }
  const pct = (n,total) => total ? (100*n/total).toFixed(2)+'%' : '—';
  return [...versions].map(([version,t]) => ({
    版本:version, 会话:t.sessions, 导入次数:t.import_ok+t.import_failed,
    导入失败率:pct(t.import_failed,t.import_ok+t.import_failed),
    捕获失败率:pct(t.invalid+t.capture_error,t.fresh+t.unchanged+t.invalid+t.capture_error),
    OCR失败率:pct(t.ocr_error,t.ocr_completed+t.ocr_error),
    'OCR≥150ms':pct(t.ocr_slow,t.ocr_completed),
    更新请求失败:t.update_failed, 引擎异常:t.overlay_error,
    ...Object.fromEntries(groups.map(g=>[g,pct(t[g+'_failed'],t[g+'_ok']+t[g+'_failed'])])),
  }));
}
if (require.main===module) {
  const rows = summarize(JSON.parse(fs.readFileSync(process.argv[2] || 0,'utf8').replace(/^\uFEFF/,'')));
  console.log('只统计已加入并送达的报告。平台列为导入失败率，无样本显示 —。');
  console.table(rows);
}
module.exports={summarize};

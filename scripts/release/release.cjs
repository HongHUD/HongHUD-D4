// Local release entry point. The default and verify commands never publish.
'use strict';
const {execFileSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const {validateVersion, validateNotes} = require('./prepare-release.cjs');
const {verifyManifest, packageName, synchronize} = require('./sync-quark.cjs');

const repo = 'HongHUD/HongHUD-D4';
const github = 'https://github.com/' + repo + '/releases';
const site = 'https://honghud.app/api/releases/';
const root = path.resolve(__dirname, '../..');
const updates = fs.readFileSync(path.join(root,'src/desktop/src/update/official-base.txt'),'utf8').trim();
const git = (...args) => execFileSync('git',args,{cwd:root,encoding:'utf8',windowsHide:true}).trim();

function plan(version, commit, text) {
  const [,major,minor,patch,pre,meta] = validateVersion(version);
  if (!/^[a-f0-9]{40}$/.test(commit)) throw Error('无法确认主线提交');
  const notes = validateNotes(text);
  const review = createHash('sha256').update(JSON.stringify([version,commit,notes])).digest('hex').slice(0,16);
  return {version, commit, notes, review, stable:!pre && !meta, numbers:[major,minor,patch].map(Number)};
}

function prepare(version, notesFile, review, run = git) {
  validateVersion(version);
  run('fetch','origin');
  const head = run('rev-parse','refs/remotes/origin/main');
  const item = plan(version,head,fs.readFileSync(notesFile,'utf8'));
  const ref = 'refs/tags/'+version;
  if (run('tag','--list',version) || run('ls-remote','--tags','origin',ref)) {
    throw Error('标签已存在，不会覆盖。请核对原标签及发布任务。');
  }
  if (item.stable) {
    const releases = run('ls-remote','--tags','--refs','origin','refs/tags/v*');
    for (const line of releases.split('\n')) {
      const match = line.match(/refs\/tags\/v(\d+)\.(\d+)\.(\d+)$/);
      if (!match) continue;
      const previous = match.slice(1).map(Number);
      const first = previous.findIndex((n,i)=>n!==item.numbers[i]);
      if (first<0 || item.numbers[first]<previous[first]) throw Error('正式版必须高于现有正式标签');
    }
  }
  if (review === undefined) return item;
  if (review !== item.review) throw Error('主线、版本或公告发生变化，请重新运行 plan');
  if (run('status','--porcelain')) throw Error('工作区存在未提交改动，请先核对');
  run('tag','-a',version,head,'--cleanup=verbatim','-m',item.notes);
  // Never push a branch, another tag, or force an existing tag.
  run('push','--no-follow-tags','origin',ref+':'+ref);
  return item;
}

class PendingRelease extends Error {
  constructor(message, delay=30000) {
    super(message);
    this.delay = delay;
  }
}

async function response(url, method='GET', timeout=15000, range) {
  const options={method,signal:AbortSignal.timeout(timeout),headers:{'User-Agent':'HongHUD-Release'}};
  // GitHub release assets redirect. The portable update service must respond directly.
  if (url.startsWith(updates+'/')) {
    options.redirect='manual';
    options.headers['Accept-Encoding']='identity';
    if (range) options.headers.Range=range;
  }
  const res = await fetch(url,options);
  if (!res.ok) {
    await res.body?.cancel().catch(()=>{});
    const message = new URL(url).hostname+' HTTP '+res.status;
    if ([404,408,429].includes(res.status) || res.status >= 500) {
      const retry = res.headers.get('retry-after');
      const delay = /^\d+$/.test(retry) ? Number(retry)*1000 : Date.parse(retry)-Date.now();
      const hint = delay > 0 ? '，请在 '+Math.ceil(delay/1000)+' 秒后重试' : '';
      throw new PendingRelease(message+hint, Math.max(30000, delay || 0));
    }
    throw Error(message);
  }
  return res;
}

// Older portable clients require a declared length even for the manifest.
async function updateResponse(get, path, method, size, offset) {
  const range=offset!==undefined;
  const manifest=size===undefined;
  const timeout=!manifest && !range && method==='GET' ? 180000 : 15000;
  const res=await get(updates+path,method,timeout,range ? 'bytes='+offset+'-' : undefined);
  const raw=res.headers.get('content-length');
  const length=Number(raw);
  const encoding=res.headers.get('content-encoding');
  const label=manifest ? '更新源清单' : '更新源 ZIP';
  if (res.redirected || res.status!==(range?206:200) || (encoding && encoding.toLowerCase()!=='identity') ||
      !/^\d+$/.test(raw) || !Number.isSafeInteger(length) || length<=0 ||
      (manifest ? length>32768 : length!==size-(offset??0)) ||
      (range && res.headers.get('content-range')!=='bytes '+offset+'-'+(size-1)+'/'+size)) {
    await res.body?.cancel().catch(()=>{});
    throw Error(label+' 大小、状态或范围与客户端要求不符');
  }
  return res;
}

// Only the bounded manifest and the small resume sample are buffered.
async function readExact(res,label) {
  const data=Buffer.alloc(Number(res.headers.get('content-length')));
  let received=0;
  if (!res.body) throw Error(label+'为空');
  for await (const chunk of res.body) {
    if (received+chunk.byteLength>data.length) throw Error(label+'超出声明长度');
    data.set(chunk,received);
    received+=chunk.byteLength;
  }
  if (received!==data.length) throw Error(label+'长度不足');
  return data;
}

async function verifyZip(file,{size,sha256},label,tail) {
  const digest=createHash('sha256');
  const offset=size-(tail?.length??0);
  let bytes=0;
  if (!file.body) throw Error(label+' ZIP 为空');
  for await (const chunk of file.body) {
    bytes+=chunk.byteLength;
    if (bytes>size) throw Error(label+' ZIP 超出签名清单大小');
    // The resume sample can straddle any number of HTTP stream chunks.
    if (tail && bytes>offset) {
      const end=bytes-offset;
      const count=Math.min(chunk.byteLength,end);
      if (!tail.subarray(end-count,end).equals(chunk.subarray(-count))) {
        throw Error(label+' ZIP 续传内容与完整下载不符');
      }
    }
    digest.update(chunk);
  }
  if (bytes!==size || digest.digest('hex')!==sha256) throw Error(label+' ZIP 内容与签名清单不符');
}

async function verifyDownloads(manifest,downloadUrl,get=response) {
  const {size,sha256}=manifest;
  if (!Number.isSafeInteger(size) || size<=0 || size>2*1024**3) throw Error('更新源 ZIP 大小超出客户端允许范围');
  const path='/packages/'+sha256+'.zip';
  await updateResponse(get,path,'HEAD',size);
  const offset=Math.max(0,size-4096);
  const tail=await readExact(await updateResponse(get,path,'GET',size,offset),'更新源续传片段');
  const file=await updateResponse(get,path,'GET',size);
  await verifyZip(file,manifest,'更新源',tail);
  await verifyZip(await get(downloadUrl,'GET',180000),manifest,'公开');
}

async function siteDocument(get,endpoint) {
  // A Pages deployment missing a function can return the homepage with HTTP 200.
  const res=await get(site+endpoint);
  try {
    const value=await res.json();
    if (value && typeof value==='object' && !Array.isArray(value)) return value;
  } catch (error) {
    if (!(error instanceof SyntaxError)) throw error;
  }
  throw new PendingRelease('官网接口 /api/releases/'+endpoint+' 尚未返回发布数据，请检查官网部署');
}

async function verifyRelease(version, {get=response, history=true, download=false}={}) {
  const manifest = verifyManifest(await (await get(github+'/latest/download/latest.json')).text());
  if (version && manifest.version !== version) throw new PendingRelease('最新签名版本与指定版本不同');
  version = manifest.version;
  const current = await siteDocument(get,'latest');
  const name = [packageName(version),packageName(version,true)]
    .find(n => current.downloadUrl === github+'/download/'+version+'/'+n);
  if (!name || current.fallback || current.version !== version || current.sizeBytes !== manifest.size ||
      current.checksumUrl !== current.downloadUrl+'.sha256' || current.releaseUrl !== github+'/tag/'+version) {
    throw new PendingRelease('官网版本、包名、大小或链接未同步');
  }
  const [zip,sum] = await Promise.all([get(current.downloadUrl,'HEAD'),get(current.checksumUrl)]);
  const [digest,file,extra] = (await sum.text()).trim().split(/\s+/);
  if (file !== name || extra || !/^[a-f0-9]{64}$/i.test(digest) ||
      digest.toLowerCase() !== manifest.sha256 || Number(zip.headers.get('content-length')) !== manifest.size) {
    throw Error('GitHub 产物与签名清单不一致');
  }
  if (history) {
    const feed = await siteDocument(get,'history');
    const entry = Array.isArray(feed.entries) && feed.entries.find(e => e?.tag === version);
    // These fields are required by the site's timeline, even for just one line.
    const visible = lines => Array.isArray(lines) && lines.length > 0 &&
      lines.every(s => typeof s === 'string' && s.trim()) && /[\p{L}\p{N}]/u.test(lines[0]);
    if (feed.fallback || !entry || !/^\d{4}-\d{2}-\d{2}$/.test(entry.date) ||
        !Number.isFinite(Date.parse(entry.date)) || !new Date(entry.date).toISOString().startsWith(entry.date) ||
        !visible(entry.zh) || (entry.en !== undefined && !visible(entry.en))) {
      throw new PendingRelease('官网公告尚未同步，勿重复打标');
    }
  }
  if (download) {
    // A healthy GitHub release does not mean the portable updater has it yet.
    const raw=await readExact(await updateResponse(get,'/latest.json','GET'),'更新源清单');
    const published=verifyManifest(new TextDecoder('utf-8',{fatal:true}).decode(raw));
    if (published.version !== version) throw new PendingRelease('便携版更新源尚未同步');
    if (published.sha256 !== manifest.sha256 || published.size !== manifest.size) {
      throw Error('同一版本的更新源与 GitHub 签名清单不一致');
    }
    await verifyDownloads(manifest,current.downloadUrl,get);
  }
  return {version, package:name, bytes:manifest.size, sha256:manifest.sha256,
    historyChecked:history, updateFeedChecked:download, updateRangeChecked:download, zipChecked:download};
}

async function verifyWhenReady(version, option, download, verify = verifyRelease,
    pause = ms => new Promise(resolve => setTimeout(resolve,ms))) {
  const deadline = Date.now()+240000;
  for (let attempt=1;;attempt++) {
    try {
      return await verify(version,{history:option!=='--downloads-only',download});
    } catch (error) {
      // Never retry invalid signatures, broken checksums or mismatched ZIP bytes.
      const temporary = error instanceof PendingRelease || error.name==='TimeoutError' ||
        ['ECONNRESET','EAI_AGAIN','ETIMEDOUT','UND_ERR_CONNECT_TIMEOUT','UND_ERR_SOCKET'].includes(error.cause?.code);
      const delay = error instanceof PendingRelease ? error.delay : 30000;
      if (!temporary || option!=='--wait' || attempt>=8 || Date.now()+delay>deadline) throw error;
      console.log(error.message+'，稍后重新核对…');
      await pause(delay);
    }
  }
}

async function main(args) {
  const [action,...values] = args;
  if (action==='verify' && values[0]?.startsWith('--')) values.unshift(undefined);
  const [version,option,...rest] = values;
  if (rest.length) throw Error('参数过多');
  if (action === 'plan' || action === 'publish') {
    if (!version || (action==='publish' ? !option : !!option)) throw Error('先用 plan <版本号> 检查本轮公告');
    const item = prepare(version,path.join(root,'.local/release-notes.md'),option);
    if (action==='publish') {
      console.log('已推送本次标签。检查构建与审批进度：https://github.com/'+repo+'/actions/workflows/release.yml');
    } else {
      console.log(item.commit, item.stable ? '正式版' : '预发布', '\n\n'+item.notes);
      console.log('\n确认上述提交与公告后运行\nnode scripts/release/release.cjs publish '+version+' '+item.review);
    }
    return;
  }
  if (action === 'verify' || action === 'sync-quark') {
    if (action==='sync-quark' && (!version || option)) throw Error('请指定要同步的正式版标签');
    if (option && !['--wait','--downloads-only'].includes(option)) throw Error('未知检查参数');
    if (version && validateVersion(version).slice(4).some(Boolean)) throw Error('只核对正式版标签');
    const result = await verifyWhenReady(version,option,action==='verify');
    console.log(JSON.stringify(result,null,2));
    if (action==='sync-quark') await synchronize(version);
    return;
  }
  if (action && action!=='--help') throw Error('未知发版操作');
  console.log('node scripts/release/release.cjs plan <版本> | publish <版本> <核对码> | verify [版本] [--wait | --downloads-only] | sync-quark <版本>');
}

module.exports = {plan,prepare,verifyRelease,verifyDownloads,verifyWhenReady};
if (require.main === module) main(process.argv.slice(2)).catch(error=>{
  console.error(error.message);
  process.exitCode=1;
});

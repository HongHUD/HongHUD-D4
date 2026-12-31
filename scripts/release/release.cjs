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
  run('push','origin',ref+':'+ref);
  return item;
}

async function response(url, method='GET', timeout=15000) {
  const res = await fetch(url,{method,signal:AbortSignal.timeout(timeout),headers:{'User-Agent':'HongHUD-Release'}});
  if (!res.ok) throw Error(new URL(url).hostname+' HTTP '+res.status);
  return res;
}

async function verifyRelease(version, {get=response, history=true, download=false}={}) {
  const manifest = verifyManifest(await (await get(github+'/latest/download/latest.json')).text());
  if (version && manifest.version !== version) throw Error('最新签名版本与指定版本不同');
  version = manifest.version;
  const current = await (await get(site+'latest')).json();
  const name = [packageName(version),packageName(version,true)]
    .find(n => current.downloadUrl === github+'/download/'+version+'/'+n);
  if (!name || current.fallback || current.version !== version || current.sizeBytes !== manifest.size ||
      current.checksumUrl !== current.downloadUrl+'.sha256' || current.releaseUrl !== github+'/tag/'+version) {
    throw Error('官网版本、包名、大小或链接未同步');
  }
  const [zip,sum] = await Promise.all([get(current.downloadUrl,'HEAD'),get(current.checksumUrl)]);
  const [digest,file,extra] = (await sum.text()).trim().split(/\s+/);
  if (file !== name || extra || !/^[a-f0-9]{64}$/i.test(digest) ||
      digest.toLowerCase() !== manifest.sha256 || Number(zip.headers.get('content-length')) !== manifest.size) {
    throw Error('GitHub 产物与签名清单不一致');
  }
  if (history) {
    const feed = await (await get(site+'history')).json();
    if (feed.fallback || !feed.entries?.some(e => e.tag===version && e.zh?.[0])) {
      throw Error('官网公告尚未同步，勿重复打标');
    }
  }
  if (download) {
    const file = await get(current.downloadUrl, 'GET', 180000);
    const digest = createHash('sha256');
    let bytes = 0;
    for await (const chunk of file.body) {
      bytes += chunk.byteLength;
      if (bytes > manifest.size) throw Error('公开 ZIP 超出签名清单大小');
      digest.update(chunk);
    }
    if (bytes !== manifest.size || digest.digest('hex') !== manifest.sha256) {
      throw Error('公开 ZIP 内容与签名清单不符');
    }
  }
  return {version, package:name, bytes:manifest.size, sha256:manifest.sha256,
    historyChecked:history, zipChecked:download};
}

async function main(args) {
  const [action,version,option,...rest] = args;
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
    const attempts = option==='--wait' ? 8 : 1;
    for (let i=0;i<attempts;i++) {
      try {
        const result = await verifyRelease(version,{history:option!=='--downloads-only',download:action==='verify'});
        console.log(JSON.stringify(result,null,2));
        break;
      } catch (error) {
        if (i===attempts-1 || !/未同步|尚未同步|签名版本与指定版本不同|HTTP 404/.test(error.message)) throw error;
        console.log(error.message+'，等待缓存刷新…');
        await new Promise(resolve=>setTimeout(resolve,30000));
      }
    }
    if (action==='sync-quark') await synchronize(version);
    return;
  }
  if (action && action!=='--help') throw Error('未知发版操作');
  console.log('node scripts/release/release.cjs plan <版本> | publish <版本> <核对码> | verify [版本] [--wait | --downloads-only] | sync-quark <版本>');
}

module.exports = {plan,prepare,verifyRelease};
if (require.main === module) main(process.argv.slice(2)).catch(error=>{
  console.error(error.message);
  process.exitCode=1;
});

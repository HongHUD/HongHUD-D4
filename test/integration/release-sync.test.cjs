const assert = require('node:assert/strict');
const {test} = require('node:test');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {createHash} = require('node:crypto');
const {plan,prepare,verifyRelease,verifyDownloads,verifyWhenReady} = require('../../scripts/release/release.cjs');
const {validateNotes} = require('../../scripts/release/prepare-release.cjs');
const {verifyManifest,packageName} = require('../../scripts/release/sync-quark.cjs');
const updates = 'https://updates.honghud.app/updates';

test('an annotated tag is bound to the reviewed main commit and exact notes',t=>{
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'release-test-'));
  t.after(()=>fs.rmSync(dir,{force:true,recursive:true}));
  const file=path.join(dir,'notes.md');
  const notes='## 更新说明\n\n- 确认公开内容。';
  fs.writeFileSync(file,notes);
  let commit='a'.repeat(40),dirty='',duplicate=false;
  const commands=[];
  function run(...args) {
    commands.push(args);
    if(args[0]==='rev-parse')return commit;
    if(args[0]==='status')return dirty;
    if(args[0]==='tag'&&args[1]==='--list'&&duplicate)return 'v2.0.0';
    if(args.includes('--refs'))return 'hash\trefs/tags/v1.9.0';
    return '';
  }
  const version='v2.0.0';
  const {review}=prepare(version,file,undefined,run);
  assert.equal(commands[0].join(' '),'fetch origin');
  assert.throws(()=>prepare('v1.8.0',file,undefined,run),/正式版/);
  fs.writeFileSync(file,notes+' changed');
  assert.throws(()=>prepare(version,file,review,run),/重新运行/);
  fs.writeFileSync(file,notes);
  commit='b'.repeat(40);
  assert.throws(()=>prepare(version,file,review,run),/重新运行/);
  commit='a'.repeat(40);
  duplicate=true;
  assert.throws(()=>prepare(version,file,review,run),/已存在/);
  duplicate=false;
  dirty=' M file';
  assert.throws(()=>prepare(version,file,review,run),/未提交/);
  assert.ok(!commands.some(args=>args[0]==='push'||args.includes('-a')));
  dirty='';
  prepare(version,file,review,run);
  assert.deepEqual(commands.slice(-2),[
    ['tag','-a',version,commit,'--cleanup=verbatim','-m',notes],
    ['push','--no-follow-tags','origin','refs/tags/v2.0.0:refs/tags/v2.0.0'],
  ]);
  assert.equal(plan('v2.0.0-rc.1',commit,notes).stable,false);
});

test('release and website share one bounded public annotation',()=>{
  const workflow=fs.readFileSync(path.resolve(__dirname,'../../.github/workflows/release.yml'),'utf8');
  assert.match(workflow,/<!-- honghud:begin -->\s+\$\{\{ steps.highlights.outputs.notes \}\}\s+<!-- honghud:end -->/);
  assert.match(workflow,/Sign-UpdateManifest\.ps1[^\n]*-Announcement release-notes\.md/);
  for(const input of ['','x'.repeat(17000),'C:\\work\\users','file:///workspace','<!-- honghud:end -->',
    'ghp_'+'x'.repeat(31),'notes .local/repro.log','-----BEGIN PRIVATE KEY-----',
    '![image](relative/path)', '公告\n<img src="a">', '## English\nEnglish only',
    '公告\n## English', '公告\n## English\n--\nno title', '[](/link)',
    '公告\n## English\nFirst\n## english\nSecond']) {
    assert.throws(()=>validateNotes(input));
  }
  assert.equal(validateNotes('## 新版\r\n\r\n## English\r\n## English title'), '## 新版\n\n## English\n## English title');
  assert.equal(validateNotes('\uFEFF[文档](https://example.org)\r\n'), '[文档](https://example.org)');
});

test('post-publication verification requires matching signature, ZIP, checksum, website and history',async()=>{
  const signed=JSON.stringify(require('../fixtures/release/v008-manifest.json'));
  const {version,size,sha256}=verifyManifest(signed);
  const root='https://github.com/HongHUD/HongHUD-D4/releases';
  const config=path.resolve(__dirname,'../../src/desktop/src/update/official-base.txt');
  assert.equal(fs.readFileSync(config,'utf8').trim(),updates);
  let name=packageName(version,true), visible=true, fallback=false, wrongHash=false, wrongSize=false;
  const entry={tag:version,date:'2026-12-01',zh:['说明']};
  let announcement=entry;
  const get=async(url,method)=>{
    const downloadUrl=root+'/download/'+version+'/'+name;
    if(url===root+'/latest/download/latest.json')return new Response(signed);
    if(url===updates+'/latest.json')return new Response(signed,{headers:{'content-length':String(Buffer.byteLength(signed))}});
    if(url===updates+'/packages/'+sha256+'.zip'){
      assert.equal(method,'HEAD');
      return new Response(null,{headers:{'content-length':String(size)}});
    }
    if(url==='https://honghud.app/api/releases/latest')return Response.json({
      version,sizeBytes:size,downloadUrl,checksumUrl:downloadUrl+'.sha256',releaseUrl:root+'/tag/'+version,fallback,
    });
    if(url==='https://honghud.app/api/releases/history')return Response.json({
      entries:visible?[announcement]:[], fallback:false,
    });
    if(url===downloadUrl+'.sha256')return new Response((wrongHash?'1'.repeat(64):sha256)+'  '+name);
    assert.equal(url,downloadUrl);
    assert.equal(method,'HEAD');
    return new Response(null,{headers:{'content-length':String(size+Number(wrongSize))}});
  };
  assert.equal((await verifyRelease(version,{get})).package,name);
  name=packageName(version);
  assert.equal((await verifyRelease(version,{get})).package,name);
  for (const endpoint of ['latest','history']) {
    const homepage = (url,method) => url==='https://honghud.app/api/releases/'+endpoint
      ? new Response('<!doctype html><title>Homepage</title>') : get(url,method);
    await assert.rejects(verifyRelease(version,{get:homepage}),new RegExp('releases/'+endpoint+'.*部署'));
  }
  for (const [status,length] of [[200,null],[200,0],[200,32769],[200,signed.length+1],
      [200,signed.length-1],[206,signed.length],[302,signed.length]]) {
    const malformed = (url,method) => url===updates+'/latest.json'
      ? new Response(signed,{status,headers:length===null?{}:{'content-length':String(length)}}) : get(url,method);
    await assert.rejects(verifyRelease(version,{get:malformed,download:true}),/更新源清单/);
  }
  const partial = (url,method) => url.startsWith(updates+'/packages/')
    ? new Response(null,{headers:{'content-length':'1'}}) : get(url,method);
  await assert.rejects(verifyRelease(version,{get:partial,download:true}),/更新源 ZIP 大小/);
  await assert.rejects(verifyRelease('v9.0.0',{get}),/签名版本/);
  wrongHash=true;
  await assert.rejects(verifyRelease(version,{get}),/产物/);
  wrongHash=false;
  wrongSize=true;
  await assert.rejects(verifyRelease(version,{get}),/产物/);
  wrongSize=false;
  for (announcement of [{...entry,zh:'标题'},{...entry,zh:['   ']},{...entry,zh:['标题','']},
      {...entry,en:[]},{...entry,date:'2026-02-30'},{...entry,date:undefined}]) {
    await assert.rejects(verifyRelease(version,{get}),/尚未同步/);
  }
  visible=false;
  await assert.rejects(verifyRelease(version,{get}),/尚未同步/);
  fallback=true;
  await assert.rejects(verifyRelease(version,{get}),/未同步/);
});

test('official ZIP verification compares the resumed tail with a complete streamed download',async t=>{
  const bytes=Buffer.from('verified stream\n'.repeat(700));
  const sha256=createHash('sha256').update(bytes).digest('hex');
  const item={size:bytes.length,sha256};
  const start=bytes.length-4096;
  const url=updates+'/packages/'+sha256+'.zip';
  const github='https://github.com/HongHUD/HongHUD-D4/releases/download/v1.2.3/'+packageName('v1.2.3');
  let mode='normal';
  const fetched=t.mock.method(globalThis,'fetch',async (target,opts)=>{
    if(target===github){
      assert.equal(opts.method,'GET');
      assert.equal(opts.redirect,undefined);
      assert.equal(opts.headers.Range,undefined);
      return new Response(mode==='badGitHub'?'wrong bytes':bytes);
    }
    assert.equal(target,url);
    assert.equal(opts.redirect,'manual');
    assert.equal(opts.headers['Accept-Encoding'],'identity');
    const headers={'content-length':String(bytes.length)};
    if(opts.method==='HEAD')return new Response(null,{headers,status:mode==='partialHead'?206:200});
    assert.equal(opts.method,'GET');
    if(opts.headers.Range) {
      assert.equal(opts.headers.Range,'bytes='+start+'-');
      headers['content-length']='4096';
      headers['content-range']='bytes '+(mode==='offset'?start-1:start)+'-'+(bytes.length-1)+'/'+bytes.length;
      const tail=Buffer.from(bytes.subarray(start));
      if (mode==='rangeBytes')tail[1]^=1;
      return new Response(mode==='shortRange'?tail.subarray(1):tail,
        {headers,status:mode==='ignoredRange'?200:206});
    }
    if (mode==='redirect')return new Response(null,{status:302,headers:{location:url}});
    if (mode==='missingLength')delete headers['content-length'];
    if (mode==='encoded')headers['content-encoding']='gzip';
    const data=Buffer.from(bytes);
    if (mode==='wrong')data[0]^=1;
    const body=new ReadableStream({start(controller) {
      controller.enqueue(data.subarray(0,start+1));
      controller.enqueue(data.subarray(start+1,mode==='short'?-1:undefined));
      controller.close();
    }});
    return new Response(body,{headers,status:mode==='partial'?206:200});
  });
  await verifyDownloads(item,github);
  assert.equal(fetched.mock.callCount(),4);
  for (mode of ['partialHead','offset','rangeBytes','shortRange','ignoredRange',
      'redirect','missingLength','encoded','wrong','short','partial']) {
    await assert.rejects(verifyDownloads(item,github),/更新源|HTTP 302/,mode);
  }
  mode='badGitHub';
  await assert.rejects(verifyDownloads(item,github),/公开 ZIP 内容/);
  await assert.rejects(verifyDownloads({...item,size:2*1024**3+1},github),/更新源 ZIP 大小/);
});

test('only --wait retries temporary publication errors, respecting Retry-After',async t=>{
  let tries=0;
  const pauses=[];
  const wait=async ms=>{pauses.push(ms)};
  const retry=async()=>++tries===1 ? verifyRelease('v1.2.3') : 'ready';
  let retryAfter = '45';
  t.mock.method(globalThis,'fetch',async()=>new Response(null,{status:429,headers:{'Retry-After':retryAfter}}));
  assert.equal(await verifyWhenReady('v1.2.3','--wait',true,retry,wait),'ready');
  assert.deepEqual(pauses,[45000]);
  tries=0;
  await assert.rejects(verifyWhenReady('v1.2.3',undefined,true,retry,wait),/HTTP 429/);
  assert.equal(tries,1);
  tries=0;
  retryAfter='3600';
  await assert.rejects(verifyWhenReady('v1.2.3','--wait',true,retry,wait),/HTTP 429.*3600 秒/);
  assert.equal(tries,1);
  const failed=async()=>{throw Error('ZIP 内容与签名清单不符')};
  await assert.rejects(verifyWhenReady('v1.2.3','--wait',true,failed,wait),/ZIP/);
  assert.deepEqual(pauses,[45000]);
});

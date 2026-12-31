const assert = require('node:assert/strict');
const {test} = require('node:test');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {plan,prepare,verifyRelease} = require('../../scripts/release/release.cjs');
const {validateNotes} = require('../../scripts/release/prepare-release.cjs');
const {verifyManifest,packageName} = require('../../scripts/release/sync-quark.cjs');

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
    ['push','origin','refs/tags/v2.0.0:refs/tags/v2.0.0'],
  ]);
  assert.equal(plan('v2.0.0-rc.1',commit,notes).stable,false);
});

test('release and website share one bounded public annotation',()=>{
  const workflow=fs.readFileSync(path.resolve(__dirname,'../../.github/workflows/release.yml'),'utf8');
  assert.match(workflow,/<!-- honghud:begin -->\s+\$\{\{ steps.highlights.outputs.notes \}\}\s+<!-- honghud:end -->/);
  for(const input of ['','x'.repeat(17000),'C:\\work\\users','file:///workspace','<!-- honghud:end -->',
    'ghp_'+'x'.repeat(31),'notes .local/repro.log','-----BEGIN PRIVATE KEY-----']) {
    assert.throws(()=>validateNotes(input));
  }
  assert.equal(validateNotes('\uFEFF[文档](https://example.org)\r\n'), '[文档](https://example.org)');
});

test('post-publication verification requires matching signature, ZIP, checksum, website and history',async()=>{
  const signed=JSON.stringify(require('../fixtures/release/v008-manifest.json'));
  const {version,size,sha256}=verifyManifest(signed);
  const root='https://github.com/HongHUD/HongHUD-D4/releases';
  let name=packageName(version,true), visible=true, fallback=false, wrongHash=false, wrongSize=false;
  const get=async(url,method)=>{
    const downloadUrl=root+'/download/'+version+'/'+name;
    if(url===root+'/latest/download/latest.json')return new Response(signed);
    if(url==='https://honghud.app/api/releases/latest')return Response.json({
      version,sizeBytes:size,downloadUrl,checksumUrl:downloadUrl+'.sha256',releaseUrl:root+'/tag/'+version,fallback,
    });
    if(url==='https://honghud.app/api/releases/history')return Response.json({
      entries:visible?[{tag:version,zh:['说明']}]:[],
    });
    if(url===downloadUrl+'.sha256')return new Response((wrongHash?'1'.repeat(64):sha256)+'  '+name);
    assert.equal(url,downloadUrl);
    assert.equal(method,'HEAD');
    return new Response(null,{headers:{'content-length':String(size+Number(wrongSize))}});
  };
  assert.equal((await verifyRelease(version,{get})).package,name);
  name=packageName(version);
  assert.equal((await verifyRelease(version,{get})).package,name);
  const altered = (url, method) => method==='GET' ? new Response('wrong bytes') : get(url,method);
  await assert.rejects(verifyRelease(version,{get:altered,download:true}),/ZIP 内容/);
  await assert.rejects(verifyRelease('v9.0.0',{get}),/签名版本/);
  wrongHash=true;
  await assert.rejects(verifyRelease(version,{get}),/产物/);
  wrongHash=false;
  wrongSize=true;
  await assert.rejects(verifyRelease(version,{get}),/产物/);
  wrongSize=false;
  visible=false;
  await assert.rejects(verifyRelease(version,{get}),/尚未同步/);
  fallback=true;
  await assert.rejects(verifyRelease(version,{get}),/未同步/);
});

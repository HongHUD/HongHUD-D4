const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const {execFile} = require('node:child_process');
const exec = require('node:util').promisify(execFile);
const worker = path.resolve(__dirname, '../../src/desktop/src/update.ps1');
const sign = path.resolve(__dirname, '../../scripts/release/Sign-UpdateManifest.ps1');

test('signed update feed and interrupted portable downloads', {skip:process.platform !== 'win32'}, async t => {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'hud-update-'));
  t.after(() => fs.rm(dir,{recursive:true,force:true}));
  const data = crypto.randomBytes(100000), hash = crypto.createHash('sha256').update(data).digest('hex');
  const file = path.join(dir,'zip'), part = path.join(dir,'partial'), feed = path.join(dir,'feed');
  await fs.writeFile(file,data);
  const {privateKey} = crypto.generateKeyPairSync('rsa',{modulusLength:3072});
  const jwk = privateKey.export({format:'jwk'});
  const xml = pairs => '<RSAKeyValue>' + pairs.map(([tag,key]) =>
    '<'+tag+'>'+Buffer.from(jwk[key],'base64url').toString('base64')+'</'+tag+'>').join('') + '</RSAKeyValue>';
  const pub = [['Modulus','n'],['Exponent','e']];
  const env = {...process.env, W:worker,S:sign,Z:file,F:feed,P:part,H:hash,
    HONGHUD_UPDATE_PUBLIC_KEY:xml(pub), UPDATE_PRIVATE_KEY:xml([...pub,['P','p'],['Q','q'],['DP','dp'],['DQ','dq'],['InverseQ','qi'],['D','d']])};
  const ps = (script,program='powershell.exe') => exec(program,
    ['-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-Command',"$ErrorActionPreference='Stop'; "+script],{env});
  await ps('& $env:S -Zip $env:Z -Version v1.2.3 -OutputFile $env:F','pwsh');
  // Capture both requests from an install, stopping before any package is written.
  const official = (await fs.readFile(path.join(path.dirname(worker),'update/official-base.txt'),'utf8')).trim();
  const github = 'https://github.com/HongHUD/HongHUD-D4/releases';
  Object.assign(env, {HUD_MODE:'install', HUD_VERSION:'v1.2.2', HUD_EXPECTED:'v1.2.3',
    HUD_KEY:env.HONGHUD_UPDATE_PUBLIC_KEY, HUD_STAGE_ID:'a'.repeat(32), HUD_OFFICIAL_BASE:official,
    HUD_ROOT:dir, HUD_CURRENT:dir, HUD_HOME:dir, HUD_CACHE:dir});
  for (const base of [official, official+'/custom']) {
    env.HUD_BASE = base+'/';
    const {stdout} = await ps(`
      . $env:W
      $env:HUD_PARENT = $PID
      $script:requests = @()
      function Invoke-Transfer($primary, $alternate, $owner, $operation) {
        $script:requests += @{url=$primary; mirror=[string]$alternate}
        if ($owner) { throw 'Package requested' }
        return ,([IO.File]::ReadAllBytes($env:F))
      }
      try { Run } catch { if ($_.Exception.Message -ne 'Package requested') { throw } }
      $script:requests | ConvertTo-Json -Compress
    `);
    assert.deepEqual(JSON.parse(stdout), [
      {url:base+'/latest.json', mirror:base===official ? github+'/latest/download/latest.json' : ''},
      {url:base+'/packages/'+hash+'.zip', mirror:base===official ? github+'/download/v1.2.3/HongHUD-D4-v1.2.3-windows-x64.zip' : ''},
    ]);
  }
  let manifest = await fs.readFile(feed), honorRange = true, range;
  const server = http.createServer((req,res) => {
    if (req.url === '/latest.json') {
      res.writeHead(200,{'Content-Length':manifest.length}); res.end(manifest); return;
    }
    range = req.headers.range;
    const offset = honorRange && range ? Number(range.match(/^bytes=(\d+)-$/)[1]) : 0;
    const headers = {'Content-Length':data.length-offset};
    if (offset) headers['Content-Range'] = 'bytes '+offset+'-'+(data.length-1)+'/'+data.length;
    res.writeHead(offset ? 206 : 200,headers); res.end(data.subarray(offset));
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  t.after(()=>new Promise(resolve=>server.close(resolve)));
  env.U = 'http://127.0.0.1:'+server.address().port;
  const read = '. $env:W; (Manifest $env:U $env:HONGHUD_UPDATE_PUBLIC_KEY).version';
  assert.equal((await ps(read)).stdout.trim(),'v1.2.3');
  env.NOTES_FILE = path.join(dir,'公告.md');
  const withNotes = '& $env:S -Zip $env:Z -Version v1.2.3 -OutputFile $env:F -Announcement $env:NOTES_FILE';
  const header = '## 测试公告\n\n## English\n## Title\n';
  const notes = header + '"'.repeat(16384 - Buffer.byteLength(header));
  await fs.writeFile(env.NOTES_FILE, '\uFEFF' + notes.replaceAll('\n','\r\n') + '\r\n');
  await ps(withNotes,'pwsh');
  manifest = await fs.readFile(feed);
  assert.ok(manifest.length <= 32768);
  const body = JSON.parse(Buffer.from(JSON.parse(manifest).payload,'base64'));
  assert.equal(Buffer.from(body.announcementBase64,'base64').toString('utf8'),notes);
  assert.match(body.announcementDate,/^\d{4}-\d{2}-\d{2}$/);
  assert.equal((await ps(read)).stdout.trim(),'v1.2.3');
  for (const invalid of ['  ', notes + 'a']) {
    await fs.writeFile(env.NOTES_FILE,invalid);
    await assert.rejects(ps(withNotes,'pwsh'),/Invalid release announcement size/);
    assert.deepEqual(await fs.readFile(feed),manifest);
  }
  const envelope = JSON.parse(manifest);
  // Even correctly signed metadata must match the wire types and exact version.
  const metadata = JSON.parse(Buffer.from(envelope.payload, 'base64'));
  for (const fields of [{version:'v1.2.3\n'}, {sha256:hash+'\n'}, {schema:'1'}, {size:data.length+0.1}]) {
    const payload = Buffer.from(JSON.stringify({...metadata, ...fields}));
    manifest = Buffer.from(JSON.stringify({
      payload:payload.toString('base64'),
      signature:crypto.sign('sha256',payload,privateKey).toString('base64'),
    }));
    await assert.rejects(ps(read), /Invalid (stable version|update metadata)/);
  }
  envelope.payload = Buffer.from('{}').toString('base64');
  manifest = Buffer.from(JSON.stringify(envelope));
  await assert.rejects(ps(read));
  const download = '. $env:W; Download $env:U $env:P 100000 $env:H';
  for (honorRange of [true,false]) {
    // A cache alias must never truncate or append to a profile file.
    const original = path.join(dir, 'source-'+honorRange);
    await fs.writeFile(original,data.subarray(0,24000));
    await fs.rm(part,{force:true});
    await fs.link(original,part);
    await ps(download);
    assert.deepEqual(await fs.readFile(original),data.subarray(0,24000));
    assert.equal(range,'bytes=24000-');
    assert.deepEqual(await fs.readFile(part),data);
  }
  // A persistent sharing violation is a local write problem. It must not
  // consume more requests or destroy the resumable prefix.
  await fs.writeFile(part, data.subarray(0,24000));
  const held = await ps(". $env:W; $handle=[IO.File]::Open($env:P,'Open','Read','Read'); "+
    "try { Download $env:U $env:P 100000 $env:H } catch { $script:status.code } finally { $handle.Dispose() }");
  assert.equal(held.stdout.trim(),'locked');
  assert.deepEqual(await fs.readFile(part),data.subarray(0,24000));
  await fs.writeFile(part,Buffer.alloc(data.length));
  await assert.rejects(ps(download));
  await assert.rejects(fs.access(part));
});

test('transport resumes after interruption, limits retries, and never falls back after integrity failures',
  {skip:process.platform !== 'win32'}, async t => {
  const dir=await fs.mkdtemp(path.join(os.tmpdir(),'hud-transfer-'));
  t.after(()=>fs.rm(dir,{recursive:true,force:true}));
  const bytes=crypto.randomBytes(256*1024);
  const hash=crypto.createHash('sha256').update(bytes).digest('hex');
  const requests=[];
  let broken=true;
  const server=http.createServer((req,res)=>{
    requests.push([req.url,req.headers.range]);
    if(req.url==='/interrupted' && broken) {
      broken=false;
      res.writeHead(200,{'Content-Length':bytes.length});
      res.write(bytes.subarray(0,8192));
      setTimeout(()=>res.destroy(),60);
      return;
    }
    if(req.url==='/limited'){res.writeHead(429,{'Retry-After':'120'});res.end();return;}
    if(req.url==='/maintenance'){res.writeHead(503,{'Retry-After':'120'});res.end();return;}
    if(req.url==='/busy'){res.writeHead(503);res.end();return;}
    if(req.url==='/redirect'){res.writeHead(302,{Location:'/full'});res.end();return;}
    const offset=req.headers.range?Number(req.headers.range.match(/^bytes=(\d+)-$/)[1]):0;
    const headers={'Content-Length':bytes.length-offset};
    if(offset) headers['Content-Range']='bytes '+offset+'-'+(bytes.length-1)+'/'+bytes.length;
    res.writeHead(offset?206:200,headers);
    res.end(req.url==='/wrong'?Buffer.alloc(bytes.length,1):bytes.subarray(offset));
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  t.after(()=>new Promise(resolve=>server.close(resolve)));
  const base='http://127.0.0.1:'+server.address().port;
  const file=path.join(dir,'package.part');
  async function run(route,mirror='') {
    requests.length=0;
    await fs.rm(file,{force:true});
    const {stdout}=await exec('powershell.exe',['-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass',
      '-Command',"$ErrorActionPreference='Stop'; . $env:W; function Wait-Transfer($seconds,$owner) {} "+
      "try { Download $env:U $env:P 262144 $env:H $null $env:M; Report done 'ok' } catch { Report error 'download' }"],
      {env:{...process.env,W:worker,U:base+route,M:mirror?base+mirror:'',P:file,H:hash}});
    return stdout.trim().split(/\r?\n/).map(JSON.parse);
  }
  const resumed=await run('/interrupted');
  assert.equal(resumed.at(-1).state,'done');
  assert.equal(resumed.filter(row=>row.message==='retry').length,1);
  assert.deepEqual(requests,[['/interrupted',undefined],['/interrupted','bytes=8192-']]);
  assert.deepEqual(await fs.readFile(file),bytes);
  const busy=await run('/busy');
  assert.equal(requests.length,4);
  assert.deepEqual(busy.filter(row=>row.message==='retry').map(d=>d.wait),[1,2,4]);
  assert.equal(busy.at(-1).http,503);
  const limited=await run('/limited');
  assert.equal(requests.length,1);
  assert.equal(limited.at(-1).wait,120);
  assert.equal(limited.at(-1).code,'limited');
  const spare=await run('/limited','/full');
  assert.deepEqual(requests.map(x=>x[0]),['/limited','/full']);
  assert.equal(spare.at(-1).source,'github');
  assert.deepEqual(await fs.readFile(file),bytes);
  const maintenance=await run('/maintenance');
  assert.equal(maintenance.at(-1).state,'error');
  assert.equal(maintenance.at(-1).wait,120);
  assert.equal(requests.length,1);
  const recovered=await run('/maintenance','/full');
  assert.deepEqual(requests.map(x=>x[0]),['/maintenance','/full']);
  assert.equal(recovered.at(-1).source,'github');
  assert.equal(recovered.at(-1).state,'done');
  for(const [route,code] of [['/wrong','checksum'],['/redirect','response']]) {
    const failed=await run(route,'/full');
    assert.equal(failed.at(-1).state,'error');
    assert.equal(failed.at(-1).code,code);
    assert.equal(requests.length,1);
    await assert.rejects(fs.access(file));
  }
});

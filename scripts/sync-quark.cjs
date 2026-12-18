const { createPublicKey, createHash, verify } = require('node:crypto');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const share = 'https://pan.quark.cn/s/d6200e3d05d7';
const folder = '洪哥暗黑4助手-HongHUD';
const stable = /^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const publicKey = createPublicKey({ format: 'jwk', key: {
  kty: 'RSA', e: 'AQAB', n: 'zemqlbOyM-UMknYKyCiYy05j8V-8iMC8Z1dHKAv2XN9Y6f-0mQf0aWjcLLVIO5a9YXIM_sG7RjS_A1kHIFeUge12vjX-ixMwdiLmIekWLNwN8WdpqadpvwZK2sD5TQEU0id_dBHQPNk8hZ_aSH58M4fr7JJTQN7lCAw-1hvH3aHDEZ9sEmX1liGKVi2vA426ehAhFT_O_wUKpi9wLu3EvPdAn07IOQ0sRI1-v90q-MPU75y-7obJAw_Qwv4lpDycqvYvFLW0IiYJ2nvt2XKiDql6Pn3oTprvUqO-Es60JLr9fOtifqbFeIKtDA8xCsiV9BGZrp0PfIqbUwqzs_qG5HjYFQkBpsk1r7XM0lgW8KJ7uKk1nFv9MPnURhIHgDnX3ib5ABCJVeDDuWN1dtIEPUcyrDhwei7Zc8zqrtuJCKbgNsq7rSi5_ncQgM-IFWVQ9nFpJ9SsyrxL7TLMu-fei9tVI5Q6hYnOt5yPlKZn68cze2XfyngI69AHvTWnODNN'
}});

function check(ok, message) {
  if (!ok) throw new Error(message);
}

function verifyFiles(dir, version) {
  check(stable.test(version), 'Only stable release tags are accepted');
  const name = 'HongHUD-D4-' + version + '-test-windows-x64.zip';
  const read = file => fs.readFileSync(path.join(dir, file));
  const envelope = JSON.parse(read('latest.json'));
  const body = Buffer.from(envelope.payload, 'base64');
  check(verify('sha256', body, publicKey, Buffer.from(envelope.signature, 'base64')), 'Invalid release signature');
  const manifest = JSON.parse(body);
  const zip = read(name);
  const digest = createHash('sha256').update(zip).digest('hex');
  check(manifest.schema === 1 && manifest.version === version && manifest.size === zip.length &&
    manifest.sha256 === digest, 'ZIP does not match the signed manifest');
  const sum = read(name + '.sha256');
  const [hash, file, extra] = sum.toString().trim().split(/\s+/);
  check(hash.toLowerCase() === digest && file === name && !extra, 'Checksum file mismatch');
  return [{name: name + '.sha256', size: sum.length}, {name, size: zip.length}];
}

function cli(...args) {
  const result = spawnSync(process.execPath, [process.env.QUARK_CLI, ...args], {
    encoding: 'utf8', timeout: 360000, maxBuffer: 16 * 1024 * 1024,
    env: {HOME: process.env.HOME, PATH: process.env.PATH, CODEX_CI: '1', LANG: 'C.UTF-8'}
  });
  // Never print CLI responses, which can include account details and share tokens.
  let last;
  for (const line of (result.stdout || '').split(/\r?\n/)) {
    try {
      const entry = JSON.parse(line);
      if (Number.isInteger(entry.code)) last = entry;
    } catch { /* ignore console output */ }
  }
  check(result.status === 0 && last?.code === 0, 'Quark ' + args[0] + ' failed: ' + (last?.code ?? 'process error'));
  return last.data;
}

function rows(data) {
  return fs.readFileSync(data.file_path, 'utf8').split(/\r?\n/).filter(Boolean).map(line => JSON.parse(line));
}

function uniqueFolder(items) {
  const matches = items.filter(x => x.filename === folder && String(x.file_type) === '0');
  check(matches.length === 1 && matches[0].fid, 'Cannot identify a unique HongHUD folder');
  return matches[0].fid;
}

function missing(items, files) {
  return files.filter(file => {
    const hits = items.filter(x => x.filename === file.name);
    check(!hits.length || (hits.length === 1 && hits[0].size === file.size), 'Conflict: ' + file.name);
    return !hits.length;
  });
}

function sharedFiles(id, files) {
  const found = [];
  for (let page = 1; page <= 100; page++) {
    const data = cli('share-detail', '--url', share, '--pdir-fid', id, '--size', '50', '--page', String(page));
    found.push(...data.files);
    if (data.files.length < 50 || missing(found, files).length === 0) break;
  }
  return found;
}

async function main() {
  const [dir, version] = process.argv.slice(2);
  const files = verifyFiles(dir, version);
  const publicId = uniqueFolder(cli('share-detail', '--url', share).files);
  const target = uniqueFolder(rows(cli('search', '--keyword', folder, '--search-type', 'dir', '--stdout-only')));
  const browse = fid => rows(cli('browse', '--parent-fid', fid, '--all'));
  const existing = browse(target);
  // The share exposes a raw FID. Both authenticated listings must identify the same items.
  const linked = browse(publicId);
  check(existing.length && existing.length === linked.length &&
    linked.every(a => existing.some(b => a.filename === b.filename && a.size === b.size && a.created_at === b.created_at)),
    'The destination does not match the published folder');
  const pending = missing(existing, files);
  for (const file of pending) {
    const result = cli('upload', path.resolve(dir, file.name), '--parent-fid', target);
    check(result.successCount === 1 && result.totalSize === file.size, 'Upload incomplete');
    console.log('Uploaded', file.name);
  }
  for (let attempt = 0; attempt < 4; attempt++) {
    if (attempt) await new Promise(resolve => setTimeout(resolve, 10000 * attempt));
    if (!missing(sharedFiles(publicId, files), files).length) {
      console.log('Verified both filenames and sizes on the original share:', version, share);
      return;
    }
  }
  throw new Error('Original share does not show both files yet');
}

module.exports = { verifyFiles, missing, uniqueFolder };
if (require.main === module) main().catch(error => {
  console.error(error.message);
  process.exitCode = 1;
});

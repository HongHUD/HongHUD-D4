const fs = require('node:fs');
const { createCipheriv, createDecipheriv, randomBytes } = require('node:crypto');

function seal(key, data) {
  const iv = randomBytes(12);
  const cipher = createCipheriv('aes-256-gcm', key, iv);
  const body = Buffer.concat([cipher.update(data), cipher.final()]);
  return Buffer.concat([iv, cipher.getAuthTag(), body]);
}

function open(key, blob) {
  const decipher = createDecipheriv('aes-256-gcm', key, blob.subarray(0, 12));
  decipher.setAuthTag(blob.subarray(12, 28));
  return Buffer.concat([decipher.update(blob.subarray(28)), decipher.final()]);
}

function main() {
  const [mode, file, snapshot] = process.argv.slice(2);
  const key = Buffer.from(process.env.QUARK_STATE_KEY, 'base64');
  if (mode === 'restore') {
    const blob = fs.existsSync(snapshot) ? fs.readFileSync(snapshot) :
      Buffer.from(process.env.QUARK_BOOTSTRAP, 'base64');
    fs.writeFileSync(file, open(key, blob), { mode: 0o600, flag: 'wx' });
  } else if (mode === 'save') {
    fs.writeFileSync(snapshot, seal(key, fs.readFileSync(file)), { mode: 0o600 });
  } else throw new Error('Bad state operation');
}

module.exports = { seal, open };
if (require.main === module) {
  try { main(); } catch {
    console.error('Unable to authenticate Quark state. Check environment secrets and authorization.');
    process.exitCode = 1;
  }
}

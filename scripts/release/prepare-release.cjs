// Only run in the disposable checkout used for a Windows release build.
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');

function git(...args) {
  return execFileSync('git', args, {encoding:'utf8'});
}

function annotation(version) {
  const format = '%(objectname)%00%(objecttype)%00%(tag)%00%(*objectname)%00%(contents:signature)%00%(contents)';
  const [object, type, name, commit, signature, text, ...extra] =
    git('for-each-ref', '--format=' + format, 'refs/tags/' + version).split('\0');
  if (type !== 'tag' || name !== version || extra.length ||
      commit !== git('rev-parse', 'HEAD').trim()) {
    throw Error('Expected an annotated tag pointing directly to the checked-out commit');
  }
  // Keep the subject and Markdown body, but never include a tag signature.
  const message = text.replace(/\n$/, '');
  if (!message.endsWith(signature)) throw Error('Unexpected tag signature boundary');
  const notes = message.slice(0, message.length - signature.length).replace(/\r\n/g, '\n').trim();
  if (!notes) throw Error('Missing player-facing tag annotation');
  return {object, notes:validateNotes(notes)};
}

function replaceOnce(text, pattern, value) {
  if (text.match(pattern)?.length !== 1) throw Error('Missing or ambiguous version field: ' + pattern);
  return text.replace(pattern, value);
}

function validateVersion(version) {
  // Cargo accepts SemVer. Each numeric Windows version component is a WORD.
  const match = /^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/.exec(version);
  if (typeof version !== 'string' || !match || match[0] !== version || match.slice(1, 4).some(n => Number(n) > 65535) ||
      match[4]?.split('.').some(id => /^0\d+$/.test(id))) {
    throw Error('Expected vMAJOR.MINOR.PATCH with optional SemVer suffix and Windows version fields <= 65535');
  }
  return match;
}

// The same text becomes the release announcement and the website feed.
// Keep local paths, credentials and internal release delimiters out of both.
function validateNotes(text) {
  const notes = text.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n').trim();
  if (!notes || Buffer.byteLength(notes) > 16 * 1024 ||
      /[\0-\x08\x0b\x0c\x0e-\x1f]|<!--|!\[|<\/?[a-z][^>]*>|file:\/|[A-Za-z]:[\\/](?!\/)|\\\\[^\\]+\\|\.local[\\/]|-----BEGIN [A-Z ]*PRIVATE KEY-----|github_pat_|gh[pousr]_[\w]{20,}/i.test(notes)) {
    throw Error('公告含本机路径、凭据、图片、HTML 或长度不合法，请检查后重试');
  }
  // Match the website's section boundary. An empty announcement cannot be
  // repaired after the tag is public without changing the reviewed content.
  const sections = notes.split(/^##[ \t]+English[ \t]*$/im);
  if (sections.length > 2 || sections.some(section => {
    const title = section.trim().split('\n', 1)[0].replace(/\[([^\]]*)\]\([^)]*\)/g, '$1');
    return !/[\p{L}\p{N}]/u.test(title);
  })) {
    throw Error('公告需要可见标题，英文版请放在唯一一行 ## English 之后');
  }
  return notes;
}

function prepare() {
  const {GITHUB_EVENT_NAME:event, GITHUB_REF_NAME:ref, MANUAL_VERSION, GITHUB_OUTPUT} = process.env;
  if (!GITHUB_OUTPUT || !['push','workflow_dispatch'].includes(event)) throw Error('Expected release workflow');
  const version = event === 'push' ? ref : MANUAL_VERSION;
  const match = validateVersion(version);
  try {
    git('merge-base', '--is-ancestor', 'HEAD', 'refs/remotes/origin/main');
  } catch {
    throw Error('Build releases only from commits on main');
  }
  const tag = event === 'push' ? annotation(version) : null;
  const cargo = version.slice(1);
  const numeric = match.slice(1, 4).join(',') + ',0';
  // Match only the package's own entry. Validate all five files before writing.
  const edits = new Map();
  for (const project of ['desktop','overlay']) {
    for (const file of ['Cargo.toml','Cargo.lock']) {
      const path = 'src/' + project + '/' + file;
      const pattern = new RegExp('^(name = "honghud-' + project + '"\\r?\\nversion = ")[^"]+"', 'gm');
      edits.set(path, replaceOnce(fs.readFileSync(path, 'utf8'), pattern, (_, prefix) => prefix + cargo + '"'));
    }
  }
  const resource = 'brand/honghud.rc';
  let rc = fs.readFileSync(resource, 'utf8');
  for (const key of ['FileVersion','ProductVersion']) {
    rc = replaceOnce(rc, new RegExp('^' + key.toUpperCase() + ' [0-9,]+', 'gm'), key.toUpperCase() + ' ' + numeric);
    rc = replaceOnce(rc, new RegExp('VALUE "' + key + '", "[^"]+"', 'g'), 'VALUE "' + key + '", "' + cargo + '"');
  }
  edits.set(resource, rc);
  for (const [path, text] of edits) fs.writeFileSync(path, text);
  if (tag) {
    fs.mkdirSync('dist', {recursive:true});
    fs.writeFileSync('dist/release-notes.md', tag.notes + '\n');
    fs.appendFileSync(GITHUB_OUTPUT, 'tag_object=' + tag.object + '\n');
  }
  fs.appendFileSync(GITHUB_OUTPUT, 'version=' + version + '\nstable=' + (!match[4] && !match[5]) + '\n');
}

module.exports = {validateVersion, validateNotes};
if (require.main === module) prepare();

'use strict';
const {readFileSync, appendFileSync, writeFileSync} = require('node:fs');
const {createHash} = require('node:crypto');
const {execFileSync} = require('node:child_process');
const repo = 'HongHUD/HongHUD-D4';
const owner = 15882434;
const context = 'HongHUD / CLA';
const query = `query($n:Int!) {
  repository(owner:"HongHUD",name:"HongHUD-D4") {
    pullRequest(number:$n) {
      state baseRefName headRefOid author { ... on User { databaseId login } }
      commits(first:100) { totalCount nodes { commit {
        authors(first:10) { totalCount nodes { user { databaseId login } } }
      } } }
    }
  }
}`;

function agreement(raw, number, sha) {
  const version = /^# HongHUD-D4 贡献者许可协议 (v\d+\.\d+)\n/.exec(raw.toString())?.[1];
  if (!version || !Number.isSafeInteger(number) || number < 1 || !/^[a-f0-9]{40}$/.test(sha))
    throw Error('Invalid CLA version, PR or commit');
  const hash = createHash('sha256').update(raw).digest('hex');
  const statement = `我已阅读并同意 HongHUD-D4 CLA ${version}，确认有权授权，允许原作者免费商用、闭源发行、再许可及转让许可。PR #${number} 提交 ${sha} 协议 SHA-256 ${hash}`;
  return {version, hash, number, sha, statement};
}

function complete(connection) {
  if (!connection?.totalCount || connection.nodes.length !== connection.totalCount)
    throw Error('Incomplete authors or commits');
  return connection.nodes;
}

function contributors(pr) {
  const people = new Map();
  function add(user) {
    if (!Number.isSafeInteger(user?.databaseId) || user.databaseId <= 0 ||
        !/^[a-zA-Z0-9_-]+$/.test(user.login || '')) throw Error('Unresolved contributor');
    if (user.databaseId !== owner) people.set(user.databaseId, user.login);
  }
  add(pr.author);
  for (const {commit} of complete(pr.commits))
    for (const {user} of complete(commit.authors)) add(user);
  return people;
}

function verify(people, comments, terms) {
  const missing = new Map(people);
  const signatures = [];
  for (const c of comments) {
    const id = c.user?.id;
    if (!missing.has(id) || c.user.type !== 'User' || c.body?.trim() !== terms.statement ||
        !c.created_at || c.created_at !== c.updated_at || !Number.isSafeInteger(c.id)) continue;
    signatures.push({id, login: people.get(id), signedAt: c.created_at,
      comment: `https://github.com/${repo}/pull/${terms.number}#issuecomment-${c.id}`});
    missing.delete(id);
  }
  return {signatures, missing: [...missing.values()]};
}

async function api(path, data) {
  const url = path === 'graphql' ? path : `repos/${repo}/${path}`;
  const response = await fetch('https://api.github.com/' + url, {
    method: data ? 'POST' : 'GET', redirect: 'error', signal: AbortSignal.timeout(20000),
    headers: {Authorization: 'Bearer ' + process.env.GH_TOKEN, 'Content-Type': 'application/json'},
    body: data ? JSON.stringify(data) : undefined
  });
  if (!response.ok) throw Error('GitHub API ' + response.status);
  const result = await response.json();
  if (result.errors?.length) throw Error('Incomplete GitHub query');
  return result;
}

async function check(n, raw, revision, request = api) {
  if (!Number.isSafeInteger(n) || n < 1 || !/^[a-f0-9]{40}$/.test(revision)) throw Error('Invalid input');
  const current = await request('pulls/' + n);
  if (current.state !== 'open' || current.base.ref !== 'main') return;
  const sha = current.head.sha;
  const status = (state, description) => request('statuses/' + sha, {context, state, description,
    target_url: `https://github.com/${repo}/pull/${n}`});
  await status('pending', '正在核对贡献者和协议版本');
  try {
    const terms = agreement(raw, n, sha);
    const pr = (await request('graphql', {query, variables: {n}})).data.repository.pullRequest;
    if (pr.headRefOid !== sha || pr.baseRefName !== 'main' || pr.state !== 'OPEN') throw Error('PR changed');
    const people = contributors(pr);
    const path = `issues/${n}/comments`;
    const comments = [];
    for (let page = 1; people.size; page++) {
      const batch = await request(path + '?per_page=100&page=' + page);
      comments.push(...batch);
      if (batch.length < 100) break;
    }
    const {missing, signatures} = verify(people, comments, terms);
    const url = `https://github.com/${repo}/blob/${revision}/CLA.md`;
    const evidence = {repo, ...terms, agreement: url, signatures};
    if (people.size) {
      const body = missing.length
        ? `### 需要确认贡献许可\n\n待签署：${missing.join('、')}。请逐人阅读 [CLA ${terms.version}](${url})，同意者用本人账号复制下方整行，新发一条独立评论。不要编辑旧评论或包含代码围栏。提交变更后请重新确认。\n\n\`\`\`text\n${terms.statement}\n\`\`\``
        : `### CLA 确认回执\n\n\`\`\`json\n${JSON.stringify(evidence, null, 2)}\n\`\`\``;
      const last = comments.filter(c => c.user?.login === 'github-actions[bot]' &&
        /^### (需要确认贡献许可|CLA 确认回执)/.test(c.body)).at(-1);
      if (last?.body !== body) await request(path, {body});
    }
    if (process.env.GITHUB_STEP_SUMMARY && request === api) {
      appendFileSync(process.env.GITHUB_STEP_SUMMARY, '~~~json\n' + JSON.stringify(evidence,null,2) + '\n~~~\n');
      if (signatures.length && !missing.length) {
        writeFileSync('cla-receipt.json', JSON.stringify(evidence,null,2) + '\n');
        appendFileSync(process.env.GITHUB_OUTPUT, 'receipt=true\n');
      }
    }
    const latest = await request('pulls/' + n);
    if (latest.head.sha !== sha || latest.state !== 'open' || latest.base.ref !== 'main') throw Error('PR changed');
    await status(missing.length ? 'failure' : 'success', missing.length
      ? '请查看 PR 中的 CLA 签署提示' : people.size ? '已核对所有识别到的外部作者' : '仅项目原作者，无需自我授权');
    return missing.length === 0;
  } catch (error) {
    await status('error', '核验失败，请核对作者账号、提交数量和工作流日志');
    throw error;
  }
}

module.exports = {agreement, contributors, verify, check};
if (require.main === module) {
  check(Number(process.env.PR_NUMBER), readFileSync('CLA.md'),
    execFileSync('git',['rev-parse','HEAD'],{encoding:'utf8'}).trim())
    .then(ok => { if (ok === false) process.exitCode = 1; })
    .catch(error => { console.error(error.message); process.exitCode = 1; });
}

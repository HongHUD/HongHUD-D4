const test = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {agreement, check, verify, contributors} = require('./check.cjs');
const raw = readFileSync(join(__dirname, '../../CLA.md'));
const sha = 'a'.repeat(40), revision = 'b'.repeat(40);
const terms = agreement(raw, 42, sha);
const author = {databaseId:1, login:'contributor'};
const other = {databaseId:2, login:'second'};
const owner = {databaseId:15882434, login:'hongge-ai'};
const connection = nodes => ({nodes,totalCount:nodes.length});
const pull = (a, ...users) => ({author:a, headRefOid:sha, state:'OPEN', baseRefName:'main',
  commits:connection([{commit:{authors:connection(users.map(user=>({user})))}}])});
const sign = id => ({id:100+id, user:{id,type:'User'}, body:terms.statement,
  created_at:'2026-12-15T01:00:00Z', updated_at:'2026-12-15T01:00:00Z'});

test('collect submitter, authors and coauthors once, exempt only original author ID',()=>{
  assert.deepEqual([...contributors(pull(author,author,other,owner))],[[1,'contributor'],[2,'second']]);
  assert.equal(contributors(pull(owner,owner)).size,0);
  assert.equal(contributors(pull(owner,{...author,login:'hongge-ai'})).size,1);
});
test('refuse unlinked users, missing authors and truncated results',()=>{
  for (const pr of [pull({},author),pull(author,null),pull(author)]) assert.throws(()=>contributors(pr));
  const pr = pull(author,other);
  pr.commits.totalCount++;
  assert.throws(()=>contributors(pr));
});
test('no acceptance by proxy, bots, edits, quoted text or stale terms',()=>{
  const p = contributors(pull(author,author));
  for (const c of [sign(2), {...sign(1),user:{id:1,type:'Bot'}}, {...sign(1),updated_at:'later'},
    {...sign(1),body:'> '+terms.statement}, {...sign(1),body:'同意'}])
    assert.deepEqual(verify(p,[c],terms).missing,['contributor']);
  for (const changed of [agreement(raw,43,sha),agreement(raw,42,revision),agreement(Buffer.concat([raw,Buffer.from('x')]),42,sha)])
    assert.deepEqual(verify(p,[sign(1)],changed).missing,['contributor']);
});

function fixture(pr, comments, changed=false) {
  const statuses=[], messages=[];
  let reads=0;
  async function request(path,data) {
    if(path==='pulls/42') return {state:'open',base:{ref:'main'},head:{sha:reads++ && changed ? revision : sha}};
    if(path==='graphql') return {data:{repository:{pullRequest:pr}}};
    if(path==='statuses/'+sha) return statuses.push(data.state);
    if(path==='issues/42/comments') return messages.push(data.body);
    if(path.startsWith('issues/42/comments?')) {
      const page=Number(path.split('=').at(-1));
      return comments.slice(100*(page-1),100*page);
    }
    assert.fail(path);
  }
  return {statuses, messages, run:()=>check(42,raw,revision,request)};
}
test('require every contributor, deduplicate prompts and recheck deletions',async()=>{
  const comments=[sign(1)], f=fixture(pull(author,other),comments);
  assert.equal(await f.run(),false);
  assert.ok(f.messages[0].includes(terms.statement));
  comments.push({user:{login:'github-actions[bot]'},body:f.messages[0]});
  await f.run();
  assert.equal(f.messages.length,1);
  comments.push(sign(2));
  assert.equal(await f.run(),true);
  comments.pop();
  assert.equal(await f.run(),false);
  assert.equal(f.statuses.at(-1),'failure');
});
test('paginate, preserve receipt, and post success to exact head',async()=>{
  const f=fixture(pull(author,other),[...Array(100).fill({}),sign(1),sign(2)]);
  assert.equal(await f.run(),true);
  assert.deepEqual(f.statuses,['pending','success']);
  for(const value of [terms.hash, sha, revision, 'issuecomment-101','issuecomment-102',sign(1).created_at])
    assert.ok(f.messages[0].includes(value));
});
test('head race and unresolved identity never produce a passing status',async()=>{
  for(const f of [fixture(pull(author,author),[sign(1)],true),fixture(pull(author,null),[])]) {
    await assert.rejects(f.run());
    assert.deepEqual(f.statuses,['pending','error']);
  }
});

// 08. node scripts/check-equipment-browse.cjs <affix.jsonl> <truth.json>
// --list <affix.jsonl> prints observations for review, never a reference answer.
// Truth is an array in hover order. Each card is [role, slot, cropX, rowCenters].
// E.g. [{"point":[1945,1015],"cards":[[0,"胸甲",1350,[523,588]],[1,"胸甲",813,[483,519]]]}]
// [] means no new submit. A zero-row read is a card with [] centers. Use hidden:true
// for a blank that must revoke the previous pair. No pointer-implied classification.
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');

const lines = path => readFileSync(path,'utf8').replace(/^\uFEFF/,'').trim().split(/\r?\n/).map(JSON.parse);
const ms = n => Number.isFinite(n) ? +n.toFixed(3) : null;
const close = (a,b,d) => Number.isFinite(a) && Number.isFinite(b) && Math.abs(a-b) <= d;

function extract(events) {
    const groups=[], scans=new Map(), errors=[];
    let g;
    const fail = msg => errors.push('hover '+groups.length+' '+msg);
    for (const e of events) {
        if (e.event === 'hover') {
            if (g) fail('missing hover_end');
            g = {point:e.point,start:e.start_ms,cards:[],submitted:[],hidden:false,rail:[],duration:null};
            groups.push(g);
        } else if (e.event === 'scan') {
            if (!g || scans.has(e.scan)) fail('orphan or duplicate dispatch '+e.scan);
            scans.set(e.scan,{owner:g,dispatch:e});
        } else if (e.event === 'scan_done') {
            const scan=scans.get(e.scan);
            if (!scan || scan.done) {
                fail('orphan or duplicate reply '+e.scan);
                continue;
            }
            scan.done=e;
            if (!e.current_generation && e.changed) fail('applied stale generation '+e.scan);
            if (scan.owner!==g && e.changed) fail('applied previous hover '+e.scan);
        } else if (e.event === 'hidden' && g) {
            if (g.cards.length) fail('vanished after submit');
            g.hidden=true;
        } else if (e.event === 'present') {
            const scan=scans.get(e.scan);
            const reply=scan?.done;
            if (!g || !reply || scan.owner!==g || scan.shown || !reply.changed ||
                !reply.current_generation || reply.result!=='view' || e.card!==reply.card) {
                fail('unverified or duplicate submit '+e.scan);
                continue;
            }
            scan.shown=true;
            if (e.rows!==e.row_centers.length || ![0,1].includes(e.card)) fail('invalid rows/side '+e.scan);
            const [x,y,w,h]=reply.crop;
            if (e.header_x!=null && !(x<=e.header_x && e.header_x<x+w)) fail('header on wrong card '+e.scan);
            if (e.row_centers.some(c=>!(y<=c && c<y+h))) fail('row outside card '+e.scan);
            const sent=scan.dispatch;
            if (!(sent.frame_ms>=0 && sent.frame_ms<=sent.hover_ms && sent.hover_ms<=e.ms)) {
                fail('invalid timing '+e.scan);
            }
            g.cards.push([e.card,e.slot,x,e.row_centers]);
            g.submitted.push({scan:e.scan,side:e.card,ms:ms(e.ms),age:ms(e.ms-sent.frame_ms),
                frame:ms(sent.frame_ms),dispatch:ms(sent.hover_ms),queue:ms(reply.queue_ms),
                ocr:ms(reply.ocr_ms),match:ms(reply.match_ms),draw:ms(e.draw_ms)});
        } else if (e.event === 'hover_end') {
            if (!g) {fail('orphan hover_end'); continue;}
            if (!g.point.every((x,i)=>e.point[i]===x)) fail('changed point');
            if (![0,1].every(i=>g.cards.some(c=>c[0]===i)===e.presented[i])) fail('inconsistent submit flags');
            g.duration=ms(e.ms);
            if (g.submitted.some(v=>v.ms>g.duration)) fail('submit after hover_end');
            // The two vertical rails may change length on an unchanged glove.
            // Report geometry only. Identity still requires an independent label.
            let last;
            for (const f of e.scanner_frames.filter(f=>f.located && f.candidate_since_ms!=null)) {
                const [x,y,w,h]=f.located;
                if (last) {
                    const [l,t,u,v]=last.located;
                    if (close(x,l,45) && close(w,u,45) && Math.max(Math.abs(t-y),Math.abs(t+v-y-h))>=64) {
                        g.rail.push({ms:ms(f.started_ms),from:last.located,to:f.located,
                            sameCandidate:f.candidate_since_ms===last.candidate_since_ms});
                    }
                }
                last=f;
            }
            g=undefined;
        }
    }
    if (g) fail('missing final hover_end');
    let discarded=0;
    for (const [n,s] of scans) {
        if (!s.done) errors.push('missing reply '+n);
        else if (s.done.changed && s.done.result==='view' && !s.shown) errors.push('missing submit '+n);
        else if (!s.done.current_generation) discarded++;
    }
    return {groups,scans:scans.size,discarded,errors};
}

// Only for routes annotated as distinct movements. A temporary scene loss
// must not reset the clock or hide a second submission for the same item.
function movements(data) {
    const groups=[];
    for (const g of data.groups) {
        const last=groups.at(-1);
        if (!last || !last.point.every((x,i)=>x===g.point[i])) {
            groups.push({...g,segments:1});
            continue;
        }
        const gap=g.start-last.start;
        assert(Number.isFinite(gap) && gap>=last.duration-.002,'missing or non-monotonic hover clock');
        assert(!last.cards.length,'lost scene after submission');
        const fromStart=v=>ms(v+gap);
        last.segments++;
        last.duration=fromStart(g.duration);
        last.hidden ||= g.hidden;
        last.cards=g.cards;
        last.rail=last.rail.concat(g.rail.map(r=>({...r,ms:fromStart(r.ms)})));
        last.submitted=g.submitted.map(v=>({...v,ms:fromStart(v.ms),
            frame:fromStart(v.frame),dispatch:fromStart(v.dispatch)}));
    }
    return {...data,groups};
}

function check(data, truth) {
    assert(Array.isArray(truth) && truth.length);
    const errors=[...data.errors], times=[];
    let expected=0, positives=0, negatives=0, rows=0, missed=0, timeouts=0, extras=0;
    if (truth.length!==data.groups.length) errors.push('expected '+truth.length+' hovers, got '+data.groups.length);
    for (const [i,t] of truth.entries()) {
        const g=data.groups[i];
        const fail = msg => errors.push((i+1)+' '+(t.label||'')+' '+msg);
        assert(t.point.length===2 && t.cards.length<=2 && new Set(t.cards.map(c=>c[0])).size===t.cards.length);
        if (!g || !t.point.every((v,j)=>close(g.point[j],v,12))) fail('wrong or missing pointer');
        if (t.hidden && !g?.hidden) fail('missing withdrawal');
        if (t.rail && (!g?.rail.length || g.rail.some(r=>!r.sameCandidate))) fail('missing or reset rail change');
        const seen=new Set();
        for (const [side,slot,x,ys] of t.cards) {
            assert([0,1].includes(side) && typeof slot==='string' && Number.isFinite(x) && Array.isArray(ys));
            expected++;
            if (ys.length) positives++; else negatives++;
            const j=g?.cards.findIndex(c=>c[0]===side)??-1;
            const card=g?.cards[j], v=g?.submitted[j];
            if (card) seen.add(j);
            const timely=v?.ms>0 && v.ms<=1200;
            if (!timely) {fail('missing or late side '+side); timeouts++;}
            if (!card || card[1]!==slot || !close(x,card[2],50)) {
                fail('missing or wrong card '+side);
                missed+=ys.length;
                extras+=card?.[3].length??0;
                continue;
            }
            const left=card[3].slice().sort((a,b)=>a-b);
            let matched=0;
            for (const y of ys.slice().sort((a,b)=>a-b)) {
                const k=left.findIndex(actual=>close(y,actual,8));
                if (k>=0) {matched++; left.splice(k,1);}
            }
            missed+=ys.length-matched;
            rows+=matched;
            extras+=left.length;
            if (matched!==ys.length || left.length) fail('wrong rows on side '+side);
            else if (timely && ys.length) times.push(v.ms);
        }
        for (const [j,card] of (g?.cards??[]).entries()) if (!seen.has(j)) {
            fail('unexpected submit '+g.submitted[j].scan);
            extras+=card[3].length;
        }
    }
    times.sort((a,b)=>a-b);
    const rank=p=>times[Math.ceil(p*times.length)-1]??null;
    return {expected,positives,negatives,ready:times.length,rows,missed,extras,timeouts,
        p50:rank(.5),p95:rank(.95),over300:times.filter(v=>v>300).length,errors};
}

if (require.main===module) {
    const [input,reference]=process.argv.slice(2);
    const listing=input==='--list';
    const data=extract(lines(listing?reference:input));
    if (!listing) {
        const result=check(data,JSON.parse(readFileSync(reference,'utf8').replace(/^\uFEFF/,'')));
        data.result=result;
        if (result.errors.length) process.exitCode=1;
    }
    console.log(JSON.stringify(data,null,2));
}
module.exports={extract,check,movements};

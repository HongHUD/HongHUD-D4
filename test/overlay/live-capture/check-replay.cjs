// Read-only companion to check.cjs. The captured output is a comparison,
// never a label for the player's input, a correct slot or a presented frame.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const count = x => Number.isSafeInteger(x) && x >= 0;
const flag = x => typeof x === 'boolean';
const pair = (values, test) => Array.isArray(values) && values.length === 2 && values.every(test);
const masked = input => input === 'Xbox' || input === 'Uncertain';
const counters = ['cell_switches', 'reuse_sent', 'reuse_rejected', 'reuse_applied',
  'expired_replies', 'applied_replies', 'rejected_replies'];

function diagnostics(row, previous, at) {
  const { choice, generations, scans, cache } = row;
  assert(['Xbox', 'Uncertain', 'KeyboardMouse', 'Outside'].includes(row.input), 'Invalid input' + at);
  assert(choice === null || (choice && pair(choice.rails, flag) && flag(choice.lone_worn) &&
    (choice.secondary === null || flag(choice.secondary))), 'Invalid slot choice' + at);
  if (choice) {
    const [main, off] = choice.rails;
    if (row.input === 'Uncertain' || (main && off) || (choice.lone_worn && !main && !off)) {
      assert.equal(choice.secondary, null, 'Ambiguous slot selected' + at);
    } else if (Object.hasOwn(choice,'comparison')) {
      const proof = choice.comparison;
      const focus = main !== off ? off : null;
      const key = row.input === 'Xbox' ? row.compare_y : row.alt;
      let expected;
      if (choice.lone_worn) {
        assert.equal(proof,null,'Unexpected comparison during direct inspection' + at);
        expected = focus;
      } else if (proof === 'conflict') expected = null;
      else if (proof === 'unknown') expected = focus;
      else if (proof === null) expected = focus ?? key ?? null;
      else {
        assert(flag(proof.slot),'Invalid visual slot evidence' + at);
        expected = focus !== null && focus !== proof.slot ? null : proof.slot;
      }
      assert.equal(choice.secondary,expected,'Comparison disagrees with visible item' + at);
    } else if (row.input === 'Xbox') {
      assert.equal(choice.secondary, off, 'Controller slot disagrees with historical logic' + at);
    } else if (flag(row.alt)) {
      const initial = choice.lone_worn && off;
      assert.equal(choice.secondary, initial !== row.alt, 'Slot disagrees with recorded Alt' + at);
    }
    if (choice.secondary === null && row.published) {
      assert(row.published.every(v=>v===null),'Stale marks for unknown slot' + at);
    }
  }
  assert(pair(generations, count) && generations.every((n, i) => n >= (previous?.generations[i] ?? 0)),
    'Invalid card generations' + at);
  assert(count(scans) && scans >= (previous?.scans ?? 0) && (row.fresh || scans === previous?.scans),
    'Invalid scan count or new scan on a poll' + at);
  assert(cache && counters.every(k => count(cache[k]) && cache[k] >= (previous?.cache[k] ?? 0)),
    'Invalid scanner counters' + at);
  assert(cache.reuse_applied + cache.reuse_rejected <= cache.reuse_sent && cache.reuse_sent <= scans &&
    cache.reuse_applied <= cache.applied_replies && cache.reuse_rejected <= cache.rejected_replies &&
    cache.applied_replies + cache.expired_replies + cache.rejected_replies <= scans,
    'Inconsistent scanner counters' + at);
}

// A legacy run has none of the new diagnostics. Do not promote a partial
// recording to a valid run or fill in an Alt value from a selected target.
function recording() {
  let previous;
  return e => {
    const at = ' at ' + e.start + ' us';
    const keys = ['probe', 'alt', 'choice', 'generations', 'cache'];
    const current = keys.some(k => Object.hasOwn(e, k));
    assert(!previous || current === Object.hasOwn(previous, 'probe'), 'Mixed recording formats' + at);
    assert(flag(e.fresh) && flag(e.sampled) && (!e.fresh || e.sampled) &&
      count(e.start) && e.start >= (previous?.end ?? 0), 'Invalid recording tick' + at);
    if (current) {
      const p = e.probe;
      assert(keys.every(k => Object.hasOwn(e, k)) && p && count(p.seq) && p.seq > 0 &&
        (previous ? p.seq === previous.probe.seq + 1 : e.fresh), 'Missing probe tick' + at);
      assert(['equipment', 'global', 'talisman', 'skip'].includes(p.task) &&
        e.global === (p.task === 'global') && [p.revoked, p.details_before, p.requested, p.details].every(flag) &&
        (!p.requested || (p.details_before && e.sampled)), 'Invalid slot request' + at);
      const active = p.task === 'equipment' || p.task === 'global';
      assert((active && !masked(e.input)) ? flag(e.alt) : e.alt === null, 'Unexpected Alt state' + at);
      assert(e.compare_y == null || (active && e.input === 'Xbox' && flag(e.compare_y)), 'Unexpected controller comparison' + at);
      assert(active || e.choice === null, 'Slot choice without a reader' + at);
      assert(pair(e.pointer, Number.isSafeInteger), 'Invalid pointer' + at);
      assert.deepEqual(e.effective, masked(e.input) ? [-1, -1] : e.pointer, 'Unmasked pointer' + at);
      assert(pair(e.views, v => v === null || (v && (p.task === 'talisman' || count(v.index)))) &&
        (!e.views.some(Boolean) || (e.show && e.guidance && !p.revoked && p.task !== 'skip')),
        'Invalid or stale recorded view' + at);
      assert(!e.views.every(Boolean) || e.views[0].index === e.views[1].index, 'Different card targets' + at);
      assert(!p.details || (active && e.views[0]), 'Details without a current card' + at);
      assert(p.panel === null || (p.details && e.submitted?.[0] === true && Array.isArray(p.panel) &&
        p.panel.length === 4 && p.panel.every(count) && p.panel[2] > 0 && p.panel[3] > 0 &&
        p.panel[0] + p.panel[2] <= e.size[0] && p.panel[1] + p.panel[3] <= e.size[1]),
        'Invalid submitted detail bounds' + at);
      diagnostics(e, previous, at);
    }
    previous = e;
  };
}

function rows(file, allowEmpty) {
  const text = fs.readFileSync(file, 'utf8');
  if (allowEmpty && !text) return [];
  assert(text.endsWith('\n'), 'Empty or unfinished replay: ' + file);
  return text.trimEnd().split(/\r?\n/).map(line => JSON.parse(line));
}

// A missing reading on either side is not a different valid target.
function totals() {
  const side = () => ({ neither: 0, recordedOnly: 0, replayOnly: 0, same: 0, different: 0 });
  return { count: 0, skipOrRevoke: 0, skipOnFirstFrame: 0, skipAfterCard: 0,
    focus: side(), equipped: side(), unknownKeyboardAlt: 0,
    recordedSubmissions: 0, requested: 0, accepted: 0 };
}

function checkReplay(retained, framesFile, pollsFile) {
  const fresh = rows(framesFile, false).values();
  const polls = rows(pollsFile, true).values();
  const report = { fresh: totals(), polls: totals(), segments: [], cache: {}, differentTargets: [], viewClears: [],
    targetChanges: [], recordedDiagnostics: Boolean(retained[0]?.event.probe), switchesWithPriorCard: 0 };
  // On a sampled poll the recorder may have asked for a slot but received
  // no texture. Only fresh frames can be compared with the offline probe.
  report.fresh.requestDifferences = report.recordedDiagnostics ? 0 : null;
  // A changed decision and a missing decision are different observations.
  report.recordedDetails = report.recordedDiagnostics ? { open: 0, submittedPanels: 0 } : null;
  report.slotComparisons = report.recordedDiagnostics ? { same: 0, different: 0, oneSided: 0 } : null;
  let previous, segment;
  for (const { event: e, ordinal, first } of retained) {
    const at = ' at frame ' + ordinal + ', ' + e.start + ' us';
    const r = (e.fresh ? fresh : polls).next().value;
    assert(r && r.ordinal === ordinal && r.segment_start === first && r.fresh === e.fresh &&
      r.start_us === e.start && r.file === (e.file ?? null), 'Missing or reordered replay event' + at);
    assert(pair(e.views, v => v === null || count(v.index)), 'Expected equipment targets' + at);
    assert.deepEqual(r.recorded, e.views.map(v => v?.index ?? null), 'Wrong recorded targets' + at);
    assert.deepEqual(r.submitted, e.submitted, 'Wrong recorded submission' + at);
    assert.deepEqual(r.recorder ?? null, e.probe ?? null, 'Wrong recording evidence' + at);
    assert.equal(r.alt, e.alt ?? null, 'Wrong recorded Alt' + at);
    assert.equal(r.compare_y ?? null, e.compare_y ?? null, 'Wrong recorded Y' + at);
    assert.deepEqual(r.pointer, masked(r.input) ? [-1, -1] : e.pointer, 'Wrong replay pointer' + at);
    if (first !== segment?.first) {
      assert(e.fresh && ordinal === first, 'Segment must start on a fresh frame' + at);
      segment = { first, fresh: 0, polls: 0, skipOrRevoke: 0 };
      report.segments.push(segment);
      previous = null;
    }
    diagnostics(r, previous, at);
    assert([r.skipped, r.revoked, r.requested, r.accepted, r.show, r.guidance].every(flag) &&
      (!r.requested || (e.fresh && e.probe?.details_before !== false)) && (!r.accepted || r.requested),
      'Invalid replay request' + at);
    assert(pair(r.published, x => x === null || count(x)) &&
      (r.published.includes(null) || r.published[0] === r.published[1]) &&
      (r.published.every(x => x === null) || (r.show && r.guidance)), 'Invalid replay publication' + at);
    const group = e.fresh ? 'fresh' : 'polls';
    const stats = report[group];
    segment[group]++;
    stats.count++;
    if (r.skipped || r.revoked) {
      assert(!r.same_focus, 'Stale comparison focus after skip or revocation' + at);
      segment.skipOrRevoke++;
      stats.skipOrRevoke++;
      // A cold scanner on a retained fragment has no old view to withdraw.
      if (ordinal === first) stats.skipOnFirstFrame++;
      if (previous?.published.some(count)) stats.skipAfterCard++;
      assert(!r.accepted && r.index === null && r.published.every(x => x === null) &&
        r.equipment_state !== 'affixes', 'Stale card after skip or revocation' + at);
      if (r.skipped) assert(r.scans === (previous?.scans ?? 0) && pair(r.bounds, b => b === null),
        'Stale bounds or new scan while skipped' + at);
    }
    if (r.choice && !masked(r.input) && r.alt === null) stats.unknownKeyboardAlt++;
    if (r.submitted?.[0]) stats.recordedSubmissions++;
    if (r.requested) stats.requested++;
    if (r.accepted) stats.accepted++;
    if (e.probe) {
      if (e.fresh && e.probe.requested !== r.requested) stats.requestDifferences++;
      if (e.probe.details) report.recordedDetails.open++;
      if (e.probe.panel) report.recordedDetails.submittedPanels++;
      if (e.choice && r.choice) {
        const same = e.input === r.input && e.choice.lone_worn === r.choice.lone_worn &&
          e.choice.rails.every((v, i) => v === r.choice.rails[i]) && e.choice.secondary === r.choice.secondary;
        report.slotComparisons[same ? 'same' : 'different']++;
      } else if (e.choice || r.choice) report.slotComparisons.oneSided++;
    }
    if (previous && previous.published.some(x => x !== null) && r.cache.cell_switches > previous.cache.cell_switches) {
      report.switchesWithPriorCard++;
      assert(r.published.every(x => x === null), 'Stale card after cell change' + at);
    }
    for (const k of counters) {
      report.cache[k] = (report.cache[k] ?? 0) + r.cache[k] - (previous?.cache[k] ?? 0);
    }
    let different = false;
    for (const [i, side] of [stats.focus, stats.equipped].entries()) {
      const a = r.recorded[i], b = r.published[i];
      if (a === null && b === null) side.neither++;
      else if (a === null) side.replayOnly++;
      else if (b === null) side.recordedOnly++;
      else if (a === b) side.same++;
      else { side.different++; different = true; }
    }
    if (different) report.differentTargets.push({ first, ordinal, fresh: e.fresh, start: e.start,
      input: r.input, alt: r.alt, recorded: r.recorded, published: r.published, submitted: r.submitted });
    // Adjacent observations only. Never carry a target across an absent
    // reading, an omitted capture or the beginning of another segment.
    for (const key of ['recorded', 'published']) {
      const from = previous?.[key][0], to = r[key][0];
      if (previous?.[key].some(count) && !r[key].some(count)) report.viewClears.push({
        first, ordinal, fresh: e.fresh, start: e.start, source: key, previous: previous[key],
        recordedSubmission: r.submitted
      });
      if (count(from) && count(to) && from !== to) report.targetChanges.push({
        first, ordinal, fresh: e.fresh, start: e.start, source: key, from, to, alt: r.alt,
        recordedSubmission: r.submitted
      });
    }
    previous = r;
  }
  assert(fresh.next().done && polls.next().done, 'Unreferenced replay events');
  return report;
}

module.exports = { recording, checkReplay };

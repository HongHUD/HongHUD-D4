'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const {checkGuideFields} = require('./replay-fields.cjs');

// Schema checks only. No frame, game state, or expected detection is generated.
test('only the historical comparison copy may omit retired identity keys', () => {
  for (const [group, keys] of [
    [null, ['identity', 'hero', 'vote', 'board_start', 'skill_profile']],
    ['input_tabs', ['class_tab', 'selected_mechanic']],
    ['sequence', ['identity', 'hero', 'suspended']],
    ['class_options', ['owner']],
  ]) {
    const wrap = fields => group ? {[group]: fields} : fields;
    for (const key of keys) {
      const previous = wrap({preserve: true, [key]: null});
      const current = wrap({preserve: true});
      assert.throws(() => checkGuideFields(previous), /retired field/);
      checkGuideFields(current, previous);
      assert.deepEqual(previous, wrap({preserve: true}));
      assert.deepEqual(current, previous);
    }
  }
});

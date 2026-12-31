'use strict';
const assert = require('node:assert/strict');

// Only the comparison copy of an older replay may lose fields. Reject
// retired keys in fresh output even when their value is null.
function checkGuideFields(current, reference) {
  for (const [next, old, keys] of [
    [current, reference, ['identity', 'vote', 'skill_profile', 'hero', 'board_start']],
    [current.input_tabs, reference?.input_tabs, ['class_tab', 'selected_mechanic']],
    [current.sequence, reference?.sequence, ['identity', 'hero', 'suspended']],
    [current.class_options, reference?.class_options, ['owner']],
  ]) {
    for (const key of keys) {
      if (next != null) assert(!Object.hasOwn(next, key), current.id + ' has retired field ' + key);
      if (old != null) delete old[key];
    }
  }
}

module.exports = {checkGuideFields};

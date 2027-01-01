-- UTC totals only. Apply to a dedicated D1 database before enabling a receiver.
CREATE TABLE IF NOT EXISTS daily (
  day TEXT NOT NULL, version TEXT NOT NULL, channel TEXT NOT NULL,
  batches INTEGER NOT NULL, sessions INTEGER NOT NULL,
  overlay_error INTEGER NOT NULL, update_ok INTEGER NOT NULL, update_failed INTEGER NOT NULL,
  d2core_ok INTEGER NOT NULL, d2core_failed INTEGER NOT NULL,
  maxroll_ok INTEGER NOT NULL, maxroll_failed INTEGER NOT NULL,
  d4builds_ok INTEGER NOT NULL, d4builds_failed INTEGER NOT NULL,
  mobalytics_ok INTEGER NOT NULL, mobalytics_failed INTEGER NOT NULL,
  infinity_ok INTEGER NOT NULL, infinity_failed INTEGER NOT NULL,
  fresh INTEGER NOT NULL, unchanged INTEGER NOT NULL, invalid INTEGER NOT NULL,
  capture_error INTEGER NOT NULL, ocr_fast INTEGER NOT NULL, ocr_medium INTEGER NOT NULL,
  ocr_slow INTEGER NOT NULL, ocr_error INTEGER NOT NULL,
  PRIMARY KEY(day, version, channel)
) WITHOUT ROWID;

CREATE TRIGGER IF NOT EXISTS expire_daily AFTER INSERT ON daily
BEGIN
  DELETE FROM daily WHERE day < date('now','-29 days');
END;

CREATE VIEW IF NOT EXISTS report AS
SELECT *, ocr_fast + ocr_medium + ocr_slow AS ocr_completed,
       d2core_ok + maxroll_ok + d4builds_ok + mobalytics_ok + infinity_ok AS import_ok,
       d2core_failed + maxroll_failed + d4builds_failed + mobalytics_failed + infinity_failed AS import_failed
FROM daily WHERE day >= date('now','-29 days');

-- Version 2 is independent of the original 30-day report. There are NO
-- installation IDs, user records, batch IDs, event times, or arbitrary dimensions.
-- 60 completed UTC days plus the current day allow 30 mature D30 cohorts.
CREATE TABLE IF NOT EXISTS operations_daily (
  day TEXT NOT NULL, version TEXT NOT NULL, channel TEXT NOT NULL,
  batches INTEGER NOT NULL CHECK (batches > 0),
  counts TEXT NOT NULL CHECK (json_valid(counts) AND json_type(counts) = 'object'),
  PRIMARY KEY(day,version,channel)
) WITHOUT ROWID;

CREATE TRIGGER IF NOT EXISTS expire_operations AFTER INSERT ON operations_daily
BEGIN
  DELETE FROM operations_daily WHERE day < date('now','-60 days');
END;

CREATE VIEW IF NOT EXISTS operations_report AS
SELECT day,version,channel,batches,counts FROM operations_daily
WHERE day BETWEEN date('now','-60 days') AND date('now');

//! Local daily contribution ledger, excluded from profile backups. No user or
//! device identifier is sent. A closed session is a reporting interval, not play time.
use super::{Counts, Deserialize, Path, PathBuf, Serialize};
use std::{fs, io};

pub(super) fn today() -> u64 {
    crate::diagnostics_settings::unix_ms() / 86_400_000
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Days {
    epoch: u64,
    first: u64,
    last: u64,
    confirmed: bool,
    first_confirmed: bool,
    open: bool,
}

#[derive(Default)]
pub(super) struct Activity {
    file: PathBuf,
    saved: Days,
    broken: bool,
    previous: Option<Days>,
}

impl Activity {
    pub(super) fn start(settings: &Path, epoch: u64, counts: &mut Counts) -> Self {
        let file = settings.with_file_name("quality-activity.json");
        let saved = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice::<Days>(&bytes).ok(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(Days::default()),
            Err(_) => None,
        };
        let Some(mut saved) = saved else {
            return Self {
                file,
                broken: true,
                ..Self::default()
            };
        };
        if saved.epoch != epoch {
            saved = Days {
                epoch,
                ..Days::default()
            };
        } else {
            counts.add("previous_session", 1);
            if saved.open {
                counts.add("previous_unclean", 1);
            }
        }
        saved.open = true;
        let mut journal = Self {
            file,
            saved,
            broken: false,
            previous: None,
        };
        journal.broken = journal.save().is_err();
        journal
    }

    fn save(&self) -> io::Result<()> {
        crate::atomic(&self.file, &serde_json::to_value(self.saved)?)
    }

    pub(super) fn clear(settings: &Path) {
        // Both files are reserved for this profile, outside settings and update backups.
        let _ = fs::remove_file(settings.with_file_name("quality-activity.json"));
        let _ = fs::remove_file(settings.with_file_name("quality-activity.pending"));
    }

    // Reserve before transport. Never replay an ambiguous POST. Failed reports
    // can undercount reach; a missing acknowledgement is visible on the next day.
    pub(super) fn reserve(&mut self, day: u64, counts: &mut Counts) -> bool {
        let previous = self.saved;
        if self.broken
            || day < 19_000
            || day < previous.last
            || previous.first > previous.last
            || (previous.first == 0) != (previous.last == 0)
        {
            counts.add("activity_suppressed", 1);
            return false;
        }
        if day == previous.last {
            return false;
        }
        if previous.first == 0 {
            self.saved.first = day;
        }
        self.saved.last = day;
        self.saved.confirmed = false;
        if self.save().is_err() {
            self.saved = previous;
            counts.add("activity_suppressed", 1);
            return false;
        }
        self.previous = Some(previous);
        counts.add("active", 1);
        if previous.first == 0 {
            counts.add("first_seen", 1);
        } else {
            if !previous.confirmed {
                counts.add("activity_unconfirmed", 1);
            }
            let gap = day - previous.last;
            if gap <= 30 {
                counts.add(&format!("gap_{gap}"), 1);
            } else {
                counts.add("gap_older", 1);
            }
            if !previous.first_confirmed {
                return true;
            }
            match day - previous.first {
                1 => counts.add("return_d1", 1),
                7 => counts.add("return_d7", 1),
                30 => counts.add("return_d30", 1),
                _ => (),
            }
        }
        true
    }

    pub(super) fn confirm(&mut self, day: u64) {
        if self.broken || self.saved.last != day || self.saved.confirmed {
            return;
        }
        self.saved.confirmed = true;
        if day == self.saved.first {
            self.saved.first_confirmed = true;
        }
        self.previous = None;
        let _ = self.save();
    }

    /// Only a known rejection (or no worker at all) can release the reservation.
    /// Never retry a lost response whose write may already have committed.
    pub(super) fn rejected(&mut self, day: u64) {
        if self.broken || self.saved.last != day {
            return;
        }
        if let Some(previous) = self.previous.take() {
            self.saved = previous;
            self.broken = self.save().is_err();
        }
    }

    pub(super) fn close(&mut self) {
        if self.broken || self.saved.epoch == 0 {
            return;
        }
        self.saved.open = false;
        let _ = self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection_tests::TestHome;

    #[test]
    fn profile_days_survive_restart_without_identifiers_in_the_wire_counts() {
        let home = TestHome::new();
        let path = home.0.join("settings.json");
        let mut row = Counts::default();
        let mut state = Activity::start(&path, 17, &mut row);
        let day = 21_000;
        assert!(state.reserve(day, &mut row));
        assert_eq!(row.0.len(), 2);
        assert_eq!(row.0["first_seen"], 1);
        state.confirm(day);
        state.close();
        let mut same = Counts::default();
        let mut state = Activity::start(&path, 17, &mut same);
        assert!(!state.reserve(day, &mut same));
        assert_eq!(same.0.len(), 1);
        assert_eq!(same.0["previous_session"], 1);
        for (age, gap, key) in [
            (1, 1, "return_d1"),
            (7, 6, "return_d7"),
            (30, 23, "return_d30"),
        ] {
            let mut counts = Counts::default();
            assert!(state.reserve(day + age, &mut counts));
            assert_eq!(counts.0[key], 1);
            assert_eq!(counts.0[format!("gap_{gap}").as_str()], 1);
            assert_eq!(counts.0.contains_key("activity_unconfirmed"), age != 1);
        }
        let mut old = Counts::default();
        assert!(!state.reserve(day + 28, &mut old));
        assert_eq!(old.0["activity_suppressed"], 1);
        let mut restart = Counts::default();
        let mut state = Activity::start(&path, 17, &mut restart);
        assert_eq!(restart.0["previous_unclean"], 1);
        assert!(state.reserve(day + 61, &mut restart));
        assert_eq!(restart.0["gap_older"], 1);
        let mut cleared = Counts::default();
        let mut state = Activity::start(&path, 19, &mut cleared);
        assert!(state.reserve(day + 62, &mut cleared));
        assert_eq!(cleared.0.len(), 2);
        assert_eq!(cleared.0["first_seen"], 1);
        Activity::clear(&path);
        assert!(!state.file.exists());
    }

    #[test]
    fn rejected_reservations_are_released_but_ambiguous_first_days_never_create_orphan_returns() {
        let home = TestHome::new();
        let path = home.0.join("settings.json");
        let mut counts = Counts::default();
        let mut state = Activity::start(&path, 9, &mut counts);
        assert!(state.reserve(21_000, &mut counts));
        state.rejected(21_000);
        let mut retry = Counts::default();
        assert!(state.reserve(21_000, &mut retry));
        assert_eq!(retry.0["first_seen"], 1);
        state.close();
        // Lost acknowledgement. A later day is active, but not a verified cohort return.
        let mut after = Activity::start(&path, 9, &mut Counts::default());
        assert!(!after.reserve(21_000, &mut Counts::default()));
        let mut day = Counts::default();
        assert!(after.reserve(21_001, &mut day));
        assert_eq!(day.0["activity_unconfirmed"], 1);
        assert!(!day.0.contains_key("return_d1"));
        Activity::clear(&path);
    }

    #[test]
    fn invalid_or_unwritable_ledger_suppresses_only_the_active_contribution() {
        let home = TestHome::new();
        let file = home.0.join("quality-activity.json");
        fs::write(&file, b"invalid").unwrap();
        let mut counts = Counts::default();
        let mut ledger = Activity::start(&home.0.join("settings.json"), 7, &mut counts);
        assert!(!ledger.reserve(21_000, &mut counts));
        ledger.close();
        assert_eq!(fs::read(&file).unwrap(), b"invalid");
        assert!(!counts.0.contains_key("active"));
        assert_eq!(counts.0["activity_suppressed"], 1);
        fs::remove_file(file).unwrap();
    }
}

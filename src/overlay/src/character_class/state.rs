//! Character identity is independent of the selected guide and the current page.
//! Only distinct, usable WGC frames can provide a second reading.
use super::CharacterClass;
use std::time::{Duration, Instant};

pub(super) const INTERVAL: Duration = Duration::from_millis(100);
const VOTE_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Evidence {
    Missing,
    Conflict,
    /// A complete weapon layout, stable class-only page, or independently solved skill tree.
    Unique(CharacterClass),
    Icon(CharacterClass),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sample {
    hero: CharacterClass,
    at: Instant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Unknown,
    Candidate(Sample),
    Locked(CharacterClass),
    /// We may have missed character selection while no usable frame arrived.
    Rechecking(CharacterClass, Option<Sample>),
    /// Retain the previous identity for diagnostics only. Never authorize it.
    Disputed(Option<CharacterClass>, Option<Sample>),
}

impl State {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Candidate(_) => "candidate",
            Self::Locked(_) => "locked",
            Self::Rechecking(..) => "rechecking",
            Self::Disputed(..) => "disputed",
        }
    }

    pub(super) fn candidate(self) -> Option<CharacterClass> {
        self.pending().map(|v| v.hero)
    }

    pub(super) fn trusted(self) -> Option<CharacterClass> {
        match self {
            Self::Locked(c) => Some(c),
            _ => None,
        }
    }

    // A board can revoke an existing lock, never supply the first vote for
    // another class, even if the very next observation is on a different page.
    pub(super) fn board_veto(self, evidence: Evidence) -> Evidence {
        match evidence {
            Evidence::Icon(c) | Evidence::Unique(c) if self.trusted() != Some(c) => {
                Evidence::Conflict
            }
            _ => evidence,
        }
    }

    pub(super) fn remembered(self) -> Option<CharacterClass> {
        match self {
            Self::Rechecking(last, _) => Some(last),
            Self::Disputed(last, _) => last,
            _ => self.trusted(),
        }
    }

    fn pending(self) -> Option<Sample> {
        match self {
            Self::Candidate(v) => Some(v),
            Self::Rechecking(_, v) | Self::Disputed(_, v) => v,
            _ => None,
        }
    }

    pub(super) fn confirmation_due(self) -> Option<Instant> {
        self.pending().map(|v| v.at + INTERVAL)
    }

    pub(super) fn interrupt(&mut self) {
        self.clear_vote();
        if let Some(last) = self.trusted() {
            *self = Self::Rechecking(last, None);
        }
    }

    fn clear_vote(&mut self) {
        *self = match *self {
            Self::Candidate(_) => Self::Unknown,
            Self::Rechecking(c, _) => Self::Rechecking(c, None),
            Self::Disputed(last, _) => Self::Disputed(last, None),
            other => other,
        };
    }

    pub(super) fn expire(&mut self, now: Instant) {
        if self
            .pending()
            .is_some_and(|v| now.saturating_duration_since(v.at) > VOTE_WINDOW)
        {
            self.clear_vote();
        }
    }

    pub(super) fn observe(&mut self, evidence: Evidence, now: Instant) {
        self.expire(now);
        let hero = match evidence {
            Evidence::Missing => return,
            Evidence::Conflict => {
                *self = Self::Disputed(self.remembered(), None);
                return;
            }
            Evidence::Unique(hero) => {
                *self = Self::Locked(hero);
                return;
            }
            Evidence::Icon(hero) => hero,
        };
        if self.trusted() == Some(hero) {
            self.clear_vote();
            return;
        }
        if let Some(v) = self.pending().filter(|v| v.hero == hero) {
            // A newly opened panel can force a probe inside the voting interval.
            // It must neither count twice nor postpone the original deadline.
            if now.saturating_duration_since(v.at) >= INTERVAL {
                *self = Self::Locked(hero);
            }
            return;
        }
        let vote = Sample { hero, at: now };
        *self = match *self {
            Self::Unknown | Self::Candidate(_) => Self::Candidate(vote),
            Self::Rechecking(old, _) if old == hero => Self::Rechecking(old, Some(vote)),
            _ => Self::Disputed(self.remembered(), Some(vote)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ClassTracker, Vote};
    use super::*;
    use CharacterClass::*;
    use Evidence::*;

    #[test]
    fn a_board_veto_cannot_help_confirm_a_class_after_leaving_the_board() {
        let now = Instant::now();
        for old in CharacterClass::ALL {
            for new in CharacterClass::ALL.into_iter().filter(|&c| c != old) {
                for input in [Icon(new), Unique(new), Conflict] {
                    let mut state = State::Locked(old);
                    state.observe(state.board_veto(input), now);
                    assert_eq!(state, State::Disputed(Some(old), None));
                    state.observe(Icon(new), now + INTERVAL);
                    assert_eq!(state.trusted(), None);
                    state.observe(Icon(new), now + INTERVAL * 2);
                    assert_eq!(state.trusted(), Some(new));
                }
            }
        }
    }

    #[test]
    fn gpu_veto_precedes_timer_and_change_checks() {
        let disputed = ClassTracker {
            state: State::Disputed(None, None),
            conflicting_frame: true,
            ..Default::default()
        };
        assert!(disputed.needs_review(Some(Vote::NoIcon)));
        assert!(disputed.suspended());
        for owner in CharacterClass::ALL {
            let mut tracker = ClassTracker {
                state: State::Locked(owner),
                ..Default::default()
            };
            for state in [
                tracker.state,
                State::Candidate(Sample {
                    hero: owner,
                    at: Instant::now(),
                }),
            ] {
                tracker.state = state;
                assert!(tracker.needs_review(Some(Vote::Conflict)));
                assert!(!tracker.needs_review(None));
                assert!(!tracker.needs_review(Some(Vote::NoIcon)));
                for hero in CharacterClass::ALL {
                    assert_eq!(tracker.needs_review(Some(Vote::Skill(hero))), owner != hero);
                }
            }
        }
    }

    #[test]
    fn only_one_complete_weapon_layout_can_vote() {
        use super::super::ClassFrame;
        assert_eq!(ClassFrame::unique_weapons(false, false), None);
        assert_eq!(ClassFrame::unique_weapons(true, false), Some(Barbarian));
        assert_eq!(ClassFrame::unique_weapons(false, true), Some(Rogue));
        assert_eq!(ClassFrame::unique_weapons(true, true), None);
    }

    #[test]
    fn every_reachable_state_respects_interruptions_and_vote_timing() {
        use State::*;
        let t = Instant::now();
        let mut states = vec![Unknown];
        let inputs = [Missing, Conflict]
            .into_iter()
            .chain(
                CharacterClass::ALL
                    .into_iter()
                    .flat_map(|c| [Unique(c), Icon(c)]),
            )
            .collect::<Vec<_>>();
        let mut index = 0;
        while index < states.len() {
            let before = states[index];
            index += 1;
            let mut visit = |mut state| {
                // There is at most one timestamp. Only its age at the next
                // event matters, so normalize it before comparing states.
                match &mut state {
                    Candidate(v) | Rechecking(_, Some(v)) | Disputed(_, Some(v)) => v.at = t,
                    _ => {}
                }
                if !states.contains(&state) {
                    states.push(state);
                }
            };
            let mut interrupted = before;
            interrupted.interrupt();
            assert_eq!(interrupted.trusted(), None);
            assert_eq!(interrupted.pending(), None);
            assert_eq!(interrupted.remembered(), before.remembered());
            visit(interrupted);
            for ms in [99, 100, 1000, 1001] {
                for &event in &inputs {
                    let mut after = before;
                    after.observe(event, t + Duration::from_millis(ms));
                    match event {
                        Missing => assert_eq!(after.trusted(), before.trusted()),
                        Conflict => assert_eq!(after, Disputed(before.remembered(), None)),
                        Unique(c) => assert_eq!(after, Locked(c)),
                        Icon(c) => {
                            let duplicate = before.pending().is_some_and(|v| v.hero == c)
                                && (100..=1000).contains(&ms);
                            if duplicate {
                                assert_eq!(after, Locked(c));
                            } else if before.remembered().is_some_and(|old| old != c) {
                                assert!(matches!(after, Disputed(..)));
                            } else if after.trusted().is_some() {
                                assert_eq!(after.trusted(), before.trusted());
                                assert_eq!(after.name(), before.name());
                            }
                        }
                    }
                    visit(after);
                }
            }
        }
        // Unknown, candidate, locked, rechecking and disputed,
        // including all eight possible owners and every legal pending vote.
        assert_eq!(states.len(), 1 + 8 + 8 + 16 + 81);
    }

    #[test]
    fn all_simultaneous_icon_emblem_layout_and_page_combinations() {
        let classes = || std::iter::once(None).chain(CharacterClass::ALL.map(Some));
        let mut combinations = 0;
        for actions in classes()
            .map(|c| c.map_or(Vote::NoIcon, Vote::Skill))
            .chain([Vote::Conflict])
        {
            for tab in classes() {
                for layout in classes() {
                    for page in classes() {
                        let bar = match actions {
                            Vote::Skill(c) => Some(c),
                            _ => None,
                        };
                        let inputs = [bar, tab, layout, page];
                        let owners: Vec<_> = CharacterClass::ALL
                            .into_iter()
                            .filter(|c| inputs.contains(&Some(*c)))
                            .collect();
                        let expected = match owners.as_slice() {
                            _ if actions == Vote::Conflict => Conflict,
                            [] => Missing,
                            [c] if layout.is_some() || page.is_some() => Unique(*c),
                            [c] => Icon(*c),
                            _ => Conflict,
                        };
                        assert_eq!(
                            ClassTracker::combine(actions, tab, layout, page),
                            expected,
                            "{actions:?} {tab:?} {layout:?} {page:?}"
                        );
                        combinations += 1;
                    }
                }
            }
        }
        assert_eq!(combinations, 10 * 9 * 9 * 9);
    }

    #[test]
    fn every_pair_of_classes_can_change() {
        let t = Instant::now();
        for before in CharacterClass::ALL {
            for after in CharacterClass::ALL {
                let mut state = State::Locked(before);
                state.observe(Missing, t + Duration::from_secs(60));
                assert_eq!(state.trusted(), Some(before));
                let change = t + Duration::from_secs(61);
                state.observe(Icon(after), change);
                assert_eq!(state.trusted(), (before == after).then_some(before));
                assert_eq!(state.remembered(), Some(before));
                state.observe(Icon(after), change + INTERVAL);
                assert_eq!(state, State::Locked(after));
                state.observe(Conflict, change + INTERVAL * 2);
                assert_eq!(state.trusted(), None);
                state.observe(Unique(before), change + INTERVAL * 8);
                assert_eq!(state, State::Locked(before));
            }
        }
    }

    #[test]
    fn two_consistent_readings_have_inclusive_time_bounds() {
        let now = Instant::now();
        let vote = Icon(Druid);
        for ms in [0, 16, 99, 100, 101, 999, 1000, 1001] {
            let mut state = State::Unknown;
            state.observe(vote, now);
            state.observe(vote, now + Duration::from_millis(ms));
            assert_eq!(state.trusted(), (100..=1000).contains(&ms).then_some(Druid));
            if ms < 100 {
                assert_eq!(state.confirmation_due(), Some(now + INTERVAL));
            }
        }
    }

    #[test]
    fn interrupted_votes_never_join_and_disputes_stay_blocked() {
        let t = Instant::now();
        let mut state = State::Unknown;
        state.observe(Icon(Paladin), t);
        state.clear_vote();
        assert_eq!(state, State::Unknown);
        state.observe(Icon(Paladin), t + INTERVAL);
        assert_eq!(state.trusted(), None);
        state.observe(Icon(Paladin), t + INTERVAL * 2);
        assert_eq!(state, State::Locked(Paladin));
        state.observe(Icon(Barbarian), t + INTERVAL * 3);
        assert_eq!(state.trusted(), None);
        state.clear_vote();
        assert_eq!(state, State::Disputed(Some(Paladin), None));
        state.observe(Icon(Barbarian), t + INTERVAL * 4);
        assert_eq!(state.trusted(), None);
        state.observe(Icon(Barbarian), t + INTERVAL * 5);
        assert_eq!(state, State::Locked(Barbarian));
    }

    #[test]
    fn an_opposing_icon_after_focus_loss_cannot_be_forgotten_by_timeout() {
        let now = Instant::now();
        for old in CharacterClass::ALL {
            for new in CharacterClass::ALL.into_iter().filter(|&new| new != old) {
                let mut state = State::Locked(old);
                state.interrupt();
                state.observe(Icon(new), now);
                assert_eq!(state.candidate(), Some(new));
                state.observe(Missing, now + VOTE_WINDOW + INTERVAL);
                assert_eq!(state, State::Disputed(Some(old), None));
                state.observe(Icon(new), now + VOTE_WINDOW + INTERVAL * 5);
                assert_eq!(state.trusted(), None);
                state.observe(Icon(new), now + VOTE_WINDOW + INTERVAL * 6);
                assert_eq!(state, State::Locked(new));
            }
        }
    }
}

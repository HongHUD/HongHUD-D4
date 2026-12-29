//! The first slot and trigger are independent. A candidate in the lower
//! picker is never evidence that it is currently equipped.
use super::{identity, pixel, text_band, title, verified, Frame, Mark, CATALOG};
use crate::{build_data::mercenary::Support, scene_symbols::Symbol, ui_layout::Anchor};

struct Skill {
    name: &'static str,
    icon: Symbol,
    target: bool,
}
pub(super) struct Target {
    member: &'static str,
    skills: Vec<Skill>,
    trigger: Option<Symbol>,
    trigger_name: Option<&'static str>,
}
impl Target {
    pub(super) fn new(support: &Support<'_>) -> Option<Self> {
        let (owner, member) = identity(support.member)?;
        if !support.skill.skill.active || support.skill.no_interact || !verified(support.skill) {
            return None;
        }
        let member_nodes = &CATALOG.members.iter().find(|m| m.key == owner)?.nodes;
        let skills = member_nodes
            .iter()
            .filter(|n| n.skill.active && !n.no_interact)
            .map(|n| {
                Some(Skill {
                    name: &n.skill.name,
                    icon: Symbol::filtered(&format!("merc-{}", n.skill.icon), 0.68, 28, 84)?,
                    target: n.skill.id == support.skill.skill.id,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        if !skills.iter().any(|s| s.target) {
            return None;
        }
        let opportunity = support.opportunity.and_then(|goal| {
            CATALOG
                .opportunities
                .iter()
                .find(|o| o.key == goal.key && o.icon == goal.icon)
        });
        let trigger =
            opportunity.and_then(|o| Symbol::filtered(&format!("merc-{}", o.icon), 0.65, 28, 84));
        let trigger_name = opportunity.map(|o| match o.key.as_str() {
            "Opportunity_Cast_When_Available" => "战斗中施放任意技能",
            "Opportunity_Cast_When_Health_Low" => "受伤时",
            "Opportunity_Cast_When_Player_Is_Crowd_Controlled" => "被控制时",
            _ => "增援条件",
        });
        Some(Self {
            member,
            skills,
            trigger,
            trigger_name,
        })
    }
    fn at(&self, f: &Frame<'_>, x: f32, y: f32, size: f32) -> Option<&Skill> {
        let mut found = None;
        let (mut best, mut second) = (0f32, 0f32);
        for s in &self.skills {
            let score = s.icon.score(f, Anchor::Right, x, y, size);
            if score > best {
                second = best;
                best = score;
                found = Some(s);
            } else {
                second = second.max(score);
            }
        }
        found.filter(|_| best >= 0.77 && best - second >= 0.12)
    }
    pub(super) fn read(&self, f: &Frame<'_>) -> Option<Reading> {
        let skill_center = skill_center(f);
        let equipped = skill_center.and_then(|(x, y)| self.at(f, x as f32, y as f32, 86.));
        let target = self.skills.iter().find(|s| s.target)?;
        let mut count = 0;
        let mut candidate = None;
        if equipped.is_none_or(|active| !active.target) {
            for i in 0..6 {
                let x = 1776 + 120 * i;
                if let Some(s) = self.at(f, x as f32 + 1., 1010., 96.) {
                    count += 1;
                    if s.target {
                        candidate = Some(x);
                    }
                }
            }
        }
        // The same trigger can be used by all four members. Require either
        // the active skill or multiple icons specific to this member.
        if equipped.is_none() && count < 2 {
            return None;
        }
        let trigger = if rim(f, 743, 64, 65)
            && self
                .trigger
                .as_ref()
                .is_some_and(|icon| icon.score(f, Anchor::Right, 2096., 744., 86.) >= 0.8)
        {
            self.trigger_name
        } else {
            None
        };
        if equipped.is_none() && trigger.is_none() {
            return None;
        }
        Some(Reading {
            member: self.member,
            active: equipped.map(|s| s.name),
            skill_center,
            target: target.name,
            candidate: candidate.filter(|_| equipped.is_some() && count >= 2),
            trigger,
        })
    }
}

fn red([r, g, b]: [u8; 3]) -> bool {
    r > 60 && r / 2 > g.max(b)
}

// A hover can tint the four red rails of ReinforcementsTrack_Skill.
// Measure the square first; the picker below never supplies its evidence.
fn skill_center(f: &Frame<'_>) -> Option<(i32, i32)> {
    use crate::icon_rim::{RimFrame, RimShape};
    let (s, left) = Anchor::Right.mapping(f.width as i32, f.height as i32);
    let frame = RimFrame {
        pixels: f.pixels,
        width: f.width,
        height: f.height,
    };
    let shape = RimShape::Square;
    let scale = 53. * s / shape.nominal_rim(0., 0., 1.).rx;
    let (rim, _) = frame.locate_skill(shape, 2096. * s + left, 572. * s, scale)?;
    let (x, y) = (
        ((rim.x - left) / s).round() as i32,
        (rim.y / s).round() as i32,
    );
    if x.abs_diff(2096) > 4 || y.abs_diff(572) > 4 {
        return None;
    }
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let confirmed = (-5..=5)
            .filter(|&t| {
                (50..=55).any(|d| {
                    let [r, g, b] = pixel(
                        f,
                        (x + dx * d + dy * t) as usize,
                        (y + dy * d + dx * t) as usize,
                    );
                    r.saturating_sub(g.max(b)) > 45
                })
            })
            .count();
        if confirmed < 6 {
            return None;
        }
    }
    Some((x, y))
}
pub(super) fn page(f: &Frame<'_>) -> bool {
    [(1998, 238), (2072, 238), (1998, 276), (2072, 276)]
        .into_iter()
        .all(|(x, y)| red(pixel(f, x, y)))
        && title(f)
        && text_band(f, 2012, 249, 47, 22)
        // The short and long localized instructions wrap differently.
        // Both words must share a baseline and the skill tab must be active.
        && [324,339].into_iter().any(|y|text_band(f, 1745, y, 140, 22)
            && text_band(f, 2150, y, 145, 22))
}
fn rim(f: &Frame<'_>, y: usize, dx: usize, dy: usize) -> bool {
    [
        (2096 - dx, y),
        (2096 + dx, y),
        (2096, y - dy),
        (2096, y + dy),
    ]
    .into_iter()
    .all(|(x, y)| (x - 1..=x + 1).any(|u| (y - 1..=y + 1).any(|v| red(pixel(f, u, v)))))
}
#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    member: &'static str,
    active: Option<&'static str>,
    skill_center: Option<(i32, i32)>,
    target: &'static str,
    candidate: Option<i32>,
    trigger: Option<&'static str>,
}
impl Reading {
    pub(super) fn report(self) -> serde_json::Value {
        serde_json::json!({
            "page": "reinforcement", "member": self.member,
            "active_skill": self.active, "skill_matched": self.active.map(|s| s == self.target),
            "candidate_visible": self.candidate.is_some(), "confirmed_trigger": self.trigger,
        })
    }

    pub(super) fn marks(self) -> [Option<Mark>; 6] {
        let mut marks = [None; 6];
        if let Some((x, y)) = self
            .skill_center
            .filter(|_| self.active == Some(self.target))
        {
            marks[0] = Some(Mark::Ring {
                x,
                y,
                radius: 69,
                matched: true,
            });
        } else if let Some(x) = self.candidate {
            marks[0] = Some(Mark::Ring {
                x,
                y: 1009,
                radius: 57,
                matched: false,
            });
        }
        if self.trigger.is_some() {
            marks[1] = Some(Mark::Ring {
                x: 2096,
                y: 743,
                radius: 83,
                matched: true,
            });
        }
        marks
    }
    pub(super) fn summary(self) -> String {
        let mut parts = Vec::new();
        if let Some(actual) = self.active {
            parts.push(if actual == self.target {
                format!("当前{actual} · 技能相符")
            } else {
                format!("当前{actual}，攻略选{}", self.target)
            });
        }
        if let Some(condition) = self.trigger {
            parts.push(format!("{condition} · 时机相符"));
        }
        format!("{} · {}", self.member, parts.join("  |  "))
    }
}

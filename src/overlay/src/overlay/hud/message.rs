//! Player-facing messages. Never use a source ID or a visible-mark count
//! as a proxy for the character's progress.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Prompt {
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) attention: bool,
}

impl Prompt {
    pub(super) fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            attention: false,
        }
    }

    fn notice(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            attention: true,
            ..Self::new(title, detail)
        }
    }
}

impl Direct2DOverlay {
    pub(super) fn prompt(
        &self,
        build: &BuildData,
        content: &Display<'_>,
        summary: &GuidanceSummary<'_>,
    ) -> Prompt {
        let Display {
            ref pose,
            paragon,
            warplan,
            expertise,
            affixes,
            ref feedback,
            ..
        } = *content;
        let variant = &build.variants[self.variant_idx];
        let plan = variant.name.trim();
        let worms = &self.hellwyrm.marks;
        if let Some(message) = self.report_notice {
            Prompt::notice(message, "")
        } else if self.visibility.enabled() && worms.visible() {
            let action = if worms.arrow.is_some() {
                "跟随箭头寻找最近的蠕虫候选点".to_owned()
            } else {
                format!(
                    "{}标出了 {} 个蠕虫候选点",
                    if worms.mini { "小地图" } else { "大地图" },
                    worms.points.len()
                )
            };
            Prompt::new(
                format!("地狱狂潮 · {}", worms.zone),
                join(&action, "F9 隐藏"),
            )
        } else if let Some(view) = feedback.shards {
            Prompt::new(view.summary(build, self.variant_idx), plan)
        } else if let Some(view) = expertise {
            Prompt::new(view.summary(), plan)
        } else if let Some(view) = warplan {
            Prompt::new(view.summary(build), plan)
        } else if let Some(view) = paragon {
            board_prompt(
                plan,
                &view.boards,
                view.instruction.as_deref(),
                summary.board_label,
                view.visible_marks(self.width, self.height).next().is_some(),
                view.observed_board(),
            )
        } else if let Some(view) = feedback.arsenal {
            Prompt::new(view.summary, plan)
        } else if let Some(text) = feedback.assignment.and_then(|v| v.summary(variant)) {
            Prompt::new(text, plan)
        } else if (feedback.talisman.is_some()
            && affixes[0]
                .or(affixes[1])
                .is_none_or(|v| v.talisman_slot.is_some()))
            || feedback.mechanic.is_some()
            || feedback.artisan.is_some()
            || (feedback.runes.is_some() && affixes[0].is_none())
        {
            Prompt::default()
        } else if !feedback.empty() {
            self.equipment_prompt(content, summary.hidden_details, build)
        } else if pose.locked {
            let goal = build
                .class_hint(self.variant_idx)
                .map(|h| format!("攻略目标 {h}"));
            let instruction = summary
                .skill_summary
                .as_deref()
                .or(goal.as_deref())
                .unwrap_or("按高亮节点加点");
            let extra = if summary.skill_summary.is_some() {
                goal.as_deref().unwrap_or("")
            } else {
                ""
            };
            Prompt::new(join("技能树", instruction), join(plan, extra))
        } else {
            Prompt::new(guide_status(build.class_label(), plan), "")
        }
    }

    fn equipment_prompt(&self, content: &Display<'_>, hidden: usize, build: &BuildData) -> Prompt {
        use crate::affix::{AffixIssue, CardStatus::*};
        let variant = &build.variants[self.variant_idx];
        let plan = variant.name.trim();
        let Display {
            feedback, affixes, ..
        } = *content;
        if let Some(view) = feedback.temper {
            return Prompt::new(view.summary(), plan);
        }
        if let Some(view) = feedback.mercenary {
            return Prompt::new(view.summary(), plan);
        }
        if matches!(feedback.cards[0], Absent | Unknown) {
            if let Some(issue) = feedback.issue {
                return match issue {
                    AffixIssue::OcrUnavailable => {
                        Prompt::notice("无法读取装备", "请检查助手文件是否完整，然后重启助手")
                    }
                    AffixIssue::ReadFailed => {
                        Prompt::notice("没能读清装备", "请移开后重新查看这件装备")
                    }
                    AffixIssue::NoTooltip | AffixIssue::Incomplete => {
                        Prompt::notice("等待装备卡", "请让装备说明完整显示")
                    }
                    AffixIssue::NoTarget => Prompt::notice("当前方案没有这个部位的目标", plan),
                };
            }
        }
        let Some(view) = affixes[0].or(affixes[1]) else {
            return match feedback.cards {
                [Unknown, _] | [Absent, Unknown] => {
                    Prompt::notice("暂时无法确认装备", "请让装备卡完整显示，或重新查看这件装备")
                }
                [NoTarget, _] | [Absent, NoTarget] => {
                    Prompt::notice("当前方案没有这个部位的目标", plan)
                }
                [Absent, Absent] => Prompt::default(),
                _ => Prompt::new("正在读取装备", plan),
            };
        };
        let target = variant.gear_affixes.get(view.target_index);
        let slot = match variant.dual_wield_offhand(&build.class_name, view.target_index) {
            Some(true) => "副手武器",
            Some(false) => "主手武器",
            None => match target.map(|v| v.slot.as_str()).unwrap_or(&view.slot) {
                "戒指一" => "上方戒指",
                "戒指二" => "下方戒指",
                "" => "装备",
                other => other,
            },
        };
        let paired = feedback.cards[1] != Absent && feedback.cards[0] != Absent;
        let action = if paired {
            format!("正在对比{slot}")
        } else {
            slot.to_string()
        };
        let mut title = join(&action, &card_result(feedback.cards[0], false));
        if feedback.cards[1] != Absent {
            title = join(&title, &card_result(feedback.cards[1], true));
        }
        let mut detail = String::new();
        if hidden > 0 {
            detail = format!("另有 {hidden} 条未展示");
        }
        if let Some(key) = view.compare_key {
            let other = if matches!(slot, "上方戒指" | "下方戒指") {
                "戒指"
            } else {
                "武器"
            };
            detail = join(&detail, &format!("按住 {key} 切换{other}"));
        }
        if !self.always_show_details && affixes[0].is_some() {
            detail = join(
                &detail,
                if self.affix_details {
                    "F8 收起"
                } else {
                    "F8 展开攻略"
                },
            );
        }
        detail = join(&detail, plan);
        let powers = affixes.map(|v| v.and_then(AffixView::item_power));
        let power = match powers {
            [Some((a, t)), Some((b, u))] if t == u => format!("强度 {a} / 已装 {b} / 目标 {t}"),
            [Some((a, t)), _] => format!("强度 {a} / 目标 {t}"),
            [None, Some((b, t))] => format!("已装强度 {b} / 目标 {t}"),
            _ => String::new(),
        };
        Prompt::new(title, join(&detail, &power))
    }
}

fn join(first: &str, second: &str) -> String {
    match (first.trim(), second.trim()) {
        ("", other) | (other, "") => other.to_owned(),
        (a, b) => format!("{a} · {b}"),
    }
}

pub(super) fn guide_status(class: &str, variant: &str) -> String {
    join(&join(class, variant), "F9 隐藏")
}

pub(super) fn card_result(status: crate::affix::CardStatus, worn: bool) -> String {
    use crate::affix::CardStatus::*;
    let label = match status {
        Absent => return String::new(),
        Reading => "读取中".into(),
        Unknown => "待确认".into(),
        NoTarget => "无目标词条".into(),
        NoMatch => "词条未匹配".into(),
        MarkedOnly => "查看高亮".into(),
        Matched {
            hits,
            total,
            uncertain,
        } => {
            let suffix = if uncertain { "，待确认" } else { "" };
            format!("词条 {hits}/{total}{suffix}")
        }
    };
    if worn {
        format!("已装{label}")
    } else {
        label
    }
}

pub(super) fn board_prompt(
    plan: &str,
    boards: &[String],
    instruction: Option<&str>,
    label: Option<&str>,
    marked: bool,
    observed: Option<&str>,
) -> Prompt {
    let name = |name: &str| {
        let name = name.strip_suffix(" · 顺时针 0 次").unwrap_or(name);
        if name == "开始" {
            "起始盘".to_owned()
        } else {
            name.to_owned()
        }
    };
    let fallback = label.map(name);
    let current = boards
        .iter()
        .map(|s| name(s))
        .collect::<Vec<_>>()
        .join("、");
    if let Some(action) = instruction {
        return Prompt::notice(
            join("巅峰", action),
            join(plan, fallback.as_deref().unwrap_or(&current)),
        );
    }
    if !marked {
        return match observed {
            Some(board) => Prompt::notice(
                join("巅峰", &name(board)),
                join("拖动盘面查看目标节点", plan),
            ),
            None => Prompt::notice("暂时无法定位巅峰盘", "请缩小视野，露出盘边或连接门"),
        };
    }
    let page = if current.is_empty() {
        "巅峰盘".into()
    } else {
        join("巅峰", &current)
    };
    let action = fallback
        .as_deref()
        .filter(|s| !page.contains(*s))
        .unwrap_or("按高亮路线加点");
    Prompt::new(page, join(plan, action))
}

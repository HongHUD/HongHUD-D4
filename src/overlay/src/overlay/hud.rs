//! HUD text, measured placement and independent map and world-boss indicators.
use super::guidance::GuidanceSummary;
use super::*;
use crate::{matcher::RectI, runtime::Display};

impl Direct2DOverlay {
    /// Only a plain status and optional clock fit the short surface. A bar
    /// observation alone paints nothing. All other feedback, including
    /// unrecognized card bounds and independent map marks, stays full-size.
    pub(super) fn status_only(&self, content: &Display<'_>) -> bool {
        let mut feedback = content.feedback;
        feedback.bar_pose = None;
        content.plans.is_none()
            && !content.pose.locked
            && content.skill_drawer.is_none()
            && content.skill_cursor.is_none()
            && content.paragon.is_none()
            && content.warplan.is_none()
            && content.expertise.is_none()
            && content.affixes.iter().all(Option::is_none)
            && feedback == Feedback::default()
            && !self.hellwyrm.marks.visible()
    }

    pub(super) fn composition_bounds(
        &mut self, target: WindowTarget, content: &Display<'_>, live: bool,
    ) -> WindowTarget {
        if !live || !target.supports_guidance() || !self.status_only(content) {
            self.compact_after = None;
            return target;
        }
        // Grow immediately. Wait across short gaps between cards before
        // shrinking a full-size target. The deadline triggers one redraw
        // even if the clock is disabled and the HUD is otherwise static.
        if self.board_surface.as_ref().is_some_and(|s| s.bounds.same_surface(target)) {
            let now = std::time::Instant::now();
            if now < *self.compact_after.get_or_insert_with(|| now + std::time::Duration::from_secs(2)) {
                return target;
            }
        }
        self.compact_after = None;
        let rows = boss_badge::status_rows(target.width as i32, target.height as i32);
        WindowTarget { height: rows.min(target.height), ..target }
    }

    pub(super) unsafe fn draw_hud(
        &mut self,
        build: &BuildData,
        content: &Display<'_>,
        game_class: Option<CharacterClass>,
        summary: GuidanceSummary<'_>,
    ) {
        let feedback = &content.feedback;
        let worms = &self.hellwyrm.marks;
        let status = self.status_text(build, content, game_class, &summary);
        let status = single_line(&status, self.width - 68);
        let mut wide: Vec<u16> = status.encode_utf16().collect();
        let pill_w = self.status_width(&status, &wide);
        let bounds = feedback.status_bounds(pill_w.ceil() as i32, self.detail_panel, self.width);
        let badge = self.place_boss(feedback.bounds, bounds);
        self.boss_bounds = badge.map(|b| b.bounds());
        self.map_arrow =
            worms.arrow.map(|arrow| badge.filter(|_| worms.mini).map_or(arrow, |p| p.minimap_arrow(arrow)));
        if self.visibility.enabled() && worms.visible() {
            self.draw_hellwyrms(worms, self.map_arrow);
        }
        if !status.is_empty() {
            let available = bounds.w;
            if pill_w > available as f32
                && self.report_notice.is_none()
                && !feedback.empty()
                && game_class.is_some_and(|class| class.id() == build.class_name)
            {
                wide =
                    self.compact_status(content, available, summary.hidden_details).encode_utf16().collect();
            }
            self.draw_status(content, bounds, pill_w, &wide);
        }

        if let Some(badge) = badge {
            self.draw_boss(badge);
        }
    }

    fn status_text(
        &self,
        build: &BuildData,
        content: &Display<'_>,
        game_class: Option<CharacterClass>,
        summary: &GuidanceSummary<'_>,
    ) -> String {
        let Display { ref pose, paragon, warplan, expertise, affixes, ref feedback, .. } = *content;
        let affix_view = affixes[0].or(affixes[1]);
        let variant = &build.variants[self.variant_idx];
        let worms = &self.hellwyrm.marks;
        // External builds use an opaque cache key. Keep it out of the HUD.
        let guide = match build.source.as_ref().and_then(|s| s.channel.as_deref()) {
            Some(site @ ("Maxroll" | "D4Builds" | "Mobalytics" | "InfinityBuilds")) => site,
            _ => build.bd.as_str(),
        };
        if let Some(message) = self.report_notice {
            message.to_owned()
        } else if let Some(class) = game_class.filter(|class| class.id() != build.class_name) {
            if self.mismatch_notice {
                format!("游戏角色是{}，当前配装适用于{}", class_label(class.id()), build.class_label())
            } else {
                String::new()
            }
        } else if paragon.is_some_and(|v| v.needs_class_confirmation) {
            crate::desktop_session::OverlayState::WaitingParagonClass.label().to_owned()
        } else if game_class.is_none() {
            "未能识别到职业".to_owned()
        } else if self.visibility.enabled() && worms.visible() {
            let map = if worms.mini { "小地图" } else { "大地图" };
            if worms.arrow.is_some() {
                format!("地狱狂潮 · {}  |  箭头指向最近的蠕虫候选点  ·  F9 隐藏", worms.zone)
            } else {
                format!("地狱狂潮 · {}  |  {map}蠕虫候选点 {}  ·  F9 隐藏", worms.zone, worms.points.len())
            }
        } else if let Some(view) = feedback.shards {
            format!("{}  |  {} · {}", view.summary(build, self.variant_idx), guide, variant.name)
        } else if let Some(view) = expertise {
            format!("{}  |  {} · {}", view.summary(), guide, variant.name)
        } else if let Some(view) = warplan {
            format!("{}  |  {} · {}", view.summary(build), guide, variant.name)
        } else if let Some(view) = paragon {
            let count = view.visible_marks(self.width, self.height).count();
            let mut line = if let Some(instruction) = &view.instruction {
                format!("{} · {} | {instruction}", guide, variant.name)
            } else if count == 0 {
                let status = view.observed_board().unwrap_or("巅峰盘定位中 · 缩小视野，露出盘边或接门");
                format!("{} · {} | {status}", guide, variant.name)
            } else {
                format!("{} · {} | {} · {} 个标记", guide, variant.name, view.boards.join(" / "), count)
            };
            if let Some(label) = summary.board_label.filter(|text| !line.contains(text)) {
                line.push_str(" | ");
                line.push_str(label);
            }
            line
        } else if let Some(view) = feedback.arsenal {
            format!("{}  |  {} · {}", view.summary, guide, variant.name)
        } else if let Some(summary) = feedback.assignment.and_then(|v| v.summary(variant)) {
            format!("{summary}  |  {} · {}", guide, variant.name)
        } else if (feedback.talisman.is_some() && affix_view.is_none_or(|v| v.talisman_slot.is_some()))
            || feedback.mechanic.is_some()
            || feedback.artisan.is_some()
            || (feedback.runes.is_some() && affix_view.is_none())
        {
            String::new()
        } else if !feedback.empty() {
            self.equipment_status(content, summary.hidden_details, guide, &variant.name)
        } else if pose.locked {
            let hint = build.class_hint(self.variant_idx, game_class.map(|class| class.id()));
            if let Some(summary) = &summary.skill_summary {
                let extra = hint.map(|h| format!(" · 攻略目标 {h}")).unwrap_or_default();
                format!("{} · {} | {summary}{extra} · F9 显隐", guide, variant.name)
            } else if let Some(hint) = hint {
                format!("{} · {} | 技能树已定位 · 攻略目标 {hint} · F9 显隐", guide, variant.name)
            } else {
                format!("{} · {} | 技能树已定位 · 显示攻略目标点数 · F9 显隐", guide, variant.name)
            }
        } else if let Some(class) = game_class {
            format!("洪哥暗黑4助手 · {} | 已识别{} · F9隐藏", variant.name, class_label(class.id()))
        } else {
            String::new()
        }
    }

    fn equipment_status(
        &self,
        content: &Display<'_>,
        hidden_details: usize,
        guide: &str,
        name: &str,
    ) -> String {
        let Display { feedback, affixes, .. } = *content;
        let affix_view = affixes[0].or(affixes[1]);
        let switch = affix_view
            .filter(|v| v.choices.len() > 1)
            .map(|v| {
                let hint = if v.alt_switch { " · 按住 Alt 切换" } else { "" };
                format!("{}{hint}  |  ", single_line(&v.slot, 135))
            })
            .unwrap_or_default();
        // An ordinary card can coexist with the wheel markers. The
        // wheel's silent HUD applies only to its own slot cards.
        let summary = Feedback { talisman: None, ..feedback }
            .summary_with_power(affixes.map(|v| v.and_then(AffixView::item_power)));
        if hidden_details > 0 {
            // Keep the count ahead of the bounded status text. A
            // visible panel has its own single omission notice.
            let label = if self.always_show_details { "对照" } else { "F8" };
            format!("{label} 未展示 {hidden_details} 条  |  {switch}{summary}  |  {} · {}", guide, name)
        } else {
            let key = if self.always_show_details {
                ""
            } else if self.affix_details {
                " · F8 收起"
            } else if affixes[0].is_some() {
                " · F8 对照"
            } else {
                ""
            };
            format!("{switch}{summary}{key}  |  {} · {}", guide, name)
        }
    }

    unsafe fn status_width(&self, status: &str, wide: &[u16]) -> f32 {
        // CJK glyphs are much wider than the old 9.2px guess, which wrapped the
        // status line mid-word. Measure the real advance with DirectWrite.
        let text_w = self
            .dwrite_factory
            .CreateTextLayout(wide, &self.hud_font, 4096.0, 64.0)
            .ok()
            .map(|layout| {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                let _ = layout.GetMetrics(&mut metrics);
                if metrics.width > 0.0 {
                    metrics.width
                } else {
                    status.chars().count() as f32 * 13.0
                }
            })
            .unwrap_or_else(|| status.chars().count() as f32 * 13.0);
        (text_w + 40.0).clamp(160.0, (self.width - 28).max(160) as f32)
    }

    fn compact_status(&self, content: &Display<'_>, available: i32, hidden_details: usize) -> String {
        let Display { ref feedback, affixes, .. } = *content;
        let affix_view = affixes[0].or(affixes[1]);
        let key = if self.always_show_details && hidden_details > 0 {
            format!(" 另{hidden_details}条")
        } else if self.always_show_details {
            String::new()
        } else if hidden_details > 0 {
            format!(" F8另{hidden_details}条")
        } else if self.affix_details {
            " F8收起".into()
        } else if affixes[0].is_some() {
            " F8对照".into()
        } else {
            String::new()
        };
        if available < 120 {
            if feedback.cards.contains(&crate::affix::CardStatus::Reading) { "读取" } else { "对照" }
                .to_owned()
        } else {
            feedback.comparison_status(
                available,
                affixes.map(|v| v.and_then(AffixView::item_power)),
                if available >= 176 { &key } else { "" },
                available >= 176 && affix_view.is_some_and(|v| v.alt_switch),
            )
        }
    }

    unsafe fn draw_status(&self, content: &Display<'_>, bounds: RectI, pill_w: f32, wide: &[u16]) {
        let Display { ref pose, paragon, affixes, .. } = *content;
        let worms = &self.hellwyrm.marks;
        let left = bounds.x as f32;
        let top = bounds.y as f32;
        let bottom = (bounds.y + bounds.h) as f32;
        let available = bounds.w;
        // Class and diagnostic notices keep their text when a card
        // appears, but their background must respect the same bounds.
        let pill_w = pill_w.min(available as f32);
        let pill_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left, top, right: left + pill_w, bottom },
            radiusX: 6.0,
            radiusY: 6.0,
        };
        self.d2d_rt.FillRoundedRectangle(&pill_rect, &self.brushes.hud_bg);
        self.d2d_rt.DrawRoundedRectangle(&pill_rect, &self.brushes.hud_border, 1.2, None);
        let fg = if (worms.visible()
            || pose.locked
            || paragon.is_some_and(|p| p.located(self.width, self.height))
            || affixes.into_iter().flatten().any(|view| !view.rows.is_empty() || view.power_matches()))
            && self.visibility.enabled()
        {
            &self.brushes.hud_locked
        } else {
            &self.brushes.hud_idle
        };
        let trect = D2D_RECT_F { left: left + 10.0, top, right: left + pill_w - 8.0, bottom };
        self.d2d_rt.DrawText(
            wide,
            &self.hud_font,
            &trect,
            fg,
            if top == 4.0 {
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP
            } else {
                D2D1_DRAW_TEXT_OPTIONS_NONE
            },
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }

    pub(super) unsafe fn draw_hellwyrms(
        &self,
        marks: &crate::hellwyrm::Marks,
        arrow: Option<[(i32, i32); 3]>,
    ) {
        if let Some(vertices) = arrow {
            let [a, b, c] = vertices.map(|(x, y)| D2D_POINT_2F { x: x as f32, y: y as f32 });
            let stroke = (marks.radius as f32 * 0.55).max(2.0);
            for (brush, width) in [(&self.brushes.badge_bg, stroke + 3.), (&self.brushes.gold_ring, stroke)] {
                self.d2d_rt.DrawLine(a, b, brush, width, None);
                self.d2d_rt.DrawLine(c, b, brush, width, None);
            }
        }
        for &(x, y) in &marks.points {
            let center = D2D_POINT_2F { x: x as f32, y: y as f32 };
            let radius = marks.radius as f32;
            let ring = D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius };
            let stroke = (radius * 0.31).max(1.5);
            self.d2d_rt.DrawEllipse(&ring, &self.brushes.badge_bg, stroke + 2.5, None);
            self.d2d_rt.DrawEllipse(&ring, &self.brushes.gold_ring, stroke, None);
            let dot = D2D1_ELLIPSE { point: center, radiusX: stroke, radiusY: stroke };
            self.d2d_rt.FillEllipse(&dot, &self.brushes.badge_bg);
            let dot = D2D1_ELLIPSE { point: center, radiusX: stroke * 0.65, radiusY: stroke * 0.65 };
            self.d2d_rt.FillEllipse(&dot, &self.brushes.text_gold);
        }
    }
}

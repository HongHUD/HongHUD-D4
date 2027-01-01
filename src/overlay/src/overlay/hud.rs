//! HUD text, measured placement and independent map and world-boss indicators.
use super::guidance::GuidanceSummary;
use super::*;
use crate::{matcher::RectI, runtime::Display};

mod message;
use message::Prompt;
#[cfg(test)]
use message::{board_prompt, card_result, guide_status};

fn text_scale(height: i32) -> f32 {
    (height as f32 / 1440.).clamp(0.9, 1.5)
}

pub(super) fn status_height(height: i32, second: bool) -> i32 {
    (text_scale(height) * if second { 58. } else { 36. }).ceil() as i32
}

struct Row {
    text: String,
    layout: IDWriteTextLayout,
    natural: f32,
}

pub(super) struct StatusBar {
    title: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    rows: [Option<Row>; 2],
    #[cfg(test)]
    pub(super) bounds: RectI,
}

impl StatusBar {
    pub(super) unsafe fn new(factory: &IDWriteFactory) -> windows::core::Result<Self> {
        use windows::Win32::Graphics::DirectWrite::*;
        let font = |size, weight| -> windows::core::Result<IDWriteTextFormat> {
            let f = factory.CreateTextFormat(
                w!("Microsoft YaHei"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let sign = factory.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &sign,
            )?;
            Ok(f)
        };
        Ok(Self {
            title: font(18., DWRITE_FONT_WEIGHT_BOLD)?,
            detail: font(14., DWRITE_FONT_WEIGHT_MEDIUM)?,
            rows: [None, None],
            #[cfg(test)]
            bounds: RectI::default(),
        })
    }

    unsafe fn measure(&mut self, factory: &IDWriteFactory, message: &Prompt) -> f32 {
        let mut width = 0f32;
        for (i, value) in [&message.title, &message.detail].into_iter().enumerate() {
            if value.is_empty() {
                self.rows[i] = None;
                continue;
            }
            let text = single_line(value, 1600);
            let slot = &mut self.rows[i];
            if slot.as_ref().is_none_or(|r| r.text != text) {
                let font = if i == 0 { &self.title } else { &self.detail };
                let wide: Vec<_> = text.encode_utf16().collect();
                *slot = factory
                    .CreateTextLayout(&wide, font, 4096., if i == 0 { 26. } else { 21. })
                    .ok()
                    .and_then(|layout| {
                        let mut metrics = DWRITE_TEXT_METRICS::default();
                        layout.GetMetrics(&mut metrics).ok()?;
                        Some(Row {
                            text,
                            layout,
                            natural: metrics.width.ceil(),
                        })
                    });
            }
            if let Some(row) = slot {
                width = width.max(row.natural);
            }
        }
        (width + 30.).clamp(80., 550.)
    }

    unsafe fn paint(
        &self,
        rt: &ID2D1RenderTarget,
        brushes: &CachedBrushes,
        bounds: RectI,
        scale: f32,
        attention: bool,
    ) {
        let w = bounds.w as f32 / scale;
        let h = bounds.h as f32 / scale;
        if w < 48. || self.rows[0].is_none() {
            return;
        }
        let mut previous = Matrix3x2::default();
        rt.GetTransform(&mut previous);
        rt.SetTransform(&Matrix3x2 {
            M11: scale,
            M22: scale,
            M31: bounds.x as f32,
            M32: bounds.y as f32,
            ..Default::default()
        });
        let panel = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.,
                top: 0.,
                right: w,
                bottom: h,
            },
            radiusX: 7.,
            radiusY: 7.,
        };
        rt.FillRoundedRectangle(&panel, &brushes.hud_bg);
        let accent = if attention {
            &brushes.gold_ring
        } else {
            &brushes.hud_locked
        };
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 5.,
                    top: 7.,
                    right: 8.,
                    bottom: h - 7.,
                },
                radiusX: 1.5,
                radiusY: 1.5,
            },
            accent,
        );
        for (i, row) in self.rows.iter().enumerate() {
            let Some(row) = row else { continue };
            let y = if i == 1 {
                31.
            } else if self.rows[1].is_some() {
                5.
            } else {
                (h - 26.) * 0.5
            };
            let max_width = w - 26.;
            if (row.layout.GetMaxWidth() - max_width).abs() > 0.1
                && row.layout.SetMaxWidth(max_width).is_err()
            {
                continue;
            }
            rt.DrawTextLayout(
                D2D_POINT_2F { x: 16., y },
                &row.layout,
                if i == 0 {
                    &brushes.white_ring
                } else {
                    &brushes.hud_idle
                },
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        rt.SetTransform(&previous);
    }
}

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
        &mut self,
        target: WindowTarget,
        content: &Display<'_>,
        live: bool,
    ) -> WindowTarget {
        if !live || !target.supports_guidance() || !self.status_only(content) {
            self.compact_after = None;
            return target;
        }
        // Grow immediately. Wait across short gaps between cards before
        // shrinking a full-size target. The deadline triggers one redraw
        // even if the clock is disabled and the HUD is otherwise static.
        if self
            .board_surface
            .as_ref()
            .is_some_and(|s| s.bounds.same_surface(target))
        {
            let now = std::time::Instant::now();
            if now
                < *self
                    .compact_after
                    .get_or_insert_with(|| now + std::time::Duration::from_secs(2))
            {
                return target;
            }
        }
        self.compact_after = None;
        let rows = boss_badge::status_rows(target.width as i32, target.height as i32);
        WindowTarget {
            height: rows.min(target.height),
            ..target
        }
    }

    pub(super) unsafe fn draw_hud(
        &mut self,
        build: &BuildData,
        content: &Display<'_>,
        summary: GuidanceSummary<'_>,
    ) {
        let feedback = &content.feedback;
        let worms = &self.hellwyrm.marks;
        let mut prompt = self.prompt(build, content, &summary);
        let mut scale = text_scale(self.height);
        let mut width = self.status_bar.measure(&self.dwrite_factory, &prompt);
        let preferred = (width * scale).ceil() as i32;
        let height = status_height(self.height, !prompt.detail.is_empty());
        let mut bounds = feedback.status_space(preferred, self.detail_panel, self.width, height);
        if prompt.title.is_empty() {
            bounds = RectI::default();
        } else if bounds.w < preferred && self.report_notice.is_none() && !feedback.empty() {
            // Keep the confirmed slot and the active control in small gutters.
            // A full-width line above the item is preferable to hiding both.
            let strip = feedback.status_bounds(preferred, self.detail_panel, self.width);
            if strip.w >= preferred && strip.h == 28 {
                bounds = strip;
                scale = 0.82;
                prompt.detail.clear();
            } else {
                scale = scale.min(1.);
                if let Some(key) = content.affixes[0]
                    .or(content.affixes[1])
                    .and_then(|v| v.compare_key)
                {
                    prompt.title = prompt
                        .title
                        .split(" · ")
                        .next()
                        .unwrap_or("")
                        .replace("正在对比", "对比");
                    prompt.detail = format!("按住 {key} 切换");
                } else if feedback
                    .cards
                    .iter()
                    .any(|c| *c != crate::affix::CardStatus::Absent)
                {
                    let text = self.compact_status(content, bounds.w, summary.hidden_details);
                    let (one, two) = text.split_once('\n').unwrap_or((&text, ""));
                    prompt = Prompt::new(one, two);
                }
                if bounds.w < 122 {
                    prompt = Prompt::new(
                        self.compact_status(content, bounds.w, summary.hidden_details),
                        "",
                    );
                    scale = 0.78;
                }
            }
            width = self.status_bar.measure(&self.dwrite_factory, &prompt);
            bounds.w = bounds.w.min((width * scale).ceil() as i32);
            bounds.h = bounds
                .h
                .min((scale * if prompt.detail.is_empty() { 36. } else { 58. }).ceil() as i32);
        }
        #[cfg(test)]
        {
            self.status_bar.bounds = bounds;
        }
        let badge = self.place_boss(feedback.bounds, bounds);
        self.boss_bounds = badge.map(|b| b.bounds());
        self.map_arrow = worms.arrow.map(|arrow| {
            badge
                .filter(|_| worms.mini)
                .map_or(arrow, |p| p.minimap_arrow(arrow))
        });
        if self.visibility.enabled() && worms.visible() {
            self.draw_hellwyrms(worms, self.map_arrow);
        }
        self.status_bar
            .paint(&self.d2d_rt, &self.brushes, bounds, scale, prompt.attention);
        if let Some(badge) = badge {
            self.draw_boss(badge);
        }
    }

    fn compact_status(
        &self,
        content: &Display<'_>,
        available: i32,
        hidden_details: usize,
    ) -> String {
        let Display {
            ref feedback,
            affixes,
            ..
        } = *content;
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
            if feedback.cards.contains(&crate::affix::CardStatus::Reading) {
                "读取"
            } else {
                "对照"
            }
            .to_owned()
        } else {
            feedback.comparison_status(
                available,
                affixes.map(|v| v.and_then(AffixView::item_power)),
                if available >= 176 { &key } else { "" },
                affix_view
                    .filter(|_| available >= 176)
                    .and_then(|v| v.compare_key),
            )
        }
    }

    pub(super) unsafe fn draw_hellwyrms(
        &self,
        marks: &crate::hellwyrm::Marks,
        arrow: Option<[(i32, i32); 3]>,
    ) {
        if let Some(vertices) = arrow {
            let [a, b, c] = vertices.map(|(x, y)| D2D_POINT_2F {
                x: x as f32,
                y: y as f32,
            });
            let stroke = (marks.radius as f32 * 0.55).max(2.0);
            for (brush, width) in [
                (&self.brushes.badge_bg, stroke + 3.),
                (&self.brushes.gold_ring, stroke),
            ] {
                self.d2d_rt.DrawLine(a, b, brush, width, None);
                self.d2d_rt.DrawLine(c, b, brush, width, None);
            }
        }
        for &(x, y) in &marks.points {
            let center = D2D_POINT_2F {
                x: x as f32,
                y: y as f32,
            };
            let radius = marks.radius as f32;
            let ring = D2D1_ELLIPSE {
                point: center,
                radiusX: radius,
                radiusY: radius,
            };
            let stroke = (radius * 0.31).max(1.5);
            self.d2d_rt
                .DrawEllipse(&ring, &self.brushes.badge_bg, stroke + 2.5, None);
            self.d2d_rt
                .DrawEllipse(&ring, &self.brushes.gold_ring, stroke, None);
            let dot = D2D1_ELLIPSE {
                point: center,
                radiusX: stroke,
                radiusY: stroke,
            };
            self.d2d_rt.FillEllipse(&dot, &self.brushes.badge_bg);
            let dot = D2D1_ELLIPSE {
                point: center,
                radiusX: stroke * 0.65,
                radiusY: stroke * 0.65,
            };
            self.d2d_rt.FillEllipse(&dot, &self.brushes.text_gold);
        }
    }
}

#[test]
fn idle_status_describes_the_selected_guide() {
    assert_eq!(guide_status("游侠", "速刷"), "游侠 · 速刷 · F9 隐藏");
    assert_eq!(guide_status("", "开荒"), "开荒 · F9 隐藏");
}

#[test]
fn board_status_prefers_a_verified_action_and_never_counts_marks_as_points() {
    let boards = ["开始".into()];
    let normal = board_prompt("中期", &boards, None, None, true, None);
    assert_eq!(normal.title, "巅峰 · 起始盘");
    assert_eq!(normal.detail, "中期 · 按高亮路线加点");
    let rotate = board_prompt("中期", &boards, Some("顺时针旋转 2 次"), None, true, None);
    assert!(rotate.attention && rotate.title.contains("旋转 2 次"));
    let observed = board_prompt("中期", &[], None, None, false, Some("开始 · 顺时针 0 次"));
    assert_eq!(observed.title, "巅峰 · 起始盘");
    let unknown = board_prompt("中期", &[], None, None, false, None);
    assert!(unknown.title.contains("无法定位") && unknown.detail.contains("缩小"));
    assert!(card_result(crate::affix::CardStatus::NoMatch, false).contains("未匹配"));
    assert_eq!(card_result(crate::affix::CardStatus::Absent, false), "");
}

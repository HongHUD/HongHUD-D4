//! In-page guidance. The rune grid and talisman wheel can coexist with one
//! foreground page. Class mechanics are the last layer before the HUD.
use super::*;
use crate::{build_data::BuildVariant, matcher::RectI, runtime::Display, ui_layout::Anchor};

/// Layout and reading results used only by the HUD of this pass.
#[derive(Default)]
pub(super) struct GuidanceSummary<'a> {
    pub(super) hidden_details: usize,
    pub(super) skill_summary: Option<String>,
    pub(super) board_label: Option<&'a str>,
}

impl Direct2DOverlay {
    pub(super) fn prepare_guidance_font(&mut self, content: &Display<'_>) {
        if !self.visibility.enabled() {
            return;
        }
        let feedback = &content.feedback;
        if content.warplan.is_some() {
            self.ensure_skill_font((self.height / 80).clamp(11, 24));
        } else if content.paragon.is_some()
            || feedback.assignment.is_some()
            || feedback.talisman.is_some()
            || feedback.mercenary.is_some()
            || feedback.mechanic.is_some()
            || feedback.enchant_slots.is_some()
            || content.expertise.is_some()
            || feedback.shards.is_some()
        {
            self.ensure_skill_font(crate::expertise::mechanics::BADGE_FONT);
        } else if content.pose.locked {
            self.ensure_skill_font((18.0 * content.pose.scale).clamp(12.0, 24.0).round() as i32);
        }
    }

    pub(super) unsafe fn draw_guidance<'a>(
        &mut self,
        build: &BuildData,
        target: WindowTarget,
        frame: Option<&[u8]>,
        content: &Display<'a>,
    ) -> GuidanceSummary<'a> {
        if !self.visibility.enabled() {
            return GuidanceSummary::default();
        }
        let Display { paragon, warplan, expertise, affixes, ref feedback, plans, .. } = *content;
        let captions = paragon.map(|view| view.captions(self.width, self.height)).unwrap_or_default();
        let mut summary = GuidanceSummary { board_label: captions.summary, ..Default::default() };
        let variant = &build.variants[self.variant_idx];
        self.draw_bag_runes(*feedback);
        // The wheel persists beside a chat tooltip. A wheel card only
        // contributes evidence to its own slot and never paints gear rows.
        if let Some(view) = feedback.talisman {
            if let Some(plan) = plans.and_then(|p| p.talisman.as_deref()) {
                let charm = affixes[0].filter(|v| v.talisman_slot.is_some());
                self.with_panel(Anchor::Right, || self.draw_wheel(plan, view, charm));
            }
        }
        if let Some(view) = feedback.arsenal {
            self.with_panel(Anchor::Center, || {
                // Leave the option, the automatic label and the wheel hint unobstructed.
                self.draw_underline(view.x - 14, view.y + 15, 28, self.goal_brush(view.matched));
            });
        } else if let Some(view) = feedback.assignment {
            self.draw_assignment(view, variant);
        } else if let Some(view) = feedback.mercenary {
            self.draw_mercenary(view, plans.and_then(|p| p.mercenary.as_ref()));
        } else if let Some(view) = feedback.artisan {
            self.draw_artisan(view);
        } else if let Some(view) = feedback.temper {
            self.with_panel(Anchor::Left, || {
                for (x, y, width) in view.lines() {
                    self.draw_underline(x, y, width, &self.brushes.white_ring);
                }
            });
        } else if let Some(view) = paragon {
            self.draw_board(view, &captions.titles, &captions.placed);
        } else if let Some((line, matched)) = expertise
            .map(|v| (v.line(), v.matched()))
            .or_else(|| feedback.shards.map(|v| (v.line(), v.matched())))
        {
            self.draw_expertise(line, matched, content);
        } else if let Some(view) = warplan {
            for mark in &view.marks {
                self.draw_warplan_mark(mark);
            }
        } else if affixes[0].or(affixes[1]).is_some_and(|v| v.talisman_slot.is_none()) {
            summary.hidden_details = self.draw_equipment(build, variant, affixes, *feedback);
        } else if content.pose.locked && build.has_skill_targets(variant) {
            summary.skill_summary = self.draw_skill_tree(build, target, frame, content);
        }
        self.draw_class_mechanic(content);
        summary
    }

    unsafe fn draw_underline(&self, x: i32, y: i32, width: i32, brush: &ID2D1SolidColorBrush) {
        self.d2d_rt.FillRectangle(
            &D2D_RECT_F { left: x as f32, top: y as f32, right: (x + width) as f32, bottom: (y + 3) as f32 },
            brush,
        );
    }

    unsafe fn draw_assignment(&self, view: crate::skill_progress::assignment::View, variant: &BuildVariant) {
        // The assignment popup is centered, but its action bar may be
        // docked on the left. Translate to each measured slot first.
        let scale = self.height as f32 / 1440.;
        for (rect, slot) in view.marks(variant) {
            self.d2d_rt.SetTransform(&Matrix3x2 {
                M11: scale,
                M22: scale,
                M31: rect.x as f32 + rect.w as f32 * 0.5,
                M32: rect.y as f32,
                ..Default::default()
            });
            self.draw_label(
                &format!("目标{slot}"),
                RectI { x: -26, y: -22, w: 52, h: 20 },
                &self.brushes.gold_ring,
            );
        }
        self.d2d_rt.SetTransform(&Matrix3x2 { M11: 1., M22: 1., ..Default::default() });
    }

    unsafe fn draw_mercenary(
        &self,
        view: crate::mercenary_panel::View,
        plan: Option<&crate::mercenary_panel::Plan>,
    ) {
        self.with_panel(Anchor::Right, || {
            use crate::mercenary_panel::Mark;
            if let Some(plan) = plan {
                self.draw_company(plan, view);
            }
            for mark in view.marks().into_iter().flatten() {
                match mark {
                    Mark::Line { x, y, w, matched } => self.draw_underline(x, y, w, self.goal_brush(matched)),
                    Mark::Ring { x, y, radius, matched } => self.d2d_rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: x as f32, y: y as f32 },
                            radiusX: radius as f32,
                            radiusY: radius as f32,
                        },
                        self.goal_brush(matched),
                        2.,
                        None,
                    ),
                }
            }
        });
    }

    unsafe fn draw_artisan(&self, view: crate::artisan::View) {
        use crate::artisan::Ink;
        for mark in view.marks.into_iter().flatten() {
            let r = mark.rect;
            let ink = match mark.ink {
                Ink::Pending => &self.brushes.white_ring,
                Ink::Met | Ink::Core => &self.brushes.gold_ring,
                Ink::Ordinary => &self.brushes.cyan_ring,
            };
            let y = (r.y + r.h + 1) as f32;
            self.d2d_rt.FillRectangle(
                &D2D_RECT_F {
                    left: r.x as f32,
                    top: y,
                    right: (r.x + r.w) as f32,
                    bottom: y + (self.height as f32 / 480.).max(1.5),
                },
                ink,
            );
        }
    }

    unsafe fn draw_board(
        &self,
        view: &crate::paragon::ParagonView,
        titles: &[(&str, RectI, Option<&str>)],
        placed: &[(&Mark, RectI)],
    ) {
        self.push_clip(view.clip);
        for (mark, position) in view.visible_marks(self.width, self.height) {
            self.draw_paragon_mark(mark, position);
        }
        for &(current, rect, action) in titles {
            let row = RectI { h: 24, ..rect };
            self.draw_label(current, row, &self.brushes.cyan_ring);
            if let Some(hint) = action {
                let action_row = RectI { y: row.y + 25, ..row };
                self.draw_label(hint, action_row, &self.brushes.gold_ring);
            }
        }
        for &(mark, rect) in placed {
            let Some(text) = mark.label.as_deref() else { continue };
            if mark.kind == MarkKind::Glyph {
                self.draw_glyph_name(text, rect, mark.glyph_matched);
            } else {
                self.draw_label(text, rect, mark.active.map_or(&self.brushes.hud_idle, |v| self.goal_brush(v)));
            }
        }
        self.d2d_rt.PopAxisAlignedClip();
        if let Some(rect) = view.orientation_ok {
            self.check((rect.x + rect.w - 8) as f32, rect.y as f32, &self.brushes.gold_ring);
        }
        for rect in &view.controls {
            self.d2d_rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: rect.x as f32,
                        top: rect.y as f32,
                        right: (rect.x + rect.w) as f32,
                        bottom: (rect.y + rect.h) as f32,
                    },
                    radiusX: 4.0,
                    radiusY: 4.0,
                },
                &self.brushes.gold_ring,
                3.0,
                None,
            );
        }
    }

    unsafe fn draw_expertise(&self, (x, y, width): (i32, i32, i32), matched: bool, content: &Display<'_>) {
        let Display { ref feedback, expertise, plans, .. } = *content;
        self.with_panel(Anchor::Right, || {
            let fragment = feedback.shards.and_then(|view| view.fragment_line());
            if let Some(plan) = plans.filter(|_| expertise.is_none_or(|v| v.badge_visible)) {
                let picked = u8::from(matched) | (u8::from(fragment.is_some_and(|v| v.3)) << 1);
                self.draw_mechanic(&plan.mechanics, picked);
            }
            if let Some((x, y, width, met)) = fragment {
                self.draw_underline(x, y, width, self.goal_brush(met));
            }
            self.draw_underline(x, y, width, self.goal_brush(matched));
        });
    }

    unsafe fn draw_equipment(
        &mut self,
        build: &BuildData,
        variant: &BuildVariant,
        affixes: [Option<&AffixView>; 2],
        feedback: Feedback,
    ) -> usize {
        if let [Some(a), Some(b)] = affixes {
            let (left, right) = if a.tooltip_header().x < b.tooltip_header().x { (a, b) } else { (b, a) };
            for (position, (index, _, core)) in left.stats.iter().enumerate() {
                if let Some(other) = left.paired_stat(position, right) {
                    self.draw_affix_link(left.rows[*index], right.rows[right.stats[other].0], *core);
                }
            }
        }
        for view in affixes.into_iter().flatten() {
            self.draw_affixes(view, build, variant);
        }
        if let Some(view) = affixes[0].filter(|_| self.affix_details) {
            match self.draw_affix_details(view, affixes[1], feedback, build, variant) {
                Ok(panel) => self.detail_panel = Some(panel),
                Err(hidden) => return hidden,
            }
        }
        0
    }

    unsafe fn draw_class_mechanic(&self, content: &Display<'_>) {
        let Display { ref feedback, plans, .. } = *content;
        if let Some(centered) = feedback.enchant_slots {
            self.with_panel(if centered { Anchor::Center } else { Anchor::Right }, || {
                for mark in feedback.mechanic_marks.marks.into_iter().flatten().filter(|m| m.matched()) {
                    let r = mark.rect;
                    let (rx, ry) = (r.w as f32 * 0.5, r.h as f32 * 0.5);
                    self.draw_enchant(r.x as f32 + rx, r.y as f32 + ry, rx, ry, true);
                }
            });
        } else if feedback.mechanic.is_some() {
            if let Some(plan) = plans {
                let evidence = feedback.mechanic_marks;
                self.with_panel(Anchor::Right, || {
                    self.draw_mechanic(&plan.mechanics, evidence.matches());
                    for mark in evidence.marks.into_iter().flatten() {
                        let r = mark.rect;
                        let y = (r.y + r.h + 4) as f32;
                        self.d2d_rt.FillRectangle(
                            &D2D_RECT_F {
                                left: r.x as f32,
                                top: y,
                                right: (r.x + r.w) as f32,
                                bottom: y + 3.,
                            },
                            self.goal_brush(mark.matched()),
                        );
                    }
                });
            }
        }
    }

    unsafe fn draw_warplan_mark(&self, mark: &crate::warplan::WarplanMark) {
        let Some(font) = &self.cached_skill_font else { return };
        let (x, y) = (mark.x as f32, mark.y as f32);
        let radius = mark.radius as f32;
        let px = self.cached_font_px as f32;
        let brush = self.rank_brush(mark.current, mark.target);
        let ring = D2D1_ELLIPSE { point: D2D_POINT_2F { x, y }, radiusX: radius, radiusY: radius };
        self.d2d_rt.DrawEllipse(&ring, brush, (radius / 12.0).max(1.5), None);
        let text = mark.badge();
        let width = (text.chars().count() as f32 * 0.78 + 0.85) * px;
        let top = y - radius - px * 1.25;
        let badge = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: x - width * 0.5, top, right: x + width * 0.5, bottom: top + px * 1.25 },
            radiusX: 4.0,
            radiusY: 4.0,
        };
        self.d2d_rt.FillRoundedRectangle(&badge, &self.brushes.badge_bg);
        let wide: Vec<_> = text.encode_utf16().collect();
        self.d2d_rt.DrawText(
            &wide,
            font,
            &badge.rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }

    // Leave the native socket visible. Outline just the text, without an
    // extra icon or badge. Scale the existing board font at low zoom.
    unsafe fn draw_glyph_name(&self, name: &str, r: RectI, matched: bool) {
        let Some(font) = &self.cached_skill_font else { return };
        let text: Vec<u16> = name.encode_utf16().collect();
        let scale = r.h as f32 / 20.;
        let mut previous = Matrix3x2::default();
        self.d2d_rt.GetTransform(&mut previous);
        self.push_clip(r);
        self.d2d_rt.SetTransform(&Matrix3x2 {
            M11: scale, M22: scale, M31: r.x as f32, M32: r.y as f32, ..Default::default()
        });
        let draw = |x, y, brush: &ID2D1SolidColorBrush| {
            let area = D2D_RECT_F { left: x, top: y, right: x + r.w as f32 / scale, bottom: y + 20. };
            self.d2d_rt.DrawText(&text, font, &area, brush, D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL);
        };
        for (x, y) in [(0., -1.), (-1., 0.), (1., 0.), (0., 1.)] {
            draw(x, y, &self.brushes.badge_bg);
        }
        draw(0., 0., self.goal_brush(matched));
        self.d2d_rt.SetTransform(&previous);
        self.d2d_rt.PopAxisAlignedClip();
    }

    unsafe fn draw_paragon_mark(&self, mark: &Mark, (x, y): (f32, f32)) {
        let center = D2D_POINT_2F { x, y };
        let stroke = mark.stroke();
        let radius = mark.radius();
        let brush = mark.active.map_or(&self.brushes.hud_idle, |v| self.goal_brush(v));
        match mark.kind {
            MarkKind::Glyph => {}
            MarkKind::Node => {
                // Keep the ring well inside the cell so the game's red
                // pre-connection markers at the cell edges stay visible.
                self.d2d_rt.DrawEllipse(
                    &D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius },
                    brush,
                    stroke,
                    None,
                );
            }
            MarkKind::Gate => {
                let reach = radius;
                let corners = [
                    D2D_POINT_2F { x, y: y - reach },
                    D2D_POINT_2F { x: x + reach, y },
                    D2D_POINT_2F { x, y: y + reach },
                    D2D_POINT_2F { x: x - reach, y },
                ];
                for i in 0..4 {
                    self.d2d_rt.DrawLine(corners[i], corners[(i + 1) % 4], brush, stroke, None);
                }
            }
        }
    }
}

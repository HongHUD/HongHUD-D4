//! Client art is cached per Direct2D target and trimmed without stretching.
use super::*;

impl Direct2DOverlay {
    fn artwork(&self, key: &str) -> Option<(ID2D1Bitmap, f32)> {
        if let Some(icon) = self.art_bitmaps.borrow().get(key) {
            return Some(icon.clone());
        }
        let img = image::load_from_memory(crate::scene_symbols::bytes(key)?)
            .ok()?
            .into_rgba8();
        let (mut x0, mut y0, mut x1, mut y1) = (img.width(), img.height(), 0, 0);
        for (x, y, _) in img.enumerate_pixels().filter(|(_, _, p)| p[3] > 8) {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let rgba = image::imageops::crop_imm(&img, x0, y0, w, h).to_image();
        let bmp = self.upload_icon(&rgba, w, h)?;
        let icon = (bmp, w as f32 / h as f32);
        let mut cache = self.art_bitmaps.borrow_mut();
        if cache.len() >= 96 {
            cache.clear();
        }
        cache.insert(key.to_owned(), icon.clone());
        Some(icon)
    }

    pub(super) unsafe fn draw_art(&self, key: &str, x: f32, y: f32, size: f32) {
        if let Some((bmp, ratio)) = self.artwork(key) {
            let (dx, dy) = (size * ratio.min(1.) / 2., size / ratio.max(1.) / 2.);
            let rect = D2D_RECT_F {
                left: x - dx,
                right: x + dx,
                top: y - dy,
                bottom: y + dy,
            };
            self.d2d_rt.DrawBitmap(
                &bmp,
                Some(&rect),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub(super) unsafe fn check(&self, x: f32, y: f32, brush: &ID2D1SolidColorBrush) {
        let points = [
            D2D_POINT_2F { x: x - 10., y },
            D2D_POINT_2F {
                x: x - 3.,
                y: y + 7.,
            },
            D2D_POINT_2F {
                x: x + 11.,
                y: y - 10.,
            },
        ];
        for (ink, width) in [(&self.brushes.badge_bg, 8.), (brush, 4.)] {
            for pair in points.windows(2) {
                self.d2d_rt.DrawLine(pair[0], pair[1], ink, width, None);
            }
        }
    }

    pub(super) unsafe fn draw_wheel(
        &self,
        plan: &crate::talisman::Plan,
        view: crate::talisman::View,
        card: Option<&AffixView>,
    ) {
        for (index, slot) in plan.slots.iter().enumerate() {
            let Some(goal) = slot else {
                continue;
            };
            let (x, y) = crate::talisman::LABELS[index];
            let size = if index == 0 {
                48
            } else if index == 4 {
                62
            } else {
                76
            };
            self.draw_art(
                &format!("talisman-{}", goal.icon),
                x as f32,
                y as f32,
                size as f32,
            );
            if view.confirmed(index, card) {
                self.check(
                    (x + size / 3) as f32,
                    (y + size / 3) as f32,
                    &self.brushes.green_ring,
                );
            }
            let max_w = if index == 0 { 136 } else { 216 };
            let w = (goal.name.chars().count() as i32 * self.cached_font_px + 16).clamp(56, max_w);
            let h = if goal.name.chars().count() as i32 * self.cached_font_px + 6 > w {
                42
            } else {
                23
            };
            self.draw_label(
                &goal.name,
                crate::matcher::RectI {
                    x: x - w / 2,
                    y: y + size / 2 + 2,
                    w,
                    h,
                },
                &self.brushes.white_ring,
            );
        }
    }
    // Light just the corners. The centre, rank badge and regular progress
    // stroke remain readable. The gold core requires actual slot evidence.
    pub(super) unsafe fn draw_enchant(&self, x: f32, y: f32, rx: f32, ry: f32, equipped: bool) {
        let unit = (rx.min(ry) / 32.).clamp(0.6, 2.);
        let core = if equipped { &self.brushes.gold_ring } else { &self.brushes.cyan_ring };
        for sx in [-1., 1.] {
            for sy in [-1., 1.] {
                let corner = D2D_POINT_2F {
                    x: x + sx * (rx + 4. * unit),
                    y: y + sy * (ry + 4. * unit),
                };
                for (ink, width, length) in [
                    (&self.brushes.enchant_glow, 8., 17.),
                    (&self.brushes.enchant_glow, 5., 16.),
                    (core, 2.8, 15.),
                    (&self.brushes.white_ring, 1.2, 8.),
                ] {
                    let dx = sx * length * unit;
                    let dy = sy * length * unit;
                    let stroke = width * unit;
                    self.d2d_rt.DrawLine(
                        D2D_POINT_2F { x: corner.x + sx * stroke * 0.5, ..corner },
                        D2D_POINT_2F { x: corner.x - dx, ..corner }, ink, stroke, None,
                    );
                    self.d2d_rt.DrawLine(
                        corner, D2D_POINT_2F { y: corner.y - dy, ..corner }, ink, stroke, None,
                    );
                }
            }
        }
    }

    // Keep the goal alongside the class panel. Relative to the right edge,
    // this space follows window moves and ultrawide resizes.
    pub(super) unsafe fn draw_mechanic(
        &self,
        plan: &crate::expertise::mechanics::Plan,
        matches: u8,
    ) {
        let (scale, left) = crate::ui_layout::Anchor::Right.mapping(self.width, self.height);
        let x = if left + 1316. * scale >= 0. {
            1464
        } else {
            1830
        };
        for (i, goal) in plan.goals.iter().enumerate() {
            let y = 376 + i as i32 * 108;
            let brush = self.goal_brush(i < 8 && matches & (1 << i) != 0);
            if let Some(key) = &goal.art {
                self.draw_art(key, x as f32, y as f32, 54.);
            }
            let w = (goal.name.chars().count() as i32 * self.cached_font_px + 20).clamp(90, 280);
            self.draw_label(
                &goal.name,
                crate::matcher::RectI {
                    x: x - w / 2,
                    y: y + 31,
                    w,
                    h: 26,
                },
                brush,
            );
        }
    }

    pub(super) unsafe fn draw_company(
        &self,
        plan: &crate::mercenary_panel::Plan,
        view: crate::mercenary_panel::View,
    ) {
        use crate::matcher::RectI;
        let (scale, left) = crate::ui_layout::Anchor::Right.mapping(self.width, self.height);
        let x = if left + 1300. * scale >= 0. {
            1460
        } else {
            1825
        };
        for (i, role) in ["雇佣", "增援"].into_iter().enumerate() {
            let Some((name, portrait)) = plan.portrait(i) else {
                continue;
            };
            let y = 356 + i as i32 * 492;
            let brush = self.goal_brush(view.member_met(i));
            self.draw_art(&format!("scene-{portrait}"), x as f32, y as f32, 88.);
            self.draw_label(
                &format!("{role} · {name}"),
                RectI {
                    x: x - 86,
                    y: y + 49,
                    w: 172,
                    h: 28,
                },
                brush,
            );
        }
        let Some(support) = &plan.support else {
            return;
        };
        let (skill, trigger) = view.reinforcement_met();
        self.draw_art(&format!("merc-{}", support.icon), x as f32 - 86., 974., 48.);
        self.draw_label(
            &support.name,
            RectI {
                x: x - 53,
                y: 959,
                w: 155,
                h: 30,
            },
            self.goal_brush(skill),
        );
        if let Some((icon, ref desc)) = support.trigger {
            self.draw_art(&format!("merc-{icon}"), x as f32, 1040., 48.);
            let h = 24 * ((desc.chars().count() as i32 + 14) / 15).clamp(1, 6) + 10;
            self.draw_label(
                desc,
                RectI {
                    x: x - 136,
                    y: 1070,
                    w: 272,
                    h,
                },
                self.goal_brush(trigger),
            );
        }
    }
}

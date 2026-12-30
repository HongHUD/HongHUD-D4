//! Skill-canvas clipping, bezel measurements, investment labels and fixed controls.
use super::*;
use crate::{matcher::RectI, runtime::Display};

impl Direct2DOverlay {
    pub(super) unsafe fn draw_skill_tree(
        &mut self,
        build: &BuildData,
        target: WindowTarget,
        pixels: Option<&[u8]>,
        content: &Display<'_>,
        game_class: Option<CharacterClass>,
    ) -> Option<String> {
        let m = &content.pose;
        if let Some(clip) = m.clip_rect {
            self.push_clip(clip);
        }
        let controls = crate::skill_progress::drawer::controls(
            target.width,
            target.height,
            m.view,
            content.skill_drawer,
        )
        .collect::<Vec<_>>();
        let summary =
            pixels.filter(|pixels| pixels.len() == target.width * target.height * 4).and_then(|pixels| {
                let frame = RimFrame { pixels, width: target.width, height: target.height };
                self.draw_skill_nodes(build, target, &frame, content, game_class, &controls)
            });
        if m.clip_rect.is_some() {
            self.d2d_rt.PopAxisAlignedClip();
        }

        // The skill canvas scrolls behind these fixed game controls.
        for rect in controls {
            self.push_clip(rect);
            self.d2d_rt.Clear(None);
            self.d2d_rt.PopAxisAlignedClip();
        }
        summary
    }

    unsafe fn draw_skill_nodes(
        &mut self,
        build: &BuildData,
        target: WindowTarget,
        frame: &RimFrame<'_>,
        content: &Display<'_>,
        game_class: Option<CharacterClass>,
        controls: &[RectI],
    ) -> Option<String> {
        let Display { pose: ref m, skill_cursor, ref feedback, plans, .. } = *content;
        let variant = &build.variants[self.variant_idx];
        let mut progress = crate::skill_progress::SkillFeedback::read(
            build,
            self.variant_idx,
            game_class.map(|class| class.id()),
            frame,
            m.view,
            feedback.bar_pose,
        );
        if let Some(reading) = &mut progress {
            reading.investment = feedback.investment;
        }
        let mut labels = skill_captions::Captions::new(build, self.variant_idx, m, target);
        for &rect in controls {
            labels.reserve(rect);
        }
        let clear = |rim| !controls.iter().any(|&rect| skill_captions::covered(rim, rect));
        let enchants = plans.filter(|_| {
            feedback.enchant_slots == Some(false) && game_class == Some(CharacterClass::Sorcerer)
        });
        for node in variant.nodes.iter().filter(|n| n.points > 0) {
            let shape = RimShape::for_node(node);
            let enchant = enchants.is_some_and(|p| p.mechanics.enchant_target(node));
            let (x, y) = m.canvas_to_screen(node.x, node.y);
            let nominal = shape.nominal_rim(x, y, m.scale);
            let visible = node_in_view(nominal, m.clip_rect, target) && clear(nominal);
            let located = if visible {
                frame
                    .locate_skill(shape, x, y, m.scale)
                    .or_else(|| progress.as_ref()?.recover_square(frame, node, x, y, m.scale, enchant))
            } else {
                None
            };
            let (rim, quality) = match located.filter(|&(rim, _)| clear(rim)) {
                Some((rim, quality)) => (Some(rim), quality),
                None => (None, 0.0),
            };
            let spent = rim.and_then(|r| progress.as_mut()?.inspect(frame, node, r, skill_cursor));
            self.rim_records.push(RimRecord {
                #[cfg(test)]
                measured: rim,
                #[cfg(test)]
                spent,
                id: node.id,
                name: node.name.clone(),
                kind: node.kind.clone(),
                shape: shape.label(),
                visible,
                nominal: [nominal.x, nominal.y, nominal.rx],
                rim: rim.map(|r| [r.x, r.y, r.rx, r.ry]),
                quality,
                stroke: rim.map(|r| r.stroke_width()).unwrap_or(0.0),
            });
            if let Some(rim) = rim {
                let brush = self.rank_brush(spent.and_then(|rank| rank.for_color(node.points)), node.points);
                if enchant {
                    self.draw_enchant(rim.x, rim.y, rim.rx, rim.ry, false);
                }
                self.draw_rim(rim, brush);
                let count = spent.map_or_else(|| "?".to_owned(), |rank| rank.to_string());
                let label = if rim.shape == RimShape::Square {
                    format!("{} {count}/{}", node.name, node.points)
                } else {
                    format!("{count}/{}", node.points)
                };
                labels.draw(self, rim, &label, brush);
            }
        }
        progress.and_then(|p| p.summary())
    }

    unsafe fn draw_rim(&self, rim: IconRim, brush: &ID2D1SolidColorBrush) {
        let stroke = rim.stroke_width();
        match rim.shape {
            RimShape::Square => {
                self.d2d_rt.DrawRectangle(
                    &D2D_RECT_F {
                        left: rim.x - rim.rx,
                        top: rim.y - rim.ry,
                        right: rim.x + rim.rx,
                        bottom: rim.y + rim.ry,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            RimShape::Diamond => {
                // A square rotated about the detected center keeps its 90° corner joins.
                let x = rim.rx * 0.5;
                let y = rim.ry * 0.5;
                self.d2d_rt.SetTransform(&Matrix3x2 {
                    M11: x,
                    M12: y,
                    M21: -x,
                    M22: y,
                    M31: rim.x,
                    M32: rim.y,
                });
                self.d2d_rt.DrawRectangle(
                    &D2D_RECT_F { left: -1.0, top: -1.0, right: 1.0, bottom: 1.0 },
                    brush,
                    stroke / x.hypot(y),
                    None,
                );
                self.d2d_rt.SetTransform(&Matrix3x2 { M11: 1.0, M22: 1.0, ..Default::default() });
            }
            RimShape::Circle => {
                self.d2d_rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: rim.x, y: rim.y },
                        radiusX: rim.rx,
                        radiusY: rim.ry,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
        }
    }
}

/// Skip the bezel search for nodes the canvas clip or the window bounds already hide.
fn node_in_view(rim: IconRim, clip: Option<crate::matcher::RectI>, target: WindowTarget) -> bool {
    let reach = rim.rx.max(rim.ry) * 1.35;
    if rim.x < -reach
        || rim.y < -reach
        || rim.x > target.width as f32 + reach
        || rim.y > target.height as f32 + reach
    {
        return false;
    }
    match clip {
        Some(c) => {
            rim.x + reach >= c.x as f32
                && rim.y + reach >= c.y as f32
                && rim.x - reach <= (c.x + c.w) as f32
                && rim.y - reach <= (c.y + c.h) as f32
        }
        None => true,
    }
}

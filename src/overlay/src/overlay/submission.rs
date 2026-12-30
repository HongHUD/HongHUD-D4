//! Binding and presentation belong to the current draw target, including fallback passes.
use super::*;
use crate::runtime::Display;

impl Direct2DOverlay {
    pub(super) unsafe fn bind_equipment_dc(&mut self, build: &BuildData, content: &Display<'_>) -> bool {
        let feedback = &content.feedback;
        // A tooltip over another panel must not truncate the panel.
        let upper = (feedback.runes.is_none()
            && feedback.talisman.is_none()
            && !self.affix_details
            && !content.pose.locked
            && feedback.bounds.iter().any(Option::is_some))
        .then(|| {
            let bottom = self.height * 3 / 5;
            let scale = (self.height as f32 / 1152.0).clamp(0.65, 2.5);
            let variant = &build.variants[self.variant_idx];
            bottom >= 52
                && content.affixes.into_iter().flatten().all(|view| {
                    view.highlighted_rows()
                        .chain(card_markers(view, build, variant, scale))
                        .all(|r| r.y + r.h + 2 <= bottom)
                })
        });
        if let Some(bottom) = self.equipment_dc.binding(self.height, upper) {
            let rect = RECT { left: 0, top: 0, right: self.width, bottom };
            if self.dc_target.BindDC(self.mem_dc, &rect).is_err() {
                self.equipment_dc = EquipmentDc::default();
                return false;
            }
        }
        true
    }

    pub(super) unsafe fn end_draw(&mut self) -> bool {
        if let Err(error) = self.d2d_rt.EndDraw(None, None) {
            #[cfg(test)]
            eprintln!("EndDraw failed (composed={}): {error:?}", self.board_target_active);
            if error.code() == windows::Win32::Foundation::D2DERR_WRONG_RESOURCE_DOMAIN {
                crate::telemetry::count("render_wrong_resource_domain");
                self.prism_bitmaps.get_mut().clear();
                self.art_bitmaps.get_mut().clear();
                self.target_card.target_changed();
            }
            if !self.board_target_active {
                crate::telemetry::count("dc_end_draw_failed");
            }
            self.equipment_dc = EquipmentDc::default();
            if self.board_target_active {
                self.composition_failed("composition_end_draw_failed");
            }
            return false;
        }
        true
    }

    // The caller has already ended drawing and rechecked the target window.
    pub(super) unsafe fn present(&mut self, target: WindowTarget) -> bool {
        if self.board_target_active {
            use crate::paragon_surface::PresentError;
            match self.board_surface.as_ref().unwrap().present() {
                Ok(()) => {
                    if self.failures > 0 {
                        crate::telemetry::count("composition_recovered");
                    }
                    self.failures = 0;
                }
                Err(PresentError::CardLayer) => {
                    self.retry_card = true;
                    return false;
                }
                Err(PresentError::Main) => {
                    self.composition_failed("composition_present_failed");
                    return false;
                }
            }
        } else if !self.present_layered(target) {
            return false;
        }
        self.set_window_active(true);
        true
    }

    unsafe fn present_layered(&self, target: WindowTarget) -> bool {
        let screen_dc = GetDC(HWND::default());
        let pt_dst = POINT { x: target.left, y: target.top };
        let pt_src = POINT { x: 0, y: 0 };
        let sz = SIZE { cx: self.width, cy: self.height };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let presented = UpdateLayeredWindow(
            self.hwnd,
            screen_dc,
            Some(&pt_dst),
            Some(&sz),
            self.mem_dc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .is_ok();
        ReleaseDC(HWND::default(), screen_dc);
        presented
    }
}

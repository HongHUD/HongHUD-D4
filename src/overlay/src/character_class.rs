//! Client controls used for page and input routing.
//! A ClassFrame is just a view of the current client pixels, with no player state.
mod disconnect;
mod selection;
#[cfg(test)]
pub(crate) use selection::fixtures::draw as draw_selection;

pub(crate) use crate::build_data::class_mechanics::CharacterClass;

#[derive(Clone, Copy)]
pub(crate) struct ClassFrame<'a> {
    pub(crate) gpu: Option<crate::capture::Evidence>,
    // Optional target supplied by the selected guide, never inferred from pixels.
    pub(crate) mechanic: Option<CharacterClass>,
    pixels: &'a [u8],
    width: usize,
    height: usize,
    scale: f32,
}

impl<'a> ClassFrame<'a> {
    pub(crate) fn new(pixels: &'a [u8], width: usize, height: usize) -> Option<Self> {
        if width < 320 || height < 240 || width.checked_mul(height).and_then(|n|n.checked_mul(4)) != Some(pixels.len()) {
            return None;
        }
        Some(Self {
            pixels,
            width,
            height,
            gpu: None,
            mechanic: None,
            scale: height as f32 / 1152.0,
        })
    }

    pub(crate) fn gpu_templates(width: usize, height: usize) -> Vec<u32> {
        // Only geometry is needed to resample the native art.
        let layout = Self { pixels: &[], width, height, scale: height as f32 / 1152., gpu: None, mechanic: None };
        let mut words = vec![0; 544];
        selection::templates(layout, &mut words);
        disconnect::templates(layout, &mut words);
        words
    }

    fn rgb(self, x: f32, y: f32) -> [i16; 3] {
        let x = (x * self.scale).round() as i32;
        let y = (y * self.scale).round() as i32;
        if x < 0 || x as usize >= self.width || y < 0 || y as usize >= self.height {
            return [0; 3];
        }
        let i = (y as usize * self.width + x as usize) * 4;
        [
            self.pixels[i + 2].into(),
            self.pixels[i + 1].into(),
            self.pixels[i].into(),
        ]
    }

    fn luma(self, x: f32, y: f32) -> i16 {
        let [r, g, b] = self.rgb(x, y);
        (3 * r + 6 * g + b) / 10
    }

    pub(crate) fn activity_panel_visible(self) -> bool {
        // The left activity panel has a pale title strip between dark rails and a
        // dark diamond at each end. Sample clear of the localized title.
        let strip = [128.0, 200.0, 264.0, 484.0, 568.0, 628.0]
            .into_iter()
            .filter(|&x| {
                let center = self.luma(x, 106.0);
                center >= 105 && center - self.luma(x, 72.0).max(self.luma(x, 142.0)) >= 60
            })
            .count();
        // Both ornaments shift together with the width of the title strip.
        strip >= 5 && [(77.0, 106.0), (67.0, 110.0)].into_iter().any(|(left, y)| {
            [left, 750.0 - left].into_iter().all(|x| {
                self.luma(x, y - 13.0).min(self.luma(x, y + 13.0)) - self.luma(x, y) >= 40
            })
        })
    }

    fn panel(self) -> crate::paragon::Frame<'a> {
        crate::paragon::Frame {
            pixels: self.pixels,
            width: self.width,
            height: self.height,
        }
    }

    pub(crate) fn prompts(self) -> crate::capture::prompts::Prompts {
        self.gpu.map(|g| g.prompts).unwrap_or_default()
    }

    // When GPU evidence is available, never turn a single visible shoulder
    // into an unshifted emblem. Closing X is independent keyboard evidence.
    fn emblem_anchors(self) -> Option<[f32; 2]> {
        use crate::capture::prompts::Strip;
        // MainInGameMenu (142317) uses 65-wide items and -2 spacing in
        // 1200-high units. A seasonal tab can be present at the right end.
        const PITCH: f32 = (65. - 2.) * 1440. / 1200.;
        match self.prompts().nav {
            nav @ Strip::Xbox(_) => {
                let inset =
                    (self.width as f32 - nav.first_icon(self.height)?) * 1440. / self.height as f32;
                // The shoulder already includes the current number of tabs.
                Some([(2560. - inset + PITCH).round(); 2])
            }
            Strip::Uncertain => None,
            Strip::Absent
                if self.gpu.is_none() && crate::ui_layout::shoulder_tabs(&self.panel()) =>
            {
                Some([2293. - 55.; 2])
            }
            Strip::Absent => {
                // A hover label may cover the close button. Require the
                // actual equipment controls or paired skill tabs in its place.
                let panel = self.character_panel_visible()
                    || (self.has_bag_art() && self.equipment_tab_selected())
                    || matches!(self.panel().tree_tab_at(false, self.prompts().tree),
                        Some(crate::paragon::CharacterTab::Skills(_)));
                panel.then_some([2293., 2293. - PITCH])
            }
        }
    }

    pub(crate) fn bag(self) -> Option<crate::ui_layout::BagTabs> {
        self.gpu.map_or_else(|| crate::ui_layout::BagTabs::locate(&self.panel()), |g| g.bag)
    }

    pub(crate) fn bag_scores(self) -> [Option<f32>; 5] {
        self.bag().map_or([None; 5], |tabs| tabs.scores)
    }

    pub(crate) fn has_bag_art(self) -> bool {
        self.bag().is_some()
    }

    pub(crate) fn socketables_visible(self) -> bool {
        use crate::capture::prompts::Strip;
        let Some(tabs) = self.bag() else { return false };
        // The dim, inactive pane in a two-panel view can still show the
        // selected category. Require its diamond as well as both red rails.
        if tabs.selected != Some(3) || self.prompts().bag == Strip::Uncertain
            || (self.prompts().vendor != Strip::Absent && self.controller_card_source_left() != Some(false))
        {
            return false;
        }
        let cx = self.width as f32 / self.scale - (215. + tabs.shift) * 0.8;
        [-3., 0., 3.].into_iter().any(|dx| self.luma(cx + dx, 741.) >= 115)
    }

    // On a dim panel the curved red rim can fall below the usual threshold.
    // Require both arms of the X to contrast with the red plate in all four
    // quadrants. Only use this after independent panel classification.
    pub(crate) fn mouse_close_visible(self) -> bool {
        if self.character_panel_visible() {
            return true;
        }
        let center = self.width as f32 / self.scale - 21.;
        // Standalone panels and the shared menu have different side insets.
        [0., -1., 1., -2., 2., -3., 3.].into_iter()
            .any(|dx| self.close_cross(center + dx, 80.))
    }

    fn close_cross(self, cx: f32, cy: f32) -> bool {
        let at = |x, y| self.rgb(cx + x, cy + y);
        let backdrop = [(-6., 0.), (6., 0.), (0., -6.), (0., 6.)].map(|(x, y)| at(x, y));
        let red_plate = backdrop.iter().filter(|&&[r, g, b]| {
            let red = r - g.max(b);
            red >= 8 && red * 3 >= r
        }).count();
        if red_plate < 3 {
            return false;
        }
        let green = backdrop.iter().map(|p| p[1]).sum::<i16>() / 4;
        let [r, g, b] = at(0., 0.);
        let contrast = g - green;
        if contrast < 25 || r < g || b <= green {
            return false;
        }
        let cross = [-1., 1.].into_iter().all(|dx| {
            [-1., 1.].into_iter().all(|dy| {
                [3., 4., 5., 6.].into_iter().filter(|&d| {
                    let [r, g, b] = at(dx * d, dy * d);
                    (g - green) * 2 >= contrast && r >= g && (b - green) * 3 >= contrast
                }).count() >= 3
            })
        });
        cross && (contrast >= 55 || self.title_keycap())
    }

    // Pale key with an inked interior and four darker edges. Search for the
    // actual rim, since the scenery immediately outside can itself be bright.
    // All offsets in this probe are 1200-high UI units, not key codes.
    fn keycap(self, cx: f32, cy: f32) -> bool {
        let unit = 1152. / 1200.;
        let at = |x: f32, y: f32| self.rgb((cx + x) * unit, (cy + y) * unit);
        let edge = |x, y| {
            let [r, g, b] = at(x, y);
            g >= 95 && (r - g).abs() <= 30 && (b - g).abs() <= 36
                && [1.2, 1.35, 1.5, 1.7].into_iter().any(|k| g - at(x * k, y * k)[1] >= 45)
        };
        if ![-1., 1.].into_iter().all(|side| {
            [-4., 0., 4.].into_iter().filter(|&v| {
                edge(side * 7., v) && edge(v, side * 7.5)
            }).count() >= 2
        }) {
            return false;
        }
        let level = at(0., -7.5)[1];
        let ink = (-2..=2).flat_map(|j| (-2..=2).map(move |i| (i, j)))
            .filter(|&(x, y)| level - at(2. * x as f32, 2. * y as f32)[1] >= 45)
            .count();
        (3..=18).contains(&ink)
    }

    pub(crate) fn title_keycap(self) -> bool {
        // MenuTitle_Prompt follows the localized title in a 280-unit container.
        let right = self.width as f32 * 1200. / self.height as f32;
        (400..=680).step_by(2).any(|inset| {
            [29., 31., 33.].into_iter().any(|cy| self.keycap(right - inset as f32, cy))
        })
    }

    // A hover label can hide the close button. Check the sidebar's own
    // Legend/KBM_Stack button rails and corroborate with ActionBar keycaps.
    // Neither the HUD nor the legend alone can identify the active panel.
    pub(crate) fn tree_mouse_controls(self) -> bool {
        let Some(bar) = self.gpu.and_then(|g| g.bar_pose) else { return false };
        if bar.client != [self.width, self.height] { return false; }
        let unit = 1152. / 1200.;
        let mid = self.width as f32 / self.scale - 384. * unit;
        // The centered legend may show one or two buttons (min width 150).
        let red = |dx: f32, bottom: f32| {
            let [r, g, b] = self.rgb(mid + dx * unit, 1152. - bottom * unit);
            r - g.max(b) >= 32
        };
        let button = (-14..=14).filter(|&i| {
            let x = i as f32 * 4.;
            [15., 45.].into_iter().all(|y| [-2., 0., 2.].into_iter().any(|d| red(x, y + d)))
                && !red(x, 6.) && !red(x, 55.)
        }).count() >= 20;
        let s = 1200. / self.height as f32;
        button && bar.slot_bounds[..4].iter().flatten().filter(|&&[x, y, w, h]| {
            let cx = (x as f32 + w as f32 * 0.5) * s;
            let cy = (y + h) as f32 * s + 19.;
            (-2..=2).any(|dy| (-2..=2).any(|dx| self.keycap(cx + dx as f32, cy + dy as f32)))
        }).count() >= 3
    }

    pub(crate) fn mouse_bag_visible(self) -> bool {
        self.bag().is_some_and(|tabs| tabs.mouse_layout())
    }

    pub(crate) fn equipment_tab_selected(self) -> bool {
        self.panel().equipment_tab(self.prompts().nav).is_some()
    }

    pub(crate) fn controller_card_source_left(self) -> Option<bool> {
        use crate::capture::prompts::Strip;
        let prompts = self.prompts();
        // Both panes contain items. The presence of the bag does not
        // identify the source of a crafting or stash tooltip.
        if prompts.vendor != Strip::Absent {
            return self.panel().controller_source_left(prompts.vendor);
        }
        (matches!(prompts.nav, Strip::Xbox(_)) && self.equipment_visible()).then_some(false)
    }

    // The runtime already masks the Xbox pointer. A controller source is
    // only an ordering hint for the rail search, never a hovered bag cell.
    pub(crate) fn equipment_pointer(self, cursor: (i32, i32)) -> (i32, i32) {
        if self.gpu.is_some() {
            if cursor.0 >= 0 { return cursor; }
            return match self.controller_card_source_left() {
                Some(true) => (0, -1),
                Some(false) => (self.width as i32 - 1, -1),
                None => (-1, -1),
            };
        }
        // Legacy CPU-only callers have no strip evidence.
        if self.bag().is_some_and(|t| t.selected == Some(1) && !t.mouse_layout())
            && self.equipment_visible()
        {
            (self.width as i32 - (711.0 * self.scale).round() as i32, -1)
        } else {
            cursor
        }
    }

    pub(crate) fn equipment_visible(self) -> bool {
        // The bag header and its red sort circle are below the paper doll.
        // Their locations are shared by both character-tab arrangements.
        let right = self.width as f32 / self.scale;
        let red = |x, y| {
            let [r, g, b] = self.rgb(x, y);
            r >= 93 && r - g >= 38 && r - b >= 45
        };
        let red_sort = [741.0, 746.0, 751.0]
            .into_iter()
            .flat_map(|y| [-10.0, -6.0, 0.0, 6.0, 10.0].map(|x| (x, y)))
            .filter(|&(x, y)| red(right - 711.0 + x, y))
            .count();
        let tab_is_red = if self.gpu.is_some() {
            self.equipment_tab_selected()
        } else {
            [214.0, 274.0, 320.0].into_iter().any(|x| {
                [21.0, 26.0, 31.0]
                    .into_iter()
                    .filter(|&y| red(right - x - 14.0, y) && red(right - x + 14.0, y))
                    .count()
                    >= 2
            })
        };
        // A comparison may cover the sort control. The active gear category
        // is independent of the top strip and of the current focus rectangle.
        let category = self.bag().is_some_and(|tabs| tabs.selected == Some(1));
        (red_sort >= 6 || category) && tab_is_red
    }

    /// The stash has no character tabs. When a comparison covers the chest
    /// header, the bag's sort button and selected category remain visible.
    pub(crate) fn stash_visible(self) -> bool {
        let right = self.width as f32 / self.scale;
        let red = |x, y| {
            let [r, g, b] = self.rgb(x, y);
            r >= 54 && r - g > 38 && r - b > 38
        };
        let red_edges = |x: f32, y: f32, spread: f32| {
            [-6.0, 0.0, 6.0].into_iter()
                .filter(|dy| red(x - spread, y + dy) && red(x + spread, y + dy))
                .count() >= 2
        };
        let gear = self.bag().filter(|tabs| tabs.selected == Some(1));
        let bag = red_edges(right - 715.0, 739.0, 10.0) && gear.is_some();
        let chest = red_edges(90.0, 253.0, 10.0)
            && (0..7).any(|i| red_edges(175.0 + 66.0 * i as f32, 181.0, 23.0));
        // Controller stash replaces the sort circle with a top-center LB/RB
        // Withdraw/Deposit bar while keeping the right-side bag category icon
        // visible (dimmed when browsing the chest).
        let mid = right / 2.0;
        let controller_top = [-54.0, 54.0].into_iter().any(|offset| {
            [18.0, 22.0, 26.0]
                .into_iter()
                .filter(|&y| red(mid + offset - 24.0, y) && red(mid + offset + 24.0, y))
                .count()
                >= 2
        });
        let controller_bag = gear.is_some_and(|tabs| !tabs.mouse_layout());
        bag || chest || (controller_top && controller_bag)
    }

    // Look for straight frame edges, including on empty or dimmed slots.
    fn slot_rim(self, inset: f32, top: f32, bottom: f32) -> bool {
        let center = self.width as f32 / self.scale - inset;
        let rail = |y| {
            (-4..=4).any(|dy| {
                let y = y + dy as f32;
                let mut rising = 0;
                let mut falling = 0;
                for n in -5..=5 {
                    let x = center + n as f32 * 4.0;
                    let delta = self.luma(x, y + 2.0) - self.luma(x, y - 2.0);
                    rising += usize::from(delta >= 5);
                    falling += usize::from(delta <= -5);
                }
                rising.max(falling) >= 9
            })
        };
        rail(top) && rail(bottom)
    }

    pub(crate) fn gear_column_visible(self) -> bool {
        // Coordinates are in 1152-high layout units, anchored to the right edge.
        // The weapon frame is larger and separated from the five armor slots.
        let armor = [(83., 178.), (184., 279.), (285., 380.), (386., 481.),
                     (487., 582.), (590., 699.)];
        let jewelry = [(191., 284.), (292., 385.), (393., 486.)];
        let column = |inset: f32, slots: &[(f32, f32)]| {
            [0., -8., 8.].into_iter().any(|dx|
                slots.iter().all(|&(top, bottom)| self.slot_rim(inset + dx, top, bottom)))
        };
        let rings = column(65., &jewelry);
        if !self.gpu.is_some_and(|g| g.hud.is_some()) {
            return rings || column(451., &armor);
        }
        // Floor tiles can line up with an entire dim column. If the full HUD
        // is present, require a second column or an independent panel control.
        // A corner HUD or a wide client can leave the HUD visible behind a bag.
        let gear = column(451., &armor);
        if rings == gear {
            return rings;
        }
        self.character_panel_visible() || self.has_bag_art()
            || self.prompts().nav.center().is_some()
            || (self.gpu.is_none() && crate::ui_layout::shoulder_tabs(&self.panel()))
    }

    // An active tab must match the specific control requested by this guide.
    pub(crate) fn mechanic_tab(self) -> Option<CharacterClass> {
        let guide = self.mechanic?;
        let anchors = self.emblem_anchors()?;
        let count = if anchors[0] == anchors[1] { 1 } else { 2 };
        crate::scene_symbols::mechanic_tab(&self.panel(), &anchors[..count], guide)
            .then_some(guide)
    }

    pub(crate) fn character_panel_visible(self) -> bool {
        // On wider windows the right-side panel can leave both globes visible.
        // Its red close button has a bright cross between the two red edges.
        let x = self.width as f32 / self.scale - 21.0;
        // Pixel rounding can move the outer samples off the curved rim.
        // Count each band once, even when both nearby rows match.
        let rows = [[70.0, 72.0], [74.0, 74.0], [90.0, 88.0]];
        let [r, g, b] = self.rgb(x, 80.0);
        r >= 130
            && g >= 115
            && b >= 95
            && rows
                .into_iter()
                .filter(|band| {
                    band.iter().any(|&y| [-10.0, 10.0].into_iter().all(|dx| {
                        let [r, g, b] = self.rgb(x + dx, y);
                        r >= 85 && r - g >= 35 && r - b >= 35
                    }))
                })
                .count()
                >= 2
    }
}

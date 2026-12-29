//! Verify the active branch using the selected tab and the matching caption.
use super::{differences, Mouse};

// Activities_Container (2372171) is 784 wide; WarPlanActivities_Default
// (2518074) is 780 wide with a -3 right inset. Nine 48 x 52 tabs, gap 5.
pub(super) fn activity_tab(index: usize, sidebar: bool) -> i32 {
    (index as i32 - 4) * (48 + 5) - if sidebar { 780 / 2 - 3 } else { 784 / 2 }
}
pub(super) const TAB_Y: i32 = 70 + 85 - 10 - 52 / 2;

// The observed mouse layout shows the whole tree. Its two-dimensional
// catalog transform differs from the controller's scrollable viewport.
// Samples below use reference pixels relative to the right edge at 1152p.
pub(super) const TABS: [(&str, [u32; 8], [u32; 8]); 9] = [
    (
        "Warplans_General",
        [
            0x2150488a, 0x6358099a, 0xfbde0b5e, 0x335e0a1a, 0x33da0bdf, 0x6b9a0bcd, 0x23d6081f, 0x00140095,
        ],
        [
            0x00000000, 0x635a519a, 0xfbdec35e, 0x335e421a, 0x33da43df, 0x639a43cd, 0xaa96580d, 0x26154091,
        ],
    ),
    (
        "Warplans_Whispers",
        [
            0x0012124a, 0x001423da, 0x001743da, 0x001f035e, 0x001d23de, 0x001413cb, 0x0010fada, 0x0000429a,
        ],
        [
            0x00000000, 0x001623db, 0x001743da, 0x0016435e, 0x001f27de, 0x001713cb, 0x00161ada, 0x001aeade,
        ],
    ),
    (
        "Warplans_NightmareDungeons",
        [
            0x0040420a, 0x005f2bdf, 0x00e4fbde, 0x03cc2bcb, 0x03cc6bc4, 0x03c43bca, 0x0224ab84, 0x04044363,
        ],
        [
            0x00000000, 0x005f6bdf, 0x00e4fbde, 0x01c4fbdf, 0x03ccebc4, 0x03c4fbca, 0x03e4ab0d, 0x0504e7a2,
        ],
    ),
    (
        "Warplans_Helltide",
        [
            0x00040008, 0x001ffa4c, 0x001f0bdf, 0x001f10dc, 0x001ef8dc, 0x001913ec, 0x001113c5, 0x00110858,
        ],
        [
            0x00000000, 0x001ef84c, 0x001f4bdf, 0x001f50dc, 0x001ef2dc, 0x001953ec, 0x001853c5, 0x0011f15c,
        ],
    ),
    (
        "Warplans_Undercity",
        [
            0x00081104, 0x0018220e, 0x000b431f, 0x001c035f, 0x0018231f, 0x000a131f, 0x001dfb15, 0x00164311,
        ],
        [
            0x00000000, 0x001a200e, 0x000b431f, 0x001a479d, 0x001a221f, 0x000a131f, 0x001d1b5f, 0x0010eb1f,
        ],
    ),
    (
        "Warplans_BossLair",
        [
            0x00121086, 0x001e124c, 0x001d0352, 0x001e419e, 0x001f7196, 0x001f401f, 0x000a4a5e, 0x00144a24,
        ],
        [
            0x00000000, 0x001e904c, 0x001e2252, 0x001f7196, 0x001f7196, 0x001c501f, 0x000e524e, 0x00145215,
        ],
    ),
    (
        "Warplans_InfernalHordes",
        [
            0x0004200a, 0x001ffa5a, 0x001f7bcf, 0x001f78cf, 0x001e78dc, 0x00197bfe, 0x0019e3cd, 0x0011c848,
        ],
        [
            0x00002000, 0x001ef85a, 0x001f7bcf, 0x001ff8cf, 0x001efadc, 0x00197bfe, 0x00186bdf, 0x0011d149,
        ],
    ),
    (
        "Warplans_Pit",
        [
            0x00000284, 0x000003df, 0x000003bf, 0x000003c1, 0x000003df, 0x000003bf, 0x000003dd, 0x0000035a,
        ],
        [
            0x00000004, 0x000003df, 0x000003bf, 0x000003d7, 0x000003df, 0x000003bf, 0x000003dd, 0x0000035b,
        ],
    ),
    (
        "Warplans_Seasonal_General",
        [
            0x200a1004, 0xfa4252df, 0x4bd56bde, 0x7bd1317f, 0x4a5b73d6, 0x2b912bcf, 0x985323f6, 0x31882284,
        ],
        [
            0x00000000, 0xfa4210ff, 0x6bd563de, 0x6bd52fdf, 0x6a5b71d6, 0x3b91a1cf, 0xf853a9ee, 0x71992384,
        ],
    ),
];

impl Mouse<'_> {
    pub(super) fn branch(&self) -> Option<&'static str> {
        // Require agreement of selected tab and its zh-CN caption. The
        // catalog can be reordered or lack one tree, so never index into it.
        let mut chosen = None;
        for (i, (key, low, native)) in TABS.iter().enumerate() {
            let scale = self.0.height as f32 / 1200.;
            let center = activity_tab(i, self.0.sidebar);
            let mut votes = 0;
            for dy in (-20..=20).step_by(3) {
                let y = ((TAB_Y + dy) as f32 * scale).round() as i32;
                for dx in [-18, 18] {
                    let x = self.0.width + ((center + dx) as f32 * scale).round() as i32;
                    let [r, g, b] = self.0.color(x, y);
                    votes += i32::from(r - g.max(b) > 22);
                }
            }
            if votes >= 14 && chosen.replace((*key, low, native)).is_some() {
                return None;
            }
        }
        let (key, low, native) = chosen?;
        let title = self.fingerprint([1628, 171, 135, 23], |x, y| self.gray(x, y) >= 115);
        if differences(&title, low).min(differences(&title, native)) <= 14 {
            return Some(key);
        }
        // Fractional window sizes shift thin glyphs across sample boundaries.
        // Compare both reference rasters at nearby pixel phases, and require
        // the selected tab to beat every other title (including short names).
        let threshold = if self.dimmed() { 45 } else { 75 };
        let mut scores = [u32::MAX; 9];
        // The caption has more left padding on the single-panel page,
        // independent of the activity strip and of the tree below it.
        let left = if self.0.sidebar { 1630 } else { 1628 };
        for dy in -1..=1 {
            for dx in -2..=2 {
                let title = self.fingerprint([left, 171, 135, 23], |x, y| {
                    let (u, v) = self.pos(x, y);
                    self.0.light(u + dx, v + dy) >= threshold
                });
                for (score, (_, low, native)) in scores.iter_mut().zip(TABS.iter()) {
                    *score = (*score)
                        .min(differences(&title, low))
                        .min(differences(&title, native));
                }
            }
        }
        let i = TABS.iter().position(|t| t.0 == key)?;
        let error = scores[i];
        scores[i] = u32::MAX;
        let ink: u32 = [low, native]
            .iter()
            .map(|mask| mask.iter().map(|r| r.count_ones()).sum::<u32>())
            .min()?;
        (error <= ink / 2 + 8 && error + 8 <= *scores.iter().min()?).then_some(key)
    }
}

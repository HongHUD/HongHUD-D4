//! Read the branch level, available points and node rank independently of targets.
use super::{differences, Frame, Mouse, Rim};

impl Mouse<'_> {
    pub(super) fn level(&self) -> Option<u32> {
        // Numerator plus slash and part of the denominator, independent of
        // branch identity. Unknown digit shapes do not become a zero level.
        const LEVELS: [(u32, [u32; 14]); 6] = [
            (
                3,
                [
                    0x20e180fc, 0x20e18186, 0x10f0c186, 0x10d8c100, 0x10c06180, 0x10c06180, 0x10c060e0,
                    0x10c020e0, 0x10c02100, 0x10c01100, 0x10c01100, 0x10c01106, 0x20c019ce, 0x20c018fc,
                ],
            ),
            (
                1,
                [
                    0x3fd8060, 0x20d8070, 0x20cc078, 0x4c06c, 0x1006060, 0x1806060, 0x1806060, 0x802060,
                    0xc02060, 0x401060, 0x601060, 0x601060, 0x201860, 0x201860,
                ],
            ),
            (
                3,
                [
                    0x3fd80fc, 0x20d8186, 0x20cc186, 0x4c100, 0x1006180, 0x1806180, 0x18060e0, 0x8020e0,
                    0xc02100, 0x401100, 0x601100, 0x601106, 0x2019ce, 0x2018fc,
                ],
            ),
            (
                2,
                [
                    0x3fd81fc, 0x20d818c, 0x20cc106, 0x4c106, 0x1006100, 0x1806180, 0x1806180, 0x8020c0,
                    0xc02060, 0x401020, 0x601010, 0x601018, 0x2019fe, 0x2019fe,
                ],
            ),
            (
                0,
                [
                    0x3fd80fc, 0x20d818c, 0x20cc106, 0x4c106, 0x1006106, 0x1806106, 0x1806106, 0x802106,
                    0xc02106, 0x401106, 0x601106, 0x601106, 0x2019dc, 0x2018f8,
                ],
            ),
            (
                10,
                [
                    0x203f060, 0x2021070, 0x21061878, 0x2106186c, 0x1861860, 0x1861860, 0x1861860, 0xc61860,
                    0xc61860, 0x661860, 0x661860, 0x661860, 0x233060, 0x21e060,
                ],
            ),
        ];
        const NATIVE: [(u32, [u32; 14]); 6] = [
            (
                3,
                [
                    0x10078, 0x20c180f8, 0x30b08184, 0x30988300, 0x30808300, 0x30804180, 0x308040e0,
                    0x308060e0, 0x30806180, 0x30806300, 0x30803300, 0x30803304, 0x30801b84, 0x2080198c,
                ],
            ),
            (
                1,
                [
                    0x7f90040, 0x7f98060, 0x6088058, 0x2008048, 0x3008040, 0x3004040, 0x1804040, 0x1806040,
                    0x806040, 0x806040, 0x403040, 0x403040, 0x401840, 0x601840,
                ],
            ),
            (
                3,
                [
                    0x7f90078, 0x7f980f8, 0x6088184, 0x2008300, 0x3008300, 0x3004180, 0x18040e0, 0x18060e0,
                    0x806180, 0x806300, 0x403300, 0x403304, 0x401b84, 0x60198c,
                ],
            ),
            (
                2,
                [
                    0x7f90070, 0x7f981f8, 0x6088304, 0x2008304, 0x3008300, 0x3004300, 0x1804180, 0x1806080,
                    0x8060c0, 0x806040, 0x403030, 0x403018, 0x401808, 0x601bfc,
                ],
            ),
            (
                0,
                [
                    0x7f90070, 0x7f980f8, 0x6088304, 0x2008304, 0x3008304, 0x3004304, 0x1804304, 0x1806304,
                    0x806304, 0x806304, 0x403304, 0x403304, 0x401984, 0x601998,
                ],
            ),
            (
                10,
                [
                    0x401c040, 0x603f060, 0x3041858, 0x23041848, 0x3041840, 0x1841840, 0x1841840, 0x841840,
                    0x841840, 0x841840, 0x441840, 0x441840, 0x661840, 0x677040,
                ],
            ),
        ];
        let read = std::array::from_fn(|j| {
            let mut row = 0;
            for i in 0..30 {
                row |= u32::from(self.gray(1939 + i, 204 + j as i32) >= 110) << i;
            }
            row
        });
        let mut known = LEVELS.iter().chain(&NATIVE).filter(|(_, glyph)| differences(glyph, &read) <= 9);
        let level = known.next()?.0;
        known.all(|(other,_)| *other==level).then_some(level)
    }

    pub(super) fn available(&self) -> Option<u32> {
        let zero = self.fingerprint([1418, 216, 17, 25], |x, y| self.red(x, y) >= 85);
        let masks = [
            [0x00000000, 0x03f81f00, 0x3fe007f0, 0x3f8007fc, 0x3f8007fc, 0x3fe007fc, 0x0fe01fc0, 0x007ff800],
            [0x00007800, 0x03fe07f0, 0x0ff807f0, 0x3ff807fc, 0x3ff807fc, 0x0ff807f0, 0x03f807f0, 0x001ff800],
        ];
        (self.red(1426,229)<40 && masks.iter().any(|m|differences(&zero,m)<=14)).then_some(0)
    }

    // Node badges in the game read current/max. They are separate from
    // the author-provided target. Verify the full fraction and its denominator.
    pub(super) fn rank(&self, rim: Rim, max: u32, choice: bool) -> Option<u32> {
        const ZERO_OF_THREE: [u64; 16] = [
            0x39c40398, 0x38460708, 0x30660604, 0x30060604, 0x30030604, 0x38030604, 0x1e038604, 0xe018604,
            0x30008604, 0x70008604, 0x6000c604, 0x6000c604, 0x3060470c, 0x38406308, 0x1fc063f8, 0xf8070f0,
        ];
        const ONE_OF_THREE: [u64; 16] = [
            0x1fcc00c0, 0x38c400e0, 0x304600f8, 0x304200d8, 0x300300c0, 0x300300c0, 0x380300c0, 0x1e0300c0,
            0x380180c0, 0x3001c0c0, 0x2000c0c0, 0x2000c0c0, 0x206040c0, 0x306040c0, 0x3cc060c0, 0x1fc020c0,
        ];
        const CHOICE_1_A: [u64; 16] = [
            0x1f8c00c0, 0x30c600f0, 0x30e600d8, 0x300600c8, 0x300300c0, 0x300300c0, 0x1e0300c0, 0x1e0100c0,
            0x380100c0, 0x700080c0, 0x6000c0c0, 0x6000c0c0, 0x7060c0c0, 0x30c060c0, 0x1fc060c0, 0xf007000,
        ];
        const CHOICE_1_B: [u64; 16] = [
            0x7800040, 0x1cc60060, 0x38620078, 0x3062005c, 0x3003004c, 0x30030040, 0x38038040, 0x1f018040,
            0xf018040, 0x3000c040, 0x3000c040, 0x30004040, 0x30004040, 0x30206040, 0x38602040, 0x1fc02040,
        ];
        const ONE_OF_25: [u64; 16] = [
            0xff0fc20060,
            0xff0fe30070,
            0x318630078,
            0x31873007c,
            0x310010064,
            0x310018060,
            0x3318008060,
            0xff08008060,
            0x830c00c060,
            0x800e00c060,
            0x800700e060,
            0x8003006060,
            0x8000807060,
            0x8300c03060,
            0xc300603060,
            0xff1ff03060,
        ];
        const ONE_HD: [u64; 16] = [
            0xf080080, 0x1f8c00c0, 0x70ce00f0, 0x70c600d0, 0x700600c0, 0x700700c0, 0x300300c0, 0x1e0300c0,
            0x1e0100c0, 0x300100c0, 0x600080c0, 0x600080c0, 0x6000c0c0, 0x60e0c0c0, 0x31c0e0c0, 0x1f8060c0,
        ];
        const CA_HD: [u64; 16] = [
            0x3f8c00c0, 0x39cc00c0, 0x30cc00f0, 0x200400d8, 0x200200c0, 0x200200c0, 0x300300c0, 0x3c0300c0,
            0x380300c0, 0x200180c0, 0x600180c0, 0x4000c0c0, 0x6040c0c0, 0x20c0c0c0, 0x31c040c0, 0x1f006000,
        ];
        const CB_HD: [u64; 16] = [
            0xf080080, 0xf8c00c0, 0x18ce00e0, 0x306600d8, 0x300700c8, 0x300300c0, 0x300300c0, 0x1f0100c0,
            0xf0100c0, 0x180180c0, 0x300080c0, 0x7000c0c0, 0x7000c0c0, 0x7060c0c0, 0x3060e0c0, 0x1fc060c0,
        ];
        const ONE_OF_25_NATIVE: [u64; 16] = [
            0x0,
            0x1fe0fc20040,
            0x238420078,
            0x23863007c,
            0x23023004c,
            0x230030044,
            0x3238018040,
            0xfe18018040,
            0x1ce1801c040,
            0x1820c00c040,
            0x1800600c040,
            0x18003004040,
            0x18003804040,
            0x18001806040,
            0x1c200c02040,
            0xce3fe03040,
        ];
        const CC_HD: [u64; 16] = [
            0xf040080, 0x1fce00e0, 0x19c600e0, 0x306600f0, 0x300200d8, 0x300200c0, 0x300300c0, 0x100100c0,
            0x1e0180c0, 0x180180c0, 0x300180c0, 0x2001c0c0, 0x2000c0c0, 0x206060c0, 0x306060c0, 0x18e060c0,
        ];
        const CD_HD: [u64; 16] = [
            0x0, 0xf0400c0, 0x18e600f0, 0x306600f0, 0x306300c8, 0x300300c8, 0x100100c0, 0x180100c0,
            0xf0100c0, 0xf0080c0, 0x300080c0, 0x3000c0c0, 0x3000c0c0, 0x300060c0, 0x306060c0, 0x18e060c0,
        ];
        const ONE_HD_B: [u64; 16] = [
            0x0, 0xf8c00c0, 0x1fcc00e0, 0x30e600f0, 0x300600c8, 0x300700c8, 0x300300c0, 0x180100c0,
            0xf0100c0, 0x1e0100c0, 0x300080c0, 0x7000c0c0, 0x7000c0c0, 0x7060c0c0, 0x3060c0c0, 0x1fc060c0,
        ];
        const CHOICE_1_C: [u64; 16] = [
            0x7800000, 0xfc60060, 0x38660078, 0x38670058, 0x30030048, 0x38038040, 0x18018040, 0xf018040,
            0xf008040, 0x18008040, 0x3000c040, 0x30004040, 0x30006040, 0x30306040, 0x18606040, 0xfc03040,
        ];
        const CHOICE_1_D: [u64; 16] = [
            0x7800040, 0xfc20060, 0x1c620070, 0x18220078, 0x30030044, 0x38030040, 0x18018040, 0x1c018040,
            0xf00c040, 0x1800c040, 0x3000c040, 0x30004040, 0x30006040, 0x30302040, 0x38202040, 0x1c602040,
        ];
        const ONE_OF_THREE_B: [u64; 16] = [
            0x1fc40060, 0x38420070, 0x30620078, 0x3003004c, 0x30030040, 0x38038040, 0x1c018040, 0xf018040,
            0x3800c040, 0x3000c040, 0x3000c040, 0x30004040, 0x30206040, 0x38602040, 0x3fc02040, 0xfc03040,
        ];
        const ZERO_HD: [u64; 16] = [
            0x1f8c01f0, 0x39cc0318, 0x20e6060c, 0x2006060c, 0x2006060c, 0x2002060c, 0x1e03060c, 0x1e01060c,
            0x3801060c, 0x2001860c, 0x6001c60c, 0x6001c60c, 0x6060c60c, 0x20e0c61c, 0x1fc063f8, 0x1f8061e0,
        ];
        let (w, ox, templates): (usize, _, &[(u32, [u64; 16])]) = match max {
            3 if choice => (
                32,
                0,
                &[
                    (0, ZERO_OF_THREE),
                    (1, CHOICE_1_A),
                    (1, CHOICE_1_B),
                    (1, CHOICE_1_C),
                    (1, CHOICE_1_D),
                    (1, CA_HD), (1, CB_HD), (1, CC_HD), (1, CD_HD),
                ],
            ),
            3 => (
                32,
                4,
                &[(0, ZERO_OF_THREE), (1, ONE_OF_THREE), (1, ONE_OF_THREE_B), (0,ZERO_HD), (1,ONE_HD), (1,ONE_HD_B)],
            ),
            25 => (42, -6, &[(1, ONE_OF_25), (1,ONE_OF_25_NATIVE)]),
            _ => return None,
        };
        let (x, y) = (rim.x + ox - 4, rim.y + if choice { 21 } else { 26 });
        let mut lines = [0u64; 24];
        for (j, line) in lines.iter_mut().enumerate() {
            for i in 0..w + 8 {
                *line |= u64::from(self.gray(x + i as i32, y + j as i32) >= 125) << i;
            }
        }
        let mut value = None;
        for &(rank, template) in templates {
            for (dy, rows) in lines.windows(16).enumerate() {
                for dx in 0..=8 {
                    let mut errors = 0;
                    for (row, expected) in rows.iter().zip(template) {
                        errors += (((row >> dx) & ((1u64 << w) - 1)) ^ expected).count_ones();
                        if errors > 22 {
                            break;
                        }
                    }
                    if errors > 22 {
                        continue;
                    }
                    // The numerator is much thinner than the slash and denominator.
                    // A matching “/25” cannot rescue a covered or altered digit.
                    let (mut points, mut mismatched) = (0, 0);
                    for (row, expected) in rows.iter().zip(template) {
                        points += (expected & 0xfff).count_ones();
                        mismatched += (((row >> dx) ^ expected) & 0xfff).count_ones();
                    }
                    if mismatched * 5 > points {
                        continue;
                    }
                    // Reject a second leading numeral (e.g. 11/25) just outside
                    // the narrow /25 template, instead of accepting its suffix.
                    if max == 25
                        && (0..16)
                            .filter(|j| (-8..0).any(|i| self.gray(x + dx + i, y + dy as i32 + j) >= 125))
                            .take(4)
                            .count()
                            >= 4
                    {
                        continue;
                    }
                    if value.replace(rank).is_some_and(|v| v != rank) {
                        return None;
                    }
                }
            }
        }
        value.or_else(|| {
            let (x,y)=self.pos(rim.x+ox+16, rim.y+if choice {33}else{38});
            let f=Frame{pixels:self.0.pixels,width:self.0.width as usize,height:self.0.height as usize};
            let number=crate::rank_digits::read(&f,x as f32,y as f32,max,16.8*self.0.height as f32/1152.)?;
            (!number.blue).then_some(number.value)
        })
    }
}

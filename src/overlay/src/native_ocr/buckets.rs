pub(super) const ROWS: usize = 6;
pub(super) const SMALL: usize = 320;
const MEDIUM: usize = 768;
pub(super) const LARGE: usize = 1280;

pub(super) fn bucket(n: usize, width: usize) -> Option<usize> {
    match (n, width) {
        (ROWS, SMALL) => Some(0),
        (1..=ROWS, SMALL..=MEDIUM) => Some(1),
        (1..=ROWS, _) if width > MEDIUM && width <= LARGE => Some(2),
        _ => None,
    }
}

pub(super) const CAPACITIES: [usize; 3] = [SMALL, MEDIUM, LARGE];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_keep_original_stride_and_step_count() {
        for n in 0..=7 {
            for width in 319..=3200 {
                let actual = bucket(n, width);
                if !(1..=ROWS).contains(&n) || !(SMALL..=LARGE).contains(&width) {
                    assert_eq!(actual, None);
                    continue;
                }
                let index = actual.unwrap();
                assert_eq!(index == 0, (n, width) == (ROWS, SMALL));
                let capacity = CAPACITIES[index];
                assert!(width <= capacity);
                let conv = |w: usize| (w + 1) / 2;
                let steps = conv(conv(width)) / 2;
                assert_eq!(width.div_ceil(4) / 2, steps);
                assert!(steps <= capacity / 8);
            }
        }
    }
}

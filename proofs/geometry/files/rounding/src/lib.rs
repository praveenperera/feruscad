//! Proofs with Kani of how far `point_in_file` moves a point. `Files.lean` beside this folder takes
//! them as its conditions

#[cfg(kani)]
mod proofs {
    use feruscad_kernel::{V3, point_in_file, v3};

    /// Checks each number within `far` of zero, whatever the other two are
    ///
    /// The difference is exact: both numbers are within a factor of two of each other, or so small
    /// that the limit is far away
    fn check_point(place: V3, far: f64, half: f64) -> V3 {
        let V3 { x, y, z } = place;
        let there = point_in_file(place);
        for (was, is) in [(x, there.x), (y, there.y), (z, there.z)] {
            if was.abs() <= far {
                assert!((is - was).abs() <= half);
            }
        }
        there
    }

    fn moves_at_most(far: f64, half: f64) {
        let place = v3(kani::any(), kani::any(), kani::any());
        let there = check_point(place, far, half);
        kani::cover!(place.x.abs() <= far && (there.x - place.x).abs() == half);
    }

    #[kani::proof]
    fn a_number_up_to_256_moves_by_half_a_step_there() {
        moves_at_most(256.0, 1.0 / 131_072.0);
    }

    #[kani::proof]
    fn a_number_up_to_2048_moves_by_half_a_step_there() {
        moves_at_most(2048.0, 1.0 / 16_384.0);
    }

    #[kani::proof]
    fn a_number_that_a_file_may_hold_moves_by_half_a_step_there() {
        moves_at_most(100_000.0, 1.0 / 256.0);
    }

    // Just below each power of two, the midpoint of the last step fits exactly in f64.
    // Only the bound in `check_point` can fail.
    #[kani::proof]
    #[kani::should_panic]
    fn a_smaller_limit_is_wrong_up_to_256() {
        let mid = 256.0 - 1.0 / 131_072.0;
        check_point(v3(mid, -mid, mid), 256.0, 1.0 / 131_073.0);
    }

    #[kani::proof]
    #[kani::should_panic]
    fn a_smaller_limit_is_wrong_up_to_2048() {
        let mid = 2048.0 - 1.0 / 16_384.0;
        check_point(v3(mid, -mid, mid), 2048.0, 1.0 / 16_385.0);
    }

    /// The limit is no larger than it has to be
    #[kani::proof]
    #[kani::should_panic]
    fn a_smaller_limit_is_wrong() {
        moves_at_most(100_000.0, 1.0 / 257.0);
    }
}

# From the verified solid to the printed file

Is what `verify` said about a solid still true of the file that gets printed? This folder looks for cases where it is not, keeps each as a
replay, and proves what was left.

It is a workspace of its own, so no other build needs it. In this folder:

```sh
cargo test                                          # what holds
cargo test --bin faults                             # boundaries, sample reports and the places to plant mistakes, without Kani
cargo test --test walls                             # wall regressions
cargo run --bin faults                              # mistakes put into a copy, each of which a test or the proof has to find
cargo test --release --test numbers -- --ignored    # all 1.2 billion numbers that a file can hold, in minutes
STLS=list.txt cargo test --release --test survey -- --nocapture    # the checks for thin walls on files of your own, one path in each line
```

The proof in Lean needs [elan](https://github.com/leanprover/elan), which gets Lean 4.37.1. In `lean`: `LEAN_NUM_THREADS=2 lake build`. The one with Kani
needs [Kani](https://model-checking.github.io/kani/) 0.68.0. Run these from this folder for the coordinate bounds alone.

```sh
(cd rounding && cargo kani)                         # three bounds and three expected counterexamples
cargo run --bin faults -- "loses a bit"             # just the two smaller ranges, each clean and then with its mistake
```

## What is checked on what

A check speaks of the geometry that it looked at. What comes after it can change that. "Step" is the distance between two numbers of 32 bits
at a place. It is about 0.000015 mm just below 256 mm and 0.0078 mm at 100,000 mm, the farthest that a file may hold.

| Property | Checked on | What comes after | Can that break it |
| --- | --- | --- | --- |
| Closed, not flat | The bytes of each STL file | Text in 3MF, a pose | No. The text reads back as the same number, see list 1. A pose turns and moves all points alike |
| No crossing, no fold | The bytes of each STL file | The same | No |
| The same in `assembled/` | Closed and folds, on the points there | Nothing | Crossings are not looked for there. None was found in 800 parts, see below. Nothing prints from these files |
| Bodies share nothing | The rounded bodies, up to 0.0009 mm | A pose | No |
| Volume, mass, size | The solid before it is rounded, "as modeled" | Rounding to 32 bits | A size by one step, a volume by about its area times half a step. Nobody says so |
| Gaps, fits, separate bodies, the bed | The rounded points in 64 bits | A pose with 12 decimals | By less than a millionth of a mm |
| Thinnest wall, `least_width` | The solid before it is rounded, using held discs at candidate narrow places and in cuts | Rounding | By up to 0.0000266 mm within 256 mm of the origin and 0.01354 mm anywhere, see list 1. See [width limits](../../../docs/limits.md#wall-width) for exclusions |
| Thinnest wall, `wall min` | The file | Nothing | No |
| What a repair changed | The result, by the kernel and by `verify` | Nothing | No |

## 1. Proven

| Claim | Function | How, and its bounds |
| --- | --- | --- |
| A question that nobody could answer never passes. "Closed" and "no crossing" hold only when all of their three questions passed, and "no shared material" only when its one did | `closed`, `crossed` and `sharing` in `crates/feruscad/src/checks/file.rs` | On the production code, by all 468 combinations of answers there are for the first two, and all 5 for the third with up to 3 pieces. Of how many faults were found it takes two numbers. The test `what_the_judge_does_not_know_never_passes` lies beside the code |
| The text of a coordinate in a 3MF file reads back as the same number of 32 bits. A reader that takes it as 64 bits and rounds that gets one number of all wrong, 7.038531e-26 mm, by 1e-32 mm | `push_mesh` in `crates/feruscad/src/print/threemf.rs` | All 1.2 billion numbers from zero to 100,000 mm, tried one by one in `tests/numbers.rs`. The test writes them the same way as `push_mesh` and does not call it. `tests/read_back.rs` reads whole files |
| Between two triangles, a wall or gap changes by at most 0.0000266 mm in a part within 256 mm of the origin, by 0.000212 mm within 2,048 mm, and by 0.01354 mm anywhere | `point_in_file` in `crates/kernel/src/in_file.rs` | In two steps. **On the production code**, Kani checks the three coordinate bounds below. **On a model**, over exact fractions: Lean proves in `lean/Files.lean` what that does between two triangles (`thickness_in_file`, `wall_anywhere`), with `moved_with_corners` of `proofs/lean`. By hand is that the Kani limits are those that Lean starts from. The export and the checks of gaps get all of their points from `point_in_file` through `join_in_file`, and the tests `a_file_holds_the_points_that_the_proof_is_about` and `what_is_measured_has_the_points_of_the_file` hold both to it on whole files. No `sorry`, and nothing but `propext`, `Classical.choice` and `Quot.sound` |

### How close each coordinate can come to the limit

In [rounding](rounding/src/lib.rs), Kani gives `point_in_file` three arbitrary `f64` numbers. Each of x, y and z gets its own
check when its absolute value is at most the stated distance, including the endpoint. The other two need not be in range.
Each of the three upper bounds also has a coverage check for an input where x moves by exactly the limit.

| Distance in mm | Largest move in mm | Input for the expected counterexample | Smaller limit in mm |
| --- | --- | --- | --- |
| 256 | 1/131072 | ±(256 − 1/131072) | 1/131073 |
| 2,048 | 1/16384 | ±(2048 − 1/16384) | 1/16385 |
| 100,000 | 1/256 | Kani searches the range | 1/257 |

At each of the first two endpoints the step just below it is twice the limit. The midpoint fits exactly in `f64` and rounds
to the endpoint, the even choice in `f32`. The two new `#[kani::should_panic]` harnesses use that midpoint with both signs.
The Rust test in `src/bin/faults.rs` finds the midpoint independently from adjacent `f32` values. It checks both ends of the
step, the tie and its two `f64` neighbours on all three axes and with both signs. These examples establish tightness for
coordinates only. The triangle bounds in Lean include room for movement on all three axes at both faces.

Each new mistake clears the last bit of the rounded number in a copy of `round32`, one for magnitudes in [128, 256) mm
and one for [1024, 2048) mm. The `f32` just below the upper endpoint then moves a whole step. Even with rounding, the error
in that range is at most three half steps, below 1/256 mm. This comparison is arithmetic. The runner only invokes the
corresponding smaller bound for each mistake. It requires one successful run of that harness before the change, then a
nonzero exit with failed verification of the same harness and only the failed check `(is - was).abs() <= half`.
The Rust tests exercise the report reader on synthetic output. The two new counterexamples and both planted mistakes
still need a run with Kani.

## 2. Counterexamples of tools

None. The run over all numbers of a 3MF file found the one that list 1 names, which does no harm.

## 3. Mistakes in the code

The regressions in `tests/walls.rs` run with the other tests. The older engine also missed these cases.

| What the SDK now checks | Replay |
| --- | --- |
| Thin material between bores and beside a groove, even between the cuts at flat faces | `two_level_bores_side_by_side_are_too_close_at_any_height`, `a_groove_for_a_snap_makes_a_wall_too_thin` |
| A thin neck beside more than 256 steps | `a_neck_beside_a_stair_with_many_steps_is_too_thin` |
| A wall on a 0.25 mm foot beside a dovetail slot | `a_wall_beside_a_dovetail_stands_on_a_thin_foot` |

Before its repair, `wall min` passed grooves and corners. It looked straight in from faces, and left out a far side that leans by more than 45 degrees. A
groove that left 0.3 mm of a plate passed for 1 mm, and so did one that left 0.05 mm. The older engine does the same. Now it looks from each face, edge
and corner. Tests: `a_groove_that_nearly_cuts_a_plate_leaves_a_thin_wall`, `pockets_corner_to_corner_leave_a_thin_wall`

The survey before these repairs in `tests/survey.rs` compared both checks with `src/narrow.rs`, which finds every place where the way
through material is shorter than any beside it. It shares no code with either. Of 502 finished files it measured 479, among them 194 of models
that somebody made to use. Of the others, 22 hold several bodies and one is cut short on purpose.

- At its usual limit of 0.5 mm the SDK missed one wall, 0.24 mm thick, which stands on its thin end
- With the limit set 0.1 mm above the thinnest place that a level cut shows, the SDK passed 19 files.
  - Seven were walls between cuts, including a basket (in two files), three lids with grooves for a snap, and both halves of a track
  - One is the wall on a thin foot
  - Four are ridges and pointed ends that the check leaves out on purpose
  - Seven have no thin wall there. They are feather edges, or rims where rounded points turn a face a little, and the comparison takes that
    for a narrow place
- Before its repair, `wall min` missed three places for certain, all in parts made to test the kernel. Three more were undecided

## 4. What is still open

- `verify` can pass a part whose export then refuses, as `assembled/` is rounded once more. It took gaps of 0.0001 mm in a part 2 m from the
  origin, or 0.00003 mm near it. The refusal says why, and no file is written
- A repair fills a small cavity whose triangles face outward, since nothing tells it from a body. `RepairReport::inner` lists it, and one that
  is larger than the allowed doubt is refused

## 5. Tests and ties

| Test | What it compares |
| --- | --- |
| `tests/numbers.rs` | Each number with what its text in a 3MF file reads back as, in 32 and in 64 bits |
| `rounding_is_as_the_proof_about_walls_says` in `tests/numbers.rs` | 600,000 random corners, rounded by `point_in_file`, the same as the proof with Kani says, for those who have no Kani |
| `a_file_holds_the_points_that_the_proof_is_about` in `tests/numbers.rs` | The bytes of STL files with the model rounded by `point_in_file`, up to 90,000 mm |
| `what_is_measured_has_the_points_of_the_file` in `crates/feruscad/src/checks/tests/file.rs` | The points that gaps, fits and overlaps are measured on with the bytes of the STL file |
| `src/bin/faults.rs` | Twelve mistakes that were never in the code: three in the verdicts about a file, one in the text of 3MF files, five in the rounding of points, one in what gaps are measured on, and two in the proof in Lean. A test in it, which every `cargo test` runs, tells when the code has moved on and a mistake has no place there any more |
| `tests/read_back.rs` | The triangles of a 3MF file with those of the STL files, and both with the model, up to 99,000 mm |
| `tests/placed.rs` | 800 parts with slots down to 0.00003 mm in `assembled/`, up to 20 m from the origin |
| `tests/walls.rs` | Wall regressions for bores, grooves, thin feet, many levels and explicit `least_width` on relieved parts (inlaid/flush bodies, and first layers above 0.2 mm beside a shallow bevel) |
| `tests/survey.rs`, `tests/profile.rs` | Both checks for thin walls with `src/narrow.rs` on files of your own, and what a narrow place looks like above, below and beside it |

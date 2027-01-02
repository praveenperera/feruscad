# 0.5.1

FerusCAD 0.5.1 tells you how deep a stop holds a part, so you can compare it with how far a snap, a hook or a rim bends.

- **How deep a stop is**
  - **In the answers of `part_play` and `stops_at`:** when something stops a part, the answer now ends with the depth of that contact, such as `until it meets base, which reaches at least 0.45mm into its way`. Compare it with how far the arm or the rim can bend
  - **What it means:** the stated depth is a lower end, so the real contact can be deeper. It says nothing about force or strength. A press fit has none, and a taper of only a few degrees often gives none yet. [motion.md](https://github.com/praveenperera/feruscad/blob/master/docs/motion.md#whether-one-part-is-free) explains it for slides, turns and threads
  - **For programs:** `check --json` has it as `stop_depth` with the `part` and `at_least_mm`, and the Rust library gives it in the answer of `PartPlay`

No check passes or fails because of the new depth, and models need no change.

- How to install it: [install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md)
- How to write a model: [language.md](https://github.com/praveenperera/feruscad/blob/master/docs/language.md)

It is still early and names may change. Inspect parts in your slicer or CAD tool before printing or machining. Native CAD rebuild checks for Fusion, Inventor, and SOLIDWORKS remain separate from the offline checks run in CI.

`SHA256SUMS` has the checksum of each archive. The programs are not signed.

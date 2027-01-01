# 0.4.0

FerusCAD 0.4.0 adds editable Fusion 360 assemblies with native joints and equation-driven features, a unified shared parametric IR with persistent IDs, nested assemblies, and 2D sketch constraints, real-print engineering and assembly checks, and four new local browser CAD generators.

- **Editable Fusion 360 assemblies, joints, and equation-driven features**
  - **Whole-design `.f3d` export:** export multi-part designs to Fusion 360 with native joints built from mates, disjoint component histories, typed archive readback verification, and inline refusal reports when an editable construct cannot be represented
  - **Equation-driven geometry:** preserve threads, gears, rings, coils, worm sweeps, tilted pads, signed cuts, reversible rod axes, and declared parameter range bounds across Fusion edits and recomputation
- **Shared parametric IR, persistent IDs, nested assemblies, and sketch constraints**
  - **Unified `.fcad` and Rust SDK history:** solids, drawings, 2D profiles, patterns, bounded loops, choices, fits, drill heads, print hints, and worms share one parametric IR with incremental rebuilds that reuse unchanged parts, placements, and checks
  - **2D sketch constraints and solve status:** add horizontal/vertical offsets, parallel, perpendicular, midpoint, symmetry, point-on-circle, and line-circle tangency constraints with residual-bounded Jacobian rank reporting (`FullyConstrained`, `UnderConstrained`, `Redundant`, `UnderConstrainedRedundant`)
  - **Persistent IDs and nested assemblies:** assign stable model IDs and topological face references that survive renames and reorders, plus nested subassemblies and mechanical couplings with explicit export loss ledgers
- **Real-print engineering, assembly, and fit verification**
  - **Fit calibration and split parts:** generate labeled calibration coupons (`feruscad fit`), track split-joint calibration and signed fit targets, and verify walls drawn line to line
  - **Assembly procedures and cantilever flex:** verify step-by-step assembly access, tool envelopes, chained motions, cantilever flex with rigid cores (`FlexInstall`), wood pilot holes, and wall anchor embedment
  - **Print planning and visuals:** support bed exclusion zones, per-part walls and infill, realistic baseline speed classes in `ready`, reference parts rendered in `look` and excluded from printed volume/mass totals, and updated plain-English documentation
- **Browser CAD generators and viewer**
  - **Local Tools gallery:** added drawer organizer, cabinet pull drill guide, vacuum hose adapter, and electronics project box generators with custom print beds and local browser STEP export
  - **Viewer polish:** added a model picker to full-screen showcase viewers and a home icon on view cube hover

- How to install it: [install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md)
- How to write a model: [language.md](https://github.com/praveenperera/feruscad/blob/master/docs/language.md)

It is still early and names may change. Inspect parts in your slicer or CAD tool before printing or machining. Native CAD rebuild checks for Fusion, Inventor, and SOLIDWORKS remain separate from the offline checks run in CI.

`SHA256SUMS` has the checksum of each archive. The programs are not signed.

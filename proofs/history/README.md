# Edits of a parametric design

A change takes away every verdict about the earlier design. Only an outside check accepts a claim, and that claim leaves it open.
An `independent_parts` declaration keeps its reason and `Declared` status across edits. It has no checker or verdict.
A separate question is which sizes and steps the change can affect. The model follows dependencies to answer that
question. It does not use the answer to decide which verdicts to keep.

This package has its own Cargo workspace. It uses Lean 4.37.1 and Kani 0.68.0. From `proofs/history` run

```sh
cargo run -- stamps
cargo test
cargo run -- lean
cargo run -- kani
cargo run -- faults
```

## 1. What Lean proves about the model

[History.lean](lean/History.lean) gives the rules. There is no bound on the number of edits, parameters or rows.
`lean` runs `lake build`. [Audit.lean](lean/Audit.lean) checks the definitions and theorems for extra axioms,
opaque definitions and gaps. It permits only propositional extensionality, classical choice and quotient soundness.

| Rule | What follows | Assumptions |
| --- | --- | --- |
| Edit and answer | Every previous verdict becomes invalid. Edits and claims cannot give a measurement. Only an outside check accepts a claim. An independent-parts declaration stays declared | Match requirements by name. A new check starts unchecked. A rebuild starts a new run |
| Publication of values | There is a rank that decreases at each reference. No published value can depend on itself, even through other values | A successful solve publishes each name once, after its dependencies. The theorem uses this order as a certificate |
| Dependencies | A stable scan contains all paths from any marked name. One ordered scan reaches the end of every chain in scan order | Start with the changed name. A pass only adds names, so equal finite set sizes mean stability. Include formula and face references, each step’s dependence on its stock and each whole-part check’s dependence on all steps. Use distinct names for each part, body and feature path. Earlier features precede their users, then mates, displaced occurrences and requirements on placed parts |
| Transfers | A report keeps the origin. The list contains every new report and each previous note whose ID is still present | The caller gives the true origin and supplies a report for each loss |
| Arithmetic | Accepted sums, differences, minima and maxima have equal dimensions. Products add the five powers, quotients subtract them and require a nonzero divisor | Integer powers. Rust also rejects powers outside −12 to 12 |
| Integer parameters | Conversion succeeds exactly when the fractional remainder is zero and the whole number is within both inclusive bounds | The evaluator supplies a dimensionless value split into a whole number and a remainder in ticks |
| Slack | If an accepted shortfall exceeds the absolute allowance, it is at most one trillionth of the largest term. Zero fails a half-gram minimum for literal masses | Exact arithmetic in integer ticks, with a comparison in trillionths of a tick. One tick in the example is a microgram |

## 2. What Kani checks on Rust

[The build script](kani/build.rs) takes the decision bodies from the same Rust files used to build FerusCAD.
The [harnesses](kani/src) supply the inputs. Some decisions run on smaller representations as shown below.
These are proofs of those decisions under the given bounds. They do not verify the whole engine or prove that
the Lean model and Rust agree.

| Decision | Code and inputs |
| --- | --- |
| Invalidation and claims | The lookup in `changed`, `Status::initial`, `after`, `is_open`, `answered_by` and `with_claim`. One known requirement or a fresh name, every status kind, all ten check kinds, both answers. A declaration has no dependencies or checker. Empty reasons and names for checkers |
| Cycles and closure | `solve` on a two-name chain with or without a back edge. Evaluation of an available term succeeds. `driven_by` on all eight subsets of three forward edges, with rows in reverse order |
| Downstream effects | `affected_by` on a chain of three parameters, one body with stock and a later step, two occurrences and one mate. Stock, step, mate and check inputs vary independently. The eight alternatives cover a face, a whole part, clearance, support, motion, independent parts, an outside check and assembly order. Independent parts have no dependency. An outside check follows driven assembly inputs or a changed part in a nested instance. Two flags stand in for these assembly dependencies. `displaced_by` follows the mate with one endpoint held and the other optionally free. Small tables and bit sets replace trees. No recursive expansion, nested tools, recipe bodies or placement formulas |
| Origin and loss | `StepOrigin` conversion and `FirstFeature::origin` for inferred pads, imported solids, authored shapes and mechanical solids. `Told::say` with a present ID, either origin, all five loss outcomes and any byte for the ID and kind. Check the record and `Outcome::is_loss` |
| Formulas | The binary arm of `FormulaExpr::worked` including `Minimum` and `Maximum` in both operand orders with the real units crate, on 6 and 2 of each base dimension or no dimension. Both signed zeros as divisors, and the negative remainder of 0.3 − 0.1 − 0.2. The limit checks use `Worked::new`, `slack_of` and `is_allowed`. Both largest terms can be any finite nonnegative binary64 values for dimensionless values, mass, length and angle. The six exact comparisons use any finite binary64 operands |
| Counts | `Parameters::integer` on a dimensionless result equal to any signed 16-bit integer divided by two, with bounds 1 through 256. The oracle uses integer arithmetic |
| Numbers | `Numbered::renamed` and `with` on one existing key and two new ones, including reuse of the vacated name. Arbitrary existing positive parameter ID below the next number, room for two allocations, distinct keys, a fresh rename target and a linear table |
| History limits | Initial counts and one iteration of `History::of`, then `within` on any pair of counts. Children have depth at most 200 and 1 to 1000 features. The running depth stays at most 201. The feature sum saturates at the machine maximum. The guard keeps exact fits and replaces larger histories with a leaf of depth 0 and count 1. The harness supplies counts in place of geometry |

## 3. What stays open

- The public edits change or rename a parameter, rename a part, body, feature or occurrence, select a label of a choice, replace a text, a font or a drawing, add or remove a later
  feature, or add a named output. Another label can also bring in another definition of a part. There are no separate edits for sketches,
  mates or requirements. The rule applies to changes routed through `changed`. A project input edit also uses `Status::after` for each verdict.
  Only `Measured` closes a check. A declaration needs no check. An outside answer can give `Claimed` or `Failed` for an outside check.
- The dependency model assumes the input edges. It does not prove that every geometry reference was
  collected, that the assembly solver moves exactly the reported occurrences, or that recursion fits the stack.
  Rust scans each body separately, including nested tool inputs. It follows changed mates through free
  occurrences and stops at held ones. A placed check can depend on both reshaping and displacement.
- Integer constraints apply to dimensionless equations. Edits and renames recheck the stored bounds.
  Pattern layouts also check counts independently and limit the total to 256 instances. The proofs do
  not cover the entire evaluator, including trigonometry, square roots and the grid product bound.
- Transfers require valid IDs. An edit removes notes for deleted items. The writers' choice
  of what to report and the accuracy of supplied notes remain open. The FreeCAD transfer tests check formula
  bindings, checked fixed solids and strict refusal separately. The change from inferred to explicit blind
  depth uses the same history limits as other cuts.
- A nonzero rounding remainder can be a divisor. The quotient of 1 by the negative remainder in the table fails
  a lower limit of 1. Reversing the sign makes it pass. There is no general rejection of rounding noise.
- Scalar size guards compare the finished extent exactly. A fit allows 1e-9 mm of excess on each axis.
  The proofs of slack cover the general formula comparison, not the geometry or the fit allowance.
- Slack uses the largest term, even after cancellation. Lengths and angles have an absolute allowance of 1e-6 mm
  or degrees as well. Literal 0 g fails a 0.5 g minimum, but subtracting one million tonnes from itself gets
  enough slack to pass that minimum. The rule cannot distinguish all real violations from rounding.
- The ID counter is a nonzero `u32` that panics at exhaustion. The proof needs enough unused
  numbers and an injective conversion from numbers to IDs. IDs are local to one kind and model.
- The proofs do not cover how IDs are stored and restored, how a new name reaches every face, mate and check, or how a
  reference finds its face again. The tests in `crates/files/tests/persistent_ids_and_topo_refs.rs` and
  `crates/project/tests/persistent_ids_and_topo_refs.rs` check those. The tests in `crates/files/tests/ir_part_definitions.rs`
  check the IDs and new names of a part with several definitions.

## 4. Checks against the code and deliberate mistakes

[The tests](tests/history.rs) use the public API. They compare all 512 directed graphs on three parameters
with an independent path search and replay the limits on notes and rounding above. A pair of discs
exercises every check before and after an edit. `Check::Measured` represents a fit by three extent
limits and volume bounds by `Measurement::Volume` with `AtMost` or `AtLeast`. The other checks are
`Formula`, `Diameter`, `Distance`, `Clearance`, `RestsOn`, `AssemblyOrder` and `Outside`.
The `IndependentParts` test checks the required reason, exclusion of an assembly order, refusal of claims and preservation through an incremental rebuild.

A pattern of ellipses uses `Parameters::with_integer` on a derived count. A two-body part reuses a
feature name to test body-specific IDs and dependencies through a sphere, a resize and an edge filter.
Formula tests distinguish exact count conversion from relative slack and the length and angle allowances.

`stamps` compares function and file hashes with [the list](stamps.txt), including the limits around the functions. It covers
every file under `history` and refuses one without a stamp.
After comparing a change with the models, use `cargo run -- stamps --write` to record it. A stamp only detects change.

`faults` first requires the unchanged proofs to pass. It then makes [one change](src/faults.rs) at a time in a
temporary copy. Each of the 17 named Lean theorems must fail at its proof, and each of the 15 Kani harnesses
must fail at the intended assertion. A missing tool or a failed Rust build cannot count as detection.

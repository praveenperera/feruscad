# Edits of a parametric design

A change takes away every verdict about the earlier design. A claim from outside can never close a requirement.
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
| Edit and answer | Every previous verdict becomes invalid. No sequence of edits and claims after that can give a measurement. Only an outside check accepts a claim | Match requirements by name. A new or unchecked requirement is unchecked. A rebuild starts a new run |
| Publication of values | There is a rank that decreases at each reference. No published value can depend on itself, even through other values | A successful solve publishes each name once, after its dependencies. The theorem uses this order as a certificate |
| Dependencies | A stable scan contains all paths from any marked name. One ordered scan reaches the end of every chain in scan order | Start with the changed name. A pass only adds names, so equal finite set sizes mean stability. Include formula and face references, each step’s dependence on its stock and each whole-part check’s dependence on all steps. Earlier features precede their users, then mates and requirements |
| Transfers | A report keeps the origin. The list contains every new report and each previous note whose ID is still present | The caller gives the true origin and supplies a report for each loss |
| Arithmetic | Accepted sums, differences and maxima have equal dimensions. Products add the five powers, quotients subtract them and require a nonzero divisor | Integer powers. Rust also rejects powers outside −12 to 12 |
| Slack | If an accepted shortfall exceeds the absolute allowance, it is at most one trillionth of the largest term. Zero fails a half-gram minimum for literal masses | Exact arithmetic in integer ticks, with a comparison in trillionths of a tick. One tick in the example is a microgram |

## 2. What Kani checks on Rust

[The build script](kani/build.rs) takes the decision bodies from the same Rust files used to build FerusCAD.
The [harnesses](kani/src) supply the inputs. Some decisions run on smaller representations as shown below.
These are proofs of those decisions under the given bounds. They do not verify the whole engine or prove that
the Lean model and Rust agree.

| Decision | Code and inputs |
| --- | --- |
| Invalidation and claims | The lookup in `changed`, `Status::after`, `is_open` and `with_claim`. One known requirement or a fresh name, every status kind, all five check kinds, both answers. Empty reasons and names for checkers |
| Cycles and closure | `solve` on a two-name chain with or without a back edge. Evaluation of an available term succeeds. `driven_by` on all eight subsets of three forward edges, with rows in reverse order |
| Downstream effects | `affected_by` on a chain of three parameters, stock and a later step with or without a face reference, two occurrences, one mate and a face or whole-part check. The four sets of direct inputs vary independently. Small tables and bit sets replace trees. The harness uses `driven` to accumulate step inputs and `geometry` to select the affected part or face |
| Origin and loss | `StepOrigin` conversion and `FirstFeature::origin` for inferred and imported steps. `Told::say` with a present ID, either origin, all five loss outcomes and any byte for the ID and kind. Check the record and `Outcome::is_loss` |
| Formulas | The binary arm of `FormulaExpr::worked` including `Maximum` in both operand orders with the real units crate, on 6 and 2 of each base dimension or no dimension. Both signed zeros as divisors, and the negative remainder of 0.3 − 0.1 − 0.2. The limit checks use `Worked::new`, `slack_of` and `is_allowed`. Both largest terms can be any finite nonnegative binary64 values for mass and length. The six exact comparisons use any finite binary64 operands |
| Numbers | `Numbered::renamed` and `with` on one existing key and two new ones, including reuse of the vacated name. Arbitrary existing positive parameter ID below the next number, room for two allocations, distinct keys, a fresh rename target and a linear table |
| History limits | Initial counts and one iteration of `History::of`, then `within` on any pair of counts. Children have depth at most 200 and 1 to 1000 features. The running depth stays at most 201. The feature sum saturates at the machine maximum. The guard keeps exact fits and replaces larger histories with a leaf of depth 0 and count 1. The harness supplies counts in place of geometry |

## 3. What stays open

- The public edits change or rename a parameter, add or remove a later feature, or add a named output. There are no separate edits for
  sketches, occurrences, mates or requirements. The rule applies to changes routed through `changed`. A project input edit also uses `Status::after` for each verdict. The only
  closed status is `Measured`. An outside answer can give `Claimed` or `Failed` for an outside check.
- Neither proof covers stack space, the collection of all references from geometry, or indirect motion through
  assembly constraints. Transfers require valid IDs. An edit removes notes for deleted items. The writers' choice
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
- The ID counter uses ordinary `u32` addition. At exhaustion it can panic or wrap. The proof needs enough unused
  numbers and an injective conversion from numbers to IDs. IDs are local to one kind and model.

## 4. Checks against the code and deliberate mistakes

[The tests](tests/history.rs) use the public API. They compare all 512 directed graphs on three parameters
with an independent path search, rebuild and edit a part, and replay the limits on notes and rounding above.
These tests give evidence for the models.

`stamps` compares function and file hashes with [the list](stamps.txt), including the limits around the functions.
After comparing a change with the models, use `cargo run -- stamps --write` to record it. A stamp only detects change.

`faults` first requires the unchanged proofs to pass. It then makes [one change](src/faults.rs) at a time in a
temporary copy. Each of the 15 named Lean theorems must fail at its proof, and each of the 14 Kani harnesses
must fail at the intended assertion. A missing tool or a failed Rust build cannot count as detection.

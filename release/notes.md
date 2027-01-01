# 0.5.0

FerusCAD 0.5.0 makes checks and docs better for parts that get printed, explains why parts move on a plate, and lets Rust programs exchange models with other CAD tools through CADIR documents.

- **Checks and docs from real prints**
  - **Warnings with their numbers:** `check --ends`, `optimize` and `slice` now show the measured value and its limit in every warning, as `check` does
  - **Snaps, beads and hooks:** FerusCAD treats all parts as rigid, so a part that holds at rest can still come out when its arms bend. [motion.md](https://github.com/praveenperera/feruscad/blob/master/docs/motion.md#a-part-held-by-something-that-bends) shows how to check both cases with one model
  - **Test pieces:** a new [recipe](https://github.com/praveenperera/feruscad/blob/master/docs/recipes.md#a-small-test-piece-of-a-joint) prints only the joint of a part, cut from the finished parts, before you print all of it
  - **Soft parts:** the docs say how to model foam, rubber or fabric that is smaller under load
  - **Assembly order:** if another scene of a model has an `assembly_order`, the note about a missing one names that scene
- **Fusion exports that stopped following an edit**
  - **Who is affected:** `.f3d` files from 0.4.0 whose model has a formula with `min` right after a number with a unit and `*` or `/`, such as `14mm * min(1, pins - 1)`. Fusion read `min` as minutes. Such a file opens with the right shape, but it stays wrong after an edit and Fusion shows no warning. Export it again with 0.5.0
  - **Parameter names:** a parameter with a name that Fusion uses for a unit, such as `foot`, gets another name in the file, and the export tells you which
- **Sliced plates with several parts**
  - **Lost labels:** `check-toolpath` lost the name of a part when OrcaSlicer wrote the end of the last part late, so it could not check the gap between two parts. It now keeps the name, and the message about missing labels says what to do
- **Plates and projects**
  - **Why a part moved:** an export that has to move a part on its plate now gives the reason, also in the report and the JSON. A gap of exactly 5 mm between parts is enough
  - **Parts with a choice:** IDs, notes and references stay when you select another option and go back, and a new name applies to every option
- **For Rust programs**
  - **CADIR documents:** the new `cadir` module of `feruscad-exchange` writes and reads parts, equations, primitives and joints, and reports each step that would lose its history
  - **Changed errors:** several error types of `feruscad-kernel` are now aliases of `Located`, so code that names them may need a small change
- **Smaller changes**
  - Straight moves of one part are now proven along their whole way instead of sampled every 0.2 mm
  - Programs built from source show their commit in `feruscad --version`

An older FerusCAD may refuse a project file from 0.5.0 if the project has a part with a choice. Projects from older versions open as before.

- How to install it: [install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md)
- How to write a model: [language.md](https://github.com/praveenperera/feruscad/blob/master/docs/language.md)

It is still early and names may change. Inspect parts in your slicer or CAD tool before printing or machining. Native CAD rebuild checks for Fusion, Inventor, and SOLIDWORKS remain separate from the offline checks run in CI.

`SHA256SUMS` has the checksum of each archive. The programs are not signed.

# 0.6.0

FerusCAD 0.6.0 can require that a snap or hook holds deeper than its arms bend, puts parts of several designs on one plate, slices with the settings of an earlier print, and keeps more shapes editable in Fusion.

- **Snap fits**
  - **A stop that is deep enough:** `part_play(plug, along: Z, at_most: 0.5mm, deeper_than: 0.3mm)` fails if the arms can bend past the contact that holds the part. You state the length: how far an arm can move, plus the play to the side of the part that it holds. `stops_at` takes it too. [motion.md](https://github.com/praveenperera/feruscad/blob/master/docs/motion.md#a-stop-that-is-deeper-than-the-parts-can-give) has an example
  - **How deep a latch has to catch:** [motion.md](https://github.com/praveenperera/feruscad/blob/master/docs/motion.md#the-length-for-a-latch) gives the length for a latch that opens by hand and for one that must never open. The recipe for a lid with clips now uses it. `printer.nozzle()` gives a model the nozzle size of your printer profile
  - **Arms and latches:** the docs explain round roots, the direction of the layers, overlap, and what no check measures
- **Reprints and plates**
  - **Export one part again:** `feruscad export part.fcad --only lid` writes the slicer files of only the parts you choose, and still checks the whole design. The next full export keeps the order, the plates and your slicer settings
  - **Several designs on one plate:** `feruscad plate a.3mf:clip b.fcad --out plate.3mf` [combines their parts](https://github.com/praveenperera/feruscad/blob/master/docs/command.md#combine-parts-onto-one-plate) and keeps walls, infill, supports, brim and filament slots. If it cannot carry something over, it stops and names the file, the part and the setting
- **Slicing**
  - **Settings of an earlier print:** `slice` and `optimize` take them from a sliced `.gcode.3mf` or an OrcaSlicer project with [`--settings-from`](https://github.com/praveenperera/feruscad/blob/master/docs/command.md#settings-from-a-3mf-file). `--filament` picks among its filaments, and `slice --out` keeps the sliced file. Scripts in such a file only run with `--allow-scripts`
  - **Single settings:** `--set brim_type=outer_only` changes one setting. The answer lists what OrcaSlicer got, and a value that it would drop is refused
  - **Cost:** `optimize --goal cost` uses the prices of the filaments that the design gets
- **Editable Fusion files**
  - **Lofts:** a loft with straight walls between parallel sections is now a step that you can change. If it can only keep the present value of some sizes, the export [names them](https://github.com/praveenperera/feruscad/blob/master/docs/command.md#sizes-that-a-loft-loses) and keeps the others editable
  - **Worm gears:** the worm of `worm_gears` with one thread is now editable, also with a shaft joined to it or cuts in it. You can change module, pressure angle, diameter, length, bore, backlash, and the teeth and thickness of its wheel, and the worm stays in mesh. The report names the widest bore
  - **Rods between moving points:** round rods between two places that both move at one level, such as links between balls on a path, stay editable too. State the least distance in the model, such as `require from.distance_to(to) >= 1mm`. Fusion does not check that limit itself, so the export report names it
  - **Requirements that a model can skip:** the export no longer relies on a requirement that some accepted sizes never reach, such as one inside a branch. It reports such a requirement as lost, so `--cad-history strict` can refuse a model that it took before. Put the requirement where every run reaches it
  - **Sketches:** the report names relations of a sketch that the file does not keep, and sketches that can still move in Fusion. This now covers parts made by joining and cutting solids too
- **Checks**
  - **Ends of the ranges:** `check --ends` says which inputs a warning needs and which sizes were built, also when a size between the ends fails or brings a new warning
  - **Text from files:** hidden characters in the text of a file or of the slicer show as codes, so a terminal never acts on them
- **For Rust programs**
  - `stop_depth` returns a `DepthSearch`, and its `deepest` is what it returned before
  - `Profile.name`, `Cost.currency`, `Warning.source`, `Warning.message` and `Estimate.version` are now `ForeignText`, which gives the text with `as_str()`
  - `read_3mf` gives the slot in which OrcaSlicer prints an object with one body

- How to install it: [install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md)
- How to write a model: [language.md](https://github.com/praveenperera/feruscad/blob/master/docs/language.md)

It is still early and names may change. Inspect parts in your slicer or CAD tool before printing or machining. Native CAD rebuild checks for Fusion, Inventor, and SOLIDWORKS remain separate from the offline checks run in CI.

`SHA256SUMS` has the checksum of each archive. The programs are not signed.

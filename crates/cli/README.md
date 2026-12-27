# feruscad

The command of [FerusCAD](https://github.com/praveenperera/feruscad), a parametric CAD tool for 3D printing. It checks a model that is
written in the `.fcad` language, builds it, and writes 3MF and STL files for a slicer only if everything that the model asks for holds.

```sh
cargo install --locked feruscad-cli   # builds it. The compiler takes up to 6 GB for it
cargo binstall feruscad-cli           # or takes the finished program of the release

feruscad new cable-box                # a box with a lid, to start from
feruscad check cable-box.fcad
feruscad export cable-box.fcad --out out/cable-box
feruscad slice cable-box.fcad --printer-profile machine.json \
  --filament-profile pla.json --process-profile fine.json
```

Use `feruscad formats` to list file conversions and `feruscad inspect motor.step`
to see the available parts. `feruscad convert motor.step --to glb` makes a
scene for viewing. Add `--report motor.json` to see any changes to part names.
Use `feruscad convert motor.step --to 3mf` for a nominal assembly with
shared meshes and colors. It has no printer settings or bed layout.
STEP, 3MF, GLB, STL and OBJ can each convert to 3MF, GLB, binary STL or OBJ.
Fusion F3D and F3Z files also convert to those mesh formats or STEP.
Use `feruscad convert plate.f3d --to ipt` for a fixed imported solid from Fusion.
STEP input also works. For multiple placements, use `feruscad inspect` and
pass one occurrence ID with `--select`. The IPT file has no editable timeline.
It has had no native Autodesk Inventor validation.
For STL and OBJ input, specify the unit, as in
`feruscad convert plate.stl --unit mm --to obj`.
For drawings, the report lists renamed layers and changes to display settings
such as dashed lines and transparency.
Conversion checks the output file and leaves design requirements unchecked.

For [slicing](https://github.com/praveenperera/feruscad/blob/master/docs/command.md#slice-a-verified-design),
install OrcaSlicer and supply three flattened presets with a name, type and origin.
The machine's `printable_area` must match the rectangular printer bed with origin
(0, 0). Give its four corners as an array or a comma-separated string.
The filament preset must give a positive, finite `filament_density`.
Keep object labels on in the process preset (`"gcode_label_objects": "1"`).
Ctrl-C stops the model build or the running slicer. On Unix a terminal hangup
also stops the command unless you ignore it with `nohup` or your shell.
FerusCAD stops the slicer's Unix process group after
each run and reports the path of any run directory it cannot remove.

`feruscad guide` has all pages of the manual in it, and `feruscad --help` lists the commands. The same pages are
[on GitHub](https://github.com/praveenperera/feruscad/tree/master/docs), with [other ways to install
it](https://github.com/praveenperera/feruscad/blob/master/docs/install.md).

It is early. Names still change, so look at every part in your slicer before you print it.

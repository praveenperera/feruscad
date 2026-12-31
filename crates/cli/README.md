# feruscad

The CLI for [FerusCAD](https://github.com/praveenperera/feruscad), a parametric CAD tool for 3D printing and CAD interoperability. It checks `.fcad` models for printability and clearances before writing 3MF, STL, STEP, and editable CAD files, checks sliced G-code toolpaths, and converts existing CAD, mesh, and drawing files offline.

```sh
cargo binstall feruscad-cli           # downloads the prebuilt release binary
cargo install --locked feruscad-cli   # or builds from source (up to 6 GB RAM; use -j 2 if tight)

feruscad demo                         # verified tube clamp with 3MF, STL, STEP, PNGs, and viewer.html
feruscad new cable-box                # starter box with lid (add `test "..." { ... }` blocks before running `feruscad test`)
feruscad check cable-box.fcad --ends
feruscad export cable-box.fcad --out out/cable-box --step cable-box.step --step-schema ap242
```

Prebuilt installers (Bash, PowerShell, npm) and source-build instructions are in [docs/install.md](https://github.com/praveenperera/feruscad/blob/master/docs/install.md).

## Editable CAD export

`feruscad export` writes verified FreeCAD (`.FCStd`), Autodesk Inventor (`.ipt`, `.iam`), SOLIDWORKS (`.sldprt`, `.sldasm`), and Fusion 360 (`.f3d`) files alongside slicer output:

```sh
feruscad export part.fcad --fcstd part.FCStd --cad-history strict
feruscad export pair.fcad --fcstd pair.FCStd --iam pair.iam --sldasm pair.sldasm --json
feruscad export box.fcad --cad-part base --ipt base.ipt --sldprt base.sldprt --f3d base.f3d
```

- `--iam` and `--sldasm` write the whole assembly and its sibling part files. Keep them together. Export to a fresh directory because existing sibling parts are never overwritten. The [assembly report](https://github.com/praveenperera/feruscad/blob/master/docs/command.md#native-assemblies) separates native joints, driven placements, fixed placements and lost relationships.
- `--cad-part NAME` selects one part in its own coordinates (required for multi-part `--ipt`, `--sldprt`, and `--f3d`; optional for `--fcstd`).
- `--cad-history allow-fixed` (default) preserves editable parameters, constrained sketches, and features where supported, falling back to numeric features or fixed surfaces in `--fcstd`, and to a checked fixed solid in `--ipt`/`--sldprt`/`--f3d` only when every curved face is supported. Parts with unsupported curved faces stop `--ipt`/`--sldprt`/`--f3d` export with exit code 2 and write no files (use `--step` or `--fcstd` instead).
- `--cad-history strict` stops before replacing any file if editable history cannot be kept.
- All export verification runs offline (`native_verified: false`). See [docs/freecad.md](https://github.com/praveenperera/feruscad/blob/master/docs/freecad.md) and [docs/convert.md](https://github.com/praveenperera/feruscad/blob/master/docs/convert.md).

## CAD inspection and conversion

Use `feruscad formats`, `feruscad inspect`, and `feruscad convert` to inspect and convert existing CAD files offline (or use [feruscad.com/convert](https://feruscad.com/convert/) locally in your browser with zero uploads):

```sh
feruscad formats --json
feruscad inspect motor.step --json
feruscad convert motor.step --to glb -o motor.glb --report motor.json
feruscad convert plate.f3d --to step -o plate.step
feruscad convert frame.iam --to step -o frame.step
feruscad convert plate.sldprt --to fcstd -o plate.FCStd
feruscad convert plate.stl --unit mm --to obj -o plate.obj
feruscad convert drawing.dxf --to svg --svg-look cut -o drawing.svg
```

Supported inputs include Fusion 360 (`.f3d`, `.f3z`), Autodesk Inventor (`.ipt`, `.iam`), SOLIDWORKS (`.sldprt`, `.sldasm`), STEP (`.step`/`.stp`), Parasolid (`.x_t`/`.x_b`), IGES (`.igs`/`.iges`), FreeCAD (`.FCStd`), 3MF, GLB, STL, OBJ, DXF, and SVG. Pass `--dry-run --json` to inspect the conversion plan first, `--select ID` for subsets (required for multi-body `--to ipt`), `--unit mm|in|...` for STL/OBJ/scaleless drawings, and `--allow-repairs` to accept listed STEP repairs. Conversion verifies readback of the output and writes fixed solids without editable history.

## Slicing, optimization, and toolpath checks

- `feruscad ready model.fcad` runs verification checks, declared model tests, range ends, and OrcaSlicer inside **Docker** (pass `--no-slicer` without Docker).
- `feruscad slice` runs a **local `orca-slicer`** binary with three flattened JSON presets (`--printer-profile`, `--filament-profile`, `--process-profile`).
- `feruscad optimize` runs **standalone** without OrcaSlicer or profiles for volume, rough mass, cost, height, and orientation search, and optionally takes the three local `orca-slicer` presets for sliced mass, cost, and print-time scoring:

```sh
feruscad slice cable-box.fcad --printer-profile machine.json \
  --filament-profile pla.json --process-profile fine.json
feruscad optimize cable-box.fcad --goal mass --orientations --evaluations 32 --json
feruscad check-toolpath plate.gcode --expect checks.json --support
```

For [slicing](https://github.com/praveenperera/feruscad/blob/master/docs/command.md#slice-a-verified-design), each preset needs a `name`, `type`, and `from`, the machine `printable_area` must match the rectangular printer bed with origin `(0, 0)`, the filament preset must give a positive finite `filament_density`, and the process preset must keep `"gcode_label_objects": "1"`.

`feruscad guide` includes the full manual offline, and `feruscad --help` lists every subcommand. All docs are also [on GitHub](https://github.com/praveenperera/feruscad/tree/master/docs).

FerusCAD is early software and names may still change; inspect exported parts in your slicer or CAD application before printing or machining.

# FerusCAD examples

15 runnable `.fcad` models covering enclosures, brackets, threads, text, lofts, split parts, moving assemblies, textures, and STL inspection. Run all commands below from the repository root.

If `feruscad` is not installed yet, see [docs/install.md](../docs/install.md) or build from source with `cargo build --release -p feruscad-cli`.

## Common workflow

```sh
feruscad list examples/starter.fcad                              # inspect parameters, defaults, and ranges
feruscad check examples/starter.fcad width=80mm                  # verify printability and clearances
feruscad look examples/starter.fcad --view iso --cut y=0         # render a quick cross-section PNG
feruscad export examples/starter.fcad --out out/starter          # write 3MF, STL, PNGs, and viewer.html
feruscad export examples/bracket.fcad --step bracket.step --step-schema ap242 --fcstd bracket.FCStd
```

## Example index

| Example | What it demonstrates | Inspect, check, or export |
| --- | --- | --- |
| [starter.fcad](starter.fcad) | Parametric box with drop-in lid and printer-calibrated fit (`width`, `depth`, `height`, `wall`, `fit`) | `feruscad check examples/starter.fcad width=80mm fit=.Snug` / `feruscad export examples/starter.fcad --cad-part base --ipt base.ipt` |
| [bracket.fcad](bracket.fcad) | Wall bracket with tangent-arc inside corner, chamfer, and two countersunk screw holes (`width`, `screw`) | `feruscad check examples/bracket.fcad width=40mm` / `feruscad export examples/bracket.fcad --step bracket.step --fcstd bracket.FCStd` |
| [screw.fcad](screw.fcad) | Printable hex-head bolt and matching nut with thread clearance checks (`diameter`, `pitch`, `length`, `clearance`) | `feruscad check examples/screw.fcad diameter=14mm length=35mm` / `feruscad export examples/screw.fcad --out out/screw` |
| [knob.fcad](knob.fcad) | Diamond-knurled potentiometer knob with wrapped raised text and a D-shaft bore (`name`, `size`, `font`) | `feruscad check examples/knob.fcad name=GAIN` / `feruscad export examples/knob.fcad --out out/knob` |
| [label.fcad](label.fcad) | Raised and engraved signs checked for 0.4 mm nozzle stroke legibility (`text`, `size`, `font`) | `feruscad check examples/label.fcad text=TEST` / `feruscad export examples/label.fcad --out out/label` |
| [nameplate.fcad](nameplate.fcad) | Single- or two-color nameplate with `.Raised`, `.Engraved`, or `.Inlaid` lettering (`text`, `lettering`, `size`, `relief`, `font`) | `feruscad check examples/nameplate.fcad lettering=.Inlaid` / `feruscad export examples/nameplate.fcad lettering=.Inlaid --out out/nameplate` |
| [sensorbox.fcad](sensorbox.fcad) | Electronics enclosure with standoffs, floor vents, cable notch, and embossed label (`width`, `depth`, `height`, `wall`, `corner`, `screw`, `vents`, `label`, `font`) | `feruscad check examples/sensorbox.fcad width=90mm vents=5` / `feruscad export examples/sensorbox.fcad --out out/sensorbox` |
| [crank.fcad](crank.fcad) | Moving crank-slider assembly with clearance checks across parts (`throw`, `rod`, `rail`, `play`) | `feruscad check examples/crank.fcad --ends` / `feruscad export examples/crank.fcad --out out/crank` |
| [duct.fcad](duct.fcad) | Curved transition duct from a round hose collar to a flat rectangular mouth (`hose`, `collar`, `width`, `height`, `turn`, `bend`, `wall`, `fit`) | `feruscad check examples/duct.fcad hose=50mm turn=30deg` / `feruscad export examples/duct.fcad --out out/duct` |
| [funnel.fcad](funnel.fcad) | Self-supporting hollow lofted funnel from a rounded-square mouth to a round spout (`width`, `spout`, `neck`, `wall`) | `feruscad check examples/funnel.fcad width=90mm spout=16mm` / `feruscad export examples/funnel.fcad --out out/funnel` |
| [handle.fcad](handle.fcad) | Ergonomic tool handle lofted through oval cross-sections with a tang bore (`length`, `width`, `depth`, `tang`, `reach`, `edge`) | `feruscad check examples/handle.fcad length=120mm` / `feruscad export examples/handle.fcad --out out/handle` |
| [channel.fcad](channel.fcad) | Curved cable channel automatically split with pins or dovetails to fit the print bed (`radius`, `turn`, `width`, `height`, `floor`, `wall`, `tails`) | `feruscad check examples/channel.fcad tails=true` / `feruscad export examples/channel.fcad tails=true --out out/channel` |
| [bassinet.fcad](bassinet.fcad) | Multi-part doll bassinet with rounded rim and interlocking leg frames (`inside_length`, `rim_width`, `clearance`) | `feruscad check examples/bassinet.fcad` / `feruscad look examples/bassinet.fcad --explode 0.4` |
| [vase.fcad](vase.fcad) | Lithophane vase with a procedural height-map texture (`height`, `width`, `thin`, `relief`, `cell`) | `feruscad check examples/vase.fcad cell=1mm` / `feruscad export examples/vase.fcad cell=1mm --out out/vase` |
| [measure.fcad](measure.fcad) | Reads an STL file (`../models/ladder/given/machine.stl` by default) and prints bounds, volume, and optional face details (`file`, `list_faces`) | `feruscad check examples/measure.fcad list_faces=true` |

Note that `knob.fcad`, `label.fcad`, `nameplate.fcad`, and `sensorbox.fcad` load `../fonts/inter/Inter-Bold-subset.ttf`, and `measure.fcad` loads `../models/ladder/given/machine.stl` relative to `examples/`.

## More models

- [models/ladder/](../models/ladder/) contains 47 additional `.fcad` models from simple brackets to gearboxes
- [models/benchmarks/](../models/benchmarks/) contains four printable assemblies that test fit and motion
- Start writing your own parts with [docs/quick.md](../docs/quick.md) and [docs/recipes.md](../docs/recipes.md)

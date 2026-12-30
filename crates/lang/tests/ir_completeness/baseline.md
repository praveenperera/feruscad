# Shared IR baseline

| Scope | Total | Complete | Partial | Fixed only | Failed |
|---|---:|---:|---:|---:|---:|
| Whole models | 94 | 88 | 4 | 0 | 2 |
| Part selections | 191 | 67 | 120 | 2 | 2 |

14 of 16 files under `examples/` are byte-identical to files under `models/`. The 94 paths and 191 selections cover 80 distinct file contents and 169 distinct content and part pairs.

Each case counts once per missing intent kind. Categories overlap.

| Missing intent | Models | Selections |
|---|---:|---:|
| features | 4 | 2 |
| sketches | 4 | 2 |
| equations | 4 | 2 |
| choices | 2 | 0 |
| requirements | 6 | 122 |

Omission numbers refer to the list for each file below. Repeated numbers retain multiplicity.

| Model | Selection | Result | Reported omissions |
|---|---|---|---|
| examples/bassinet.fcad | (whole) | CompleteEditableIr |  |
| examples/bassinet.fcad | basket | PartialEditableIr | 1, 2, 3, 4 |
| examples/bassinet.fcad | frame-left | PartialEditableIr | 1, 2, 3, 4 |
| examples/bassinet.fcad | frame-right | PartialEditableIr | 1, 2, 3, 4 |
| examples/bracket.fcad | (whole) | CompleteEditableIr |  |
| examples/bracket.fcad | bracket | CompleteEditableIr |  |
| examples/channel.fcad | (whole) | CompleteEditableIr |  |
| examples/channel.fcad | channel | CompleteEditableIr |  |
| examples/crank.fcad | (whole) | CompleteEditableIr |  |
| examples/crank.fcad | base | PartialEditableIr | 2, 3, 4, 5 |
| examples/crank.fcad | disc | PartialEditableIr | 1, 2, 3, 4, 5 |
| examples/crank.fcad | rod | PartialEditableIr | 2, 3, 4, 5 |
| examples/crank.fcad | slider | PartialEditableIr | 2, 3, 4, 5 |
| examples/duct.fcad | (whole) | CompleteEditableIr |  |
| examples/duct.fcad | duct | CompleteEditableIr |  |
| examples/funnel.fcad | (whole) | CompleteEditableIr |  |
| examples/funnel.fcad | funnel | CompleteEditableIr |  |
| examples/handle.fcad | (whole) | CompleteEditableIr |  |
| examples/handle.fcad | grip | CompleteEditableIr |  |
| examples/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| examples/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4 |
| examples/label.fcad | (whole) | PartialEditableIr | 1 |
| examples/label.fcad | label-engraved | PartialEditableIr | 1 |
| examples/label.fcad | label-raised | PartialEditableIr | 1 |
| examples/measure.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5 |
| examples/measure.fcad | part | GenuineFixedOnly |  |
| examples/nameplate.fcad | (whole) | CompleteEditableIr |  |
| examples/nameplate.fcad | plate | CompleteEditableIr |  |
| examples/plate.fcad | (whole) | CompleteEditableIr |  |
| examples/plate.fcad | plate | CompleteEditableIr |  |
| examples/screw.fcad | (whole) | CompleteEditableIr |  |
| examples/screw.fcad | nut | PartialEditableIr | 1 |
| examples/screw.fcad | screw | PartialEditableIr | 1 |
| examples/sensorbox.fcad | (whole) | CompleteEditableIr |  |
| examples/sensorbox.fcad | box | CompleteEditableIr |  |
| examples/starter.fcad | (whole) | CompleteEditableIr |  |
| examples/starter.fcad | base | PartialEditableIr | 1 |
| examples/starter.fcad | lid | PartialEditableIr | 1 |
| examples/vase.fcad | (whole) | CompleteEditableIr |  |
| examples/vase.fcad | vase | CompleteEditableIr |  |
| models/bassinet.fcad | (whole) | CompleteEditableIr |  |
| models/bassinet.fcad | basket | PartialEditableIr | 1, 2, 3, 4 |
| models/bassinet.fcad | frame-left | PartialEditableIr | 1, 2, 3, 4 |
| models/bassinet.fcad | frame-right | PartialEditableIr | 1, 2, 3, 4 |
| models/benchmarks/filter-wheel.fcad | (whole) | CompleteEditableIr |  |
| models/benchmarks/filter-wheel.fcad | base | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | collar | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | end-bolt | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | filter-0 | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | filter-1 | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | filter-2 | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | filter-3 | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | index-pin | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | light | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | shaft | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/filter-wheel.fcad | wheel | PartialEditableIr | 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| models/benchmarks/geared-drive-housing.fcad | (whole) | CompleteEditableIr |  |
| models/benchmarks/geared-drive-housing.fcad | bolt-0 | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | bolt-1 | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | cover | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-0 | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-1 | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-2 | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-3 | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | housing | PartialEditableIr | 1, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | motor | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | output | PartialEditableIr | 2, 3, 3, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | pinion | PartialEditableIr | 1, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/geared-drive-housing.fcad | shuttle | PartialEditableIr | 1, 2, 3, 3, 5, 5, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 |
| models/benchmarks/gusseted-motor-bracket.fcad | (whole) | CompleteEditableIr |  |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-0 | PartialEditableIr | 2, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-1 | PartialEditableIr | 2, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-2 | PartialEditableIr | 2, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-3 | PartialEditableIr | 2, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-0 | PartialEditableIr | 2, 3, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-1 | PartialEditableIr | 2, 3, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-2 | PartialEditableIr | 2, 3, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-3 | PartialEditableIr | 2, 3, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | motor | PartialEditableIr | 1, 2, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12, 13 |
| models/benchmarks/gusseted-motor-bracket.fcad | mount | PartialEditableIr | 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 12 |
| models/benchmarks/screw-lid-bin.fcad | (whole) | CompleteEditableIr |  |
| models/benchmarks/screw-lid-bin.fcad | bin | PartialEditableIr | 1, 2, 3, 4 |
| models/benchmarks/screw-lid-bin.fcad | lid | PartialEditableIr | 1, 2, 3, 4 |
| models/bracket.fcad | (whole) | CompleteEditableIr |  |
| models/bracket.fcad | bracket | CompleteEditableIr |  |
| models/calibration.fcad | (whole) | CompleteEditableIr |  |
| models/calibration.fcad | foot-0 | CompleteEditableIr |  |
| models/calibration.fcad | foot-10 | CompleteEditableIr |  |
| models/calibration.fcad | foot-15 | CompleteEditableIr |  |
| models/calibration.fcad | foot-20 | CompleteEditableIr |  |
| models/calibration.fcad | foot-25 | CompleteEditableIr |  |
| models/calibration.fcad | foot-30 | CompleteEditableIr |  |
| models/calibration.fcad | foot-5 | CompleteEditableIr |  |
| models/calibration.fcad | gauge | CompleteEditableIr |  |
| models/calibration.fcad | key | CompleteEditableIr |  |
| models/channel.fcad | (whole) | CompleteEditableIr |  |
| models/channel.fcad | channel | CompleteEditableIr |  |
| models/crank.fcad | (whole) | CompleteEditableIr |  |
| models/crank.fcad | base | PartialEditableIr | 2, 3, 4, 5 |
| models/crank.fcad | disc | PartialEditableIr | 1, 2, 3, 4, 5 |
| models/crank.fcad | rod | PartialEditableIr | 2, 3, 4, 5 |
| models/crank.fcad | slider | PartialEditableIr | 2, 3, 4, 5 |
| models/duct.fcad | (whole) | CompleteEditableIr |  |
| models/duct.fcad | duct | CompleteEditableIr |  |
| models/funnel.fcad | (whole) | CompleteEditableIr |  |
| models/funnel.fcad | funnel | CompleteEditableIr |  |
| models/handle.fcad | (whole) | CompleteEditableIr |  |
| models/handle.fcad | grip | CompleteEditableIr |  |
| models/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/label.fcad | (whole) | PartialEditableIr | 1 |
| models/label.fcad | label-engraved | PartialEditableIr | 1 |
| models/label.fcad | label-raised | PartialEditableIr | 1 |
| models/ladder/ball-mount.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/ball-mount.fcad | ball | PartialEditableIr | 1, 2, 3 |
| models/ladder/ball-mount.fcad | base | PartialEditableIr | 1, 2, 3 |
| models/ladder/ball-mount.fcad | ring | PartialEditableIr | 1, 2, 3 |
| models/ladder/bike-fender.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/bike-fender.fcad | front | PartialEditableIr | 1, 2 |
| models/ladder/bike-fender.fcad | middle | PartialEditableIr | 1, 2 |
| models/ladder/bike-fender.fcad | rear | PartialEditableIr | 1, 2 |
| models/ladder/blower.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/blower.fcad | cover | PartialEditableIr | 1, 2, 3 |
| models/ladder/blower.fcad | housing | PartialEditableIr | 1, 2, 3 |
| models/ladder/blower.fcad | wheel | PartialEditableIr | 1, 2, 3 |
| models/ladder/crank-slider.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/crank-slider.fcad | base | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/crank-slider.fcad | crank | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/crank-slider.fcad | rod | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/crank-slider.fcad | slider | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/crossing-manifold.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/crossing-manifold.fcad | part | CompleteEditableIr |  |
| models/ladder/duct-transition.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/duct-transition.fcad | part | CompleteEditableIr |  |
| models/ladder/electronics-box.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/electronics-box.fcad | part | CompleteEditableIr |  |
| models/ladder/fish-jar.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/fish-jar.fcad | jar | PartialEditableIr | 1 |
| models/ladder/fish-jar.fcad | lid | PartialEditableIr | 1 |
| models/ladder/flanged-hub.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/flanged-hub.fcad | part | CompleteEditableIr |  |
| models/ladder/gear-pair.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/gear-pair.fcad | large | CompleteEditableIr |  |
| models/ladder/gear-pair.fcad | small | CompleteEditableIr |  |
| models/ladder/honeycomb-grille.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/honeycomb-grille.fcad | part | CompleteEditableIr |  |
| models/ladder/hose-adapter.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/hose-adapter.fcad | part | CompleteEditableIr |  |
| models/ladder/hose-elbow.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/hose-elbow.fcad | part | CompleteEditableIr |  |
| models/ladder/lattice-panel.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/lattice-panel.fcad | part | CompleteEditableIr |  |
| models/ladder/lidded-box.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/lidded-box.fcad | box | PartialEditableIr | 1 |
| models/ladder/lidded-box.fcad | lid | PartialEditableIr | 1 |
| models/ladder/lock-clamp.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/lock-clamp.fcad | part | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | lower | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | pin | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | upper | CompleteEditableIr |  |
| models/ladder/meter-case.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/meter-case.fcad | case | PartialEditableIr | 1 |
| models/ladder/meter-case.fcad | lid | PartialEditableIr | 1 |
| models/ladder/name-tag.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/name-tag.fcad | part | CompleteEditableIr |  |
| models/ladder/parts-tray.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/parts-tray.fcad | part | CompleteEditableIr |  |
| models/ladder/picture-vase.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/picture-vase.fcad | part | CompleteEditableIr |  |
| models/ladder/pin-hinge.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/pin-hinge.fcad | left | PartialEditableIr | 1, 2, 3 |
| models/ladder/pin-hinge.fcad | pin | PartialEditableIr | 1, 2, 3 |
| models/ladder/pin-hinge.fcad | right | PartialEditableIr | 1, 2, 3 |
| models/ladder/pipe-saddle.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/pipe-saddle.fcad | part | CompleteEditableIr |  |
| models/ladder/planetary-gearbox.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/planetary-gearbox.fcad | part | CompleteEditableIr |  |
| models/ladder/printed-chain.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/printed-chain.fcad | part | CompleteEditableIr |  |
| models/ladder/printed-hinge.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/printed-hinge.fcad | part | CompleteEditableIr |  |
| models/ladder/pull-handle.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/pull-handle.fcad | part | CompleteEditableIr |  |
| models/ladder/ribbed-cover.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/ribbed-cover.fcad | part | CompleteEditableIr |  |
| models/ladder/rounded-corner.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/rounded-corner.fcad | part | CompleteEditableIr |  |
| models/ladder/scale-ring.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/scale-ring.fcad | part | CompleteEditableIr |  |
| models/ladder/scalloped-knob.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/scalloped-knob.fcad | part | CompleteEditableIr |  |
| models/ladder/scraper-handle.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/scraper-handle.fcad | handle | CompleteEditableIr |  |
| models/ladder/screw-jar.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/screw-jar.fcad | jar | PartialEditableIr | 1 |
| models/ladder/screw-jar.fcad | lid | PartialEditableIr | 1 |
| models/ladder/sensor-housing.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/sensor-housing.fcad | housing | CompleteEditableIr |  |
| models/ladder/sensor-housing.fcad | plate | CompleteEditableIr |  |
| models/ladder/shelf-bracket.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/shelf-bracket.fcad | part | CompleteEditableIr |  |
| models/ladder/snap-cover.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/snap-cover.fcad | cover | PartialEditableIr | 1 |
| models/ladder/snap-cover.fcad | frame | PartialEditableIr | 1 |
| models/ladder/split-wrist-rest.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/split-wrist-rest.fcad | left | PartialEditableIr | 1 |
| models/ladder/split-wrist-rest.fcad | right | PartialEditableIr | 1 |
| models/ladder/spring-button.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/spring-button.fcad | base | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/spring-button.fcad | button | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/spring-button.fcad | housing | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/spring-button.fcad | spring | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/step-drive.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/step-drive.fcad | base | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/step-drive.fcad | cover | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/step-drive.fcad | crank | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/step-drive.fcad | wheel | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/t-grip.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/t-grip.fcad | part | CompleteEditableIr |  |
| models/ladder/tool-grip.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/tool-grip.fcad | grip | CompleteEditableIr |  |
| models/ladder/tube-holder.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/tube-holder.fcad | cap | PartialEditableIr | 1 |
| models/ladder/tube-holder.fcad | holder | PartialEditableIr | 1 |
| models/ladder/twisted-impeller.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/twisted-impeller.fcad | part | CompleteEditableIr |  |
| models/ladder/vent-grille.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/vent-grille.fcad | part | CompleteEditableIr |  |
| models/ladder/vented-shell.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/vented-shell.fcad | part | CompleteEditableIr |  |
| models/ladder/wall-plate.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/wall-plate.fcad | part | CompleteEditableIr |  |
| models/ladder/worm-box.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/worm-box.fcad | bottom | PartialEditableIr | 1 |
| models/ladder/worm-box.fcad | top | PartialEditableIr | 1 |
| models/ladder/worm-box.fcad | wheel | PartialEditableIr | 1 |
| models/ladder/worm-box.fcad | worm | PartialEditableIr | 1 |
| models/measure.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5 |
| models/measure.fcad | part | GenuineFixedOnly |  |
| models/nameplate.fcad | (whole) | CompleteEditableIr |  |
| models/nameplate.fcad | plate | CompleteEditableIr |  |
| models/screw.fcad | (whole) | CompleteEditableIr |  |
| models/screw.fcad | nut | PartialEditableIr | 1 |
| models/screw.fcad | screw | PartialEditableIr | 1 |
| models/sensorbox.fcad | (whole) | CompleteEditableIr |  |
| models/sensorbox.fcad | box | CompleteEditableIr |  |
| models/starter.fcad | (whole) | CompleteEditableIr |  |
| models/starter.fcad | base | PartialEditableIr | 1 |
| models/starter.fcad | lid | PartialEditableIr | 1 |
| models/tube-clamp.fcad | (whole) | CompleteEditableIr |  |
| models/tube-clamp.fcad | base | PartialEditableIr | 1 |
| models/tube-clamp.fcad | cap | PartialEditableIr | 1 |
| models/vase.fcad | (whole) | CompleteEditableIr |  |
| models/vase.fcad | vase | CompleteEditableIr |  |
| site/demos/barrel-hinge/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/barrel-hinge/model.fcad | hinge | CompleteEditableIr |  |
| site/demos/battery-tray/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/battery-tray/model.fcad | tray | CompleteEditableIr |  |
| site/demos/cable-organizer/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/cable-organizer/model.fcad | organizer | CompleteEditableIr |  |
| site/demos/drawer-organizer/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/drawer-organizer/model.fcad | tray | CompleteEditableIr |  |
| site/demos/phone-stand/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/phone-stand/model.fcad | arm | PartialEditableIr | 1, 2 |
| site/demos/phone-stand/model.fcad | base | PartialEditableIr | 1, 2 |
| site/demos/planetary-gearbox/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/planetary-gearbox/model.fcad | carrier | PartialEditableIr | 1, 2 |
| site/demos/planetary-gearbox/model.fcad | planet-a | PartialEditableIr | 1, 2 |
| site/demos/planetary-gearbox/model.fcad | planet-b | PartialEditableIr | 1, 2 |
| site/demos/planetary-gearbox/model.fcad | planet-c | PartialEditableIr | 1, 2 |
| site/demos/planetary-gearbox/model.fcad | ring | PartialEditableIr | 1, 2 |
| site/demos/planetary-gearbox/model.fcad | sun | PartialEditableIr | 1, 2 |
| site/demos/plant-pot/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/plant-pot/model.fcad | pot | PartialEditableIr | 1, 2, 3 |
| site/demos/plant-pot/model.fcad | tray | PartialEditableIr | 1, 2, 3 |
| site/demos/sensor-enclosure/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/sensor-enclosure/model.fcad | base | PartialEditableIr | 1 |
| site/demos/sensor-enclosure/model.fcad | lid | PartialEditableIr | 1 |
| site/demos/spur-gears/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/spur-gears/model.fcad | frame | PartialEditableIr | 1, 2, 3, 4 |
| site/demos/spur-gears/model.fcad | pinion | PartialEditableIr | 1, 2, 3, 4 |
| site/demos/spur-gears/model.fcad | wheel | PartialEditableIr | 1, 2, 3, 4 |
| site/demos/wall-bracket/model.fcad | (whole) | CompleteEditableIr |  |
| site/demos/wall-bracket/model.fcad | bracket | CompleteEditableIr |  |

## Omissions by file

### `examples/bassinet.fcad`

```text
1  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
2  L47  requirements  unsupported  "rests_on(basket, left)"
3  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
4  L49  requirements  unsupported  "rests_on(basket, right)"
```

### `examples/crank.fcad`

```text
1  L50  requirements  unsupported  "rod >= shortest"
2  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
3  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
4  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
5  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
```

### `examples/knob.fcad`

```text
1  L4  equations  unsupported  "name"
2  L31  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
3  L37  sketches  unsupported  "grip.solid.raised(letters, on: blank.skin_at(at: front_at(name_at), up: Z)?, height: raised)"
4  L38  features  unsupported  "part(\"knob\", knob)"
```

### `examples/label.fcad`

```text
1  L28  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
```

### `examples/measure.fcad`

```text
1  file  features  fixed  "it came as finished faces"
2  file  sketches  missing  "it came as finished faces"
3  file  equations  missing  "it came as finished faces"
4  file  requirements  missing  "it came as finished faces"
5  L19  choices  fixed  "only list_faces = false is captured because the model's structure depends on it"
```

### `examples/screw.fcad`

```text
1  L31  requirements  unsupported  "clearance(screw, nut, gap: clearance / 2, within: 0.05mm)"
```

### `examples/starter.fcad`

```text
1  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `models/bassinet.fcad`

```text
1  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
2  L47  requirements  unsupported  "rests_on(basket, left)"
3  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
4  L49  requirements  unsupported  "rests_on(basket, right)"
```

### `models/benchmarks/filter-wheel.fcad`

```text
1  L44  requirements  unsupported  "filter.seats(wheel)"
2  L51  requirements  unsupported  "clearance(wheel, pin, gap: 0.8mm, pulled: (x - index_x, y, 0mm))"
3  L55  requirements  unsupported  "clearance(wheel, light, gap: 1.2mm, pulled: (x - track, y, 0mm))"
4  L79  requirements  unsupported  "clearance(base, wheel, gap: running)"
5  L80  requirements  unsupported  "clearance(wheel, shaft, gap: drive_gap)"
6  L81  requirements  unsupported  "clearance(wheel, collar, gap: 0.35mm)"
7  L82  requirements  unsupported  "shaft.seats(collar)"
8  L83  requirements  unsupported  "bolt.seats(collar)"
9  L84  requirements  unsupported  "shaft.press(bolt, overlap: 0.25mm)"
10  L85  requirements  unsupported  "clearance(base, light, gap: 0.2mm)"
11  L86  requirements  unsupported  "light.seats(filters[0])"
12  L87  requirements  unsupported  "pin.seats(base)"
13  L88  requirements  unsupported  "clearance(base, pin, gap: 0.2mm, pulled: Z * 0.5mm)"
14  L91  requirements  unsupported  "indexing.keeps_clear(0.25mm)"
15  L92  requirements  unsupported  "pin.slides_free(Z)"
16  L94  requirements  unsupported  "check_fastener(end_screw, at: end_seat, into: -Z, under: collar, last: shaft, medium: .Metal, wall: 1.5mm, without: [bolt])"
17  L95  requirements  unsupported  "wheel.stops_at(2deg, around: Z, together_with: filters, without: [shaft, light])"
18  L96  requirements  unsupported  "wheel.stops_at(12deg, around: Z, together_with: filters, without: [pin, light])"
19  L97  requirements  unsupported  "wheel.stops_at(0.5mm, along: Z, together_with: filters, without: [pin, light])"
```

### `models/benchmarks/geared-drive-housing.fcad`

```text
1  L26  requirements  unsupported  "every_tooth_drives(pinion: small, output: rotor, center)?"
2  L33  requirements  unsupported  "shell.common(journal)?.volume() >= journal.volume() - 0.01mm3"
3  L37  requirements  unsupported  "shell.common(ledge)?.volume() >= ledge.volume() - 0.01mm3"
4  L42  requirements  unsupported  "rotor.bounds().high().z - bar.bounds().low().z >= 3mm"
5  L52  requirements  unsupported  "screw.seats(base)"
6  L53  requirements  unsupported  "motor.press(screw, overlap: 0.25mm)"
7  L61  requirements  unsupported  "screw.seats(cover)"
8  L62  requirements  unsupported  "base.press(screw, overlap: 0.2mm)"
9  L64  requirements  unsupported  "check_fastener(cover_screw, at: corners[i], into: -Z, under: cover, last: base, medium: .Plastic, without: [cover_screws[i]])"
10  L68  requirements  unsupported  "check_fastener(bolt, at: bolt_seats[i], into: -Z, under: base, last: motor, medium: .Metal, thread: 3mm, without: [screws[i], pinion, output, slide, cover])"
11  L85  requirements  unsupported  "cover.rests_on(base)"
12  L86  requirements  unsupported  "motor.seats(base)"
13  L87  requirements  unsupported  "clearance(motor, pinion, gap: shaft_gap)"
14  L88  requirements  unsupported  "clearance(cover, pinion, gap: 0.5mm)"
15  L89  requirements  unsupported  "clearance(base, pinion, gap: 0.5mm)"
16  L90  requirements  unsupported  "clearance(base, output, gap: 0.3mm)"
17  L91  requirements  unsupported  "clearance(pinion, output, gap: mesh.gap, within: 0.04mm)"
18  L92  requirements  unsupported  "clearance(output, slide, gap: 0.3mm)"
19  L93  requirements  unsupported  "clearance(cover, slide, gap: 0.4mm)"
20  L94  requirements  unsupported  "clearance(base, slide, gap: 0.4mm)"
21  L97  requirements  unsupported  "gears.keeps_clear(0.2mm)"
22  L99  requirements  unsupported  "part_play(pinion, around: Z, locked: 5deg, without: [output])"
23  L100  requirements  unsupported  "part_play(pinion, along: Z, locked: 0.55mm)"
24  L101  requirements  unsupported  "stroke.keeps_clear(0.3mm)"
25  L102  requirements  unsupported  "pin_travel.keeps_clear(0.28mm)"
26  L103  requirements  unsupported  "slide.stops_at(0.5mm, along: -X)"
27  L104  requirements  unsupported  "slide.stops_at(0.45mm, along: -Z, without: [output])"
```

### `models/benchmarks/gusseted-motor-bracket.fcad`

```text
1  L19  requirements  unsupported  "front - stock - root >= socket + 1mm"
2  L19  requirements  unsupported  "half_span - web - base_row >= socket + 1mm"
3  L20  requirements  unsupported  "axis_height - 15.5mm >= stock + root + 4mm"
4  L47  requirements  unsupported  "frame.common(legs)?.volume() >= legs.volume() - 0.01mm3"
5  L53  requirements  unsupported  "frame.common(required)?.volume() >= required.volume() - 0.01mm3"
6  L64  requirements  unsupported  "bolt.seats(mount)"
7  L65  requirements  unsupported  "motor.press(bolt, overlap: 0.25mm)"
8  L67  requirements  unsupported  "check_fastener(screw, at: seats[i], into: -X, under: mount, last: motor, medium: .Metal, thread: 3mm, without: [screws[i]])"
9  L76  requirements  unsupported  "bolt.seats(mount)"
10  L77  requirements  unsupported  "clearance(mount, bolt, gap: (printer.hole(5.5mm) - 5mm) / 2, pulled: Z * 1mm)"
11  L80  requirements  unsupported  "clearance(mount, motor, gap: 0.3mm, pulled: -X * 1mm)"
12  L80  requirements  unsupported  "motor.seats(mount)"
13  L81  requirements  unsupported  "mass_at_most(mount, 85g, density: 1.24g/cm3)"
```

### `models/benchmarks/screw-lid-bin.fcad`

```text
1  L40  requirements  unsupported  "clearance(bin, lid, gap: play, pulled: Z * play, within: 0.03mm)"
2  L40  requirements  unsupported  "lid.rests_on(bin)"
3  L41  requirements  unsupported  "lid.stops_at(1.2mm, along: Z)"
4  L41  requirements  unsupported  "opening.keeps_clear(0mm)"
```

### `models/crank.fcad`

```text
1  L50  requirements  unsupported  "rod >= shortest"
2  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
3  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
4  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
5  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
```

### `models/knob.fcad`

```text
1  L4  equations  unsupported  "name"
2  L31  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
3  L37  sketches  unsupported  "grip.solid.raised(letters, on: blank.skin_at(at: front_at(name_at), up: Z)?, height: raised)"
4  L38  features  unsupported  "part(\"knob\", knob)"
```

### `models/label.fcad`

```text
1  L28  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
```

### `models/ladder/ball-mount.fcad`

```text
1  L38  requirements  unsupported  "clearance(ball, ring, gap: 0.3mm)"
2  L38  requirements  unsupported  "clearance(base, ball, gap: 0.2mm)"
3  L38  requirements  unsupported  "clearance(base, ring, gap: 0.29mm)"
```

### `models/ladder/bike-fender.fcad`

```text
1  L27  requirements  unsupported  "clearance(forward, middle, gap: 0.2mm)"
2  L27  requirements  unsupported  "clearance(middle, back, gap: 0.2mm)"
```

### `models/ladder/blower.fcad`

```text
1  L34  requirements  unsupported  "clearance(wheel, cover, gap: 2mm)"
2  L34  requirements  unsupported  "clearance(wheel, housing, gap: 1mm)"
3  L34  requirements  unsupported  "rests_on(cover, housing)"
```

### `models/ladder/crank-slider.fcad`

```text
1  L31  requirements  unsupported  "clearance(base, crank, gap: 0.2mm)"
2  L32  requirements  unsupported  "clearance(crank, rod, gap: 0.2mm)"
3  L33  requirements  unsupported  "clearance(rod, slider, gap: 0.2mm)"
4  L34  requirements  unsupported  "clearance(base, slider, gap: 0.3mm)"
```

### `models/ladder/fish-jar.fcad`

```text
1  L49  requirements  unsupported  "clearance(jar, lid, gap: 0.2mm)"
```

### `models/ladder/lidded-box.fcad`

```text
1  L17  requirements  unsupported  "clearance(base, lid, gap: 0.2mm, pulled: (0mm, 0mm, 1mm))"
```

### `models/ladder/meter-case.fcad`

```text
1  L16  requirements  unsupported  "rests_on(lid, case)"
```

### `models/ladder/pin-hinge.fcad`

```text
1  L23  requirements  unsupported  "clearance(left, pin, gap: 0.2mm)"
2  L23  requirements  unsupported  "clearance(left, right, gap: 0.5mm)"
3  L23  requirements  unsupported  "clearance(right, pin, gap: 0.2mm)"
```

### `models/ladder/screw-jar.fcad`

```text
1  L26  requirements  unsupported  "clearance(jar, lid, gap: 0.4mm)"
```

### `models/ladder/snap-cover.fcad`

```text
1  L19  requirements  unsupported  "clearance(frame, cover, gap: 0.2mm)"
```

### `models/ladder/split-wrist-rest.fcad`

```text
1  L19  requirements  unsupported  "clearance(left, right, gap: gap)"
```

### `models/ladder/spring-button.fcad`

```text
1  L33  requirements  unsupported  "clearance(base, spring, gap: 0.1mm)"
2  L34  requirements  unsupported  "clearance(spring, button, gap: 0.1mm)"
3  L35  requirements  unsupported  "clearance(button, housing, gap: 0.2mm)"
4  L36  requirements  unsupported  "clearance(base, button, gap: 22mm - stop)"
```

### `models/ladder/step-drive.fcad`

```text
1  L16  requirements  unsupported  "clearance(base, wheel, gap: 0.2mm)"
2  L17  requirements  unsupported  "clearance(base, crank, gap: 0.2mm)"
3  L18  requirements  unsupported  "clearance(wheel, crank, gap: 0.4mm)"
4  L19  requirements  unsupported  "clearance(crank, cover, gap: 0.4mm)"
```

### `models/ladder/tube-holder.fcad`

```text
1  L48  requirements  unsupported  "clearance(holder, cap, gap: 2 * gap)"
```

### `models/ladder/worm-box.fcad`

```text
1  L34  requirements  unsupported  "clearance(worm, wheel, gap: backlash)"
```

### `models/measure.fcad`

```text
1  file  features  fixed  "it came as finished faces"
2  file  sketches  missing  "it came as finished faces"
3  file  equations  missing  "it came as finished faces"
4  file  requirements  missing  "it came as finished faces"
5  L19  choices  fixed  "only list_faces = false is captured because the model's structure depends on it"
```

### `models/screw.fcad`

```text
1  L31  requirements  unsupported  "clearance(screw, nut, gap: clearance / 2, within: 0.05mm)"
```

### `models/starter.fcad`

```text
1  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `models/tube-clamp.fcad`

```text
1  L29  requirements  unsupported  "clearance(base, cap, squeeze)"
```

### `site/demos/phone-stand/model.fcad`

```text
1  L42  requirements  unsupported  "assembly_order(base: [base], steps: [insert_step(arm, -Z, 110mm)?])"
2  L43  requirements  unsupported  "tilt.keeps_clear(0.2mm)"
```

### `site/demos/planetary-gearbox/model.fcad`

```text
1  L45  requirements  unsupported  "assembly_order(base: [carrier], steps: [\n        insert_step(ring, -Z, 30mm)?, insert_step(sun, -Z, 30mm)?, insert_step(a, -Z, 30mm)?,\n        insert_step(b, -Z, 30mm)?, insert_step(c, -Z, 30mm)?,\n    ])"
2  L49  requirements  unsupported  "run.stays_down(held: [carrier, ring], ways: [way_up(\"upright\", up: Z)], climb: 0.1mm)"
```

### `site/demos/plant-pot/model.fcad`

```text
1  L67  requirements  unsupported  "assembly_order(base: [tray], steps: [insert_step(pot, -Z, height + 20mm)?])"
2  L71  requirements  unsupported  "rests_on(pot, tray)"
3  L72  requirements  unsupported  "clearance(tray, pot, gap: seat_gap, pulled: Z * 1mm)"
```

### `site/demos/sensor-enclosure/model.fcad`

```text
1  L42  requirements  unsupported  "clearance(base, lid, gap)"
```

### `site/demos/spur-gears/model.fcad`

```text
1  L45  requirements  unsupported  "assembly_order(\n        base: [frame],\n        steps: [\n            insert_step(pinion, -Z, thickness + 15mm)?,\n            insert_step(wheel, -Z, thickness + 15mm)?,\n        ],\n    )"
2  L54  requirements  unsupported  "rests_on(pinion, frame)"
3  L54  requirements  unsupported  "rests_on(wheel, frame)"
4  L55  requirements  unsupported  "spin.keeps_clear(0.05mm)"
```

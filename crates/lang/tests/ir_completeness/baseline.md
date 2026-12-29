# Shared IR baseline

| Scope | Total | Complete | Partial | Fixed only | Failed |
|---|---:|---:|---:|---:|---:|
| Whole models | 94 | 1 | 1 | 0 | 92 |
| Part selections | 191 | 2 | 0 | 0 | 189 |

14 of 16 files under `examples/` are byte-identical to files under `models/`. The 94 paths and 191 selections cover 80 distinct file contents and 169 distinct content and part pairs.

Each case counts once per missing intent kind. Categories overlap.

| Missing intent | Models | Selections |
|---|---:|---:|
| features | 93 | 189 |
| sketches | 89 | 147 |
| equations | 49 | 40 |
| requirements | 42 | 129 |

Omission numbers refer to the list for each file below. Repeated numbers retain multiplicity.

| Model | Selection | Result | Reported omissions |
|---|---|---|---|
| examples/bassinet.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| examples/bassinet.fcad | basket | CaptureFailed (Empty) | 1, 2, 9, 10, 11, 12 |
| examples/bassinet.fcad | frame-left | CaptureFailed (Empty) | 3, 4, 6, 9, 10, 11, 12 |
| examples/bassinet.fcad | frame-right | CaptureFailed (Empty) | 3, 4, 7, 9, 10, 11, 12 |
| examples/bracket.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| examples/bracket.fcad | bracket | CaptureFailed (Empty) | 1, 2, 3, 4 |
| examples/channel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| examples/channel.fcad | channel | CaptureFailed (Empty) | 11, 12 |
| examples/crank.fcad | (whole) | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| examples/crank.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 10, 11, 12, 13 |
| examples/crank.fcad | disc | CaptureFailed (Empty) | 1, 4, 5, 10, 11, 12, 13 |
| examples/crank.fcad | rod | CaptureFailed (Empty) | 1, 6, 7, 10, 11, 12, 13 |
| examples/crank.fcad | slider | CaptureFailed (Empty) | 1, 8, 9, 10, 11, 12, 13 |
| examples/duct.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| examples/duct.fcad | duct | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| examples/funnel.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| examples/funnel.fcad | funnel | CaptureFailed (Empty) | 1, 2 |
| examples/handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| examples/handle.fcad | grip | CaptureFailed (Empty) | 1, 3, 4, 5, 6 |
| examples/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| examples/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| examples/label.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| examples/label.fcad | label-engraved | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 10, 11 |
| examples/label.fcad | label-raised | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/measure.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| examples/measure.fcad | part | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8, 10, 12, 13 |
| examples/nameplate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10 |
| examples/nameplate.fcad | plate | CaptureFailed (Empty) | 9, 10 |
| examples/plate.fcad | (whole) | CompleteEditableIr |  |
| examples/plate.fcad | plate | CompleteEditableIr |  |
| examples/screw.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| examples/screw.fcad | nut | CaptureFailed (Empty) | 2, 4, 5 |
| examples/screw.fcad | screw | CaptureFailed (Empty) | 1, 3, 5 |
| examples/sensorbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/sensorbox.fcad | box | CaptureFailed (Empty) | 4, 5, 6, 7, 8, 9 |
| examples/starter.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/starter.fcad | base | CaptureFailed (Empty) | 2, 3, 7, 9 |
| examples/starter.fcad | lid | CaptureFailed (Empty) | 1, 4, 5, 6, 8, 9 |
| examples/vase.fcad | (whole) | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8 |
| examples/vase.fcad | vase | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/bassinet.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/bassinet.fcad | basket | CaptureFailed (Empty) | 1, 2, 9, 10, 11, 12 |
| models/bassinet.fcad | frame-left | CaptureFailed (Empty) | 3, 4, 6, 9, 10, 11, 12 |
| models/bassinet.fcad | frame-right | CaptureFailed (Empty) | 3, 4, 7, 9, 10, 11, 12 |
| models/benchmarks/filter-wheel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | base | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | collar | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | end-bolt | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | filter-0 | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | filter-1 | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | filter-2 | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | filter-3 | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | index-pin | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | light | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | shaft | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/filter-wheel.fcad | wheel | CaptureFailed (Empty) | 23, 24, 25, 26, 27, 28, 29, 30 |
| models/benchmarks/geared-drive-housing.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | bolt-0 | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | bolt-1 | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | cover | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-0 | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-1 | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-2 | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-3 | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | housing | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | motor | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | output | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | pinion | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/geared-drive-housing.fcad | shuttle | CaptureFailed (Empty) | 4, 5, 16, 21, 22, 26, 51, 52, 53 |
| models/benchmarks/gusseted-motor-bracket.fcad | (whole) | CaptureFailed (Empty) | 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-0 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-1 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-2 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-3 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-0 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-1 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-2 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-3 | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | motor | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/gusseted-motor-bracket.fcad | mount | CaptureFailed (Empty) | 1, 2, 3, 21, 23, 38, 39, 40 |
| models/benchmarks/screw-lid-bin.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/benchmarks/screw-lid-bin.fcad | bin | CaptureFailed (Empty) | 1, 4, 6, 7, 8, 9 |
| models/benchmarks/screw-lid-bin.fcad | lid | CaptureFailed (Empty) | 2, 3, 5, 6, 7, 8, 9 |
| models/bracket.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/bracket.fcad | bracket | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/calibration.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/calibration.fcad | foot-0 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | foot-10 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | foot-15 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | foot-20 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | foot-25 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | foot-30 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | foot-5 | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | gauge | CaptureFailed (Empty) | 6 |
| models/calibration.fcad | key | CaptureFailed (Empty) | 6 |
| models/channel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/channel.fcad | channel | CaptureFailed (Empty) | 11, 12 |
| models/crank.fcad | (whole) | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/crank.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 10, 11, 12, 13 |
| models/crank.fcad | disc | CaptureFailed (Empty) | 1, 4, 5, 10, 11, 12, 13 |
| models/crank.fcad | rod | CaptureFailed (Empty) | 1, 6, 7, 10, 11, 12, 13 |
| models/crank.fcad | slider | CaptureFailed (Empty) | 1, 8, 9, 10, 11, 12, 13 |
| models/duct.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/duct.fcad | duct | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/funnel.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/funnel.fcad | funnel | CaptureFailed (Empty) | 1, 2 |
| models/handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/handle.fcad | grip | CaptureFailed (Empty) | 1, 3, 4, 5, 6 |
| models/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/label.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/label.fcad | label-engraved | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 10, 11 |
| models/label.fcad | label-raised | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/ladder/ball-mount.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/ball-mount.fcad | ball | CaptureFailed (Empty) | 3, 6, 8, 9, 10 |
| models/ladder/ball-mount.fcad | base | CaptureFailed (Empty) | 1, 2, 5, 8, 9, 10 |
| models/ladder/ball-mount.fcad | ring | CaptureFailed (Empty) | 4, 7, 8, 9, 10 |
| models/ladder/bike-fender.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/ladder/bike-fender.fcad | front | CaptureFailed (Empty) | 1, 4, 8, 9 |
| models/ladder/bike-fender.fcad | middle | CaptureFailed (Empty) | 3, 5, 6, 8, 9 |
| models/ladder/bike-fender.fcad | rear | CaptureFailed (Empty) | 2, 7, 8, 9 |
| models/ladder/blower.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18 |
| models/ladder/blower.fcad | cover | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 12, 13, 16, 17, 18 |
| models/ladder/blower.fcad | housing | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18 |
| models/ladder/blower.fcad | wheel | CaptureFailed (Empty) | 14, 15, 16, 17, 18 |
| models/ladder/crank-slider.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/ladder/crank-slider.fcad | base | CaptureFailed (Empty) | 1, 5, 9, 10, 11, 12 |
| models/ladder/crank-slider.fcad | crank | CaptureFailed (Empty) | 2, 6, 9, 10, 11, 12 |
| models/ladder/crank-slider.fcad | rod | CaptureFailed (Empty) | 3, 7, 9, 10, 11, 12 |
| models/ladder/crank-slider.fcad | slider | CaptureFailed (Empty) | 4, 8, 9, 10, 11, 12 |
| models/ladder/crossing-manifold.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/ladder/crossing-manifold.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/ladder/duct-transition.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/duct-transition.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/electronics-box.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/electronics-box.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/fish-jar.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/fish-jar.fcad | jar | CaptureFailed (Empty) | 1, 2, 3, 6, 8 |
| models/ladder/fish-jar.fcad | lid | CaptureFailed (Empty) | 4, 5, 7, 8 |
| models/ladder/flanged-hub.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/flanged-hub.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/gear-pair.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/gear-pair.fcad | large | CaptureFailed (Empty) | 1, 2, 3, 5 |
| models/ladder/gear-pair.fcad | small | CaptureFailed (Empty) | 4, 6 |
| models/ladder/honeycomb-grille.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/honeycomb-grille.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/hose-adapter.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/ladder/hose-adapter.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/ladder/hose-elbow.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/hose-elbow.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/lattice-panel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/lattice-panel.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/lidded-box.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/lidded-box.fcad | box | CaptureFailed (Empty) | 1, 2, 3, 8, 10 |
| models/ladder/lidded-box.fcad | lid | CaptureFailed (Empty) | 1, 4, 5, 6, 7, 9, 10 |
| models/ladder/lock-clamp.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/lock-clamp.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/marble-track.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30 |
| models/ladder/marble-track.fcad | lower | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 27, 28, 30 |
| models/ladder/marble-track.fcad | pin | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | upper | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 29 |
| models/ladder/meter-case.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/meter-case.fcad | case | CaptureFailed (Empty) | 2, 3, 6 |
| models/ladder/meter-case.fcad | lid | CaptureFailed (Empty) | 4, 5, 6 |
| models/ladder/name-tag.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/name-tag.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/parts-tray.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/parts-tray.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/picture-vase.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/picture-vase.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/pin-hinge.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/pin-hinge.fcad | left | CaptureFailed (Empty) | 1, 2, 7, 11, 12, 13 |
| models/ladder/pin-hinge.fcad | pin | CaptureFailed (Empty) | 4, 5, 6, 9, 10, 11, 12, 13 |
| models/ladder/pin-hinge.fcad | right | CaptureFailed (Empty) | 3, 8, 11, 12, 13 |
| models/ladder/pipe-saddle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/pipe-saddle.fcad | part | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/planetary-gearbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/planetary-gearbox.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/printed-chain.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/printed-chain.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/printed-hinge.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/printed-hinge.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/pull-handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/pull-handle.fcad | part | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/ribbed-cover.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/ribbed-cover.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/rounded-corner.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/rounded-corner.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/scale-ring.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/scale-ring.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/scalloped-knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/scalloped-knob.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/scraper-handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/scraper-handle.fcad | handle | CaptureFailed (Empty) | 4, 5 |
| models/ladder/screw-jar.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/screw-jar.fcad | jar | CaptureFailed (Empty) | 1, 3, 5 |
| models/ladder/screw-jar.fcad | lid | CaptureFailed (Empty) | 2, 4, 5 |
| models/ladder/sensor-housing.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| models/ladder/sensor-housing.fcad | housing | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 14 |
| models/ladder/sensor-housing.fcad | plate | CaptureFailed (Empty) | 10, 11, 12, 13, 15 |
| models/ladder/shelf-bracket.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/shelf-bracket.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/snap-cover.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/snap-cover.fcad | cover | CaptureFailed (Empty) | 3, 5, 6 |
| models/ladder/snap-cover.fcad | frame | CaptureFailed (Empty) | 1, 2, 4, 6 |
| models/ladder/split-wrist-rest.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/ladder/split-wrist-rest.fcad | left | CaptureFailed (Empty) | 1, 3, 5, 6, 9 |
| models/ladder/split-wrist-rest.fcad | right | CaptureFailed (Empty) | 2, 4, 7, 8, 9 |
| models/ladder/spring-button.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23 |
| models/ladder/spring-button.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 20, 21, 22, 23 |
| models/ladder/spring-button.fcad | button | CaptureFailed (Empty) | 14, 18, 20, 21, 22, 23 |
| models/ladder/spring-button.fcad | housing | CaptureFailed (Empty) | 1, 12, 13, 19, 20, 21, 22, 23 |
| models/ladder/spring-button.fcad | spring | CaptureFailed (Empty) | 16, 17, 20, 21, 22, 23 |
| models/ladder/step-drive.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/ladder/step-drive.fcad | base | CaptureFailed (Empty) | 1, 2, 9, 10, 11, 12 |
| models/ladder/step-drive.fcad | cover | CaptureFailed (Empty) | 7, 8, 9, 10, 11, 12 |
| models/ladder/step-drive.fcad | crank | CaptureFailed (Empty) | 5, 6, 9, 10, 11, 12 |
| models/ladder/step-drive.fcad | wheel | CaptureFailed (Empty) | 3, 4, 9, 10, 11, 12 |
| models/ladder/t-grip.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/t-grip.fcad | part | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/tool-grip.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/tool-grip.fcad | grip | CaptureFailed (Empty) | 2, 3 |
| models/ladder/tube-holder.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17 |
| models/ladder/tube-holder.fcad | cap | CaptureFailed (Empty) | 1, 4, 5, 6, 12, 16, 17 |
| models/ladder/tube-holder.fcad | holder | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17 |
| models/ladder/twisted-impeller.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/twisted-impeller.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/vent-grille.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/vent-grille.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/vented-shell.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/vented-shell.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/wall-plate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/wall-plate.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/worm-box.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/ladder/worm-box.fcad | bottom | CaptureFailed (Empty) | 8, 9, 12 |
| models/ladder/worm-box.fcad | top | CaptureFailed (Empty) | 10, 11, 12 |
| models/ladder/worm-box.fcad | wheel | CaptureFailed (Empty) | 3, 6, 7, 12 |
| models/ladder/worm-box.fcad | worm | CaptureFailed (Empty) | 3, 4, 5, 12 |
| models/measure.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/measure.fcad | part | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8, 10, 12, 13 |
| models/nameplate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10 |
| models/nameplate.fcad | plate | CaptureFailed (Empty) | 9, 10 |
| models/screw.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/screw.fcad | nut | CaptureFailed (Empty) | 2, 4, 5 |
| models/screw.fcad | screw | CaptureFailed (Empty) | 1, 3, 5 |
| models/sensorbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/sensorbox.fcad | box | CaptureFailed (Empty) | 4, 5, 6, 7, 8, 9 |
| models/starter.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/starter.fcad | base | CaptureFailed (Empty) | 2, 3, 7, 9 |
| models/starter.fcad | lid | CaptureFailed (Empty) | 1, 4, 5, 6, 8, 9 |
| models/tube-clamp.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/tube-clamp.fcad | base | CaptureFailed (Empty) | 1, 2, 5, 7 |
| models/tube-clamp.fcad | cap | CaptureFailed (Empty) | 3, 4, 6, 7 |
| models/vase.fcad | (whole) | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8 |
| models/vase.fcad | vase | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| site/demos/barrel-hinge/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| site/demos/barrel-hinge/model.fcad | hinge | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| site/demos/battery-tray/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| site/demos/battery-tray/model.fcad | tray | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| site/demos/cable-organizer/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| site/demos/cable-organizer/model.fcad | organizer | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| site/demos/drawer-organizer/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| site/demos/drawer-organizer/model.fcad | tray | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| site/demos/phone-stand/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| site/demos/phone-stand/model.fcad | arm | CaptureFailed (Empty) | 4, 5, 6, 7 |
| site/demos/phone-stand/model.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 6, 7 |
| site/demos/planetary-gearbox/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 11, 12, 13, 14, 15, 16, 17 |
| site/demos/planetary-gearbox/model.fcad | carrier | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 16, 17 |
| site/demos/planetary-gearbox/model.fcad | planet-a | CaptureFailed (Empty) | 1, 11, 12, 16, 17 |
| site/demos/planetary-gearbox/model.fcad | planet-b | CaptureFailed (Empty) | 1, 11, 13, 16, 17 |
| site/demos/planetary-gearbox/model.fcad | planet-c | CaptureFailed (Empty) | 1, 11, 14, 16, 17 |
| site/demos/planetary-gearbox/model.fcad | ring | CaptureFailed (Empty) | 1, 9, 10, 16, 17 |
| site/demos/planetary-gearbox/model.fcad | sun | CaptureFailed (Empty) | 1, 7, 8, 16, 17 |
| site/demos/plant-pot/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| site/demos/plant-pot/model.fcad | pot | CaptureFailed (Empty) | 1, 2, 10, 11, 12, 13 |
| site/demos/plant-pot/model.fcad | tray | CaptureFailed (Empty) | 3, 4, 5, 6, 7, 8, 9, 11, 12, 13 |
| site/demos/sensor-enclosure/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| site/demos/sensor-enclosure/model.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 9 |
| site/demos/sensor-enclosure/model.fcad | lid | CaptureFailed (Empty) | 1, 6, 7, 8, 9 |
| site/demos/spur-gears/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18 |
| site/demos/spur-gears/model.fcad | frame | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 15, 16, 17, 18 |
| site/demos/spur-gears/model.fcad | pinion | CaptureFailed (Empty) | 10, 11, 12, 15, 16, 17, 18 |
| site/demos/spur-gears/model.fcad | wheel | CaptureFailed (Empty) | 1, 2, 8, 9, 10, 13, 14, 15, 16, 17, 18 |
| site/demos/wall-bracket/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| site/demos/wall-bracket/model.fcad | bracket | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |

## Omissions by file

### `examples/bassinet.fcad`

```text
1  L26  features  unsupported  "part(\"basket\", basket()?, place: (0mm, 0mm, stand_height), plate: 1, spot: (0mm, 0mm),\n        // the ceilings of the two stars, which are 0.8 mm deep\n        most_reach: 0.9mm,\n        // the bed has no room for a brim, and supports would only fill the stars\n        supports: .Off, brim: .Off)"
2  L26  sketches  unsupported  "basket()"
3  L31  features  unsupported  "frame()?"
4  L31  sketches  unsupported  "frame()"
5  L36  equations  unsupported  "(stand_height + (arm_height + tab_height) / 2) / cos(tilt) + frame_thickness * tan(tilt) / 2 + 2mm"
6  L38  features  unsupported  "part(\"frame-left\", leg, print: back, place: stands.then(back), plate: 2, spot: (-9mm, apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
7  L40  features  unsupported  "part(\"frame-right\", leg, place: stands, plate: 2, spot: (9mm, -apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
8  L44  equations  unsupported  "(out * sin(tilt), -out * cos(tilt))"
9  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
10  L47  requirements  unsupported  "rests_on(basket, left)"
11  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
12  L49  requirements  unsupported  "rests_on(basket, right)"
```

### `examples/bracket.fcad`

```text
1  L19  features  unsupported  "side_view()?.extrude(width)"
2  L20  features  unsupported  "for up in [22mm, 40mm] with bracket = bracket {\n        // drilled from the room toward the wall\n        bracket.drill(at: (thick, up, width / 2), way: -X, radius: screw / 2, head: .Countersink(radius: screw, angle: 90deg))?\n    }"
3  L25  sketches  unsupported  "bracket.chamfer(edges().at((reach, thick, width / 2)), size: bevel)"
4  L26  features  unsupported  "part(\"bracket\", bracket)"
```

### `examples/channel.fcad`

```text
1  L16  equations  unsupported  "tails"
2  L21  features  unsupported  "sector(inner, outer, from: 0mm, to: height)?"
3  L22  features  unsupported  "sector(inner: inner + wall, outer: outer - wall, from: floor, to: height)?"
4  L24  features  unsupported  "for i in 0..7 with whole = ring.cut(room)? {\n        let at = polar(radius, turn * ((i + 0.5) / 7 - 0.5))\n        whole.cut(cylinder(radius: 2.5mm, height: 3 * floor, at: (at.x, at.y, -floor))?)?\n    }"
5  L30  features  unsupported  "if tails {\n        .Dovetails(slide: -Z, width: 14mm, depth: 4mm, count: 2)\n    } else {\n        .Pins(diameter: 5mm, depth: 12mm, count: 2)\n    }"
6  L36  features  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
7  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)"
8  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)?.with_x(Z)"
9  L39  features  unsupported  "for i in 1..pieces {\n        seam(start.moved(turn(turn * (i / pieces - 0.5), around: Z))?, joint)?\n    }"
10  L43  features  unsupported  "if tails { None } else { Some(2.5mm) }"
11  L44  features  unsupported  "split(\"channel\", whole, seams, most_reach)"
12  L44  sketches  unsupported  "split(\"channel\", whole, seams, most_reach)"
```

### `examples/crank.fcad`

```text
1  L50  requirements  unsupported  "rod >= shortest"
2  L52  features  unsupported  "part(\"base\", base()?)"
3  L52  sketches  unsupported  "base()"
4  L53  features  unsupported  "part(\"disc\", disc()?)"
5  L53  sketches  unsupported  "disc()"
6  L54  features  unsupported  "part(\"rod\", rod_between()?)"
7  L54  sketches  unsupported  "rod_between()"
8  L55  features  unsupported  "part(\"slider\", slider()?)"
9  L55  sketches  unsupported  "slider()"
10  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
11  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
12  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
13  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
```

### `examples/duct.fcad`

```text
1  L18  equations  unsupported  "fit"
2  L21  features  unsupported  "circle(radius: hose / 2 - printer.gap(fit))"
3  L23  features  unsupported  "rounded_rectangle(width: height, height: width, radius: height / 6)"
4  L26  features  unsupported  "path_of_the_air()?"
5  L27  equations  unsupported  "collar / path.length()"
6  L34  features  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
7  L34  sketches  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
8  L42  features  unsupported  "part(\"duct\", duct)"
```

### `examples/funnel.fcad`

```text
1  L21  sketches  unsupported  "loft([\n        section(mouth.drawing().cut(throat.drawing())?, on: GROUND),\n        section(ring, on: plane(at: (0mm, 0mm, slope), facing: Z)?),\n        section(ring, on: plane(at: (0mm, 0mm, slope + neck), facing: Z)?),\n    ])"
2  L26  features  unsupported  "part(\"funnel\", funnel)"
```

### `examples/handle.fcad`

```text
1  L20  features  unsupported  "Oval(up: 0, size: 0.8)"
2  L29  equations  unsupported  "foot.size * min(width, depth) - 2 * edge"
3  L30  requirements  unsupported  "tang + 2 * around <= least"
4  L32  features  unsupported  "for oval in ovals {\n        ellipse(radius_x: oval.size * width / 2, radius_y: oval.size * depth / 2)?\n            .on(plane(at: (0mm, 0mm, oval.up * length), facing: Z)?)\n    }"
5  L39  sketches  unsupported  "grip.chamfer(edges().beside(faces().facing(-Z)), size: edge)?\n        .drill(at: (0mm, 0mm, 0mm), way: Z, radius: tang / 2, depth: reach)"
6  L42  features  unsupported  "part(\"grip\", grip, most_reach: tang / 2)"
```

### `examples/knob.fcad`

```text
1  L4  equations  unsupported  "name"
2  L8  equations  unsupported  "font"
3  L31  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
4  L32  requirements  unsupported  "STANDARD_NOZZLE.check_relief(raised, .Upright)?"
5  L34  features  unsupported  "blank()?"
6  L35  features  unsupported  "blank.gripped(on: blank.skin_at(at: front_at(grip_at), up: Z)?, length: grip_length)"
7  L35  features  unsupported  "blank.skin_at(at: front_at(grip_at), up: Z)"
8  L36  requirements  unsupported  "STANDARD_NOZZLE.check_grip(grip)?"
9  L37  sketches  unsupported  "grip.solid.raised(letters, on: blank.skin_at(at: front_at(name_at), up: Z)?, height: raised)"
10  L38  features  unsupported  "part(\"knob\", knob)"
```

### `examples/label.fcad`

```text
1  L4  equations  unsupported  "text"
2  L8  equations  unsupported  "font"
3  L23  features  unsupported  "letters.bounds()"
4  L24  equations  unsupported  "around.width + 2 * margin"
5  L25  equations  unsupported  "around.height + 2 * margin"
6  L26  requirements  unsupported  "max(width, height) <= longest"
7  L28  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
8  L36  features  unsupported  "part(\"label-raised\", plate.join(standing)?)"
9  L36  sketches  unsupported  "plate.join(standing)"
10  L37  features  unsupported  "part(\"label-engraved\", plate.cut(standing)?, place: behind)"
11  L37  sketches  unsupported  "plate.cut(standing)"
```

### `examples/measure.fcad`

```text
1  L4  equations  unsupported  "file"
2  L6  equations  unsupported  "list_faces"
3  L12  sketches  unsupported  "file.read_stl(unit: .Millimeter)?.solid()"
4  L13  features  unsupported  "solid.bounds()"
5  L14  requirements  unsupported  "dbg(bounds.size())"
6  L15  requirements  unsupported  "dbg(bounds.low())"
7  L16  requirements  unsupported  "dbg(bounds.high())"
8  L17  requirements  unsupported  "dbg(solid.volume())"
9  L19  features  unsupported  "if list_faces { solid.faces()? } else { [] }"
10  L20  requirements  unsupported  "for face in listed if face.area() >= ledge { dbg(told(face)) }"
11  L21  features  unsupported  "(for face in listed if face.area() < ledge { face }).len()"
12  L22  requirements  unsupported  "if ledges > 0 { dbg(\"{ledges} more faces below {ledge}, between the facets of round ones\") }"
13  L23  features  unsupported  "part(\"part\", solid)"
```

### `examples/nameplate.fcad`

```text
1  L7  equations  unsupported  "text"
2  L9  equations  unsupported  "lettering"
3  L15  equations  unsupported  "font"
4  L23  features  unsupported  "font.draw(text, size, align: .Center)"
5  L23  features  unsupported  "font.draw(text, size, align: .Center)?.centered()"
6  L24  features  unsupported  "words.bounds()"
7  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )"
8  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )?.extrude(thick)"
9  L32  features  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
10  L32  sketches  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
```

### `examples/screw.fcad`

```text
1  L20  sketches  unsupported  "head.join(rod.moved((0mm, 0mm, start))?)"
2  L26  sketches  unsupported  "nut.moved((0mm, 0mm, start + 3 * pitch))"
3  L28  features  unsupported  "part(\"screw\", screw)"
4  L29  features  unsupported  "part(\"nut\", nut)"
5  L31  requirements  unsupported  "clearance(screw, nut, gap: clearance / 2, within: 0.05mm)"
```

### `examples/sensorbox.fcad`

```text
1  L16  equations  unsupported  "vents"
2  L18  equations  unsupported  "label"
3  L20  equations  unsupported  "font"
4  L28  features  unsupported  "tray()?\n        .join(posts()?)"
5  L28  features  unsupported  "tray()?\n        .join(posts()?)?\n        .cut(slots()?)"
6  L28  features  unsupported  "tray()?\n        .join(posts()?)?\n        .cut(slots()?)?\n        .join(letters()?)"
7  L32  features  unsupported  "for x in [-width / 4, width / 4] with box = box {\n        // for the screws into the wall, each with a cone for the head\n        box.drill(at: (x, 0mm, wall), way: -Z, radius: 2mm, head: .Countersink(radius: 3mm, angle: 90deg))?\n    }"
8  L38  sketches  unsupported  "box.punch(notch, on: FRONT.moved((0mm, -depth / 2, 0mm))?, depth: wall + more)"
9  L39  features  unsupported  "part(\"box\", box)"
```

### `examples/starter.fcad`

```text
1  L12  equations  unsupported  "fit"
2  L18  features  unsupported  "block(width: width - 2 * wall, depth: depth - 2 * wall, height, from: wall)?"
3  L19  sketches  unsupported  "block(width, depth, height, from: 0mm)?.cut(room)"
4  L22  equations  unsupported  "2 * (wall + printer.gap(fit))"
5  L24  features  unsupported  "block(width: width - inset, depth: depth - inset, height: lip + wall / 2, from: height - lip)?"
6  L25  sketches  unsupported  "block(width, depth, height: wall, from: height)?.join(tongue)"
7  L27  features  unsupported  "part(\"base\", base)"
8  L29  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
9  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `examples/vase.fcad`

```text
1  L29  requirements  unsupported  "height >= least_shape * width"
2  L31  features  unsupported  "faces()"
3  L31  features  unsupported  "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)"
4  L33  features  unsupported  "hollow.whole_skin_at(at: (0mm, -foot * width / 2, 0.001mm), up: Z)"
5  L34  features  unsupported  "hollow.engraved_texture(\n        height_map(picture())?,\n        on: side.skin,\n        span: .Around(1),\n        height: side.length - 2 * border,\n        relief,\n        cell,\n        // the edge of the picture leans out over the vase, so a deep one takes a longer way to run out\n        fade: 2 * relief,\n    )"
6  L35  features  unsupported  "height_map(picture())"
7  L44  features  unsupported  "part(\"vase\", lit.solid)"
8  L44  sketches  unsupported  "lit.solid"
```

### `models/bassinet.fcad`

```text
1  L26  features  unsupported  "part(\"basket\", basket()?, place: (0mm, 0mm, stand_height), plate: 1, spot: (0mm, 0mm),\n        // the ceilings of the two stars, which are 0.8 mm deep\n        most_reach: 0.9mm,\n        // the bed has no room for a brim, and supports would only fill the stars\n        supports: .Off, brim: .Off)"
2  L26  sketches  unsupported  "basket()"
3  L31  features  unsupported  "frame()?"
4  L31  sketches  unsupported  "frame()"
5  L36  equations  unsupported  "(stand_height + (arm_height + tab_height) / 2) / cos(tilt) + frame_thickness * tan(tilt) / 2 + 2mm"
6  L38  features  unsupported  "part(\"frame-left\", leg, print: back, place: stands.then(back), plate: 2, spot: (-9mm, apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
7  L40  features  unsupported  "part(\"frame-right\", leg, place: stands, plate: 2, spot: (9mm, -apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
8  L44  equations  unsupported  "(out * sin(tilt), -out * cos(tilt))"
9  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
10  L47  requirements  unsupported  "rests_on(basket, left)"
11  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
12  L49  requirements  unsupported  "rests_on(basket, right)"
```

### `models/benchmarks/filter-wheel.fcad`

```text
1  L20  features  unsupported  "cylinder(radius: 42mm, height: floor, at: (0mm, 0mm, 0mm))"
2  L21  features  unsupported  "cylinder(radius: 7mm, height: floor + 2mm, at: (track, 0mm, -1mm))"
3  L22  features  unsupported  "cylinder(radius: 4.5mm, height: floor + 2mm, at: (0mm, 0mm, -1mm))"
4  L23  features  unsupported  "cylinder(radius: 2.4mm, height: 3mm, at: (index_x, 0mm, 2mm))"
5  L24  features  unsupported  "part(\"base\", plate.cut(window)?.cut(bearing)?.cut(socket)?, least_width: 2mm, most_overhang: 1mm2)"
6  L24  features  unsupported  "plate.cut(window)"
7  L24  features  unsupported  "plate.cut(window)?.cut(bearing)"
8  L24  features  unsupported  "plate.cut(window)?.cut(bearing)?.cut(socket)"
9  L27  features  unsupported  "cylinder(radius, height: thick, at: (0mm, 0mm, bottom))"
10  L28  features  unsupported  "for i in 0..4 with disc = disc {\n        let angle = i * 90deg\n        let (x, y) = polar(radius: track, angle)\n        let (u, v) = polar(radius, angle)\n        let beam = cylinder(radius: 8mm, height: thick + 2mm, at: (x, y, bottom - 1mm))?\n        let seat = cylinder(radius: 10.2mm, height: pocket + 1mm, at: (x, y, top - pocket))?\n        let notch = cylinder(radius: 3mm, height: thick + 2mm, at: (u, v, bottom - 1mm))?\n        disc.cut(beam)?.cut(seat)?.cut(notch)?\n    }"
11  L37  features  unsupported  "spindle(gap: drive_gap, height: top + 1mm)?"
12  L40  features  unsupported  "for i in 0..4 {\n        let (x, y) = polar(radius: track, angle: i * 90deg)\n        reference(\"filter-{i}\", cylinder(radius: 10mm, height: pocket, at: (x, y, top - pocket))?)?\n    }"
13  L44  features  unsupported  "for filter in filters { filter.seats(wheel)? }"
14  L49  features  unsupported  "for i in 0..4 {\n        let (x, y) = polar(radius: index_x, angle: i * 90deg)\n        clearance(wheel, pin, gap: 0.8mm, pulled: (x - index_x, y, 0mm))?\n    }"
15  L53  features  unsupported  "for i in 0..4 {\n        let (x, y) = polar(radius: track, angle: i * 90deg)\n        clearance(wheel, light, gap: 1.2mm, pulled: (x - track, y, 0mm))?\n    }"
16  L67  features  unsupported  "motion(0deg, 90deg)"
17  L67  features  unsupported  "motion(0deg, 90deg)?\n        .with_part(base)"
18  L67  features  unsupported  "motion(0deg, 90deg)?\n        .with_part(base)?\n        .with_part(wheel, [turn_around(Z)])"
19  L67  features  unsupported  "motion(0deg, 90deg)?\n        .with_part(base)?\n        .with_part(wheel, [turn_around(Z)])?\n        .with_part(shaft, [turn_around(Z)])"
20  L67  features  unsupported  "motion(0deg, 90deg)?\n        .with_part(base)?\n        .with_part(wheel, [turn_around(Z)])?\n        .with_part(shaft, [turn_around(Z)])?\n        .with_part(collar, [turn_around(Z)])"
21  L67  features  unsupported  "motion(0deg, 90deg)?\n        .with_part(base)?\n        .with_part(wheel, [turn_around(Z)])?\n        .with_part(shaft, [turn_around(Z)])?\n        .with_part(collar, [turn_around(Z)])?\n        .with_part(bolt, [turn_around(Z)])"
22  L73  features  unsupported  "for filter in filters with motion = indexing {\n        motion.with_part(filter, [turn_around(Z)])?\n    }"
23  L76  features  unsupported  "design(\n        parts: [base, wheel, shaft, collar, bolt, pin, light].concat(filters),\n        fits: [\n            clearance(base, wheel, gap: running)?,\n            clearance(wheel, shaft, gap: drive_gap)?,\n            clearance(wheel, collar, gap: 0.35mm)?,\n            shaft.seats(collar)?,\n            bolt.seats(collar)?,\n            shaft.press(bolt, overlap: 0.25mm)?,\n            clearance(base, light, gap: 0.2mm)?,\n            light.seats(filters[0])?,\n            pin.seats(base)?,\n            clearance(base, pin, gap: 0.2mm, pulled: Z * 0.5mm)?,\n        ].concat(seats).concat(notches).concat(apertures),\n        requirements: [\n            indexing.keeps_clear(0.25mm)?,\n            pin.slides_free(Z)?,\n            // the flat leaves 1.55 mm of metal beside the thread, just below the default for a wall\n            check_fastener(end_screw, at: end_seat, into: -Z, under: collar, last: shaft, medium: .Metal, wall: 1.5mm, without: [bolt])?,\n            wheel.stops_at(2deg, around: Z, together_with: filters, without: [shaft, light])?,\n            wheel.stops_at(12deg, around: Z, together_with: filters, without: [pin, light])?,\n            wheel.stops_at(0.5mm, along: Z, together_with: filters, without: [pin, light])?,\n        ],\n    )"
24  L78  requirements  unsupported  "[\n            clearance(base, wheel, gap: running)?,\n            clearance(wheel, shaft, gap: drive_gap)?,\n            clearance(wheel, collar, gap: 0.35mm)?,\n            shaft.seats(collar)?,\n            bolt.seats(collar)?,\n            shaft.press(bolt, overlap: 0.25mm)?,\n            clearance(base, light, gap: 0.2mm)?,\n            light.seats(filters[0])?,\n            pin.seats(base)?,\n            clearance(base, pin, gap: 0.2mm, pulled: Z * 0.5mm)?,\n        ].concat(seats).concat(notches).concat(apertures)"
25  L91  requirements  unsupported  "indexing.keeps_clear(0.25mm)"
26  L92  requirements  unsupported  "pin.slides_free(Z)"
27  L94  requirements  unsupported  "check_fastener(end_screw, at: end_seat, into: -Z, under: collar, last: shaft, medium: .Metal, wall: 1.5mm, without: [bolt])"
28  L95  requirements  unsupported  "wheel.stops_at(2deg, around: Z, together_with: filters, without: [shaft, light])"
29  L96  requirements  unsupported  "wheel.stops_at(12deg, around: Z, together_with: filters, without: [pin, light])"
30  L97  requirements  unsupported  "wheel.stops_at(0.5mm, along: Z, together_with: filters, without: [pin, light])"
```

### `models/benchmarks/geared-drive-housing.fcad`

```text
1  L16  features  unsupported  "gear(teeth: 18, module: 1.5mm, backlash, thickness: teeth_height)"
2  L17  features  unsupported  "driver.mate(teeth: 30, bore: 6.6mm)"
3  L18  features  unsupported  "driver.mesh(driven)"
4  L19  requirements  unsupported  "mesh.contact >= 1.2"
5  L19  requirements  unsupported  "mesh.gap >= 0.15mm"
6  L20  equations  unsupported  "mesh.center_distance"
7  L21  features  unsupported  "motor_shaft(gap: shaft_gap, from: lift - 1mm, to: face + 1mm)?"
8  L22  features  unsupported  "driver.solid()"
9  L22  features  unsupported  "driver.solid().moved((0mm, 0mm, lift))"
10  L22  features  unsupported  "driver.solid().moved((0mm, 0mm, lift))?.cut(bore)"
11  L23  features  unsupported  "driven.solid()"
12  L23  features  unsupported  "driven.solid().moved(mesh.place)"
13  L23  features  unsupported  "driven.solid().moved(mesh.place)?.moved((0mm, 0mm, lift))"
14  L24  features  unsupported  "cylinder(radius: 2.5mm, height: 5mm, at: (center + throw, 0mm, face - 1mm))"
15  L25  features  unsupported  "wheel.join(pin)"
16  L26  requirements  unsupported  "every_tooth_drives(pinion: small, output: rotor, center)?"
17  L27  features  unsupported  "part(\"pinion\", small, least_width: 0.5mm, most_overhang: 1mm2)"
18  L28  features  unsupported  "part(\"output\", rotor, least_width: 0.5mm, most_overhang: 1mm2)"
19  L30  features  unsupported  "tray(center)?"
20  L32  features  unsupported  "cylinder(radius: 2.9mm, height: lift - floor + 6mm, at: (center, 0mm, floor - 1mm))"
21  L33  requirements  unsupported  "shell.common(journal)?.volume() >= journal.volume() - 0.01mm3"
22  L35  requirements  unsupported  "for y in [-25.5mm, 25.5mm] {\n        let ledge = box(width: 2 * throw + 16mm, depth: 1.4mm, height: rail - floor - 1mm, center: (center, y, (floor + rail - 3mm) / 2))?\n        ensure(shell.common(ledge)?.volume() >= ledge.volume() - 0.01mm3, \"both ends of the shuttle need a ledge for the full stroke\")?\n    }"
23  L39  features  unsupported  "part(\"housing\", shell, least_width: 1.6mm, most_overhang: 1mm2)"
24  L40  features  unsupported  "part(\"cover\", cover(center)?, print: turn(180deg, around: X), least_width: 1.6mm, most_overhang: 1mm2)"
25  L41  features  unsupported  "yoke(center + throw)?"
26  L42  requirements  unsupported  "rotor.bounds().high().z - bar.bounds().low().z >= 3mm"
27  L43  features  unsupported  "part(\"shuttle\", bar, least_width: 2mm, most_overhang: 1mm2)"
28  L46  features  unsupported  "reference(\"motor\", drive_motor()?)"
29  L47  features  unsupported  "screw(.ButtonHead, .M3, 6mm)"
30  L48  features  unsupported  "for y in [-12mm, 12mm] { (0mm, y, 2mm) }"
31  L49  features  unsupported  "for i in 0..2 {\n        reference(\"bolt-{i}\", bolt.solid()?.moved(bolt.place(at: bolt_seats[i], into: -Z)?)?)?\n    }"
32  L52  features  unsupported  "for screw in screws { screw.seats(base)? }"
33  L53  features  unsupported  "for screw in screws { motor.press(screw, overlap: 0.25mm)? }"
34  L56  features  unsupported  "screw(.ButtonHead, .M3, 10mm)"
35  L58  features  unsupported  "for i in 0..4 {\n        reference(\"cover-bolt-{i}\", cover_screw.solid()?.moved(cover_screw.place(at: corners[i], into: -Z)?)?)?\n    }"
36  L61  features  unsupported  "for screw in cover_screws { screw.seats(cover)? }"
37  L62  features  unsupported  "for screw in cover_screws { base.press(screw, overlap: 0.2mm)? }"
38  L63  features  unsupported  "for i in 0..4 {\n        check_fastener(cover_screw, at: corners[i], into: -Z, under: cover, last: base, medium: .Plastic, without: [cover_screws[i]])?\n    }"
39  L67  features  unsupported  "for i in 0..2 {\n        check_fastener(bolt, at: bolt_seats[i], into: -Z, under: base, last: motor, medium: .Metal, thread: 3mm, without: [screws[i], pinion, output, slide, cover])?\n    }"
40  L71  features  unsupported  "motion(0deg, 600deg)"
41  L71  features  unsupported  "motion(0deg, 600deg)?\n        .with_part(pinion, [turn_around(Z)])"
42  L71  features  unsupported  "motion(0deg, 600deg)?\n        .with_part(pinion, [turn_around(Z)])?\n        .with_part(output, [turn_around(axis(through: (center, 0mm, 0mm), along: Z), ratio: -driver.teeth() / driven.teeth())])"
43  L71  features  unsupported  "motion(0deg, 600deg)?\n        .with_part(pinion, [turn_around(Z)])?\n        .with_part(output, [turn_around(axis(through: (center, 0mm, 0mm), along: Z), ratio: -driver.teeth() / driven.teeth())])?\n        .with_part(base)"
44  L76  features  unsupported  "motion(-2 * throw, 0mm)"
45  L76  features  unsupported  "motion(-2 * throw, 0mm)?\n        .with_part(slide, [pushed_slide(X)])"
46  L76  features  unsupported  "motion(-2 * throw, 0mm)?\n        .with_part(slide, [pushed_slide(X)])?\n        .with_part(base)"
47  L76  features  unsupported  "motion(-2 * throw, 0mm)?\n        .with_part(slide, [pushed_slide(X)])?\n        .with_part(base)?\n        .with_part(cover)"
48  L81  features  unsupported  "motion(-throw, throw)"
49  L81  features  unsupported  "motion(-throw, throw)?.with_part(slide, [pushed_slide(Y)])"
50  L81  features  unsupported  "motion(-throw, throw)?.with_part(slide, [pushed_slide(Y)])?.with_part(output)"
51  L82  features  unsupported  "design(\n        parts: [base, cover, pinion, output, slide, motor].concat(screws).concat(cover_screws),\n        fits: [\n            cover.rests_on(base)?,\n            motor.seats(base)?,\n            clearance(motor, pinion, gap: shaft_gap)?,\n            clearance(cover, pinion, gap: 0.5mm)?,\n            clearance(base, pinion, gap: 0.5mm)?,\n            clearance(base, output, gap: 0.3mm)?,\n            clearance(pinion, output, gap: mesh.gap, within: 0.04mm)?,\n            clearance(output, slide, gap: 0.3mm)?,\n            clearance(cover, slide, gap: 0.4mm)?,\n            clearance(base, slide, gap: 0.4mm)?,\n        ].concat(heads).concat(threads).concat(cover_heads).concat(cover_threads),\n        requirements: [\n            gears.keeps_clear(0.2mm)?,\n            // the flat of the motor shaft turns the pinion without help from the output gear\n            part_play(pinion, around: Z, locked: 5deg, without: [output])?,\n            part_play(pinion, along: Z, locked: 0.55mm)?,\n            stroke.keeps_clear(0.3mm)?,\n            pin_travel.keeps_clear(0.28mm)?,\n            slide.stops_at(0.5mm, along: -X)?,\n            slide.stops_at(0.45mm, along: -Z, without: [output])?,\n        ].concat(mounted).concat(fastened),\n    )"
52  L84  requirements  unsupported  "[\n            cover.rests_on(base)?,\n            motor.seats(base)?,\n            clearance(motor, pinion, gap: shaft_gap)?,\n            clearance(cover, pinion, gap: 0.5mm)?,\n            clearance(base, pinion, gap: 0.5mm)?,\n            clearance(base, output, gap: 0.3mm)?,\n            clearance(pinion, output, gap: mesh.gap, within: 0.04mm)?,\n            clearance(output, slide, gap: 0.3mm)?,\n            clearance(cover, slide, gap: 0.4mm)?,\n            clearance(base, slide, gap: 0.4mm)?,\n        ].concat(heads).concat(threads).concat(cover_heads).concat(cover_threads)"
53  L96  requirements  unsupported  "[\n            gears.keeps_clear(0.2mm)?,\n            // the flat of the motor shaft turns the pinion without help from the output gear\n            part_play(pinion, around: Z, locked: 5deg, without: [output])?,\n            part_play(pinion, along: Z, locked: 0.55mm)?,\n            stroke.keeps_clear(0.3mm)?,\n            pin_travel.keeps_clear(0.28mm)?,\n            slide.stops_at(0.5mm, along: -X)?,\n            slide.stops_at(0.45mm, along: -Z, without: [output])?,\n        ].concat(mounted).concat(fastened)"
```

### `models/benchmarks/gusseted-motor-bracket.fcad`

```text
1  L19  requirements  unsupported  "front - stock - root >= socket + 1mm"
2  L19  requirements  unsupported  "half_span - web - base_row >= socket + 1mm"
3  L20  requirements  unsupported  "axis_height - 15.5mm >= stock + root + 4mm"
4  L21  features  unsupported  "path(from: (0mm, 0mm))"
5  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))"
6  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))?\n        .line(to: (length, stock))"
7  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))?\n        .line(to: (length, stock))?\n        .line(to: (stock + root, stock))"
8  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))?\n        .line(to: (length, stock))?\n        .line(to: (stock + root, stock))?\n        .tangent_arc(to: (stock, stock + root))"
9  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))?\n        .line(to: (length, stock))?\n        .line(to: (stock + root, stock))?\n        .tangent_arc(to: (stock, stock + root))?\n        .line(to: (stock, axis_height + 22mm))"
10  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))?\n        .line(to: (length, stock))?\n        .line(to: (stock + root, stock))?\n        .tangent_arc(to: (stock, stock + root))?\n        .line(to: (stock, axis_height + 22mm))?\n        .line(to: (0mm, axis_height + 22mm))"
11  L21  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (length, 0mm))?\n        .line(to: (length, stock))?\n        .line(to: (stock + root, stock))?\n        .tangent_arc(to: (stock, stock + root))?\n        .line(to: (stock, axis_height + 22mm))?\n        .line(to: (0mm, axis_height + 22mm))?\n        .close()"
12  L29  features  unsupported  "FRONT.moved((0mm, half_span, 0mm))"
13  L29  features  unsupported  "flange.extrude(2 * half_span, on: FRONT.moved((0mm, half_span, 0mm))?)"
14  L30  features  unsupported  "for y in [half_span, web - half_span] {\n        polygon([(2mm, 2mm), (length - 3mm, 2mm), (length - 3mm, stock), (stock, axis_height + 16mm), (2mm, axis_height + 16mm)])?\n            .extrude(web, on: FRONT.moved((0mm, y, 0mm))?)?\n    }"
15  L34  features  unsupported  "angle.join_all(braces)"
16  L34  features  unsupported  "angle.join_all(braces)?.cut(through_face(y: 0mm, z: axis_height, radius: 11.3mm)?)"
17  L35  features  unsupported  "for side in [-1, 1] with frame = frame {\n        let bolts = for z in [axis_height - 15.5mm, axis_height + 15.5mm] {\n            through_face(y: side * 15.5mm, z, radius: printer.hole(3.4mm) / 2)?\n        }\n        let feet = for x in [front, length - 9mm] {\n            cylinder(radius: printer.hole(5.5mm) / 2, height: stock + 2mm, at: (x, side * base_row, -1mm))?\n        }\n        frame.cut_all(bolts)?.cut_all(feet)?\n    }"
18  L45  features  unsupported  "polygon([(0mm, 0mm), (length, 0mm), (length, 6mm), (6mm, 6mm), (6mm, axis_height + 22mm), (0mm, axis_height + 22mm)])"
19  L45  features  unsupported  "polygon([(0mm, 0mm), (length, 0mm), (length, 6mm), (6mm, 6mm), (6mm, axis_height + 22mm), (0mm, axis_height + 22mm)])?\n        .extrude(3mm, on: FRONT.moved((0mm, 24mm, 0mm))?)"
20  L46  features  unsupported  "FRONT.moved((0mm, 24mm, 0mm))"
21  L47  requirements  unsupported  "frame.common(legs)?.volume() >= legs.volume() - 0.01mm3"
22  L50  features  unsupported  "polygon([(0mm, 0mm), (length - 3mm, 0mm), (length - 3mm, 6mm), (6mm, axis_height + 16mm), (0mm, axis_height + 16mm)])"
23  L51  requirements  unsupported  "for y in [half_span, 5mm - half_span] {\n        let required = section.extrude(5mm, on: FRONT.moved((0mm, y, 0mm))?)?\n        ensure(frame.common(required)?.volume() >= required.volume() - 0.01mm3, \"both sides need a full 5 mm gusset\")?\n    }"
24  L56  features  unsupported  "part(\"mount\", frame, supports: .Everywhere, most_overhang: 150mm2, least_width: 2mm)"
25  L58  features  unsupported  "reference(\"motor\", tapped(nema)?.moved(turn(90deg, around: Y))?.moved(Z * axis_height)?)"
26  L58  features  unsupported  "tapped(nema)?.moved(turn(90deg, around: Y))"
27  L58  features  unsupported  "tapped(nema)?.moved(turn(90deg, around: Y))?.moved(Z * axis_height)"
28  L59  features  unsupported  "screw(.SocketHeadCap, .M3, 10mm)"
29  L60  features  unsupported  "for (x, y) in nema.screw_places() { (stock, y, axis_height - x) }"
30  L61  features  unsupported  "for i in 0..4 {\n        reference(\"bolt-{i}\", screw.solid()?.moved(screw.place(at: seats[i], into: -X)?)?)?\n    }"
31  L64  features  unsupported  "for bolt in screws { bolt.seats(mount)? }"
32  L65  features  unsupported  "for bolt in screws { motor.press(bolt, overlap: 0.25mm)? }"
33  L66  features  unsupported  "for i in 0..4 {\n        check_fastener(screw, at: seats[i], into: -X, under: mount, last: motor, medium: .Metal, thread: 3mm, without: [screws[i]])?\n    }"
34  L70  features  unsupported  "screw(.HexBolt, .M5, 16mm)"
35  L72  features  unsupported  "for i in 0..4 {\n        let (x, y) = places[i]\n        reference(\"foot-bolt-{i}\", foot_bolt.solid()?.moved(foot_bolt.place(at: (x, y, stock), into: -Z)?)?)?\n    }"
36  L76  features  unsupported  "for bolt in feet { bolt.seats(mount)? }"
37  L77  features  unsupported  "for bolt in feet { clearance(mount, bolt, gap: (printer.hole(5.5mm) - 5mm) / 2, pulled: Z * 1mm)? }"
38  L78  features  unsupported  "design(\n        parts: [mount, motor].concat(screws).concat(feet),\n        fits: [motor.seats(mount)?, clearance(mount, motor, gap: 0.3mm, pulled: -X * 1mm)?].concat(heads).concat(threads).concat(foot_heads).concat(foot_room),\n        requirements: [mass_at_most(mount, 85g, density: 1.24g/cm3)?].concat(fastened),\n    )"
39  L80  requirements  unsupported  "[motor.seats(mount)?, clearance(mount, motor, gap: 0.3mm, pulled: -X * 1mm)?].concat(heads).concat(threads).concat(foot_heads).concat(foot_room)"
40  L81  requirements  unsupported  "[mass_at_most(mount, 85g, density: 1.24g/cm3)?].concat(fastened)"
```

### `models/benchmarks/screw-lid-bin.fcad`

```text
1  L20  sketches  unsupported  "barrel.join(mouth)?.cut(cavity)?.join(lead(neck, false)?)"
2  L26  features  unsupported  "for i in 0..12 {\n        let (x, y) = polar(radius: outside, angle: i * 30deg)\n        cylinder(radius: 1.6mm, height: rim + play + wall - height, at: (x, y, height))?\n    }"
3  L30  sketches  unsupported  "blank.cut(recess)?.join(inside)?.join_all(ribs)"
4  L31  features  unsupported  "part(\"bin\", body, least_width: 1.6mm, most_overhang: 1mm2)"
5  L32  features  unsupported  "part(\"lid\", cap, print: turn(180deg, around: X), least_width: 1.6mm, most_overhang: 1mm2)"
6  L40  requirements  unsupported  "clearance(bin, lid, gap: play, pulled: Z * play, within: 0.03mm)"
7  L40  requirements  unsupported  "lid.rests_on(bin)"
8  L41  requirements  unsupported  "lid.stops_at(1.2mm, along: Z)"
9  L41  requirements  unsupported  "opening.keeps_clear(0mm)"
```

### `models/bracket.fcad`

```text
1  L19  features  unsupported  "side_view()?.extrude(width)"
2  L20  features  unsupported  "for up in [22mm, 40mm] with bracket = bracket {\n        // drilled from the room toward the wall\n        bracket.drill(at: (thick, up, width / 2), way: -X, radius: screw / 2, head: .Countersink(radius: screw, angle: 90deg))?\n    }"
3  L25  sketches  unsupported  "bracket.chamfer(edges().at((reach, thick, width / 2)), size: bevel)"
4  L26  features  unsupported  "part(\"bracket\", bracket)"
```

### `models/calibration.fcad`

```text
1  L32  features  unsupported  "part(\"gauge\", gauge()?, least_width: 0mm)"
2  L33  features  unsupported  "post(side: 14mm, x: -43mm, from: 0mm, to: 5mm)?"
3  L35  features  unsupported  "handle.join(post(side: key, x: -43mm, from: 4mm, to: 18mm)?)"
4  L35  features  unsupported  "part(\"key\", handle.join(post(side: key, x: -43mm, from: 4mm, to: 18mm)?)?)"
5  L36  features  unsupported  "for i in 0..columns { part(\"foot-{5 * i}\", foot(i)?, least_width: 0mm)? }"
6  L37  features  unsupported  "design(parts: [[gauge, grip], feet].flat())"
```

### `models/channel.fcad`

```text
1  L16  equations  unsupported  "tails"
2  L21  features  unsupported  "sector(inner, outer, from: 0mm, to: height)?"
3  L22  features  unsupported  "sector(inner: inner + wall, outer: outer - wall, from: floor, to: height)?"
4  L24  features  unsupported  "for i in 0..7 with whole = ring.cut(room)? {\n        let at = polar(radius, turn * ((i + 0.5) / 7 - 0.5))\n        whole.cut(cylinder(radius: 2.5mm, height: 3 * floor, at: (at.x, at.y, -floor))?)?\n    }"
5  L30  features  unsupported  "if tails {\n        .Dovetails(slide: -Z, width: 14mm, depth: 4mm, count: 2)\n    } else {\n        .Pins(diameter: 5mm, depth: 12mm, count: 2)\n    }"
6  L36  features  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
7  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)"
8  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)?.with_x(Z)"
9  L39  features  unsupported  "for i in 1..pieces {\n        seam(start.moved(turn(turn * (i / pieces - 0.5), around: Z))?, joint)?\n    }"
10  L43  features  unsupported  "if tails { None } else { Some(2.5mm) }"
11  L44  features  unsupported  "split(\"channel\", whole, seams, most_reach)"
12  L44  sketches  unsupported  "split(\"channel\", whole, seams, most_reach)"
```

### `models/crank.fcad`

```text
1  L50  requirements  unsupported  "rod >= shortest"
2  L52  features  unsupported  "part(\"base\", base()?)"
3  L52  sketches  unsupported  "base()"
4  L53  features  unsupported  "part(\"disc\", disc()?)"
5  L53  sketches  unsupported  "disc()"
6  L54  features  unsupported  "part(\"rod\", rod_between()?)"
7  L54  sketches  unsupported  "rod_between()"
8  L55  features  unsupported  "part(\"slider\", slider()?)"
9  L55  sketches  unsupported  "slider()"
10  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
11  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
12  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
13  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
```

### `models/duct.fcad`

```text
1  L18  equations  unsupported  "fit"
2  L21  features  unsupported  "circle(radius: hose / 2 - printer.gap(fit))"
3  L23  features  unsupported  "rounded_rectangle(width: height, height: width, radius: height / 6)"
4  L26  features  unsupported  "path_of_the_air()?"
5  L27  equations  unsupported  "collar / path.length()"
6  L34  features  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
7  L34  sketches  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
8  L42  features  unsupported  "part(\"duct\", duct)"
```

### `models/funnel.fcad`

```text
1  L21  sketches  unsupported  "loft([\n        section(mouth.drawing().cut(throat.drawing())?, on: GROUND),\n        section(ring, on: plane(at: (0mm, 0mm, slope), facing: Z)?),\n        section(ring, on: plane(at: (0mm, 0mm, slope + neck), facing: Z)?),\n    ])"
2  L26  features  unsupported  "part(\"funnel\", funnel)"
```

### `models/handle.fcad`

```text
1  L20  features  unsupported  "Oval(up: 0, size: 0.8)"
2  L29  equations  unsupported  "foot.size * min(width, depth) - 2 * edge"
3  L30  requirements  unsupported  "tang + 2 * around <= least"
4  L32  features  unsupported  "for oval in ovals {\n        ellipse(radius_x: oval.size * width / 2, radius_y: oval.size * depth / 2)?\n            .on(plane(at: (0mm, 0mm, oval.up * length), facing: Z)?)\n    }"
5  L39  sketches  unsupported  "grip.chamfer(edges().beside(faces().facing(-Z)), size: edge)?\n        .drill(at: (0mm, 0mm, 0mm), way: Z, radius: tang / 2, depth: reach)"
6  L42  features  unsupported  "part(\"grip\", grip, most_reach: tang / 2)"
```

### `models/knob.fcad`

```text
1  L4  equations  unsupported  "name"
2  L8  equations  unsupported  "font"
3  L31  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
4  L32  requirements  unsupported  "STANDARD_NOZZLE.check_relief(raised, .Upright)?"
5  L34  features  unsupported  "blank()?"
6  L35  features  unsupported  "blank.gripped(on: blank.skin_at(at: front_at(grip_at), up: Z)?, length: grip_length)"
7  L35  features  unsupported  "blank.skin_at(at: front_at(grip_at), up: Z)"
8  L36  requirements  unsupported  "STANDARD_NOZZLE.check_grip(grip)?"
9  L37  sketches  unsupported  "grip.solid.raised(letters, on: blank.skin_at(at: front_at(name_at), up: Z)?, height: raised)"
10  L38  features  unsupported  "part(\"knob\", knob)"
```

### `models/label.fcad`

```text
1  L4  equations  unsupported  "text"
2  L8  equations  unsupported  "font"
3  L23  features  unsupported  "letters.bounds()"
4  L24  equations  unsupported  "around.width + 2 * margin"
5  L25  equations  unsupported  "around.height + 2 * margin"
6  L26  requirements  unsupported  "max(width, height) <= longest"
7  L28  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
8  L36  features  unsupported  "part(\"label-raised\", plate.join(standing)?)"
9  L36  sketches  unsupported  "plate.join(standing)"
10  L37  features  unsupported  "part(\"label-engraved\", plate.cut(standing)?, place: behind)"
11  L37  sketches  unsupported  "plate.cut(standing)"
```

### `models/ladder/ball-mount.fcad`

```text
1  L13  features  unsupported  "for i in 0..3 { cylinder(radius: 2.25mm, height: 8mm, at: (20mm, 0mm, -1mm))?.moved(turn(120deg * i, around: Z))? }"
2  L15  sketches  unsupported  "base.cut(sphere(radius: 10.2mm, center: middle)?)?.cut_all(holes)"
3  L17  sketches  unsupported  "sphere(radius: 10mm, center: middle)?.join(cylinder(radius: 4mm, height: stem, at: middle)?)"
4  L31  sketches  unsupported  "ring.join(ridge(bore, inward: true)?.moved(turn(180deg, around: Z))?)"
5  L33  features  unsupported  "part(\"base\", base)"
6  L34  features  unsupported  "part(\"ball\", ball, print: turn(180deg, around: X), supports: .Everywhere)"
7  L35  features  unsupported  "part(\"ring\", ring, print: turn(180deg, around: X))"
8  L38  requirements  unsupported  "clearance(ball, ring, gap: 0.3mm)"
9  L38  requirements  unsupported  "clearance(base, ball, gap: 0.2mm)"
10  L38  requirements  unsupported  "clearance(base, ring, gap: 0.29mm)"
```

### `models/ladder/bike-fender.fcad`

```text
1  L17  sketches  unsupported  "piece(from: front, to: 74deg)?.cut(over_tongue(74deg)?)"
2  L19  sketches  unsupported  "arch(from: 106deg + slit, to: rear, outer: 0mm, inner: wall, side: 70deg)?.cut(under_start(106deg)?)"
3  L20  features  unsupported  "for y in [-22mm, 27mm] { lug(y)? }"
4  L22  features  unsupported  "part(\"front\", forward, print: turn(front, around: Y))"
5  L23  features  unsupported  "part(\"middle\", middle.join_all(lugs)?, print: turn(74deg + slit, around: Y), supports: .Everywhere, most_overhang: 1000mm2)"
6  L23  sketches  unsupported  "middle.join_all(lugs)"
7  L24  features  unsupported  "part(\"rear\", back, print: turn(rear - 180deg, around: Y))"
8  L27  requirements  unsupported  "clearance(forward, middle, gap: 0.2mm)"
9  L27  requirements  unsupported  "clearance(middle, back, gap: 0.2mm)"
```

### `models/ladder/blower.fcad`

```text
1  L4  equations  unsupported  "blades"
2  L13  features  unsupported  "snail()?"
3  L14  features  unsupported  "room.offset(wall)"
4  L14  features  unsupported  "room.offset(wall)?.cut(beyond(out)?)"
5  L16  features  unsupported  "for at in screws { circle(radius: 4mm, at: at)? }"
6  L17  features  unsupported  "for post in posts with all = outline { all.join(post)? }"
7  L19  features  unsupported  "for (x, y) in screws { cylinder(radius: 1.45mm, height: 13mm, at: (x, y, top - 12mm))? }"
8  L20  features  unsupported  "for i in 0..4 {\n        let turn = 45deg + 90deg * i\n        cylinder(radius: 1.6mm, height: 4mm, at: (12.5mm * cos(turn), 12.5mm * sin(turn), -1mm))?\n    }"
9  L26  features  unsupported  "cylinder(radius: 5mm, height: 4mm, at: (0mm, 0mm, -1mm))"
10  L27  sketches  unsupported  "box.join(pipe()?)?.cut_all(holes.concat(motor).concat([shaft]))"
11  L29  features  unsupported  "part(\"housing\", housing, supports: .Everywhere)"
12  L30  features  unsupported  "part(\"cover\", cover(shape.cut(beyond(out - 0.2mm)?)?, screws: screws)?)"
13  L30  sketches  unsupported  "cover(shape.cut(beyond(out - 0.2mm)?)?, screws: screws)"
14  L31  features  unsupported  "part(\"wheel\", wheel()?)"
15  L31  sketches  unsupported  "wheel()"
16  L34  requirements  unsupported  "clearance(wheel, cover, gap: 2mm)"
17  L34  requirements  unsupported  "clearance(wheel, housing, gap: 1mm)"
18  L34  requirements  unsupported  "rests_on(cover, housing)"
```

### `models/ladder/crank-slider.fcad`

```text
1  L14  sketches  unsupported  "join_all([plate, post, rail, rail.moved(mirror(through: FRONT))?])"
2  L15  sketches  unsupported  "cylinder(radius: 20mm, height: 6mm, at: (0mm, 0mm, 5.4mm))?\n        .cut(cylinder(radius: 4.2mm, height: 8mm, at: (0mm, 0mm, 4.4mm))?)?\n        .join(pin(throw)?)"
3  L20  sketches  unsupported  "arm.cut(circle(radius: 3.2mm)?)?.cut(circle(radius: 3.2mm, at: (rod_length, 0mm))?)?\n        .extrude(5mm, on: GROUND.moved((throw, 0mm, 11.8mm))?)"
4  L23  sketches  unsupported  "polygon(section)?.extrude(24mm, on: SIDE.moved((reach - 12mm, 0mm, 0mm))?)?.join(pin(reach)?)"
5  L24  features  unsupported  "part(\"base\", base)"
6  L25  features  unsupported  "part(\"crank\", wheel)"
7  L26  features  unsupported  "part(\"rod\", rod)"
8  L27  features  unsupported  "part(\"slider\", slider)"
9  L31  requirements  unsupported  "clearance(base, crank, gap: 0.2mm)"
10  L32  requirements  unsupported  "clearance(crank, rod, gap: 0.2mm)"
11  L33  requirements  unsupported  "clearance(rod, slider, gap: 0.2mm)"
12  L34  requirements  unsupported  "clearance(base, slider, gap: 0.3mm)"
```

### `models/ladder/crossing-manifold.fcad`

```text
1  L8  features  unsupported  "pipe(from: (-41mm, 0mm, 10mm), to: (0mm, 0mm, 10mm))?"
2  L9  features  unsupported  "bend(long: 40mm, side: 16mm)?.moved((0mm, 0mm, 10mm))"
3  L10  features  unsupported  "for y in [-16mm, 16mm] { pipe(from: (39.9mm, y, 10mm), to: (41mm, y, 10mm))? }"
4  L12  features  unsupported  "bend(long: 30mm, side: 12.5mm)?.moved(turn(90deg, around: X))"
5  L12  features  unsupported  "bend(long: 30mm, side: 12.5mm)?.moved(turn(90deg, around: X))?.moved(turn(90deg, around: Z))"
6  L12  features  unsupported  "bend(long: 30mm, side: 12.5mm)?.moved(turn(90deg, around: X))?.moved(turn(90deg, around: Z))?.moved((-12mm, -30mm, 10mm))"
7  L13  features  unsupported  "pipe(from: (-12mm, -31mm, 10mm), to: (-12mm, -29.9mm, 10mm))?"
8  L14  features  unsupported  "[entry, branch, branch.moved(mirror(through: FRONT))?].concat(exits)"
9  L16  features  unsupported  "for one in second { one.moved(mirror(through: FRONT))? }"
10  L17  features  unsupported  "part(\"part\", block.cut_all(first.concat(second).concat(back))?)"
11  L17  sketches  unsupported  "block.cut_all(first.concat(second).concat(back))"
```

### `models/ladder/duct-transition.fcad`

```text
1  L9  sketches  unsupported  "way(less: 0mm, more: 0mm)?.cut(way(less: wall, more: 1mm)?)"
2  L10  features  unsupported  "part(\"part\", duct)"
```

### `models/ladder/electronics-box.fcad`

```text
1  L7  features  unsupported  "box(width: length, depth: 55mm, height: 35mm, center: (0mm, 0mm, 20mm))"
2  L8  features  unsupported  "box(width: length + 5mm, depth: 60mm, height: 35mm, center: (0mm, 0mm, 17.5mm))"
3  L9  features  unsupported  "outside.cut(room)"
4  L11  features  unsupported  "for x in [-post_at, post_at] { for y in [-20mm, 20mm] { (x, y) } }.flat()"
5  L12  features  unsupported  "for (x, y) in places with body = shell {\n        // each starts inside of the floor, so that all becomes one body\n        let post = cylinder(radius: 4mm, height: 9.5mm, at: (x, y, 1mm))?\n        let screw = cylinder(radius: 1.5mm, height: 8mm, at: (x, y, 3.5mm))?\n        body.join(post)?.cut(screw)?\n    }"
6  L20  features  unsupported  "part(\"part\", posts.cut(cable)?.cut(slot)?)"
7  L20  sketches  unsupported  "posts.cut(cable)?.cut(slot)"
```

### `models/ladder/fish-jar.fcad`

```text
1  L4  equations  unsupported  "drawing"
2  L29  equations  unsupported  "(sum + (2 * inner.squared() - sum.squared()).sqrt()) / 2"
3  L38  sketches  unsupported  "jar.cut(inside)?.join_all(ridges(22mm, low: 75.6mm, inward: false)?)"
4  L43  features  unsupported  "for i in 0..18 { cylinder(radius: 2.5mm, height: 17mm, at: (29.5mm, 0mm, 69mm))?.moved(turn(20deg * i, around: Z))? }"
5  L45  sketches  unsupported  "lid.join_all(ridges(23.5mm, low: 73.6mm, inward: true)?)"
6  L47  features  unsupported  "part(\"jar\", jar)"
7  L48  features  unsupported  "part(\"lid\", lid, supports: .Everywhere)"
8  L49  requirements  unsupported  "clearance(jar, lid, gap: 0.2mm)"
```

### `models/ladder/flanged-hub.fcad`

```text
1  L4  equations  unsupported  "screws"
2  L13  features  unsupported  "for i in 0..screws {\n        let turn = 360deg / screws * i\n        cylinder(radius: 1.7mm, height: 8mm, at: (16mm * cos(turn), 16mm * sin(turn), -1mm))?\n    }"
3  L17  features  unsupported  "part(\"part\", hub.cut(bore)?.cut(nut)?.cut_all(holes)?)"
4  L17  sketches  unsupported  "hub.cut(bore)?.cut(nut)?.cut_all(holes)"
```

### `models/ladder/gear-pair.fcad`

```text
1  L4  equations  unsupported  "teeth"
2  L10  features  unsupported  "small.mesh(large)"
3  L11  features  unsupported  "part(\"large\", large.solid().moved(pair.place)?)"
4  L11  features  unsupported  "part(\"small\", small.solid())"
5  L11  sketches  unsupported  "large.solid().moved(pair.place)"
6  L11  sketches  unsupported  "small.solid()"
```

### `models/ladder/honeycomb-grille.fcad`

```text
1  L4  equations  unsupported  "rings"
2  L13  features  unsupported  "for row in -rings..=rings {\n        let count = 2 * rings + 1 - row.abs()\n        for i in 0..count { hexagon(at: ((i - (count - 1) / 2) * pitch, row * pitch * cos(30deg)))? }\n    }"
3  L18  features  unsupported  "part(\"part\", grille.extrude(3mm)?)"
4  L18  sketches  unsupported  "grille.extrude(3mm)"
```

### `models/ladder/hose-adapter.fcad`

```text
1  L4  equations  unsupported  "barbs"
2  L7  equations  unsupported  "barbs * 8mm"
3  L8  equations  unsupported  "first + 8mm"
4  L10  features  unsupported  "for i in 0..barbs { [(9.5mm, 8mm * i), (10.5mm, 8mm * i + 8mm)] }"
5  L11  features  unsupported  "for i in 0..barbs { [(7.5mm, second + 8mm * i), (6.5mm, second + 8mm * i + 8mm)] }"
6  L12  equations  unsupported  "second + barbs * 8mm"
7  L15  features  unsupported  "[(7.5mm, 0mm)].concat(below.flat()).concat(collar).concat(above.flat()).concat(bore)"
8  L16  features  unsupported  "part(\"part\", polygon(corners)?.revolve(around: Z, on: FRONT)?)"
9  L16  sketches  unsupported  "polygon(corners)?.revolve(around: Z, on: FRONT)"
```

### `models/ladder/hose-elbow.fcad`

```text
1  L10  equations  unsupported  "bend * sin(45deg)"
2  L24  features  unsupported  "for at in [(31.6mm, 0mm), (-31.6mm, 0mm), (0mm, 16.6mm), (0mm, -16.6mm)] { circle(radius: 2.2mm, at: at)? }"
3  L25  features  unsupported  "for hole in holes with all = oval.offset(14mm)?.cut(oval)? { all.cut(hole)? }"
4  L28  features  unsupported  "part(\"part\", pipe.join(neck)?.join(flange.cut(seal)?)?, print: turn(90deg, around: Y), supports: .Everywhere)"
5  L28  sketches  unsupported  "pipe.join(neck)?.join(flange.cut(seal)?)"
```

### `models/ladder/lattice-panel.fcad`

```text
1  L4  equations  unsupported  "cells"
2  L11  equations  unsupported  "cell * cells"
3  L12  features  unsupported  "for z in [skin / 2, high - skin / 2] { box(width: wide, depth: wide, height: skin, center: (wide / 2, wide / 2, z))? }"
4  L13  features  unsupported  "for i in 0..cells {\n        for j in 0..cells {\n            for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {\n                let low = (cell * (i + a), cell * (j + b), skin)\n                let up = (cell * (i + 1 - a), cell * (j + 1 - b), high - skin)\n                bar(from: low, to: up, radius: 1.2mm)\n            }\n        }.flat()\n    }.flat()"
5  L24  features  unsupported  "part(\"part\", core.join(join_all(skins)?)?)"
6  L24  sketches  unsupported  "core.join(join_all(skins)?)"
```

### `models/ladder/lidded-box.fcad`

```text
1  L7  features  unsupported  "rounded_rectangle(width: 80mm, height: 60mm, radius: 5mm)"
2  L8  features  unsupported  "between(outside.offset(-2mm)?, low: 2mm, high: height + 1mm)?"
3  L9  sketches  unsupported  "between(outside, low: 0mm, high: height)?.cut(room)"
4  L11  features  unsupported  "outside.offset(-2.2mm)"
5  L12  features  unsupported  "between(rim.offset(-1.6mm)?, low: height - 7mm, high: height)?"
6  L13  features  unsupported  "between(outside, low: height, high: height + 2.4mm)?"
7  L14  sketches  unsupported  "plate.join(between(rim, low: height - 6mm, high: height + 1mm)?)?.cut(hollow)"
8  L15  features  unsupported  "part(\"box\", base)"
9  L16  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
10  L17  requirements  unsupported  "clearance(base, lid, gap: 0.2mm, pulled: (0mm, 0mm, 1mm))"
```

### `models/ladder/lock-clamp.fcad`

```text
1  L23  features  unsupported  "strip(from: arm_on_base, to: polar(50mm, 156deg), width: 10mm)?"
2  L24  features  unsupported  "socketed(jaw.join(strip(from: arm_on_base, to: link_on_arm, width: 8mm)?)?, [\n        Socket(at: arm_on_base, from: 220deg, to: 295deg),\n        Socket(at: link_on_arm, from: 288deg, to: 385deg),\n    ])?"
3  L28  features  unsupported  "strip(from: lever_on_base, to: (lever_on_base.x + handle, 0mm), width: 10mm)?"
4  L29  features  unsupported  "socketed(grip.join(strip(from: link_on_lever, to: lever_on_base, width: 8mm)?)?, [\n        Socket(at: link_on_lever, from: 87deg, to: 205deg),\n        Socket(at: lever_on_base, from: 200deg, to: 295deg),\n    ])?"
5  L33  features  unsupported  "part(\"part\", join_all([base, link, arm, lever])?, pieces: 4)"
6  L33  sketches  unsupported  "join_all([base, link, arm, lever])"
```

### `models/ladder/marble-track.fcad`

```text
1  L11  equations  unsupported  "round * 90deg.radians()"
2  L12  equations  unsupported  "2 * bank + bow"
3  L16  features  unsupported  "wire_through(for i in 0..=90 { on_track(bank + bow * i / 90) })"
4  L17  features  unsupported  "wire([(-2mm, 0mm, high + 0.12mm), bend.start()])"
5  L18  features  unsupported  "on_track(whole)"
6  L19  features  unsupported  "wire([bend.end(), (last.x, last.y + 2mm, last.z - 0.12mm)])"
7  L20  features  unsupported  "joined_wires([before, bend, after])"
8  L22  features  unsupported  "circle(radius: 9mm)"
9  L22  features  unsupported  "circle(radius: 9mm)?.join(rectangle(width: 18mm, height: 9mm, at: (0mm, 4.5mm))?)"
10  L22  features  unsupported  "rectangle(width: 18mm, height: 9mm, at: (0mm, 4.5mm))"
11  L23  features  unsupported  "rectangle(width: 36mm, height: 16mm, at: (0mm, -4mm))"
12  L23  features  unsupported  "rectangle(width: 36mm, height: 16mm, at: (0mm, -4mm))?.cut(groove)"
13  L25  features  unsupported  "for (s, lean) in [(-2mm, 0deg), (bank, 0deg), (bank + bow / 3, -18deg), (bank + bow * 2 / 3, -18deg), (bank + bow, 0deg), (whole + 2mm, 0deg)] {\n        twist_at((s + 2mm) / (whole + 4mm), lean)\n    }"
14  L28  features  unsupported  "channel.sweep(way, frame: .Upright(Z), twist: .EvenStops(stops))"
15  L29  features  unsupported  "box(width: 5mm, depth: 60mm, height: 80mm, center: (-2.5mm, 0mm, high + 10mm))"
16  L29  features  unsupported  "track.cut(box(width: 5mm, depth: 60mm, height: 80mm, center: (-2.5mm, 0mm, high + 10mm))?)"
17  L30  features  unsupported  "box(width: 60mm, depth: 5mm, height: 80mm, center: (250mm, 252.5mm, 40mm))"
18  L30  features  unsupported  "track.cut(box(width: 60mm, depth: 5mm, height: 80mm, center: (250mm, 252.5mm, 40mm))?)"
19  L31  features  unsupported  "for s in [40mm, 190mm, 267mm, 417mm] with all = track {\n        let at = on_track(s)\n        let foot = cylinder(radius: 20mm, height: 4mm, at: (at.x, at.y, 0mm))?\n        let post = circle(radius: 7mm)?.extrude_to(track, into: 0.5mm, on: plane(at: (at.x, at.y, 4mm), facing: Z)?)?\n        all.join(foot)?.join(post)?\n    }"
20  L38  features  unsupported  "on_track(whole / 2)"
21  L39  features  unsupported  "direction((1mm, 1mm, 0mm))"
22  L39  features  unsupported  "plane(at: middle, facing: direction((1mm, 1mm, 0mm))?)"
23  L39  features  unsupported  "track.halved(plane(at: middle, facing: direction((1mm, 1mm, 0mm))?)?)"
24  L41  features  unsupported  "for side in [-13mm, 13mm] {\n        let left = (side * cos(18deg) - 4mm * sin(18deg)) * sin(45deg)\n        (middle.x - left, middle.y + left, middle.z - 4mm * cos(18deg) - side * sin(18deg))\n    }"
25  L45  features  unsupported  "for at in holes with all = halves.back.ok_or(\"the upper piece is missing\")? { all.drill(at: at, way: direction((-1mm, -1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
26  L45  sketches  unsupported  "for at in holes with all = halves.back.ok_or(\"the upper piece is missing\")? { all.drill(at: at, way: direction((-1mm, -1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
27  L46  features  unsupported  "for at in holes with all = halves.front.ok_or(\"the lower piece is missing\")? { all.drill(at: at, way: direction((1mm, 1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
28  L46  sketches  unsupported  "for at in holes with all = halves.front.ok_or(\"the lower piece is missing\")? { all.drill(at: at, way: direction((1mm, 1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
29  L48  features  unsupported  "part(\"upper\", upper, supports: .Everywhere, most_overhang: 20000mm2)"
30  L49  features  unsupported  "part(\"lower\", lower, supports: .Everywhere, most_overhang: 20000mm2)"
```

### `models/ladder/meter-case.fcad`

```text
1  L9  equations  unsupported  "tan(3deg)"
2  L14  features  unsupported  "part(\"case\", case()?, supports: .Everywhere)"
3  L14  sketches  unsupported  "case()"
4  L15  features  unsupported  "part(\"lid\", lid()?, print: turn(180deg, around: X), supports: .Everywhere)"
5  L15  sketches  unsupported  "lid()"
6  L16  requirements  unsupported  "rests_on(lid, case)"
```

### `models/ladder/name-tag.fcad`

```text
1  L4  equations  unsupported  "words"
2  L6  equations  unsupported  "font"
3  L12  requirements  unsupported  "words.bounds().high().x < 34mm"
4  L12  requirements  unsupported  "words.bounds().low().x > -25.5mm"
5  L15  features  unsupported  "part(\"part\", tag.cut(hole)?.join(letters)?)"
6  L15  sketches  unsupported  "tag.cut(hole)?.join(letters)"
```

### `models/ladder/parts-tray.fcad`

```text
1  L4  equations  unsupported  "columns"
2  L6  equations  unsupported  "rows"
3  L16  equations  unsupported  "(room.x - (columns - 1) * divider) / columns"
4  L17  equations  unsupported  "(room.y - (rows - 1) * divider) / rows"
5  L20  features  unsupported  "for i in 0..columns {\n        for j in 0..rows {\n            let x = (i - (columns - 1) / 2) * (across + divider)\n            let y = (j - (rows - 1) / 2) * (along + divider)\n            box(width: across, depth: along, height: 30mm, center: (x, y, floor + 15mm))?\n        }\n    }"
6  L27  features  unsupported  "part(\"part\", blank.cut_all(cells.flat())?)"
7  L27  sketches  unsupported  "blank.cut_all(cells.flat())"
```

### `models/ladder/picture-vase.fcad`

```text
1  L16  features  unsupported  "side(inward: 0mm, low: 0mm, high: high)?.cut(side(inward: wall, low: 3mm, high: high + 1mm)?)"
2  L18  features  unsupported  "hollow.whole_skin_at(at: (-30mm, 0mm, widest), up: Z)"
3  L19  features  unsupported  "for r in 0..400 {\n        // from the top down, as in a picture\n        let up = 1 - (r + 0.5) / 400\n        for c in 0..576 { 1 - depth(turn: 360deg * (c + 0.5) / 576, up: up) / 2.3 }\n    }"
4  L24  features  unsupported  "hollow.engraved_texture(\n        height_map(rows)?,\n        on: around.skin,\n        span: .Around(1),\n        height: around.length - 10mm,\n        relief: 2.3mm,\n        cell: 0.5mm,\n        fade: 10mm,\n    )"
5  L25  features  unsupported  "height_map(rows)"
6  L33  features  unsupported  "part(\"part\", lit.solid)"
7  L33  sketches  unsupported  "lit.solid"
```

### `models/ladder/pin-hinge.fcad`

```text
1  L12  features  unsupported  "leaf(sections: [0, 2, 4], others: [1, 3])?"
2  L12  sketches  unsupported  "leaf(sections: [0, 2, 4], others: [1, 3])"
3  L14  sketches  unsupported  "leaf(sections: [1, 3], others: [0, 2, 4])?.moved(turn(180deg, around: Z))"
4  L15  features  unsupported  "rod(radius: 2.5mm, from: -30mm, to: 30mm)?"
5  L16  features  unsupported  "rod(radius: 4.5mm, from: 30.2mm, to: 32.2mm)?"
6  L17  features  unsupported  "rod(radius: 2.5mm, from: 29mm, to: 31mm)?"
7  L18  features  unsupported  "part(\"left\", left)"
8  L19  features  unsupported  "part(\"right\", right)"
9  L20  features  unsupported  "part(\"pin\", shaft.join(neck)?.join(head)?, print: turn(-90deg, around: X))"
10  L20  sketches  unsupported  "shaft.join(neck)?.join(head)"
11  L23  requirements  unsupported  "clearance(left, pin, gap: 0.2mm)"
12  L23  requirements  unsupported  "clearance(left, right, gap: 0.5mm)"
13  L23  requirements  unsupported  "clearance(right, pin, gap: 0.2mm)"
```

### `models/ladder/pipe-saddle.fcad`

```text
1  L14  features  unsupported  "for x in [-1, 1] {\n        cylinder(radius: 2.5mm, height: wall + 2mm, at: (x * (radius + 12.25mm), 0mm, -1mm))?\n    }"
2  L17  features  unsupported  "part(\"part\", saddle.cut_all(holes)?, print: turn(90deg, around: X))"
3  L17  sketches  unsupported  "saddle.cut_all(holes)"
```

### `models/ladder/planetary-gearbox.fcad`

```text
1  L12  equations  unsupported  "atan(module * sun_teeth / 2 * 10deg.radians() / (thick / 2))"
2  L13  features  unsupported  "planetary_gears(\n        sun_teeth: sun_teeth,\n        planet_teeth: 15,\n        planets: 3,\n        module: module,\n        backlash: 0.25mm,\n        thickness: thick,\n        rim: 37mm - 30mm - 1.25 * module,\n        lean: .Herringbone(lean, .Right),\n        measured: .Transverse,\n        planet_bore: 5mm,\n        // fewer than 18 teeth lose a part of their feet, which a toy can do without\n        undercut: .Allowed,\n        gives_way: .InnerFeet,\n    )"
3  L28  equations  unsupported  "key / 2 / cos(30deg)"
4  L29  features  unsupported  "polygon(for i in 0..6 { (corner * sin(60deg * i), corner * cos(60deg * i)) }.reversed())"
5  L30  features  unsupported  "hexagon.extrude(thick + 2mm)"
6  L30  features  unsupported  "hexagon.extrude(thick + 2mm)?.moved((0mm, 0mm, -1mm))"
7  L31  features  unsupported  "gears.sun().solid()"
8  L31  features  unsupported  "gears.sun().solid().cut(hole)"
9  L32  features  unsupported  "gears.ring().solid()"
10  L32  features  unsupported  "gears.ring().solid().moved(gears.ring_place())"
11  L33  features  unsupported  "for place in gears.planet_places() { gears.planet().solid().moved(place)? }"
12  L34  features  unsupported  "part(\"part\", join_all(planets.concat([sun, ring]))?, pieces: 5)"
13  L34  sketches  unsupported  "join_all(planets.concat([sun, ring]))"
```

### `models/ladder/printed-chain.fcad`

```text
1  L4  equations  unsupported  "links"
2  L10  features  unsupported  "rounded_rectangle(width: 32mm, height: 20mm, radius: 10mm)"
3  L11  features  unsupported  "rounded_rectangle(width: 24mm, height: 12mm, radius: 6mm)"
4  L12  features  unsupported  "GROUND.moved((0mm, 0mm, -2mm))"
5  L12  features  unsupported  "outside.cut(inside)"
6  L12  features  unsupported  "outside.cut(inside)?.extrude(4mm, on: GROUND.moved((0mm, 0mm, -2mm))?)"
7  L13  features  unsupported  "box(width: 40mm, depth: 40mm, height: 10mm, center: (0mm, 0mm, -5mm))"
8  L14  features  unsupported  "for i in 0..links {\n        // the first one leans with its upper side toward +y\n        let lean = if i % 2 == 0 { 45deg } else { -45deg }\n        let link = flat.moved(turn(lean, around: X))?.moved((0mm, 0mm, middle))?.cut(bed)?\n        link.moved((22.5mm * (i - (links - 1) / 2), 0mm, 0mm))?\n    }"
9  L20  features  unsupported  "part(\"part\", join_all(all)?, pieces: links)"
10  L20  sketches  unsupported  "join_all(all)"
```

### `models/ladder/printed-hinge.fcad`

```text
1  L10  features  unsupported  "side(sections: [0, 2, 4], to: -reach)?"
2  L11  features  unsupported  "side(sections: [1, 3], to: reach)?"
3  L13  features  unsupported  "for i in [1, 3] { [cone_at(start(i) - gap, up: true)?, cone_at(start(i) + section + gap, up: false)?] }"
4  L14  features  unsupported  "for i in [1, 3] { [cone_at(start(i), up: true)?, cone_at(start(i) + section, up: false)?] }"
5  L15  sketches  unsupported  "left.join(join_all(cones.flat())?)?.join(right.cut_all(rooms.flat())?)"
6  L16  features  unsupported  "part(\"part\", whole, pieces: 2)"
```

### `models/ladder/pull-handle.fcad`

```text
1  L18  features  unsupported  "for x in [-apart / 2, apart / 2] { cylinder(radius: 1.7mm, height: 15mm, at: (x, 0mm, -1mm))? }"
2  L19  features  unsupported  "part(\"part\", whole.cut_all(screws)?, supports: .Everywhere, most_overhang: 2000mm2)"
3  L19  sketches  unsupported  "whole.cut_all(screws)"
```

### `models/ladder/ribbed-cover.fcad`

```text
1  L10  features  unsupported  "tapered(less: 0mm, low: 0mm, high: whole)?"
2  L11  features  unsupported  "tapered(less: wall, low: -1mm, high: whole - top)?"
3  L13  features  unsupported  "for x in [-25mm, 0mm, 25mm] { box(width: 1.6mm, depth: 80mm, height: 7mm, center: (x, 0mm, whole - top - 2.5mm))? }"
4  L14  features  unsupported  "box(width: 120mm, depth: 1.6mm, height: 7mm, center: (0mm, 0mm, whole - top - 2.5mm))"
5  L16  features  unsupported  "part(\"part\", outside.cut(room)?.join(ribs)?, print: turn(180deg, around: X))"
6  L16  sketches  unsupported  "outside.cut(room)?.join(ribs)"
```

### `models/ladder/rounded-corner.fcad`

```text
1  L23  features  unsupported  "part(\"part\", soft.cut_all(holes)?)"
2  L23  sketches  unsupported  "soft.cut_all(holes)"
```

### `models/ladder/scale-ring.fcad`

```text
1  L11  features  unsupported  "path(from: (25mm, 0mm))"
2  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))"
3  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))?\n        .arc(through: (33mm, 15mm), to: (30mm, 30mm))"
4  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))?\n        .arc(through: (33mm, 15mm), to: (30mm, 30mm))?\n        .line((27mm, 30mm))"
5  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))?\n        .arc(through: (33mm, 15mm), to: (30mm, 30mm))?\n        .line((27mm, 30mm))?\n        .line((27mm, 4mm))"
6  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))?\n        .arc(through: (33mm, 15mm), to: (30mm, 30mm))?\n        .line((27mm, 30mm))?\n        .line((27mm, 4mm))?\n        .line((25mm, 4mm))"
7  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))?\n        .arc(through: (33mm, 15mm), to: (30mm, 30mm))?\n        .line((27mm, 30mm))?\n        .line((27mm, 4mm))?\n        .line((25mm, 4mm))?\n        .close()"
8  L11  features  unsupported  "path(from: (25mm, 0mm))?\n        .line((30mm, 0mm))?\n        .arc(through: (33mm, 15mm), to: (30mm, 30mm))?\n        .line((27mm, 30mm))?\n        .line((27mm, 4mm))?\n        .line((25mm, 4mm))?\n        .close()?\n        .revolve(around: Z, on: FRONT)"
9  L19  features  unsupported  "for i in 0..36 with body = ring {\n        let low = if i % 3 == 0 { 18mm } else { 20mm }\n        let mark = rectangle(width: 0.8mm, height: 25mm - low, at: (0mm, (25mm + low) / 2))?\n        let drawing = if i % 3 == 0 { for stroke in number(10 * i)? with all = mark.drawing() { all.join(stroke)? } } else { mark }\n        let turn = 10deg * i\n        let out = direction(toward: (cos(turn) * 1mm, sin(turn) * 1mm, 0mm))?\n        let from = plane(at: (40mm * cos(turn), 40mm * sin(turn), 0mm), facing: out)?\n        // an inlay is equally deep everywhere, also where the surface leans\n        body.inlaid_along(drawing, from: from, depth: deep)?.body\n    }"
10  L29  features  unsupported  "groove()?"
11  L30  features  unsupported  "for i in 0..72 { groove.moved(turn(5deg * i, around: Z))? }"
12  L31  features  unsupported  "part(\"part\", marked.cut_all(grooves)?)"
13  L31  sketches  unsupported  "marked.cut_all(grooves)"
```

### `models/ladder/scalloped-knob.fcad`

```text
1  L4  equations  unsupported  "grooves"
2  L9  features  unsupported  "for i in 0..grooves {\n        let turn = 360deg / grooves * i\n        cylinder(radius: 4mm, height: 16mm, at: (19.5mm * cos(turn), 19.5mm * sin(turn), -1mm))?\n    }"
3  L16  sketches  unsupported  "half.revolve(around: Z, on: FRONT)?.cut_all(tools)?.cut(shaft)"
4  L17  features  unsupported  "part(\"part\", knob)"
```

### `models/ladder/scraper-handle.fcad`

```text
1  L14  equations  unsupported  "half / cos(30deg)"
2  L20  features  unsupported  "for x in [8mm, 18mm] { bar(from: (x, -30mm, 0mm), to: (x, 30mm, 0mm), radius: 1.6mm).solid()? }"
3  L21  features  unsupported  "box(width: 34mm, depth: 2.2mm, height: 8mm, center: (7mm, 0mm, 0mm))"
4  L28  features  unsupported  "part_of_bodies(\"handle\", bodies, supports: .Everywhere, least_contact: 0mm2, most_overhang: 4000mm2)"
5  L28  sketches  unsupported  "part_of_bodies(\"handle\", bodies, supports: .Everywhere, least_contact: 0mm2, most_overhang: 4000mm2)"
```

### `models/ladder/screw-jar.fcad`

```text
1  L15  sketches  unsupported  "body.join(neck)?.join(outer)?.cut(inside)"
2  L22  sketches  unsupported  "cap.cut(room)?.join(inner)"
3  L24  features  unsupported  "part(\"jar\", jar)"
4  L25  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
5  L26  requirements  unsupported  "clearance(jar, lid, gap: 0.4mm)"
```

### `models/ladder/sensor-housing.fcad`

```text
1  L11  features  unsupported  "domed(less: 0mm)?"
2  L12  features  unsupported  "domed(less: wall)?"
3  L15  features  unsupported  "for (x, y) in post_at { cylinder(radius: 3.5mm, height: 34mm, at: (x, y, 6mm))?.common(outside)? }"
4  L16  features  unsupported  "for (x, y) in post_at { cylinder(radius: 1.25mm, height: 11mm, at: (x, y, 5mm))? }"
5  L17  features  unsupported  "rounded_rectangle(width: 2.5mm, height: 30mm, radius: 1.25mm)"
6  L17  features  unsupported  "rounded_rectangle(width: 2.5mm, height: 30mm, radius: 1.25mm)?.extrude(20mm)"
7  L18  features  unsupported  "for i in -3..=3 { slot.moved((i * 5mm, 0mm, 25mm))? }"
8  L19  features  unsupported  "for x in [-20mm, 20mm] { box(width: 8.6mm, depth: depth + 2mm, height: 4.2mm, center: (x, 0mm, 15.9mm))? }"
9  L20  sketches  unsupported  "outside.cut(inside)?.join_all(posts)?.cut_all(screws)?.cut_all(slots)?.cut_all(windows)"
10  L24  features  unsupported  "tongue()?"
11  L25  features  unsupported  "tongue.moved(turn(180deg, around: Z))"
12  L26  features  unsupported  "for x in [-20mm, 20mm] { [tongue.moved((x, 0mm, 0mm))?, turned.moved((x, 0mm, 0mm))?] }.flat()"
13  L27  sketches  unsupported  "foot.join(field)?.join_all(tongues)"
14  L28  features  unsupported  "part(\"housing\", housing, supports: .Everywhere)"
15  L28  features  unsupported  "part(\"plate\", plate)"
```

### `models/ladder/shelf-bracket.fcad`

```text
1  L7  features  unsupported  "part(\"part\", bracket()?, print: turn(90deg, around: Y))"
2  L7  sketches  unsupported  "bracket()"
```

### `models/ladder/snap-cover.fcad`

```text
1  L7  features  unsupported  "for x in [-18.25mm, 18.25mm] { rectangle(width: 4.1mm, height: 8.6mm, at: (x, 0mm))? }"
2  L8  sketches  unsupported  "rectangle(width: 60mm, height: 30mm)?.with_holes(slots)?.extrude(high)"
3  L16  sketches  unsupported  "plate.join(arm)?.join(arm.moved(turn(180deg, around: Z))?)"
4  L17  features  unsupported  "part(\"frame\", frame)"
5  L18  features  unsupported  "part(\"cover\", cover, print: turn(180deg, around: X))"
6  L19  requirements  unsupported  "clearance(frame, cover, gap: 0.2mm)"
```

### `models/ladder/split-wrist-rest.fcad`

```text
1  L11  features  unsupported  "bar_from(-long / 2, to: 0mm)?"
2  L12  features  unsupported  "bar_from(gap, to: long / 2)?"
3  L13  features  unsupported  "for y in [-18mm, 18mm] { key(room: 0mm)?.moved((0mm, y))?.extrude(high)? }"
4  L14  features  unsupported  "for y in [-18mm, 18mm] {\n        key(room: gap)?.moved((0mm, y))?.extrude(high + 2mm, on: GROUND.moved((0mm, 0mm, -1mm))?)?\n    }"
5  L17  features  unsupported  "part(\"left\", left.join(join_all(keys)?)?)"
6  L17  sketches  unsupported  "left.join(join_all(keys)?)"
7  L18  features  unsupported  "part(\"right\", right.cut_all(pockets)?)"
8  L18  sketches  unsupported  "right.cut_all(pockets)"
9  L19  requirements  unsupported  "clearance(left, right, gap: gap)"
```

### `models/ladder/spring-button.fcad`

```text
1  L7  features  unsupported  "for i in 0..4 { (22.75mm * cos(45deg + 90deg * i), 22.75mm * sin(45deg + 90deg * i)) }"
2  L9  features  unsupported  "circle(radius: 15.6mm)"
3  L9  features  unsupported  "circle(radius: 17.5mm)"
4  L9  features  unsupported  "circle(radius: 17.5mm)?.cut(circle(radius: 15.6mm)?)"
5  L9  features  unsupported  "circle(radius: 17.5mm)?.cut(circle(radius: 15.6mm)?)?.extrude(6mm)"
6  L10  features  unsupported  "cylinder(radius: 27mm, height: 4mm, at: (0mm, 0mm, 0mm))"
7  L10  features  unsupported  "cylinder(radius: 27mm, height: 4mm, at: (0mm, 0mm, 0mm))?.join(cylinder(radius: 5mm, height: stop, at: (0mm, 0mm, 0mm))?)"
8  L10  features  unsupported  "cylinder(radius: 27mm, height: 4mm, at: (0mm, 0mm, 0mm))?.join(cylinder(radius: 5mm, height: stop, at: (0mm, 0mm, 0mm))?)?.join(ring)"
9  L10  features  unsupported  "cylinder(radius: 5mm, height: stop, at: (0mm, 0mm, 0mm))"
10  L11  features  unsupported  "for p in places with base = plate {\n        base.drill(at: (p.x, p.y, 0mm), way: Z, radius: 1.7mm, depth: 5mm, head: .Countersink(radius: 3.4mm, angle: 90deg))?\n    }"
11  L11  sketches  unsupported  "for p in places with base = plate {\n        base.drill(at: (p.x, p.y, 0mm), way: Z, radius: 1.7mm, depth: 5mm, head: .Countersink(radius: 3.4mm, angle: 90deg))?\n    }"
12  L18  features  unsupported  "for p in places { cylinder(radius: 1.45mm, height: 11mm, at: (p.x, p.y, 3mm))? }"
13  L19  sketches  unsupported  "block.cut_all(holes)"
14  L24  sketches  unsupported  "button.join(cylinder(radius: 6.5mm, height: 4.4mm, at: (0mm, 0mm, 22mm))?)"
15  L26  features  unsupported  "part(\"base\", base)"
16  L27  features  unsupported  "part(\"spring\", spring()?, supports: .Everywhere, most_overhang: 1000mm2)"
17  L27  sketches  unsupported  "spring()"
18  L28  features  unsupported  "part(\"button\", button, supports: .Everywhere)"
19  L29  features  unsupported  "part(\"housing\", housing, print: turn(180deg, around: X))"
20  L33  requirements  unsupported  "clearance(base, spring, gap: 0.1mm)"
21  L34  requirements  unsupported  "clearance(spring, button, gap: 0.1mm)"
22  L35  requirements  unsupported  "clearance(button, housing, gap: 0.2mm)"
23  L36  requirements  unsupported  "clearance(base, button, gap: 22mm - stop)"
```

### `models/ladder/step-drive.fcad`

```text
1  L9  features  unsupported  "part(\"base\", base()?)"
2  L9  sketches  unsupported  "base()"
3  L10  features  unsupported  "part(\"wheel\", wheel()?)"
4  L10  sketches  unsupported  "wheel()"
5  L11  features  unsupported  "part(\"crank\", crank()?, supports: .Everywhere, most_overhang: 1000mm2)"
6  L11  sketches  unsupported  "crank()"
7  L12  features  unsupported  "part(\"cover\", cover()?)"
8  L12  sketches  unsupported  "cover()"
9  L16  requirements  unsupported  "clearance(base, wheel, gap: 0.2mm)"
10  L17  requirements  unsupported  "clearance(base, crank, gap: 0.2mm)"
11  L18  requirements  unsupported  "clearance(wheel, crank, gap: 0.4mm)"
12  L19  requirements  unsupported  "clearance(crank, cover, gap: 0.4mm)"
```

### `models/ladder/t-grip.fcad`

```text
1  L19  equations  unsupported  "6.5mm / 2 / cos(30deg)"
2  L22  features  unsupported  "part(\"part\", grip.cut(bit)?, supports: .Everywhere, most_overhang: 4000mm2)"
3  L22  sketches  unsupported  "grip.cut(bit)"
```

### `models/ladder/tool-grip.fcad`

```text
1  L12  features  unsupported  "surface()?"
2  L21  features  unsupported  "part_of_bodies(\"grip\", [handle, pad])"
3  L21  sketches  unsupported  "part_of_bodies(\"grip\", [handle, pad])"
```

### `models/ladder/tube-holder.fcad`

```text
1  L4  equations  unsupported  "machine"
2  L16  features  unsupported  "features()"
3  L16  features  unsupported  "given.features(features().holes().with_radius(1.65mm))"
4  L18  features  unsupported  "-recess.axis().ok_or(\"a hole has an axis\")?"
5  L19  features  unsupported  "face + out * reach"
6  L33  features  unsupported  "for at in ears { cylinder(radius: 2.2mm, height: 40mm, at: at - Z * 9mm)? }"
7  L35  features  unsupported  "regular(sides: 6, across: 7.2mm)"
8  L35  features  unsupported  "regular(sides: 6, across: 7.2mm)?.turned(90deg)"
9  L36  features  unsupported  "for at in ears { hexagon.extrude(5mm, on: plane(at: at - Z * 10.1mm, facing: Z)?)? }"
10  L37  features  unsupported  "for screw in screws { cylinder_along(from: screw.at(), to: screw.at() + out * 7mm, radius: 2.2mm)? }"
11  L38  features  unsupported  "for screw in screws { cylinder_along(from: screw.at() + out * 3mm, to: screw.at() + out * 9mm, radius: 4mm)? }"
12  L40  sketches  unsupported  "clamp.common(above)?.cut(bore)?.cut_all(bolts)"
13  L41  sketches  unsupported  "stem.join(pin)?.join(clamp)?.cut_all([upper, bore])?.cut_all(bolts.concat(nuts).concat(holes).concat(heads))"
14  L44  features  unsupported  "out * 1mm"
15  L46  features  unsupported  "part(\"holder\", holder, print: upright, supports: .Everywhere)"
16  L47  features  unsupported  "part(\"cap\", cap)"
17  L48  requirements  unsupported  "clearance(holder, cap, gap: 2 * gap)"
```

### `models/ladder/twisted-impeller.fcad`

```text
1  L4  equations  unsupported  "blades"
2  L13  features  unsupported  "rectangle(width: 26mm, height: 2mm, at: (20mm, 0mm))"
3  L14  features  unsupported  "foot.extrude_shaped(18mm, on: plane(at: (0mm, 0mm, 3mm), facing: Z)?, twist: twist)"
4  L14  features  unsupported  "plane(at: (0mm, 0mm, 3mm), facing: Z)"
5  L15  features  unsupported  "for i in 0..blades { blade.moved(turn(360deg / blades * i, around: Z))? }"
6  L17  features  unsupported  "part(\"part\", plate.join(hub)?.join_all(all)?.cut(bore)?)"
7  L17  sketches  unsupported  "plate.join(hub)?.join_all(all)?.cut(bore)"
```

### `models/ladder/vent-grille.fcad`

```text
1  L7  features  unsupported  "for row in -18..=18 {\n        // every second row is half a step to the side and has one hole less\n        let most = if row % 2 == 0 { 15 } else { 14.5 }\n        let count = if row % 2 == 0 { 31 } else { 30 }\n        for i in 0..count { circle(radius: 2.5mm, at: (7mm * (i - most), 6mm * row))? }\n    }"
2  L13  features  unsupported  "for x in [-112mm, 112mm] { for y in [-112mm, 112mm] { circle(radius: 2.25mm, at: (x, y))? } }"
3  L15  features  unsupported  "part(\"part\", plate.with_holes(rows.flat().concat(screws.flat()))?.extrude(thick)?)"
4  L15  sketches  unsupported  "plate.with_holes(rows.flat().concat(screws.flat()))?.extrude(thick)"
```

### `models/ladder/vented-shell.fcad`

```text
1  L11  features  unsupported  "tub(length, depth, bottom: 0mm, radius: 10mm, foot: 4mm)?"
2  L12  features  unsupported  "tub(length: length - 2 * wall, depth: depth - 2 * wall, bottom: wall, radius: 10mm - wall, foot: 4mm - wall)?"
3  L13  features  unsupported  "rounded_rectangle(width: 2.5mm, height: 24mm, radius: 1.25mm)"
4  L13  features  unsupported  "rounded_rectangle(width: 2.5mm, height: 24mm, radius: 1.25mm)?.extrude(wall + 2mm)"
5  L13  features  unsupported  "rounded_rectangle(width: 2.5mm, height: 24mm, radius: 1.25mm)?.extrude(wall + 2mm)?.moved((0mm, 0mm, -1mm))"
6  L14  features  unsupported  "for i in 0..8 { slot.moved(((i - 3.5) * 7mm, 0mm, 0mm))? }"
7  L15  features  unsupported  "part(\"part\", outside.cut(inside)?.cut_all(slots)?)"
8  L15  sketches  unsupported  "outside.cut(inside)?.cut_all(slots)"
```

### `models/ladder/wall-plate.fcad`

```text
1  L9  features  unsupported  "rounded_rectangle(width: apart + 16mm, height: 50mm, radius: 6mm)"
2  L10  features  unsupported  "circle(radius: 10mm)"
3  L10  features  unsupported  "outside.cut(circle(radius: 10mm)?)"
4  L10  features  unsupported  "outside.cut(circle(radius: 10mm)?)?.extrude(thickness)"
5  L12  features  unsupported  "for (x, y) in places with body = blank {\n        body.cut(screw(at: (x * apart / 2, y * 17mm))?)?\n    }"
6  L12  sketches  unsupported  "for (x, y) in places with body = blank {\n        body.cut(screw(at: (x * apart / 2, y * 17mm))?)?\n    }"
7  L15  features  unsupported  "part(\"part\", plate)"
```

### `models/ladder/worm-box.fcad`

```text
1  L12  features  unsupported  "Bearing(outside: 22mm, wide: 7mm)"
2  L13  equations  unsupported  "bearing.outside / 2 + 0.1mm"
3  L19  features  unsupported  "worm_gears(\n        wheel_teeth: teeth,\n        module: module,\n        measured: .Transverse,\n        backlash: backlash,\n        worm_diameter: 20mm,\n        worm_length: 36mm,\n        wheel_thickness: 10mm,\n    )"
4  L28  features  unsupported  "part(\"worm\", worm(gears)?, supports: .Everywhere, most_overhang: 2000mm2, least_contact: 0mm2)"
5  L28  sketches  unsupported  "worm(gears)"
6  L29  features  unsupported  "part(\"wheel\", wheel(gears.first())?, supports: .Everywhere, most_overhang: 2000mm2)"
7  L29  sketches  unsupported  "wheel(gears.first())"
8  L30  features  unsupported  "part(\"bottom\", bottom()?)"
9  L30  sketches  unsupported  "bottom()"
10  L31  features  unsupported  "part(\"top\", top()?, print: turn(180deg, around: X))"
11  L31  sketches  unsupported  "top()"
12  L34  requirements  unsupported  "clearance(worm, wheel, gap: backlash)"
```

### `models/measure.fcad`

```text
1  L4  equations  unsupported  "file"
2  L6  equations  unsupported  "list_faces"
3  L12  sketches  unsupported  "file.read_stl(unit: .Millimeter)?.solid()"
4  L13  features  unsupported  "solid.bounds()"
5  L14  requirements  unsupported  "dbg(bounds.size())"
6  L15  requirements  unsupported  "dbg(bounds.low())"
7  L16  requirements  unsupported  "dbg(bounds.high())"
8  L17  requirements  unsupported  "dbg(solid.volume())"
9  L19  features  unsupported  "if list_faces { solid.faces()? } else { [] }"
10  L20  requirements  unsupported  "for face in listed if face.area() >= ledge { dbg(told(face)) }"
11  L21  features  unsupported  "(for face in listed if face.area() < ledge { face }).len()"
12  L22  requirements  unsupported  "if ledges > 0 { dbg(\"{ledges} more faces below {ledge}, between the facets of round ones\") }"
13  L23  features  unsupported  "part(\"part\", solid)"
```

### `models/nameplate.fcad`

```text
1  L7  equations  unsupported  "text"
2  L9  equations  unsupported  "lettering"
3  L15  equations  unsupported  "font"
4  L23  features  unsupported  "font.draw(text, size, align: .Center)"
5  L23  features  unsupported  "font.draw(text, size, align: .Center)?.centered()"
6  L24  features  unsupported  "words.bounds()"
7  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )"
8  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )?.extrude(thick)"
9  L32  features  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
10  L32  sketches  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
```

### `models/screw.fcad`

```text
1  L20  sketches  unsupported  "head.join(rod.moved((0mm, 0mm, start))?)"
2  L26  sketches  unsupported  "nut.moved((0mm, 0mm, start + 3 * pitch))"
3  L28  features  unsupported  "part(\"screw\", screw)"
4  L29  features  unsupported  "part(\"nut\", nut)"
5  L31  requirements  unsupported  "clearance(screw, nut, gap: clearance / 2, within: 0.05mm)"
```

### `models/sensorbox.fcad`

```text
1  L16  equations  unsupported  "vents"
2  L18  equations  unsupported  "label"
3  L20  equations  unsupported  "font"
4  L28  features  unsupported  "tray()?\n        .join(posts()?)"
5  L28  features  unsupported  "tray()?\n        .join(posts()?)?\n        .cut(slots()?)"
6  L28  features  unsupported  "tray()?\n        .join(posts()?)?\n        .cut(slots()?)?\n        .join(letters()?)"
7  L32  features  unsupported  "for x in [-width / 4, width / 4] with box = box {\n        // for the screws into the wall, each with a cone for the head\n        box.drill(at: (x, 0mm, wall), way: -Z, radius: 2mm, head: .Countersink(radius: 3mm, angle: 90deg))?\n    }"
8  L38  sketches  unsupported  "box.punch(notch, on: FRONT.moved((0mm, -depth / 2, 0mm))?, depth: wall + more)"
9  L39  features  unsupported  "part(\"box\", box)"
```

### `models/starter.fcad`

```text
1  L12  equations  unsupported  "fit"
2  L18  features  unsupported  "block(width: width - 2 * wall, depth: depth - 2 * wall, height, from: wall)?"
3  L19  sketches  unsupported  "block(width, depth, height, from: 0mm)?.cut(room)"
4  L22  equations  unsupported  "2 * (wall + printer.gap(fit))"
5  L24  features  unsupported  "block(width: width - inset, depth: depth - inset, height: lip + wall / 2, from: height - lip)?"
6  L25  sketches  unsupported  "block(width, depth, height: wall, from: height)?.join(tongue)"
7  L27  features  unsupported  "part(\"base\", base)"
8  L29  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
9  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `models/tube-clamp.fcad`

```text
1  L24  features  unsupported  "half(base_side()?)?"
2  L24  sketches  unsupported  "half(base_side()?)"
3  L25  features  unsupported  "half(cap_side()?)?"
4  L25  sketches  unsupported  "half(cap_side()?)"
5  L27  features  unsupported  "part(\"base\", base, print: turn(90deg, around: X))"
6  L28  features  unsupported  "part(\"cap\", cap, print: turn(90deg, around: X))"
7  L29  requirements  unsupported  "clearance(base, cap, squeeze)"
```

### `models/vase.fcad`

```text
1  L29  requirements  unsupported  "height >= least_shape * width"
2  L31  features  unsupported  "faces()"
3  L31  features  unsupported  "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)"
4  L33  features  unsupported  "hollow.whole_skin_at(at: (0mm, -foot * width / 2, 0.001mm), up: Z)"
5  L34  features  unsupported  "hollow.engraved_texture(\n        height_map(picture())?,\n        on: side.skin,\n        span: .Around(1),\n        height: side.length - 2 * border,\n        relief,\n        cell,\n        // the edge of the picture leans out over the vase, so a deep one takes a longer way to run out\n        fade: 2 * relief,\n    )"
6  L35  features  unsupported  "height_map(picture())"
7  L44  features  unsupported  "part(\"vase\", lit.solid)"
8  L44  sketches  unsupported  "lit.solid"
```

### `site/demos/barrel-hinge/model.fcad`

```text
1  L14  features  unsupported  "leaf(knuckles: [0, 2, 4], way: -1)?"
2  L15  features  unsupported  "leaf(knuckles: [1, 3], way: 1)?"
3  L17  features  unsupported  "for i in [1, 3] { [cone_at(start(i) - gap, up: true)?, cone_at(start(i) + section + gap, up: false)?] }"
4  L18  features  unsupported  "for i in [1, 3] { [cone_at(start(i), up: true)?, cone_at(start(i) + section, up: false)?] }"
5  L22  features  unsupported  "part(\"hinge\", left.join(right)?, pieces: 2, body_gap: 0.35mm)"
6  L22  sketches  unsupported  "left.join(right)"
```

### `site/demos/battery-tray/model.fcad`

```text
1  L7  equations  unsupported  "battery"
2  L9  equations  unsupported  "cols"
3  L11  equations  unsupported  "rows"
4  L17  equations  unsupported  "match battery {\n        .AAA => 11.1mm,\n        .AA => 15.1mm,\n        .C => 26.9mm,\n        .Li18650 => 19.2mm,\n    }"
5  L23  equations  unsupported  "match battery {\n        .AAA => 26mm,\n        .AA => 30mm,\n        .C => 30mm,\n        .Li18650 => 36mm,\n    }"
6  L30  equations  unsupported  "cell_dia / 2"
7  L31  equations  unsupported  "cell_dia + wall"
8  L32  equations  unsupported  "cols * pitch + wall"
9  L33  equations  unsupported  "rows * pitch + wall"
10  L34  equations  unsupported  "pocket_depth + wall"
11  L35  equations  unsupported  "cell_r * 0.7 + wall"
12  L38  features  unsupported  "plane(at: (0mm, 0mm, wall), facing: Z)"
13  L39  features  unsupported  "for col in 0..cols {\n        for row in 0..rows {\n            let at = (pitch * (2 * col + 1 - cols) / 2, pitch * (2 * row + 1 - rows) / 2)\n            let hole = circle(radius: cell_r, at)?.extrude(pocket_depth + 1mm, on: floor)?\n            // 45-degree entry bevel at each cell mouth eases insertion\n            let lead = cone(\n                bottom: cell_r - 0.1mm,\n                top: cell_r + 0.7mm,\n                height: 0.8mm,\n                at: (at.x, at.y, height - 0.7mm),\n            )?\n            hole.join(lead)?\n        }\n    }"
14  L53  features  unsupported  "part(\"tray\", blank.cut_all(cells.flat())?)"
15  L53  sketches  unsupported  "blank.cut_all(cells.flat())"
```

### `site/demos/cable-organizer/model.fcad`

```text
1  L6  equations  unsupported  "count"
2  L22  equations  unsupported  "count * cable_dia + (count - 1) * rib + 2 * end_wall"
3  L25  equations  unsupported  "r * sin(55deg)"
4  L27  equations  unsupported  "cz + r * cos(55deg)"
5  L28  equations  unsupported  "z_pinch + 0.6mm"
6  L29  equations  unsupported  "z_throat + lead"
7  L32  features  unsupported  "FRONT.moved((0mm, depth / 2 + 1mm, 0mm))"
8  L33  features  unsupported  "for i in 0..count {\n        let x = pitch * (2 * i + 1 - count) / 2\n        let channel = circle(radius: r, at: (x, cz))?\n        let mouth = polygon([\n            (x - mw, cz),\n            (x + mw, cz),\n            (x + mw, z_throat),\n            (x + mw + lead + 1mm, height + 1mm),\n            (x - mw - lead - 1mm, height + 1mm),\n            (x - mw, z_throat),\n        ])?\n        channel.join(mouth)?.extrude(depth + 2mm, on: cut_plane)?\n    }"
9  L46  features  unsupported  "part(\"organizer\", body.cut_all(slots)?)"
10  L46  sketches  unsupported  "body.cut_all(slots)"
```

### `site/demos/drawer-organizer/model.fcad`

```text
1  L10  equations  unsupported  "cols"
2  L12  equations  unsupported  "rows"
3  L18  equations  unsupported  "(width - wall) / cols"
4  L19  equations  unsupported  "(depth - wall) / rows"
5  L21  features  unsupported  "plane(at: (0mm, 0mm, wall), facing: Z)"
6  L22  features  unsupported  "for col in 0..cols {\n        for row in 0..rows {\n            let at = (dx * (2 * col + 1 - cols) / 2, dy * (2 * row + 1 - rows) / 2)\n            rounded_rectangle(width: dx - wall, height: dy - wall, radius: 4mm, at)?.extrude(height, on: floor)?\n        }\n    }"
7  L28  features  unsupported  "part(\"tray\", blank.cut_all(pockets.flat())?)"
8  L28  sketches  unsupported  "blank.cut_all(pockets.flat())"
```

### `site/demos/phone-stand/model.fcad`

```text
1  L21  features  unsupported  "for side in [-1, 1] {\n        let x = side * (width - cheek) / 2\n        let block = box(width: cheek, depth: 12mm, height: pivot, center: (x, 0mm, pivot / 2))?\n        block.join(barrel(cheek)?.moved((x, 0mm, pivot))?)?\n    }"
2  L27  features  unsupported  "part(\"base\", deck.cut(bore()?.moved(Z * pivot)?)?)"
3  L27  sketches  unsupported  "deck.cut(bore()?.moved(Z * pivot)?)"
4  L32  sketches  unsupported  "panel.cut(window)?.join(barrel(span)?)?.cut(bore()?)"
5  L34  features  unsupported  "part(\"arm\", arm, print: turn(180deg, around: X), place)"
6  L39  requirements  unsupported  "assembly_order(base: [base], steps: [insert_step(arm, -Z, 110mm)?])"
7  L40  requirements  unsupported  "tilt.keeps_clear(0.2mm)"
```

### `site/demos/planetary-gearbox/model.fcad`

```text
1  L17  requirements  unsupported  "train.gap() > 0.05mm"
2  L18  equations  unsupported  "train.center_distance()"
3  L19  features  unsupported  "for i in 0..3 {\n        cylinder(radius: bore / 2 - 0.3mm, height: thickness + 1mm, at: center(radius, 120deg * i, -1mm))?\n    }"
4  L23  features  unsupported  "for i in 0..3 {\n        cylinder(radius: radius / 4, height: plate + 2mm, at: center(radius: radius * 0.7, 60deg + i * 120deg, z: -plate - 1mm))?\n    }"
5  L27  features  unsupported  "part(\"carrier\", disk.cut(shaft)?.cut_all(windows)?.join_all(pins)?)"
6  L27  sketches  unsupported  "disk.cut(shaft)?.cut_all(windows)?.join_all(pins)"
7  L28  features  unsupported  "part(\"sun\", train.sun().solid())"
8  L28  sketches  unsupported  "train.sun().solid()"
9  L29  features  unsupported  "part(\"ring\", train.ring().solid(), place: train.ring_place())"
10  L29  sketches  unsupported  "train.ring().solid()"
11  L31  sketches  unsupported  "train.planet().solid()"
12  L32  features  unsupported  "part(\"planet-a\", planet, place: places[0])"
13  L33  features  unsupported  "part(\"planet-b\", planet, place: places[1])"
14  L34  features  unsupported  "part(\"planet-c\", planet, place: places[2])"
15  L37  equations  unsupported  "1 / train.reduction()"
16  L43  requirements  unsupported  "assembly_order(base: [carrier], steps: [\n        insert_step(ring, -Z, 30mm)?, insert_step(sun, -Z, 30mm)?, insert_step(a, -Z, 30mm)?,\n        insert_step(b, -Z, 30mm)?, insert_step(c, -Z, 30mm)?,\n    ])"
17  L47  requirements  unsupported  "run.stays_down(held: [carrier, ring], ways: [way_up(\"upright\", up: Z)], climb: 0.1mm)"
```

### `site/demos/plant-pot/model.fcad`

```text
1  L26  features  unsupported  "[circle(radius: drainage / 2)?].concat(for i in 0..4 {\n        circle(radius: drainage * 0.35, at: polar(radius: ring_r, angle: 45deg + i * 90deg))?\n    })"
2  L35  sketches  unsupported  "pot_floor.join(pot_wall)"
3  L45  equations  unsupported  "max(diameter * 0.22, drainage / 2 + 4mm)"
4  L48  features  unsupported  "polygon([\n        (rib_start, wall - 0.5mm),\n        (rib_end, wall - 0.5mm),\n        (rib_end, wall + riser + 3mm),\n        (stop_start, wall + riser + 3mm),\n        (stop_start, wall + riser),\n        (rib_start, wall + riser),\n    ])"
5  L56  features  unsupported  "FRONT.moved((0mm, 2mm, 0mm))"
6  L56  features  unsupported  "rib_profile.extrude(4mm, on: FRONT.moved((0mm, 2mm, 0mm))?)"
7  L57  features  unsupported  "for i in 0..4 { rib.moved(turn(i * 90deg, around: Z))? }"
8  L58  sketches  unsupported  "tray_floor.join(tray_wall)?.join_all(ribs)"
9  L60  features  unsupported  "part(\"tray\", tray_solid)"
10  L61  features  unsupported  "part(\"pot\", pot_solid)"
11  L62  requirements  unsupported  "assembly_order(base: [tray], steps: [insert_step(pot, -Z, height + 20mm)?])"
12  L66  requirements  unsupported  "rests_on(pot, tray)"
13  L67  requirements  unsupported  "clearance(tray, pot, gap: seat_gap, pulled: Z * 1mm)"
```

### `site/demos/sensor-enclosure/model.fcad`

```text
1  L16  equations  unsupported  "(board_x + 7mm, board_y + 6mm, room + wall)"
2  L21  equations  unsupported  "(board_x / 2 - 3mm, board_y / 2 - 3mm)"
3  L22  features  unsupported  "for at in [(-x, -y), (x, -y), (-x, y), (x, y)] {\n        let hole = circle(radius: printer.hole(2.1mm) / 2, at)?\n        circle(radius: 3mm, at)?.with_holes([hole])?.extrude(post + 1mm, on: level(wall - 1mm)?)?\n    }"
4  L33  features  unsupported  "part(\"base\", shell.join_all(posts)?.cut_all([plug, windows])?)"
5  L33  sketches  unsupported  "shell.join_all(posts)?.cut_all([plug, windows])"
6  L36  features  unsupported  "hook(inner: width / 2 - wall - gap, top: height + gap)?"
7  L37  sketches  unsupported  "plate.join_all([arm, arm.moved(turn(180deg, around: Z))?])"
8  L38  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
9  L39  requirements  unsupported  "clearance(base, lid, gap)"
```

### `site/demos/spur-gears/model.fcad`

```text
1  L4  equations  unsupported  "teeth"
2  L16  features  unsupported  "small.mesh(large)"
3  L17  equations  unsupported  "mesh.center_distance"
4  L20  equations  unsupported  "bore / 2 - printer.gap(.Loose)"
5  L21  features  unsupported  "for x in [0mm, far] {\n        let pin = cylinder(radius: pin, height: floor + thickness + 1mm, at: (x, 0mm, 0mm))?\n        pin.chamfer(edges().beside(faces().facing(Z)), size: 0.6mm)?\n    }"
6  L26  features  unsupported  "part(\"frame\", frame.join_all(pins)?)"
7  L26  sketches  unsupported  "frame.join_all(pins)"
8  L29  equations  unsupported  "teeth * 1mm / 2 + 1mm"
9  L30  features  unsupported  "for i in 0..6 { cylinder(radius: web / 4, height: thickness + 2mm, at: across(web, 60deg * i))? }"
10  L33  features  unsupported  "Z * floor"
11  L34  features  unsupported  "part(\"pinion\", small.solid().moved(up)?)"
12  L34  sketches  unsupported  "small.solid().moved(up)"
13  L35  features  unsupported  "part(\"wheel\", wheel.moved(up)?)"
14  L35  sketches  unsupported  "wheel.moved(up)"
15  L43  requirements  unsupported  "assembly_order(\n        base: [frame],\n        steps: [\n            insert_step(pinion, -Z, thickness + 15mm)?,\n            insert_step(wheel, -Z, thickness + 15mm)?,\n        ],\n    )"
16  L52  requirements  unsupported  "rests_on(pinion, frame)"
17  L52  requirements  unsupported  "rests_on(wheel, frame)"
18  L53  requirements  unsupported  "spin.keeps_clear(0.05mm)"
```

### `site/demos/wall-bracket/model.fcad`

```text
1  L18  features  unsupported  "join(upright(width)?, gusset()?)"
2  L20  features  unsupported  "edges()"
3  L20  features  unsupported  "edges().along(X).concave().at((width / 3, -thick, thick))"
4  L20  features  unsupported  "plates.fillet(edges().along(X).concave().at((width / 3, -thick, thick)), radius: 4mm)"
5  L22  equations  unsupported  "printer.hole(4.3mm) / 2"
6  L23  features  unsupported  "DrillHead.Countersink(radius: 4.2mm, angle: 90deg)"
7  L24  features  unsupported  "for x in [-width / 2 + inset, width / 2 - inset] with body = body {\n        // drill through the backplate into the wall, and down through the arm\n        let body = body.drill(at: (x, -thick, height - inset), way: Y, radius: hole, head)?\n        body.drill(at: (x, inset - reach, thick), way: -Z, radius: hole, head)?\n    }"
8  L24  sketches  unsupported  "for x in [-width / 2 + inset, width / 2 - inset] with body = body {\n        // drill through the backplate into the wall, and down through the arm\n        let body = body.drill(at: (x, -thick, height - inset), way: Y, radius: hole, head)?\n        body.drill(at: (x, inset - reach, thick), way: -Z, radius: hole, head)?\n    }"
9  L30  features  unsupported  "part(\"bracket\", body, print: turn(-90deg, around: X))"
```

# Shared IR baseline

| Scope | Total | Complete | Partial | Fixed only | Failed |
|---|---:|---:|---:|---:|---:|
| Whole models | 94 | 65 | 6 | 0 | 23 |
| Part selections | 191 | 46 | 102 | 0 | 43 |

14 of 16 files under `examples/` are byte-identical to files under `models/`. The 94 paths and 191 selections cover 80 distinct file contents and 169 distinct content and part pairs.

Each case counts once per missing intent kind. Categories overlap.

| Missing intent | Models | Selections |
|---|---:|---:|
| features | 28 | 44 |
| sketches | 25 | 41 |
| equations | 18 | 23 |
| requirements | 16 | 127 |

Omission numbers refer to the list for each file below. Repeated numbers retain multiplicity.

| Model | Selection | Result | Reported omissions |
|---|---|---|---|
| examples/bassinet.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 9 |
| examples/bassinet.fcad | basket | CaptureFailed (Empty) | 1, 4, 5, 6, 7, 8 |
| examples/bassinet.fcad | frame-left | CaptureFailed (Empty) | 2, 4, 5, 6, 7, 9 |
| examples/bassinet.fcad | frame-right | CaptureFailed (Empty) | 3, 4, 5, 6, 7, 9 |
| examples/bracket.fcad | (whole) | CompleteEditableIr |  |
| examples/bracket.fcad | bracket | CompleteEditableIr |  |
| examples/channel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| examples/channel.fcad | channel | CaptureFailed (Empty) | 9, 10 |
| examples/crank.fcad | (whole) | CompleteEditableIr |  |
| examples/crank.fcad | base | PartialEditableIr | 2, 3, 4, 5 |
| examples/crank.fcad | disc | PartialEditableIr | 1, 2, 3, 4, 5 |
| examples/crank.fcad | rod | PartialEditableIr | 2, 3, 4, 5 |
| examples/crank.fcad | slider | PartialEditableIr | 2, 3, 4, 5 |
| examples/duct.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| examples/duct.fcad | duct | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| examples/funnel.fcad | (whole) | CompleteEditableIr |  |
| examples/funnel.fcad | funnel | CompleteEditableIr |  |
| examples/handle.fcad | (whole) | CompleteEditableIr |  |
| examples/handle.fcad | grip | CompleteEditableIr |  |
| examples/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/label.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| examples/label.fcad | label-engraved | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 11, 12 |
| examples/label.fcad | label-raised | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 9, 10 |
| examples/measure.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| examples/measure.fcad | part | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8, 10, 12, 13 |
| examples/nameplate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 7, 8, 9, 10 |
| examples/nameplate.fcad | plate | CaptureFailed (Empty) | 7, 8, 10 |
| examples/plate.fcad | (whole) | CompleteEditableIr |  |
| examples/plate.fcad | plate | CompleteEditableIr |  |
| examples/screw.fcad | (whole) | CompleteEditableIr |  |
| examples/screw.fcad | nut | PartialEditableIr | 1 |
| examples/screw.fcad | screw | PartialEditableIr | 1 |
| examples/sensorbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| examples/sensorbox.fcad | box | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| examples/starter.fcad | (whole) | CompleteEditableIr |  |
| examples/starter.fcad | base | PartialEditableIr | 1 |
| examples/starter.fcad | lid | PartialEditableIr | 1 |
| examples/vase.fcad | (whole) | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 |
| examples/vase.fcad | vase | CaptureFailed (Empty) | 1, 6 |
| models/bassinet.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 9 |
| models/bassinet.fcad | basket | CaptureFailed (Empty) | 1, 4, 5, 6, 7, 8 |
| models/bassinet.fcad | frame-left | CaptureFailed (Empty) | 2, 4, 5, 6, 7, 9 |
| models/bassinet.fcad | frame-right | CaptureFailed (Empty) | 3, 4, 5, 6, 7, 9 |
| models/benchmarks/filter-wheel.fcad | (whole) | PartialEditableIr | 1, 1, 1, 1, 7, 8, 9, 11, 12, 15, 16 |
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
| models/benchmarks/geared-drive-housing.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 19, 20, 21, 22, 23, 24, 25, 28, 29, 30, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | bolt-0 | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | bolt-1 | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | cover | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-0 | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-1 | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-2 | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-3 | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | housing | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | motor | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | output | CaptureFailed (Empty) | 1, 2, 4, 5, 7, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | pinion | CaptureFailed (Empty) | 1, 2, 3, 5, 6, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/geared-drive-housing.fcad | shuttle | PartialEditableIr | 1, 2, 5, 9, 10, 11, 12, 12, 13, 13, 14, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34 |
| models/benchmarks/gusseted-motor-bracket.fcad | (whole) | PartialEditableIr | 4, 5, 6, 7, 8, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-0 | PartialEditableIr | 2, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-1 | PartialEditableIr | 2, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-2 | PartialEditableIr | 2, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-3 | PartialEditableIr | 2, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-0 | PartialEditableIr | 2, 3, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-1 | PartialEditableIr | 2, 3, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-2 | PartialEditableIr | 2, 3, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-3 | PartialEditableIr | 2, 3, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | motor | PartialEditableIr | 1, 2, 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/gusseted-motor-bracket.fcad | mount | PartialEditableIr | 7, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 15, 16, 17 |
| models/benchmarks/screw-lid-bin.fcad | (whole) | CompleteEditableIr |  |
| models/benchmarks/screw-lid-bin.fcad | bin | PartialEditableIr | 1, 2, 3, 4 |
| models/benchmarks/screw-lid-bin.fcad | lid | PartialEditableIr | 1, 2, 3, 4 |
| models/bracket.fcad | (whole) | CompleteEditableIr |  |
| models/bracket.fcad | bracket | CompleteEditableIr |  |
| models/calibration.fcad | (whole) | PartialEditableIr | 1, 2, 2, 2, 2, 2, 2, 3, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-0 | PartialEditableIr | 4, 4, 4, 4, 4, 4, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-10 | CaptureFailed (Empty) | 2, 4, 4, 4, 4, 4, 4, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-15 | CaptureFailed (Empty) | 2, 4, 4, 4, 4, 4, 4, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-20 | CaptureFailed (Empty) | 2, 4, 4, 4, 4, 4, 4, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-25 | CaptureFailed (Empty) | 2, 4, 4, 4, 4, 4, 4, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-30 | CaptureFailed (Empty) | 2, 4, 4, 4, 4, 4, 4, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | foot-5 | CaptureFailed (Empty) | 2, 4, 4, 4, 4, 4, 4, 5, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | gauge | CaptureFailed (Empty) | 1, 3 |
| models/calibration.fcad | key | CompleteEditableIr |  |
| models/channel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/channel.fcad | channel | CaptureFailed (Empty) | 9, 10 |
| models/crank.fcad | (whole) | CompleteEditableIr |  |
| models/crank.fcad | base | PartialEditableIr | 2, 3, 4, 5 |
| models/crank.fcad | disc | PartialEditableIr | 1, 2, 3, 4, 5 |
| models/crank.fcad | rod | PartialEditableIr | 2, 3, 4, 5 |
| models/crank.fcad | slider | PartialEditableIr | 2, 3, 4, 5 |
| models/duct.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/duct.fcad | duct | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/funnel.fcad | (whole) | CompleteEditableIr |  |
| models/funnel.fcad | funnel | CompleteEditableIr |  |
| models/handle.fcad | (whole) | CompleteEditableIr |  |
| models/handle.fcad | grip | CompleteEditableIr |  |
| models/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/label.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/label.fcad | label-engraved | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 11, 12 |
| models/label.fcad | label-raised | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 9, 10 |
| models/ladder/ball-mount.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/ball-mount.fcad | ball | PartialEditableIr | 1, 2, 3 |
| models/ladder/ball-mount.fcad | base | PartialEditableIr | 1, 2, 3 |
| models/ladder/ball-mount.fcad | ring | PartialEditableIr | 1, 2, 3 |
| models/ladder/bike-fender.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/bike-fender.fcad | front | CaptureFailed (Empty) | 1, 3, 7, 8 |
| models/ladder/bike-fender.fcad | middle | CaptureFailed (Empty) | 4, 5, 7, 8 |
| models/ladder/bike-fender.fcad | rear | CaptureFailed (Empty) | 2, 6, 7, 8 |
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
| models/ladder/fish-jar.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4 |
| models/ladder/fish-jar.fcad | jar | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/fish-jar.fcad | lid | PartialEditableIr | 4 |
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
| models/ladder/name-tag.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/name-tag.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/parts-tray.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/parts-tray.fcad | part | CompleteEditableIr |  |
| models/ladder/picture-vase.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14 |
| models/ladder/picture-vase.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14 |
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
| models/ladder/scale-ring.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 11, 11, 11, 11, 12, 13, 14, 15, 16, 17, 17, 17, 17, 18, 18 |
| models/ladder/scale-ring.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 11, 11, 11, 11, 12, 13, 14, 15, 16, 17, 17, 17, 17, 18, 18 |
| models/ladder/scalloped-knob.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/scalloped-knob.fcad | part | CompleteEditableIr |  |
| models/ladder/scraper-handle.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/scraper-handle.fcad | handle | CompleteEditableIr |  |
| models/ladder/screw-jar.fcad | (whole) | PartialEditableIr | 1, 2, 3 |
| models/ladder/screw-jar.fcad | jar | PartialEditableIr | 3 |
| models/ladder/screw-jar.fcad | lid | CaptureFailed (Empty) | 1, 2, 3 |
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
| models/ladder/tube-holder.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21 |
| models/ladder/tube-holder.fcad | cap | CaptureFailed (Empty) | 1, 4, 5, 6, 7, 14, 20, 21 |
| models/ladder/tube-holder.fcad | holder | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11, 11, 12, 13, 15, 16, 17, 18, 19, 21 |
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
| models/measure.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/measure.fcad | part | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8, 10, 12, 13 |
| models/nameplate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 7, 8, 9, 10 |
| models/nameplate.fcad | plate | CaptureFailed (Empty) | 7, 8, 10 |
| models/screw.fcad | (whole) | CompleteEditableIr |  |
| models/screw.fcad | nut | PartialEditableIr | 1 |
| models/screw.fcad | screw | PartialEditableIr | 1 |
| models/sensorbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/sensorbox.fcad | box | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/starter.fcad | (whole) | CompleteEditableIr |  |
| models/starter.fcad | base | PartialEditableIr | 1 |
| models/starter.fcad | lid | PartialEditableIr | 1 |
| models/tube-clamp.fcad | (whole) | CompleteEditableIr |  |
| models/tube-clamp.fcad | base | PartialEditableIr | 1 |
| models/tube-clamp.fcad | cap | PartialEditableIr | 1 |
| models/vase.fcad | (whole) | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 |
| models/vase.fcad | vase | CaptureFailed (Empty) | 1, 6 |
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
1  L26  features  unsupported  "part(\"basket\", basket()?, place: (0mm, 0mm, stand_height), plate: 1, spot: (0mm, 0mm),\n        // the ceilings of the two stars, which are 0.8 mm deep\n        most_reach: 0.9mm,\n        // the bed has no room for a brim, and supports would only fill the stars\n        supports: .Off, brim: .Off)"
2  L38  features  unsupported  "part(\"frame-left\", leg, print: back, place: stands.then(back), plate: 2, spot: (-9mm, apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
3  L40  features  unsupported  "part(\"frame-right\", leg, place: stands, plate: 2, spot: (9mm, -apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
4  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
5  L47  requirements  unsupported  "rests_on(basket, left)"
6  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
7  L49  requirements  unsupported  "rests_on(basket, right)"
8  L72  sketches  unsupported  "body.cut_all(slots.flat().concat(stars))"
9  L139  sketches  unsupported  "joined.cut(stub(side, radius: 1.7mm, start: 6.6mm, depth: 2mm)?)"
```

### `examples/channel.fcad`

```text
1  L16  equations  unsupported  "tails"
2  L30  features  unsupported  "if tails {\n        .Dovetails(slide: -Z, width: 14mm, depth: 4mm, count: 2)\n    } else {\n        .Pins(diameter: 5mm, depth: 12mm, count: 2)\n    }"
3  L36  features  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
4  L36  equations  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
5  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)"
6  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)?.with_x(Z)"
7  L39  features  unsupported  "for i in 1..pieces {\n        seam(start.moved(turn(turn * (i / pieces - 0.5), around: Z))?, joint)?\n    }"
8  L43  features  unsupported  "if tails { None } else { Some(2.5mm) }"
9  L44  features  unsupported  "split(\"channel\", whole, seams, most_reach)"
10  L44  sketches  unsupported  "split(\"channel\", whole, seams, most_reach)"
```

### `examples/crank.fcad`

```text
1  L50  requirements  unsupported  "rod >= shortest"
2  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
3  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
4  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
5  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
```

### `examples/duct.fcad`

```text
1  L21  features  unsupported  "circle(radius: hose / 2 - printer.gap(fit))"
2  L23  features  unsupported  "rounded_rectangle(width: height, height: width, radius: height / 6)"
3  L27  equations  unsupported  "collar / path.length()"
4  L34  features  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
5  L34  sketches  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
6  L34  equations  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
7  L42  features  unsupported  "part(\"duct\", duct)"
8  L51  features  unsupported  "joined_wires([wire([start, low])?, wire_tangent_arc(from: low, leave: Z, to: high)?, wire([high, end])?])"
9  L51  features  unsupported  "wire([high, end])"
10  L51  features  unsupported  "wire([start, low])"
11  L51  features  unsupported  "wire_tangent_arc(from: low, leave: Z, to: high)"
```

### `examples/knob.fcad`

```text
1  L4  equations  unsupported  "name"
2  L8  equations  unsupported  "font"
3  L31  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
4  L32  requirements  unsupported  "STANDARD_NOZZLE.check_relief(raised, .Upright)?"
5  L35  features  unsupported  "blank.gripped(on: blank.skin_at(at: front_at(grip_at), up: Z)?, length: grip_length)"
6  L35  features  unsupported  "blank.skin_at(at: front_at(grip_at), up: Z)"
7  L36  requirements  unsupported  "STANDARD_NOZZLE.check_grip(grip)?"
8  L37  sketches  unsupported  "grip.solid.raised(letters, on: blank.skin_at(at: front_at(name_at), up: Z)?, height: raised)"
9  L38  features  unsupported  "part(\"knob\", knob)"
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
8  L34  features  unsupported  "height + 5mm"
9  L36  features  unsupported  "part(\"label-raised\", plate.join(standing)?)"
10  L36  sketches  unsupported  "plate.join(standing)"
11  L37  features  unsupported  "part(\"label-engraved\", plate.cut(standing)?, place: behind)"
12  L37  sketches  unsupported  "plate.cut(standing)"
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
2  L15  equations  unsupported  "font"
3  L23  features  unsupported  "font.draw(text, size, align: .Center)"
4  L23  features  unsupported  "font.draw(text, size, align: .Center)?.centered()"
5  L24  features  unsupported  "words.bounds()"
6  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )?.extrude(thick)"
7  L32  features  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
8  L32  sketches  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
9  L32  equations  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
10  L41  features  unsupported  "plate"
```

### `examples/screw.fcad`

```text
1  L31  requirements  unsupported  "clearance(screw, nut, gap: clearance / 2, within: 0.05mm)"
```

### `examples/sensorbox.fcad`

```text
1  L18  equations  unsupported  "label"
2  L20  equations  unsupported  "font"
3  L38  sketches  unsupported  "box.punch(notch, on: FRONT.moved((0mm, -depth / 2, 0mm))?, depth: wall + more)"
4  L39  features  unsupported  "part(\"box\", box)"
5  L66  features  unsupported  "GROUND.moved((0mm, 0mm, -more))"
```

### `examples/starter.fcad`

```text
1  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `examples/vase.fcad`

```text
1  L29  requirements  unsupported  "height >= least_shape * width"
2  L31  features  unsupported  "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)"
3  L33  features  unsupported  "hollow.whole_skin_at(at: (0mm, -foot * width / 2, 0.001mm), up: Z)"
4  L34  features  unsupported  "hollow.engraved_texture(\n        height_map(picture())?,\n        on: side.skin,\n        span: .Around(1),\n        height: side.length - 2 * border,\n        relief,\n        cell,\n        // the edge of the picture leans out over the vase, so a deep one takes a longer way to run out\n        fade: 2 * relief,\n    )"
5  L35  features  unsupported  "height_map(picture())"
6  L44  features  unsupported  "design(parts: [part(\"vase\", lit.solid)?])"
7  L50  features  unsupported  "path(from: (0mm, 0mm))"
8  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))"
9  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))"
10  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))"
11  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))"
12  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))"
13  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()"
14  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()?\n        .revolve(around: Z, on: FRONT)"
```

### `models/bassinet.fcad`

```text
1  L26  features  unsupported  "part(\"basket\", basket()?, place: (0mm, 0mm, stand_height), plate: 1, spot: (0mm, 0mm),\n        // the ceilings of the two stars, which are 0.8 mm deep\n        most_reach: 0.9mm,\n        // the bed has no room for a brim, and supports would only fill the stars\n        supports: .Off, brim: .Off)"
2  L38  features  unsupported  "part(\"frame-left\", leg, print: back, place: stands.then(back), plate: 2, spot: (-9mm, apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
3  L40  features  unsupported  "part(\"frame-right\", leg, place: stands, plate: 2, spot: (9mm, -apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
4  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
5  L47  requirements  unsupported  "rests_on(basket, left)"
6  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
7  L49  requirements  unsupported  "rests_on(basket, right)"
8  L72  sketches  unsupported  "body.cut_all(slots.flat().concat(stars))"
9  L139  sketches  unsupported  "joined.cut(stub(side, radius: 1.7mm, start: 6.6mm, depth: 2mm)?)"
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
1  L19  requirements  unsupported  "mesh.contact >= 1.2"
2  L19  requirements  unsupported  "mesh.gap >= 0.15mm"
3  L22  sketches  unsupported  "driver.solid().moved((0mm, 0mm, lift))?.cut(bore)"
4  L25  sketches  unsupported  "wheel.join(pin)"
5  L26  requirements  unsupported  "every_tooth_drives(pinion: small, output: rotor, center)?"
6  L27  features  unsupported  "part(\"pinion\", small, least_width: 0.5mm, most_overhang: 1mm2)"
7  L28  features  unsupported  "part(\"output\", rotor, least_width: 0.5mm, most_overhang: 1mm2)"
8  L32  features  unsupported  "cylinder(radius: 2.9mm, height: lift - floor + 6mm, at: (center, 0mm, floor - 1mm))"
9  L33  requirements  unsupported  "shell.common(journal)?.volume() >= journal.volume() - 0.01mm3"
10  L35  requirements  unsupported  "for y in [-25.5mm, 25.5mm] {\n        let ledge = box(width: 2 * throw + 16mm, depth: 1.4mm, height: rail - floor - 1mm, center: (center, y, (floor + rail - 3mm) / 2))?\n        ensure(shell.common(ledge)?.volume() >= ledge.volume() - 0.01mm3, \"both ends of the shuttle need a ledge for the full stroke\")?\n    }"
11  L42  requirements  unsupported  "rotor.bounds().high().z - bar.bounds().low().z >= 3mm"
12  L52  requirements  unsupported  "screw.seats(base)"
13  L53  requirements  unsupported  "motor.press(screw, overlap: 0.25mm)"
14  L61  requirements  unsupported  "screw.seats(cover)"
15  L62  requirements  unsupported  "base.press(screw, overlap: 0.2mm)"
16  L64  requirements  unsupported  "check_fastener(cover_screw, at: corners[i], into: -Z, under: cover, last: base, medium: .Plastic, without: [cover_screws[i]])"
17  L68  requirements  unsupported  "check_fastener(bolt, at: bolt_seats[i], into: -Z, under: base, last: motor, medium: .Metal, thread: 3mm, without: [screws[i], pinion, output, slide, cover])"
18  L85  requirements  unsupported  "cover.rests_on(base)"
19  L86  requirements  unsupported  "motor.seats(base)"
20  L87  requirements  unsupported  "clearance(motor, pinion, gap: shaft_gap)"
21  L88  requirements  unsupported  "clearance(cover, pinion, gap: 0.5mm)"
22  L89  requirements  unsupported  "clearance(base, pinion, gap: 0.5mm)"
23  L90  requirements  unsupported  "clearance(base, output, gap: 0.3mm)"
24  L91  requirements  unsupported  "clearance(pinion, output, gap: mesh.gap, within: 0.04mm)"
25  L92  requirements  unsupported  "clearance(output, slide, gap: 0.3mm)"
26  L93  requirements  unsupported  "clearance(cover, slide, gap: 0.4mm)"
27  L94  requirements  unsupported  "clearance(base, slide, gap: 0.4mm)"
28  L97  requirements  unsupported  "gears.keeps_clear(0.2mm)"
29  L99  requirements  unsupported  "part_play(pinion, around: Z, locked: 5deg, without: [output])"
30  L100  requirements  unsupported  "part_play(pinion, along: Z, locked: 0.55mm)"
31  L101  requirements  unsupported  "stroke.keeps_clear(0.3mm)"
32  L102  requirements  unsupported  "pin_travel.keeps_clear(0.28mm)"
33  L103  requirements  unsupported  "slide.stops_at(0.5mm, along: -X)"
34  L104  requirements  unsupported  "slide.stops_at(0.45mm, along: -Z, without: [output])"
```

### `models/benchmarks/gusseted-motor-bracket.fcad`

```text
1  L19  requirements  unsupported  "front - stock - root >= socket + 1mm"
2  L19  requirements  unsupported  "half_span - web - base_row >= socket + 1mm"
3  L20  requirements  unsupported  "axis_height - 15.5mm >= stock + root + 4mm"
4  L45  features  unsupported  "polygon([(0mm, 0mm), (length, 0mm), (length, 6mm), (6mm, 6mm), (6mm, axis_height + 22mm), (0mm, axis_height + 22mm)])"
5  L45  features  unsupported  "polygon([(0mm, 0mm), (length, 0mm), (length, 6mm), (6mm, 6mm), (6mm, axis_height + 22mm), (0mm, axis_height + 22mm)])?\n        .extrude(3mm, on: FRONT.moved((0mm, 24mm, 0mm))?)"
6  L46  features  unsupported  "FRONT.moved((0mm, 24mm, 0mm))"
7  L47  requirements  unsupported  "frame.common(legs)?.volume() >= legs.volume() - 0.01mm3"
8  L50  features  unsupported  "polygon([(0mm, 0mm), (length - 3mm, 0mm), (length - 3mm, 6mm), (6mm, axis_height + 16mm), (0mm, axis_height + 16mm)])"
9  L51  requirements  unsupported  "for y in [half_span, 5mm - half_span] {\n        let required = section.extrude(5mm, on: FRONT.moved((0mm, y, 0mm))?)?\n        ensure(frame.common(required)?.volume() >= required.volume() - 0.01mm3, \"both sides need a full 5 mm gusset\")?\n    }"
10  L64  requirements  unsupported  "bolt.seats(mount)"
11  L65  requirements  unsupported  "motor.press(bolt, overlap: 0.25mm)"
12  L67  requirements  unsupported  "check_fastener(screw, at: seats[i], into: -X, under: mount, last: motor, medium: .Metal, thread: 3mm, without: [screws[i]])"
13  L76  requirements  unsupported  "bolt.seats(mount)"
14  L77  requirements  unsupported  "clearance(mount, bolt, gap: (printer.hole(5.5mm) - 5mm) / 2, pulled: Z * 1mm)"
15  L80  requirements  unsupported  "clearance(mount, motor, gap: 0.3mm, pulled: -X * 1mm)"
16  L80  requirements  unsupported  "motor.seats(mount)"
17  L81  requirements  unsupported  "mass_at_most(mount, 85g, density: 1.24g/cm3)"
```

### `models/benchmarks/screw-lid-bin.fcad`

```text
1  L40  requirements  unsupported  "clearance(bin, lid, gap: play, pulled: Z * play, within: 0.03mm)"
2  L40  requirements  unsupported  "lid.rests_on(bin)"
3  L41  requirements  unsupported  "lid.stops_at(1.2mm, along: Z)"
4  L41  requirements  unsupported  "opening.keeps_clear(0mm)"
```

### `models/calibration.fcad`

```text
1  L32  features  unsupported  "part(\"gauge\", gauge()?, least_width: 0mm)"
2  L36  features  unsupported  "part(\"foot-{5 * i}\", foot(i)?, least_width: 0mm)"
3  L59  sketches  unsupported  "plate.chamfer(rims, size: mouth)?.cut_all([gaps, more].flat().flat())"
4  L76  equations  unsupported  "printer.first_layer()"
5  L78  sketches  unsupported  "foot.cut_all(engraving(5 * i, at: (x, behind), face: 10mm)?)"
6  L83  features  unsupported  "(from + to) / 2"
7  L83  features  unsupported  "box(width: side, depth: side, height: to - from, center: (x, behind, (from + to) / 2))"
```

### `models/channel.fcad`

```text
1  L16  equations  unsupported  "tails"
2  L30  features  unsupported  "if tails {\n        .Dovetails(slide: -Z, width: 14mm, depth: 4mm, count: 2)\n    } else {\n        .Pins(diameter: 5mm, depth: 12mm, count: 2)\n    }"
3  L36  features  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
4  L36  equations  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
5  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)"
6  L38  features  unsupported  "plane(at: (radius, 0mm, 0mm), facing: Y)?.with_x(Z)"
7  L39  features  unsupported  "for i in 1..pieces {\n        seam(start.moved(turn(turn * (i / pieces - 0.5), around: Z))?, joint)?\n    }"
8  L43  features  unsupported  "if tails { None } else { Some(2.5mm) }"
9  L44  features  unsupported  "split(\"channel\", whole, seams, most_reach)"
10  L44  sketches  unsupported  "split(\"channel\", whole, seams, most_reach)"
```

### `models/crank.fcad`

```text
1  L50  requirements  unsupported  "rod >= shortest"
2  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
3  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
4  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
5  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
```

### `models/duct.fcad`

```text
1  L21  features  unsupported  "circle(radius: hose / 2 - printer.gap(fit))"
2  L23  features  unsupported  "rounded_rectangle(width: height, height: width, radius: height / 6)"
3  L27  equations  unsupported  "collar / path.length()"
4  L34  features  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
5  L34  sketches  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
6  L34  equations  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
7  L42  features  unsupported  "part(\"duct\", duct)"
8  L51  features  unsupported  "joined_wires([wire([start, low])?, wire_tangent_arc(from: low, leave: Z, to: high)?, wire([high, end])?])"
9  L51  features  unsupported  "wire([high, end])"
10  L51  features  unsupported  "wire([start, low])"
11  L51  features  unsupported  "wire_tangent_arc(from: low, leave: Z, to: high)"
```

### `models/knob.fcad`

```text
1  L4  equations  unsupported  "name"
2  L8  equations  unsupported  "font"
3  L31  requirements  unsupported  "STANDARD_NOZZLE.check_drawing(letters)?"
4  L32  requirements  unsupported  "STANDARD_NOZZLE.check_relief(raised, .Upright)?"
5  L35  features  unsupported  "blank.gripped(on: blank.skin_at(at: front_at(grip_at), up: Z)?, length: grip_length)"
6  L35  features  unsupported  "blank.skin_at(at: front_at(grip_at), up: Z)"
7  L36  requirements  unsupported  "STANDARD_NOZZLE.check_grip(grip)?"
8  L37  sketches  unsupported  "grip.solid.raised(letters, on: blank.skin_at(at: front_at(name_at), up: Z)?, height: raised)"
9  L38  features  unsupported  "part(\"knob\", knob)"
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
8  L34  features  unsupported  "height + 5mm"
9  L36  features  unsupported  "part(\"label-raised\", plate.join(standing)?)"
10  L36  sketches  unsupported  "plate.join(standing)"
11  L37  features  unsupported  "part(\"label-engraved\", plate.cut(standing)?, place: behind)"
12  L37  sketches  unsupported  "plate.cut(standing)"
```

### `models/ladder/ball-mount.fcad`

```text
1  L38  requirements  unsupported  "clearance(ball, ring, gap: 0.3mm)"
2  L38  requirements  unsupported  "clearance(base, ball, gap: 0.2mm)"
3  L38  requirements  unsupported  "clearance(base, ring, gap: 0.29mm)"
```

### `models/ladder/bike-fender.fcad`

```text
1  L17  sketches  unsupported  "piece(from: front, to: 74deg)?.cut(over_tongue(74deg)?)"
2  L19  sketches  unsupported  "arch(from: 106deg + slit, to: rear, outer: 0mm, inner: wall, side: 70deg)?.cut(under_start(106deg)?)"
3  L22  features  unsupported  "part(\"front\", forward, print: turn(front, around: Y))"
4  L23  features  unsupported  "part(\"middle\", middle.join_all(lugs)?, print: turn(74deg + slit, around: Y), supports: .Everywhere, most_overhang: 1000mm2)"
5  L23  sketches  unsupported  "middle.join_all(lugs)"
6  L24  features  unsupported  "part(\"rear\", back, print: turn(rear - 180deg, around: Y))"
7  L27  requirements  unsupported  "clearance(forward, middle, gap: 0.2mm)"
8  L27  requirements  unsupported  "clearance(middle, back, gap: 0.2mm)"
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
1  L4  equations  unsupported  "drawing"
2  L38  sketches  unsupported  "jar.cut(inside)?.join_all(ridges(22mm, low: 75.6mm, inward: false)?)"
3  L47  features  unsupported  "part(\"jar\", jar)"
4  L49  requirements  unsupported  "clearance(jar, lid, gap: 0.2mm)"
```

### `models/ladder/lidded-box.fcad`

```text
1  L17  requirements  unsupported  "clearance(base, lid, gap: 0.2mm, pulled: (0mm, 0mm, 1mm))"
```

### `models/ladder/meter-case.fcad`

```text
1  L16  requirements  unsupported  "rests_on(lid, case)"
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

### `models/ladder/picture-vase.fcad`

```text
1  L16  features  unsupported  "side(inward: 0mm, low: 0mm, high: high)?.cut(side(inward: wall, low: 3mm, high: high + 1mm)?)"
2  L18  features  unsupported  "hollow.whole_skin_at(at: (-30mm, 0mm, widest), up: Z)"
3  L19  features  unsupported  "for r in 0..400 {\n        // from the top down, as in a picture\n        let up = 1 - (r + 0.5) / 400\n        for c in 0..576 { 1 - depth(turn: 360deg * (c + 0.5) / 576, up: up) / 2.3 }\n    }"
4  L24  features  unsupported  "hollow.engraved_texture(\n        height_map(rows)?,\n        on: around.skin,\n        span: .Around(1),\n        height: around.length - 10mm,\n        relief: 2.3mm,\n        cell: 0.5mm,\n        fade: 10mm,\n    )"
5  L25  features  unsupported  "height_map(rows)"
6  L33  features  unsupported  "part(\"part\", lit.solid)"
7  L33  sketches  unsupported  "lit.solid"
8  L47  features  unsupported  "path(from: (0mm, low))"
9  L47  features  unsupported  "path(from: (0mm, low))?\n        .line((foot, low))"
10  L47  features  unsupported  "path(from: (0mm, low))?\n        .line((foot, low))?\n        .arc(through: (belly_center + lower, widest), to: joint)"
11  L47  features  unsupported  "path(from: (0mm, low))?\n        .line((foot, low))?\n        .arc(through: (belly_center + lower, widest), to: joint)?\n        .arc(through: (waist_center - upper, neck), to: (rim, high))"
12  L47  features  unsupported  "path(from: (0mm, low))?\n        .line((foot, low))?\n        .arc(through: (belly_center + lower, widest), to: joint)?\n        .arc(through: (waist_center - upper, neck), to: (rim, high))?\n        .line((0mm, high))"
13  L47  features  unsupported  "path(from: (0mm, low))?\n        .line((foot, low))?\n        .arc(through: (belly_center + lower, widest), to: joint)?\n        .arc(through: (waist_center - upper, neck), to: (rim, high))?\n        .line((0mm, high))?\n        .close()"
14  L47  features  unsupported  "path(from: (0mm, low))?\n        .line((foot, low))?\n        .arc(through: (belly_center + lower, widest), to: joint)?\n        .arc(through: (waist_center - upper, neck), to: (rim, high))?\n        .line((0mm, high))?\n        .close()?\n        .revolve(around: Z, on: FRONT)"
```

### `models/ladder/pin-hinge.fcad`

```text
1  L23  requirements  unsupported  "clearance(left, pin, gap: 0.2mm)"
2  L23  requirements  unsupported  "clearance(left, right, gap: 0.5mm)"
3  L23  requirements  unsupported  "clearance(right, pin, gap: 0.2mm)"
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
10  L21  features  unsupported  "rectangle(width: 0.8mm, height: 25mm - low, at: (0mm, (25mm + low) / 2))"
11  L22  features  unsupported  "all.join(stroke)"
12  L22  features  unsupported  "mark.drawing()"
13  L24  features  unsupported  "direction(toward: (cos(turn) * 1mm, sin(turn) * 1mm, 0mm))"
14  L25  features  unsupported  "plane(at: (40mm * cos(turn), 40mm * sin(turn), 0mm), facing: out)"
15  L31  features  unsupported  "part(\"part\", marked.cut_all(grooves)?)"
16  L31  sketches  unsupported  "marked.cut_all(grooves)"
17  L59  features  unsupported  "rectangle(width: 0.8mm, height: 2.5mm, at: at)"
18  L59  features  unsupported  "rectangle(width: 3mm, height: 0.8mm, at: at)"
```

### `models/ladder/screw-jar.fcad`

```text
1  L22  sketches  unsupported  "cap.cut(room)?.join(inner)"
2  L25  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
3  L26  requirements  unsupported  "clearance(jar, lid, gap: 0.4mm)"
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
1  L4  equations  unsupported  "machine"
2  L16  features  unsupported  "features()"
3  L16  features  unsupported  "given.features(features().holes().with_radius(1.65mm))"
4  L18  features  unsupported  "-recess.axis().ok_or(\"a hole has an axis\")?"
5  L19  features  unsupported  "face + out * reach"
6  L32  features  unsupported  "tube + Y * 22mm"
7  L32  features  unsupported  "tube - Y * 22mm"
8  L35  features  unsupported  "regular(sides: 6, across: 7.2mm)"
9  L35  features  unsupported  "regular(sides: 6, across: 7.2mm)?.turned(90deg)"
10  L36  features  unsupported  "hexagon.extrude(5mm, on: plane(at: at - Z * 10.1mm, facing: Z)?)"
11  L36  features  unsupported  "plane(at: at - Z * 10.1mm, facing: Z)"
12  L37  features  unsupported  "for screw in screws { cylinder_along(from: screw.at(), to: screw.at() + out * 7mm, radius: 2.2mm)? }"
13  L38  features  unsupported  "for screw in screws { cylinder_along(from: screw.at() + out * 3mm, to: screw.at() + out * 9mm, radius: 4mm)? }"
14  L40  sketches  unsupported  "clamp.common(above)?.cut(bore)?.cut_all(bolts)"
15  L41  sketches  unsupported  "stem.join(pin)?.join(clamp)?.cut_all([upper, bore])?.cut_all(bolts.concat(nuts).concat(holes).concat(heads))"
16  L44  features  unsupported  "out * 1mm"
17  L45  features  unsupported  "-step.x"
18  L45  features  unsupported  "step.y"
19  L46  features  unsupported  "part(\"holder\", holder, print: upright, supports: .Everywhere)"
20  L47  features  unsupported  "part(\"cap\", cap)"
21  L48  requirements  unsupported  "clearance(holder, cap, gap: 2 * gap)"
```

### `models/ladder/worm-box.fcad`

```text
1  L34  requirements  unsupported  "clearance(worm, wheel, gap: backlash)"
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
2  L15  equations  unsupported  "font"
3  L23  features  unsupported  "font.draw(text, size, align: .Center)"
4  L23  features  unsupported  "font.draw(text, size, align: .Center)?.centered()"
5  L24  features  unsupported  "words.bounds()"
6  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )?.extrude(thick)"
7  L32  features  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
8  L32  sketches  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
9  L32  equations  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
10  L41  features  unsupported  "plate"
```

### `models/screw.fcad`

```text
1  L31  requirements  unsupported  "clearance(screw, nut, gap: clearance / 2, within: 0.05mm)"
```

### `models/sensorbox.fcad`

```text
1  L18  equations  unsupported  "label"
2  L20  equations  unsupported  "font"
3  L38  sketches  unsupported  "box.punch(notch, on: FRONT.moved((0mm, -depth / 2, 0mm))?, depth: wall + more)"
4  L39  features  unsupported  "part(\"box\", box)"
5  L66  features  unsupported  "GROUND.moved((0mm, 0mm, -more))"
```

### `models/starter.fcad`

```text
1  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `models/tube-clamp.fcad`

```text
1  L29  requirements  unsupported  "clearance(base, cap, squeeze)"
```

### `models/vase.fcad`

```text
1  L29  requirements  unsupported  "height >= least_shape * width"
2  L31  features  unsupported  "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)"
3  L33  features  unsupported  "hollow.whole_skin_at(at: (0mm, -foot * width / 2, 0.001mm), up: Z)"
4  L34  features  unsupported  "hollow.engraved_texture(\n        height_map(picture())?,\n        on: side.skin,\n        span: .Around(1),\n        height: side.length - 2 * border,\n        relief,\n        cell,\n        // the edge of the picture leans out over the vase, so a deep one takes a longer way to run out\n        fade: 2 * relief,\n    )"
5  L35  features  unsupported  "height_map(picture())"
6  L44  features  unsupported  "design(parts: [part(\"vase\", lit.solid)?])"
7  L50  features  unsupported  "path(from: (0mm, 0mm))"
8  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))"
9  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))"
10  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))"
11  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))"
12  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))"
13  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()"
14  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()?\n        .revolve(around: Z, on: FRONT)"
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

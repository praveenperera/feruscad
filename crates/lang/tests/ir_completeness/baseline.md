# Shared IR baseline

| Scope | Total | Complete | Partial | Fixed only | Failed |
|---|---:|---:|---:|---:|---:|
| Whole models | 94 | 5 | 14 | 0 | 75 |
| Part selections | 191 | 7 | 18 | 0 | 166 |

14 of 16 files under `examples/` are byte-identical to files under `models/`. The 94 paths and 191 selections cover 80 distinct file contents and 169 distinct content and part pairs.

Each case counts once per missing intent kind. Categories overlap.

| Missing intent | Models | Selections |
|---|---:|---:|
| features | 87 | 170 |
| sketches | 86 | 160 |
| equations | 44 | 46 |
| requirements | 42 | 127 |

Omission numbers refer to the list for each file below. Repeated numbers retain multiplicity.

| Model | Selection | Result | Reported omissions |
|---|---|---|---|
| examples/bassinet.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14, 15, 15, 16, 16, 16, 16, 17, 17, 17, 17, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 49 |
| examples/bassinet.fcad | basket | CaptureFailed (Empty) | 1, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14, 15, 15, 16, 16, 16, 16, 17, 17, 17, 17, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48 |
| examples/bassinet.fcad | frame-left | CaptureFailed (Empty) | 2, 5, 6, 7, 8, 9, 10, 11, 12, 49 |
| examples/bassinet.fcad | frame-right | CaptureFailed (Empty) | 3, 5, 6, 7, 8, 9, 10, 11, 12, 49 |
| examples/bracket.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| examples/bracket.fcad | bracket | CaptureFailed (Empty) | 1, 2 |
| examples/channel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| examples/channel.fcad | channel | CaptureFailed (Empty) | 9, 10 |
| examples/crank.fcad | (whole) | PartialEditableIr | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| examples/crank.fcad | base | CaptureFailed (Empty) | 2, 5, 6, 7, 8, 9 |
| examples/crank.fcad | disc | PartialEditableIr | 1, 5, 6, 7, 8 |
| examples/crank.fcad | rod | CaptureFailed (Empty) | 3, 5, 6, 7, 8, 10 |
| examples/crank.fcad | slider | CaptureFailed (Empty) | 4, 5, 6, 7, 8, 11 |
| examples/duct.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| examples/duct.fcad | duct | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| examples/funnel.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| examples/funnel.fcad | funnel | CaptureFailed (Empty) | 1, 2 |
| examples/handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 8, 8, 9, 10 |
| examples/handle.fcad | grip | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 7, 8, 8, 8, 8, 9, 10 |
| examples/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| examples/label.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| examples/label.fcad | label-engraved | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 11, 12 |
| examples/label.fcad | label-raised | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 9, 10 |
| examples/measure.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| examples/measure.fcad | part | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8, 10, 12, 13 |
| examples/nameplate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 10 |
| examples/nameplate.fcad | plate | CaptureFailed (Empty) | 8, 9, 10 |
| examples/plate.fcad | (whole) | CompleteEditableIr |  |
| examples/plate.fcad | plate | CompleteEditableIr |  |
| examples/screw.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| examples/screw.fcad | nut | CaptureFailed (Empty) | 2, 4, 5 |
| examples/screw.fcad | screw | CaptureFailed (Empty) | 1, 3, 5 |
| examples/sensorbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| examples/sensorbox.fcad | box | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| examples/starter.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6 |
| examples/starter.fcad | base | PartialEditableIr | 6 |
| examples/starter.fcad | lid | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| examples/vase.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| examples/vase.fcad | vase | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| models/bassinet.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14, 15, 15, 16, 16, 16, 16, 17, 17, 17, 17, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 49 |
| models/bassinet.fcad | basket | CaptureFailed (Empty) | 1, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14, 15, 15, 16, 16, 16, 16, 17, 17, 17, 17, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48 |
| models/bassinet.fcad | frame-left | CaptureFailed (Empty) | 2, 5, 6, 7, 8, 9, 10, 11, 12, 49 |
| models/bassinet.fcad | frame-right | CaptureFailed (Empty) | 3, 5, 6, 7, 8, 9, 10, 11, 12, 49 |
| models/benchmarks/filter-wheel.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | base | PartialEditableIr | 1, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | collar | PartialEditableIr | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 14, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | end-bolt | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | filter-0 | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | filter-1 | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | filter-2 | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | filter-3 | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | index-pin | CaptureFailed (Empty) | 2, 3, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | light | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 9, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | shaft | CaptureFailed (Empty) | 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 12, 13, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/filter-wheel.fcad | wheel | PartialEditableIr | 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 10, 10, 10, 10, 11, 11, 11, 11, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32 |
| models/benchmarks/geared-drive-housing.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 34, 34, 34, 34, 35, 35, 35, 35, 36, 36, 37, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | bolt-0 | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | bolt-1 | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | cover | CaptureFailed (Empty) | 1, 2, 3, 4, 8, 15, 16, 18, 19, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-0 | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-1 | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-2 | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-3 | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | housing | CaptureFailed (Empty) | 1, 2, 3, 4, 8, 11, 12, 15, 16, 17, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | motor | CaptureFailed (Empty) | 2, 3, 8, 15, 16, 22, 24, 25, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | output | CaptureFailed (Empty) | 1, 2, 3, 4, 6, 7, 8, 10, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | pinion | CaptureFailed (Empty) | 2, 3, 5, 8, 9, 15, 16, 22, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/geared-drive-housing.fcad | shuttle | CaptureFailed (Empty) | 1, 2, 3, 4, 8, 15, 16, 20, 21, 22, 23, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 35, 35, 35, 35, 37, 37, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55 |
| models/benchmarks/gusseted-motor-bracket.fcad | (whole) | CaptureFailed (Empty) | 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14, 15, 15, 16, 16, 17, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 27, 27, 27, 28, 28, 28, 28, 29, 29, 29, 29, 30, 30, 30, 30, 31, 31, 31, 31, 32, 32, 32, 32, 33, 33, 33, 33, 34, 34, 34, 34, 35, 36, 37, 38, 39, 40, 41, 42 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-0 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-1 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-2 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-3 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-0 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-1 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-2 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-3 | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | motor | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/gusseted-motor-bracket.fcad | mount | CaptureFailed (Empty) | 1, 2, 3, 23, 25, 34, 34, 34, 34, 39, 40, 41 |
| models/benchmarks/screw-lid-bin.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/benchmarks/screw-lid-bin.fcad | bin | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8 |
| models/benchmarks/screw-lid-bin.fcad | lid | CaptureFailed (Empty) | 2, 4, 5, 6, 7, 8 |
| models/bracket.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/bracket.fcad | bracket | CaptureFailed (Empty) | 1, 2 |
| models/calibration.fcad | (whole) | PartialEditableIr | 1, 2, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8, 9, 9, 9, 9, 9, 9 |
| models/calibration.fcad | foot-0 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | foot-10 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | foot-15 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | foot-20 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | foot-25 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | foot-30 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | foot-5 | CaptureFailed (Empty) | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/calibration.fcad | gauge | CaptureFailed (Empty) | 1, 2, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7 |
| models/calibration.fcad | key | PartialEditableIr | 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4 |
| models/channel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/channel.fcad | channel | CaptureFailed (Empty) | 9, 10 |
| models/crank.fcad | (whole) | PartialEditableIr | 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/crank.fcad | base | CaptureFailed (Empty) | 2, 5, 6, 7, 8, 9 |
| models/crank.fcad | disc | PartialEditableIr | 1, 5, 6, 7, 8 |
| models/crank.fcad | rod | CaptureFailed (Empty) | 3, 5, 6, 7, 8, 10 |
| models/crank.fcad | slider | CaptureFailed (Empty) | 4, 5, 6, 7, 8, 11 |
| models/duct.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/duct.fcad | duct | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 |
| models/funnel.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/funnel.fcad | funnel | CaptureFailed (Empty) | 1, 2 |
| models/handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 8, 8, 9, 10 |
| models/handle.fcad | grip | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 7, 8, 8, 8, 8, 9, 10 |
| models/knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/knob.fcad | knob | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/label.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/label.fcad | label-engraved | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 11, 12 |
| models/label.fcad | label-raised | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 9, 10 |
| models/ladder/ball-mount.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9 |
| models/ladder/ball-mount.fcad | ball | CaptureFailed (Empty) | 2, 5, 7, 8, 9 |
| models/ladder/ball-mount.fcad | base | CaptureFailed (Empty) | 1, 4, 7, 8, 9 |
| models/ladder/ball-mount.fcad | ring | CaptureFailed (Empty) | 3, 6, 7, 8, 9 |
| models/ladder/bike-fender.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/bike-fender.fcad | front | CaptureFailed (Empty) | 1, 3, 7, 8 |
| models/ladder/bike-fender.fcad | middle | CaptureFailed (Empty) | 4, 5, 7, 8 |
| models/ladder/bike-fender.fcad | rear | CaptureFailed (Empty) | 2, 6, 7, 8 |
| models/ladder/blower.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13, 14, 15, 16, 17, 18, 19, 19, 19, 19, 20, 20, 20, 20, 21, 21, 21, 21, 22, 23, 24, 24, 24, 24, 25, 26, 26, 26, 26, 26, 27, 27, 27, 27, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40 |
| models/ladder/blower.fcad | cover | CaptureFailed (Empty) | 4, 5, 6, 9, 10, 11, 12, 13, 27, 27, 27, 27, 27, 28, 29, 30 |
| models/ladder/blower.fcad | housing | CaptureFailed (Empty) | 2, 3, 9, 10, 11, 14, 15, 16, 17, 18, 19, 19, 19, 19, 20, 20, 20, 20, 21, 21, 21, 21, 22, 23, 24, 24, 24, 24, 25, 26, 26, 26, 26, 26 |
| models/ladder/blower.fcad | wheel | CaptureFailed (Empty) | 1, 7, 8, 9, 10, 11, 13, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40 |
| models/ladder/crank-slider.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/crank-slider.fcad | base | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8 |
| models/ladder/crank-slider.fcad | crank | PartialEditableIr | 5, 6, 7, 8 |
| models/ladder/crank-slider.fcad | rod | CaptureFailed (Empty) | 2, 4, 5, 6, 7, 8 |
| models/ladder/crank-slider.fcad | slider | PartialEditableIr | 5, 6, 7, 8 |
| models/ladder/crossing-manifold.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/crossing-manifold.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/duct-transition.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/duct-transition.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/electronics-box.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/electronics-box.fcad | part | CompleteEditableIr |  |
| models/ladder/fish-jar.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 7, 8, 8 |
| models/ladder/fish-jar.fcad | jar | CaptureFailed (Empty) | 1, 2, 4, 6, 7, 8 |
| models/ladder/fish-jar.fcad | lid | CaptureFailed (Empty) | 3, 5, 6, 7, 8 |
| models/ladder/flanged-hub.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/flanged-hub.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/gear-pair.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/gear-pair.fcad | large | CaptureFailed (Empty) | 1, 2, 3, 5 |
| models/ladder/gear-pair.fcad | small | CaptureFailed (Empty) | 4, 6 |
| models/ladder/honeycomb-grille.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/honeycomb-grille.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/hose-adapter.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 |
| models/ladder/hose-adapter.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 |
| models/ladder/hose-elbow.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/hose-elbow.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/lattice-panel.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 3, 3, 3, 4, 5, 5, 6, 7 |
| models/ladder/lattice-panel.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 3, 3, 3, 4, 5, 5, 6, 7 |
| models/ladder/lidded-box.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/lidded-box.fcad | box | CaptureFailed (Empty) | 1, 3, 5 |
| models/ladder/lidded-box.fcad | lid | CaptureFailed (Empty) | 2, 4, 5 |
| models/ladder/lock-clamp.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 17, 17 |
| models/ladder/lock-clamp.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 15, 15, 15, 16, 16, 16, 16, 17, 17, 17, 17 |
| models/ladder/marble-track.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 30, 31, 31, 32, 32, 33, 34, 35, 36, 37, 38 |
| models/ladder/marble-track.fcad | lower | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 30, 31, 31, 32, 32, 35, 36, 38 |
| models/ladder/marble-track.fcad | pin | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | upper | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 30, 31, 31, 32, 32, 33, 34, 37 |
| models/ladder/meter-case.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6 |
| models/ladder/meter-case.fcad | case | CaptureFailed (Empty) | 1, 3, 4 |
| models/ladder/meter-case.fcad | lid | CaptureFailed (Empty) | 2, 3, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 6 |
| models/ladder/name-tag.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/name-tag.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/ladder/parts-tray.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/parts-tray.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/picture-vase.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14 |
| models/ladder/picture-vase.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14 |
| models/ladder/pin-hinge.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/pin-hinge.fcad | left | CaptureFailed (Empty) | 2, 4, 5, 6, 7 |
| models/ladder/pin-hinge.fcad | pin | PartialEditableIr | 4, 5, 6 |
| models/ladder/pin-hinge.fcad | right | CaptureFailed (Empty) | 1, 3, 4, 5, 6 |
| models/ladder/pipe-saddle.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/pipe-saddle.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/planetary-gearbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/ladder/planetary-gearbox.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 |
| models/ladder/printed-chain.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/printed-chain.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/printed-hinge.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/printed-hinge.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/pull-handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/pull-handle.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/ribbed-cover.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/ribbed-cover.fcad | part | CompleteEditableIr |  |
| models/ladder/rounded-corner.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/rounded-corner.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/scale-ring.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/scale-ring.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/ladder/scalloped-knob.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/scalloped-knob.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4 |
| models/ladder/scraper-handle.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/scraper-handle.fcad | handle | CaptureFailed (Empty) | 1, 2 |
| models/ladder/screw-jar.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/screw-jar.fcad | jar | CaptureFailed (Empty) | 1, 3, 5 |
| models/ladder/screw-jar.fcad | lid | CaptureFailed (Empty) | 2, 4, 5 |
| models/ladder/sensor-housing.fcad | (whole) | PartialEditableIr | 1, 2 |
| models/ladder/sensor-housing.fcad | housing | CaptureFailed (Empty) | 1, 2 |
| models/ladder/sensor-housing.fcad | plate | CompleteEditableIr |  |
| models/ladder/shelf-bracket.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/shelf-bracket.fcad | part | CompleteEditableIr |  |
| models/ladder/snap-cover.fcad | (whole) | PartialEditableIr | 1 |
| models/ladder/snap-cover.fcad | cover | PartialEditableIr | 1 |
| models/ladder/snap-cover.fcad | frame | PartialEditableIr | 1 |
| models/ladder/split-wrist-rest.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/ladder/split-wrist-rest.fcad | left | CaptureFailed (Empty) | 1, 2, 5 |
| models/ladder/split-wrist-rest.fcad | right | CaptureFailed (Empty) | 3, 4, 5 |
| models/ladder/spring-button.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| models/ladder/spring-button.fcad | base | CaptureFailed (Empty) | 1, 3, 6, 7, 8, 9 |
| models/ladder/spring-button.fcad | button | CaptureFailed (Empty) | 2, 5, 6, 7, 8, 9 |
| models/ladder/spring-button.fcad | housing | PartialEditableIr | 6, 7, 8, 9 |
| models/ladder/spring-button.fcad | spring | CaptureFailed (Empty) | 4, 6, 7, 8, 9, 10 |
| models/ladder/step-drive.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6, 7, 8 |
| models/ladder/step-drive.fcad | base | PartialEditableIr | 3, 4, 5, 6 |
| models/ladder/step-drive.fcad | cover | PartialEditableIr | 3, 4, 5, 6 |
| models/ladder/step-drive.fcad | crank | CaptureFailed (Empty) | 2, 3, 4, 5, 6, 8 |
| models/ladder/step-drive.fcad | wheel | CaptureFailed (Empty) | 1, 3, 4, 5, 6, 7 |
| models/ladder/t-grip.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/t-grip.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/tool-grip.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3 |
| models/ladder/tool-grip.fcad | grip | CaptureFailed (Empty) | 1, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3 |
| models/ladder/tube-holder.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21 |
| models/ladder/tube-holder.fcad | cap | CaptureFailed (Empty) | 1, 4, 5, 6, 7, 14, 20, 21 |
| models/ladder/tube-holder.fcad | holder | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11, 11, 12, 13, 15, 16, 17, 18, 19, 21 |
| models/ladder/twisted-impeller.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/twisted-impeller.fcad | part | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/ladder/vent-grille.fcad | (whole) | CompleteEditableIr |  |
| models/ladder/vent-grille.fcad | part | CompleteEditableIr |  |
| models/ladder/vented-shell.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/vented-shell.fcad | part | CaptureFailed (Empty) | 1, 2, 3 |
| models/ladder/wall-plate.fcad | (whole) | CaptureFailed (Empty) | 1, 2 |
| models/ladder/wall-plate.fcad | part | CaptureFailed (Empty) | 1, 2 |
| models/ladder/worm-box.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 14, 15, 15, 16, 17 |
| models/ladder/worm-box.fcad | bottom | CaptureFailed (Empty) | 1, 2, 5, 7, 14, 15, 16 |
| models/ladder/worm-box.fcad | top | CaptureFailed (Empty) | 1, 2, 6, 7, 14, 15, 17 |
| models/ladder/worm-box.fcad | wheel | CaptureFailed (Empty) | 4, 7, 11, 12, 13 |
| models/ladder/worm-box.fcad | worm | CaptureFailed (Empty) | 3, 7, 8, 9, 10 |
| models/measure.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 |
| models/measure.fcad | part | CaptureFailed (Empty) | 1, 3, 5, 6, 7, 8, 10, 12, 13 |
| models/nameplate.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 10 |
| models/nameplate.fcad | plate | CaptureFailed (Empty) | 8, 9, 10 |
| models/screw.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5 |
| models/screw.fcad | nut | CaptureFailed (Empty) | 2, 4, 5 |
| models/screw.fcad | screw | CaptureFailed (Empty) | 1, 3, 5 |
| models/sensorbox.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/sensorbox.fcad | box | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/starter.fcad | (whole) | PartialEditableIr | 1, 2, 3, 4, 5, 6 |
| models/starter.fcad | base | PartialEditableIr | 6 |
| models/starter.fcad | lid | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| models/tube-clamp.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7 |
| models/tube-clamp.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 5, 6 |
| models/tube-clamp.fcad | cap | CaptureFailed (Empty) | 4, 5, 7 |
| models/vase.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| models/vase.fcad | vase | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| site/demos/barrel-hinge/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 5, 6, 6 |
| site/demos/barrel-hinge/model.fcad | hinge | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 5, 6, 6 |
| site/demos/battery-tray/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| site/demos/battery-tray/model.fcad | tray | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| site/demos/cable-organizer/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| site/demos/cable-organizer/model.fcad | organizer | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| site/demos/drawer-organizer/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| site/demos/drawer-organizer/model.fcad | tray | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8 |
| site/demos/phone-stand/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6 |
| site/demos/phone-stand/model.fcad | arm | CaptureFailed (Empty) | 3, 4, 5, 6 |
| site/demos/phone-stand/model.fcad | base | CaptureFailed (Empty) | 1, 2, 5, 6 |
| site/demos/planetary-gearbox/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 9, 10, 11, 12, 13, 14, 15, 16, 16, 16, 17, 17, 17 |
| site/demos/planetary-gearbox/model.fcad | carrier | CaptureFailed (Empty) | 1, 2, 3, 4, 14, 15, 16, 16, 16, 17, 17, 17 |
| site/demos/planetary-gearbox/model.fcad | planet-a | CaptureFailed (Empty) | 1, 9, 10, 14, 15 |
| site/demos/planetary-gearbox/model.fcad | planet-b | CaptureFailed (Empty) | 1, 9, 11, 14, 15 |
| site/demos/planetary-gearbox/model.fcad | planet-c | CaptureFailed (Empty) | 1, 9, 12, 14, 15 |
| site/demos/planetary-gearbox/model.fcad | ring | CaptureFailed (Empty) | 1, 7, 8, 14, 15 |
| site/demos/planetary-gearbox/model.fcad | sun | CaptureFailed (Empty) | 1, 5, 6, 14, 15 |
| site/demos/plant-pot/model.fcad | (whole) | PartialEditableIr | 1, 2, 3 |
| site/demos/plant-pot/model.fcad | pot | PartialEditableIr | 1, 2, 3 |
| site/demos/plant-pot/model.fcad | tray | PartialEditableIr | 1, 2, 3 |
| site/demos/sensor-enclosure/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 |
| site/demos/sensor-enclosure/model.fcad | base | CaptureFailed (Empty) | 1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 8, 9, 10, 15 |
| site/demos/sensor-enclosure/model.fcad | lid | CaptureFailed (Empty) | 1, 11, 12, 13, 14, 15 |
| site/demos/spur-gears/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19 |
| site/demos/spur-gears/model.fcad | frame | CaptureFailed (Empty) | 1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 17, 18, 19 |
| site/demos/spur-gears/model.fcad | pinion | CaptureFailed (Empty) | 11, 12, 16, 17, 18, 19 |
| site/demos/spur-gears/model.fcad | wheel | CaptureFailed (Empty) | 1, 2, 10, 13, 14, 16, 17, 18, 19 |
| site/demos/wall-bracket/model.fcad | (whole) | CaptureFailed (Empty) | 1, 2, 3, 4 |
| site/demos/wall-bracket/model.fcad | bracket | CaptureFailed (Empty) | 1, 2, 3, 4 |

## Omissions by file

### `examples/bassinet.fcad`

```text
1  L26  features  unsupported  "part(\"basket\", basket()?, place: (0mm, 0mm, stand_height), plate: 1, spot: (0mm, 0mm),\n        // the ceilings of the two stars, which are 0.8 mm deep\n        most_reach: 0.9mm,\n        // the bed has no room for a brim, and supports would only fill the stars\n        supports: .Off, brim: .Off)"
2  L38  features  unsupported  "part(\"frame-left\", leg, print: back, place: stands.then(back), plate: 2, spot: (-9mm, apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
3  L40  features  unsupported  "part(\"frame-right\", leg, place: stands, plate: 2, spot: (9mm, -apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
4  L44  equations  unsupported  "(out * sin(tilt), -out * cos(tilt))"
5  L46  features  unsupported  "-across"
6  L46  features  unsupported  "down"
7  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
8  L47  requirements  unsupported  "rests_on(basket, left)"
9  L48  features  unsupported  "across"
10  L48  features  unsupported  "down"
11  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
12  L49  requirements  unsupported  "rests_on(basket, right)"
13  L72  sketches  unsupported  "body.cut_all(slots.flat().concat(stars))"
14  L82  features  unsupported  "inside_length / 2 + l.end - l.radius"
15  L82  features  unsupported  "rim_width / 2 - l.side - l.radius"
16  L83  features  unsupported  "-x"
17  L83  features  unsupported  "-y"
18  L83  features  unsupported  "x"
19  L83  features  unsupported  "y"
20  L95  features  unsupported  "Level(z: 0mm, end: 1mm, side: 19.8mm, radius: 18mm)"
21  L96  features  unsupported  "Level(z: 0.8mm, end: 1.8mm, side: 19mm, radius: 18.8mm)"
22  L97  features  unsupported  "Level(z: floor, end: 1.8mm, side: 18.4mm, radius: 19mm)"
23  L98  features  unsupported  "Level(z: 25mm, end: 1.8mm, side: 13.4mm, radius: 22mm)"
24  L99  features  unsupported  "Level(z: 33mm, end: 1.8mm, side: 5.6mm, radius: 25mm)"
25  L100  features  unsupported  "Level(z: 34mm, end: 1.8mm, side: 5.6mm, radius: 25mm)"
26  L101  features  unsupported  "Level(z: 35mm, end: 1.45mm, side: 6.2mm, radius: 25mm)"
27  L102  features  unsupported  "Level(z: 40mm, end: 1.8mm, side: 1.3mm, radius: 26mm)"
28  L103  features  unsupported  "Level(z: 41mm, end: 1.8mm, side: 0.7mm, radius: 26mm)"
29  L104  features  unsupported  "Level(z: 42.5mm, end: 1.8mm, side: 0.2mm, radius: 26mm)"
30  L105  features  unsupported  "Level(z: 44mm, end: 1.8mm, side: 0mm, radius: 26mm)"
31  L106  features  unsupported  "Level(z: 48mm, end: 1.8mm, side: 0mm, radius: 26mm)"
32  L107  features  unsupported  "Level(z: 50mm, end: 1.78mm, side: 0.34mm, radius: 25.8mm)"
33  L108  features  unsupported  "Level(z: 52mm, end: 1.68mm, side: 1.53mm, radius: 25.3mm)"
34  L109  features  unsupported  "Level(z: 53.2mm, end: 1.52mm, side: 3mm, radius: 25mm)"
35  L110  features  unsupported  "Level(z: 53.8mm, end: 1.28mm, side: 4.5mm, radius: 24.6mm)"
36  L111  features  unsupported  "Level(z: basket_height, end: 1mm, side: 6mm, radius: 24mm)"
37  L118  features  unsupported  "Level(z: floor, end: 0mm, side: 20.2mm, radius: 17.2mm)"
38  L119  features  unsupported  "Level(z: 25mm, end: 0mm, side: 15.2mm, radius: 20.2mm)"
39  L120  features  unsupported  "Level(z: 28mm, end: 0mm, side: 12.4mm, radius: 21mm)"
40  L121  features  unsupported  "Level(z: 33mm, end: 0mm, side: 12.4mm, radius: 21mm)"
41  L122  features  unsupported  "Level(z: 40mm, end: 0mm, side: 14mm, radius: 20.8mm)"
42  L123  features  unsupported  "Level(z: 48mm, end: 0mm, side: 14mm, radius: 20.8mm)"
43  L124  features  unsupported  "Level(z: 50mm, end: 0.02mm, side: 13.66mm, radius: 21mm)"
44  L125  features  unsupported  "Level(z: 52mm, end: 0.12mm, side: 12.47mm, radius: 21.5mm)"
45  L126  features  unsupported  "Level(z: 53.2mm, end: 0.28mm, side: 11mm, radius: 22mm)"
46  L127  features  unsupported  "Level(z: 53.8mm, end: 0.52mm, side: 9.5mm, radius: 22.5mm)"
47  L128  features  unsupported  "Level(z: basket_height, end: 0.8mm, side: 8mm, radius: 23mm)"
48  L130  features  unsupported  "Level(z: basket_height + 1mm, end: 0.8mm, side: 8mm, radius: 23mm)"
49  L139  sketches  unsupported  "joined.cut(stub(side, radius: 1.7mm, start: 6.6mm, depth: 2mm)?)"
```

### `examples/bracket.fcad`

```text
1  L25  sketches  unsupported  "bracket.chamfer(edges().at((reach, thick, width / 2)), size: bevel)"
2  L26  features  unsupported  "part(\"bracket\", bracket)"
```

### `examples/channel.fcad`

```text
1  L16  equations  unsupported  "tails"
2  L22  features  unsupported  "sector(inner: inner + wall, outer: outer - wall, from: floor, to: height)?"
3  L30  features  unsupported  "if tails {\n        .Dovetails(slide: -Z, width: 14mm, depth: 4mm, count: 2)\n    } else {\n        .Pins(diameter: 5mm, depth: 12mm, count: 2)\n    }"
4  L36  features  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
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
2  L52  features  unsupported  "part(\"base\", base()?)"
3  L54  features  unsupported  "part(\"rod\", rod_between()?)"
4  L55  features  unsupported  "part(\"slider\", slider()?)"
5  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
6  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
7  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
8  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
9  L75  sketches  unsupported  "block(from: (-behind, -half_depth, 0mm), to: (end, half_depth, plate))?\n        .join(upright(radius: post, x: 0mm, from: plate - overlap, to: plate + rail)?)?\n        .join_all(rails)"
10  L93  sketches  unsupported  "rounded_rectangle(width: rod + 2 * rod_end, height: 2 * rod_end, radius: rod_end)?\n        .extrude(rod_height)?\n        .moved((throw + rod / 2, 0mm, high))?\n        .cut_all(holes)"
11  L101  sketches  unsupported  "block(from: (far - half_slider, -slider_side, low), to: (far + half_slider, slider_side, low + disc_height))?\n        .join(upright(radius: pin, x: far, from: low + overlap, to: pin_top)?)"
```

### `examples/duct.fcad`

```text
1  L18  equations  unsupported  "fit"
2  L21  features  unsupported  "circle(radius: hose / 2 - printer.gap(fit))"
3  L23  features  unsupported  "rounded_rectangle(width: height, height: width, radius: height / 6)"
4  L27  equations  unsupported  "collar / path.length()"
5  L34  features  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
6  L34  sketches  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
7  L42  features  unsupported  "part(\"duct\", duct)"
8  L51  features  unsupported  "joined_wires([wire([start, low])?, wire_tangent_arc(from: low, leave: Z, to: high)?, wire([high, end])?])"
9  L51  features  unsupported  "wire([high, end])"
10  L51  features  unsupported  "wire([start, low])"
11  L51  features  unsupported  "wire_tangent_arc(from: low, leave: Z, to: high)"
```

### `examples/funnel.fcad`

```text
1  L21  sketches  unsupported  "loft([\n        section(mouth.drawing().cut(throat.drawing())?, on: GROUND),\n        section(ring, on: plane(at: (0mm, 0mm, slope), facing: Z)?),\n        section(ring, on: plane(at: (0mm, 0mm, slope + neck), facing: Z)?),\n    ])"
2  L26  features  unsupported  "part(\"funnel\", funnel)"
```

### `examples/handle.fcad`

```text
1  L20  features  unsupported  "Oval(up: 0, size: 0.8)"
2  L22  features  unsupported  "Oval(up: 0.28, size: 1)"
3  L22  features  unsupported  "Oval(up: 0.56, size: 0.84)"
4  L22  features  unsupported  "Oval(up: 0.82, size: 0.94)"
5  L22  features  unsupported  "foot"
6  L29  equations  unsupported  "foot.size * min(width, depth) - 2 * edge"
7  L30  requirements  unsupported  "tang + 2 * around <= least"
8  L34  features  unsupported  "oval.up * length"
9  L39  sketches  unsupported  "grip.chamfer(edges().beside(faces().facing(-Z)), size: edge)?\n        .drill(at: (0mm, 0mm, 0mm), way: Z, radius: tang / 2, depth: reach)"
10  L42  features  unsupported  "part(\"grip\", grip, most_reach: tang / 2)"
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
2  L9  equations  unsupported  "lettering"
3  L15  equations  unsupported  "font"
4  L23  features  unsupported  "font.draw(text, size, align: .Center)"
5  L23  features  unsupported  "font.draw(text, size, align: .Center)?.centered()"
6  L24  features  unsupported  "words.bounds()"
7  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )?.extrude(thick)"
8  L32  features  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
9  L32  sketches  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
10  L41  features  unsupported  "plate"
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
4  L37  features  unsupported  "rounded_rectangle(width: 8mm, height: 12mm, radius: 4mm, at: (0mm, height))?"
5  L38  sketches  unsupported  "box.punch(notch, on: FRONT.moved((0mm, -depth / 2, 0mm))?, depth: wall + more)"
6  L39  features  unsupported  "part(\"box\", box)"
7  L66  features  unsupported  "GROUND.moved((0mm, 0mm, -more))"
```

### `examples/starter.fcad`

```text
1  L12  equations  unsupported  "fit"
2  L22  equations  unsupported  "2 * (wall + printer.gap(fit))"
3  L24  features  unsupported  "block(width: width - inset, depth: depth - inset, height: lip + wall / 2, from: height - lip)?"
4  L25  sketches  unsupported  "block(width, depth, height: wall, from: height)?.join(tongue)"
5  L29  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
6  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `examples/vase.fcad`

```text
1  L31  features  unsupported  "faces()"
2  L31  features  unsupported  "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)"
3  L33  features  unsupported  "hollow.whole_skin_at(at: (0mm, -foot * width / 2, 0.001mm), up: Z)"
4  L34  features  unsupported  "hollow.engraved_texture(\n        height_map(picture())?,\n        on: side.skin,\n        span: .Around(1),\n        height: side.length - 2 * border,\n        relief,\n        cell,\n        // the edge of the picture leans out over the vase, so a deep one takes a longer way to run out\n        fade: 2 * relief,\n    )"
5  L35  features  unsupported  "height_map(picture())"
6  L44  features  unsupported  "part(\"vase\", lit.solid)"
7  L44  sketches  unsupported  "lit.solid"
8  L50  features  unsupported  "path(from: (0mm, 0mm))"
9  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))"
10  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))"
11  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))"
12  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))"
13  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))"
14  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()"
15  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()?\n        .revolve(around: Z, on: FRONT)"
```

### `models/bassinet.fcad`

```text
1  L26  features  unsupported  "part(\"basket\", basket()?, place: (0mm, 0mm, stand_height), plate: 1, spot: (0mm, 0mm),\n        // the ceilings of the two stars, which are 0.8 mm deep\n        most_reach: 0.9mm,\n        // the bed has no room for a brim, and supports would only fill the stars\n        supports: .Off, brim: .Off)"
2  L38  features  unsupported  "part(\"frame-left\", leg, print: back, place: stands.then(back), plate: 2, spot: (-9mm, apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
3  L40  features  unsupported  "part(\"frame-right\", leg, place: stands, plate: 2, spot: (9mm, -apart),\n        most_reach: 2.1mm, supports: .Off, brim: .Off)"
4  L44  equations  unsupported  "(out * sin(tilt), -out * cos(tilt))"
5  L46  features  unsupported  "-across"
6  L46  features  unsupported  "down"
7  L46  requirements  unsupported  "clearance(basket, left, gap: clearance, pulled: (-across, 0mm, down))"
8  L47  requirements  unsupported  "rests_on(basket, left)"
9  L48  features  unsupported  "across"
10  L48  features  unsupported  "down"
11  L48  requirements  unsupported  "clearance(basket, right, gap: clearance, pulled: (across, 0mm, down))"
12  L49  requirements  unsupported  "rests_on(basket, right)"
13  L72  sketches  unsupported  "body.cut_all(slots.flat().concat(stars))"
14  L82  features  unsupported  "inside_length / 2 + l.end - l.radius"
15  L82  features  unsupported  "rim_width / 2 - l.side - l.radius"
16  L83  features  unsupported  "-x"
17  L83  features  unsupported  "-y"
18  L83  features  unsupported  "x"
19  L83  features  unsupported  "y"
20  L95  features  unsupported  "Level(z: 0mm, end: 1mm, side: 19.8mm, radius: 18mm)"
21  L96  features  unsupported  "Level(z: 0.8mm, end: 1.8mm, side: 19mm, radius: 18.8mm)"
22  L97  features  unsupported  "Level(z: floor, end: 1.8mm, side: 18.4mm, radius: 19mm)"
23  L98  features  unsupported  "Level(z: 25mm, end: 1.8mm, side: 13.4mm, radius: 22mm)"
24  L99  features  unsupported  "Level(z: 33mm, end: 1.8mm, side: 5.6mm, radius: 25mm)"
25  L100  features  unsupported  "Level(z: 34mm, end: 1.8mm, side: 5.6mm, radius: 25mm)"
26  L101  features  unsupported  "Level(z: 35mm, end: 1.45mm, side: 6.2mm, radius: 25mm)"
27  L102  features  unsupported  "Level(z: 40mm, end: 1.8mm, side: 1.3mm, radius: 26mm)"
28  L103  features  unsupported  "Level(z: 41mm, end: 1.8mm, side: 0.7mm, radius: 26mm)"
29  L104  features  unsupported  "Level(z: 42.5mm, end: 1.8mm, side: 0.2mm, radius: 26mm)"
30  L105  features  unsupported  "Level(z: 44mm, end: 1.8mm, side: 0mm, radius: 26mm)"
31  L106  features  unsupported  "Level(z: 48mm, end: 1.8mm, side: 0mm, radius: 26mm)"
32  L107  features  unsupported  "Level(z: 50mm, end: 1.78mm, side: 0.34mm, radius: 25.8mm)"
33  L108  features  unsupported  "Level(z: 52mm, end: 1.68mm, side: 1.53mm, radius: 25.3mm)"
34  L109  features  unsupported  "Level(z: 53.2mm, end: 1.52mm, side: 3mm, radius: 25mm)"
35  L110  features  unsupported  "Level(z: 53.8mm, end: 1.28mm, side: 4.5mm, radius: 24.6mm)"
36  L111  features  unsupported  "Level(z: basket_height, end: 1mm, side: 6mm, radius: 24mm)"
37  L118  features  unsupported  "Level(z: floor, end: 0mm, side: 20.2mm, radius: 17.2mm)"
38  L119  features  unsupported  "Level(z: 25mm, end: 0mm, side: 15.2mm, radius: 20.2mm)"
39  L120  features  unsupported  "Level(z: 28mm, end: 0mm, side: 12.4mm, radius: 21mm)"
40  L121  features  unsupported  "Level(z: 33mm, end: 0mm, side: 12.4mm, radius: 21mm)"
41  L122  features  unsupported  "Level(z: 40mm, end: 0mm, side: 14mm, radius: 20.8mm)"
42  L123  features  unsupported  "Level(z: 48mm, end: 0mm, side: 14mm, radius: 20.8mm)"
43  L124  features  unsupported  "Level(z: 50mm, end: 0.02mm, side: 13.66mm, radius: 21mm)"
44  L125  features  unsupported  "Level(z: 52mm, end: 0.12mm, side: 12.47mm, radius: 21.5mm)"
45  L126  features  unsupported  "Level(z: 53.2mm, end: 0.28mm, side: 11mm, radius: 22mm)"
46  L127  features  unsupported  "Level(z: 53.8mm, end: 0.52mm, side: 9.5mm, radius: 22.5mm)"
47  L128  features  unsupported  "Level(z: basket_height, end: 0.8mm, side: 8mm, radius: 23mm)"
48  L130  features  unsupported  "Level(z: basket_height + 1mm, end: 0.8mm, side: 8mm, radius: 23mm)"
49  L139  sketches  unsupported  "joined.cut(stub(side, radius: 1.7mm, start: 6.6mm, depth: 2mm)?)"
```

### `models/benchmarks/filter-wheel.fcad`

```text
1  L24  requirements  unsupported  "part(\"base\", plate.cut(window)?.cut(bearing)?.cut(socket)?, least_width: 2mm, most_overhang: 1mm2)"
2  L25  features  unsupported  "reference(\"index-pin\", cylinder(radius: 2.2mm, height: 16mm, at: (index_x, 0mm, 2mm))?)"
3  L25  sketches  unsupported  "reference(\"index-pin\", cylinder(radius: 2.2mm, height: 16mm, at: (index_x, 0mm, 2mm))?)"
4  L38  requirements  unsupported  "part(\"wheel\", disc.cut(opening)?, least_width: 1.6mm, most_overhang: 1mm2)"
5  L42  features  unsupported  "reference(\"filter-{i}\", cylinder(radius: 10mm, height: pocket, at: (x, y, top - pocket))?)"
6  L42  sketches  unsupported  "reference(\"filter-{i}\", cylinder(radius: 10mm, height: pocket, at: (x, y, top - pocket))?)"
7  L44  requirements  unsupported  "filter.seats(wheel)"
8  L46  features  unsupported  "reference(\"light\", cylinder(radius: 6.8mm, height: top - pocket, at: (track, 0mm, 0mm))?)"
9  L46  sketches  unsupported  "reference(\"light\", cylinder(radius: 6.8mm, height: top - pocket, at: (track, 0mm, 0mm))?)"
10  L51  requirements  unsupported  "clearance(wheel, pin, gap: 0.8mm, pulled: (x - index_x, y, 0mm))"
11  L55  requirements  unsupported  "clearance(wheel, light, gap: 1.2mm, pulled: (x - track, y, 0mm))"
12  L60  features  unsupported  "reference(\"shaft\", spindle(gap: 0mm, height: shaft_end)?.cut(tap)?)"
13  L60  sketches  unsupported  "reference(\"shaft\", spindle(gap: 0mm, height: shaft_end)?.cut(tap)?)"
14  L62  requirements  unsupported  "part(\"collar\", ring.moved((0mm, 0mm, shaft_end))?, least_width: 2mm, most_overhang: 1mm2)"
15  L65  features  unsupported  "reference(\"end-bolt\", end_screw.solid()?.moved(end_screw.place(at: end_seat, into: -Z)?)?)"
16  L65  sketches  unsupported  "reference(\"end-bolt\", end_screw.solid()?.moved(end_screw.place(at: end_seat, into: -Z)?)?)"
17  L79  requirements  unsupported  "clearance(base, wheel, gap: running)"
18  L80  requirements  unsupported  "clearance(wheel, shaft, gap: drive_gap)"
19  L81  requirements  unsupported  "clearance(wheel, collar, gap: 0.35mm)"
20  L82  requirements  unsupported  "shaft.seats(collar)"
21  L83  requirements  unsupported  "bolt.seats(collar)"
22  L84  requirements  unsupported  "shaft.press(bolt, overlap: 0.25mm)"
23  L85  requirements  unsupported  "clearance(base, light, gap: 0.2mm)"
24  L86  requirements  unsupported  "light.seats(filters[0])"
25  L87  requirements  unsupported  "pin.seats(base)"
26  L88  requirements  unsupported  "clearance(base, pin, gap: 0.2mm, pulled: Z * 0.5mm)"
27  L91  requirements  unsupported  "indexing.keeps_clear(0.25mm)"
28  L92  requirements  unsupported  "pin.slides_free(Z)"
29  L94  requirements  unsupported  "check_fastener(end_screw, at: end_seat, into: -Z, under: collar, last: shaft, medium: .Metal, wall: 1.5mm, without: [bolt])"
30  L95  requirements  unsupported  "wheel.stops_at(2deg, around: Z, together_with: filters, without: [shaft, light])"
31  L96  requirements  unsupported  "wheel.stops_at(12deg, around: Z, together_with: filters, without: [pin, light])"
32  L97  requirements  unsupported  "wheel.stops_at(0.5mm, along: Z, together_with: filters, without: [pin, light])"
```

### `models/benchmarks/geared-drive-housing.fcad`

```text
1  L18  features  unsupported  "driver.mesh(driven)"
2  L19  requirements  unsupported  "mesh.contact >= 1.2"
3  L19  requirements  unsupported  "mesh.gap >= 0.15mm"
4  L20  equations  unsupported  "mesh.center_distance"
5  L22  sketches  unsupported  "driver.solid().moved((0mm, 0mm, lift))?.cut(bore)"
6  L24  features  unsupported  "center + throw"
7  L25  sketches  unsupported  "wheel.join(pin)"
8  L26  requirements  unsupported  "every_tooth_drives(pinion: small, output: rotor, center)?"
9  L27  features  unsupported  "part(\"pinion\", small, least_width: 0.5mm, most_overhang: 1mm2)"
10  L28  features  unsupported  "part(\"output\", rotor, least_width: 0.5mm, most_overhang: 1mm2)"
11  L30  features  unsupported  "tray(center)?"
12  L30  sketches  unsupported  "tray(center)"
13  L32  features  unsupported  "center"
14  L32  features  unsupported  "cylinder(radius: 2.9mm, height: lift - floor + 6mm, at: (center, 0mm, floor - 1mm))"
15  L33  requirements  unsupported  "shell.common(journal)?.volume() >= journal.volume() - 0.01mm3"
16  L35  requirements  unsupported  "for y in [-25.5mm, 25.5mm] {\n        let ledge = box(width: 2 * throw + 16mm, depth: 1.4mm, height: rail - floor - 1mm, center: (center, y, (floor + rail - 3mm) / 2))?\n        ensure(shell.common(ledge)?.volume() >= ledge.volume() - 0.01mm3, \"both ends of the shuttle need a ledge for the full stroke\")?\n    }"
17  L39  features  unsupported  "part(\"housing\", shell, least_width: 1.6mm, most_overhang: 1mm2)"
18  L40  features  unsupported  "part(\"cover\", cover(center)?, print: turn(180deg, around: X), least_width: 1.6mm, most_overhang: 1mm2)"
19  L40  sketches  unsupported  "cover(center)"
20  L41  features  unsupported  "yoke(center + throw)?"
21  L41  sketches  unsupported  "yoke(center + throw)"
22  L42  requirements  unsupported  "rotor.bounds().high().z - bar.bounds().low().z >= 3mm"
23  L43  features  unsupported  "part(\"shuttle\", bar, least_width: 2mm, most_overhang: 1mm2)"
24  L46  features  unsupported  "reference(\"motor\", drive_motor()?)"
25  L46  sketches  unsupported  "reference(\"motor\", drive_motor()?)"
26  L50  features  unsupported  "reference(\"bolt-{i}\", bolt.solid()?.moved(bolt.place(at: bolt_seats[i], into: -Z)?)?)"
27  L50  sketches  unsupported  "reference(\"bolt-{i}\", bolt.solid()?.moved(bolt.place(at: bolt_seats[i], into: -Z)?)?)"
28  L52  requirements  unsupported  "screw.seats(base)"
29  L53  requirements  unsupported  "motor.press(screw, overlap: 0.25mm)"
30  L59  features  unsupported  "reference(\"cover-bolt-{i}\", cover_screw.solid()?.moved(cover_screw.place(at: corners[i], into: -Z)?)?)"
31  L59  sketches  unsupported  "reference(\"cover-bolt-{i}\", cover_screw.solid()?.moved(cover_screw.place(at: corners[i], into: -Z)?)?)"
32  L61  requirements  unsupported  "screw.seats(cover)"
33  L62  requirements  unsupported  "base.press(screw, overlap: 0.2mm)"
34  L64  features  unsupported  "cover_screws[i]"
35  L64  requirements  unsupported  "check_fastener(cover_screw, at: corners[i], into: -Z, under: cover, last: base, medium: .Plastic, without: [cover_screws[i]])"
36  L68  features  unsupported  "screws[i]"
37  L68  requirements  unsupported  "check_fastener(bolt, at: bolt_seats[i], into: -Z, under: base, last: motor, medium: .Metal, thread: 3mm, without: [screws[i], pinion, output, slide, cover])"
38  L73  features  unsupported  "center"
39  L85  requirements  unsupported  "cover.rests_on(base)"
40  L86  requirements  unsupported  "motor.seats(base)"
41  L87  requirements  unsupported  "clearance(motor, pinion, gap: shaft_gap)"
42  L88  requirements  unsupported  "clearance(cover, pinion, gap: 0.5mm)"
43  L89  requirements  unsupported  "clearance(base, pinion, gap: 0.5mm)"
44  L90  requirements  unsupported  "clearance(base, output, gap: 0.3mm)"
45  L91  requirements  unsupported  "clearance(pinion, output, gap: mesh.gap, within: 0.04mm)"
46  L92  requirements  unsupported  "clearance(output, slide, gap: 0.3mm)"
47  L93  requirements  unsupported  "clearance(cover, slide, gap: 0.4mm)"
48  L94  requirements  unsupported  "clearance(base, slide, gap: 0.4mm)"
49  L97  requirements  unsupported  "gears.keeps_clear(0.2mm)"
50  L99  requirements  unsupported  "part_play(pinion, around: Z, locked: 5deg, without: [output])"
51  L100  requirements  unsupported  "part_play(pinion, along: Z, locked: 0.55mm)"
52  L101  requirements  unsupported  "stroke.keeps_clear(0.3mm)"
53  L102  requirements  unsupported  "pin_travel.keeps_clear(0.28mm)"
54  L103  requirements  unsupported  "slide.stops_at(0.5mm, along: -X)"
55  L104  requirements  unsupported  "slide.stops_at(0.45mm, along: -Z, without: [output])"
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
14  L31  features  unsupported  "polygon([(2mm, 2mm), (length - 3mm, 2mm), (length - 3mm, stock), (stock, axis_height + 16mm), (2mm, axis_height + 16mm)])"
15  L31  features  unsupported  "polygon([(2mm, 2mm), (length - 3mm, 2mm), (length - 3mm, stock), (stock, axis_height + 16mm), (2mm, axis_height + 16mm)])?\n            .extrude(web, on: FRONT.moved((0mm, y, 0mm))?)"
16  L32  features  unsupported  "FRONT.moved((0mm, y, 0mm))"
17  L34  features  unsupported  "angle.join_all(braces)"
18  L34  features  unsupported  "angle.join_all(braces)?.cut(through_face(y: 0mm, z: axis_height, radius: 11.3mm)?)"
19  L35  features  unsupported  "for side in [-1, 1] with frame = frame {\n        let bolts = for z in [axis_height - 15.5mm, axis_height + 15.5mm] {\n            through_face(y: side * 15.5mm, z, radius: printer.hole(3.4mm) / 2)?\n        }\n        let feet = for x in [front, length - 9mm] {\n            cylinder(radius: printer.hole(5.5mm) / 2, height: stock + 2mm, at: (x, side * base_row, -1mm))?\n        }\n        frame.cut_all(bolts)?.cut_all(feet)?\n    }"
20  L45  features  unsupported  "polygon([(0mm, 0mm), (length, 0mm), (length, 6mm), (6mm, 6mm), (6mm, axis_height + 22mm), (0mm, axis_height + 22mm)])"
21  L45  features  unsupported  "polygon([(0mm, 0mm), (length, 0mm), (length, 6mm), (6mm, 6mm), (6mm, axis_height + 22mm), (0mm, axis_height + 22mm)])?\n        .extrude(3mm, on: FRONT.moved((0mm, 24mm, 0mm))?)"
22  L46  features  unsupported  "FRONT.moved((0mm, 24mm, 0mm))"
23  L47  requirements  unsupported  "frame.common(legs)?.volume() >= legs.volume() - 0.01mm3"
24  L50  features  unsupported  "polygon([(0mm, 0mm), (length - 3mm, 0mm), (length - 3mm, 6mm), (6mm, axis_height + 16mm), (0mm, axis_height + 16mm)])"
25  L51  requirements  unsupported  "for y in [half_span, 5mm - half_span] {\n        let required = section.extrude(5mm, on: FRONT.moved((0mm, y, 0mm))?)?\n        ensure(frame.common(required)?.volume() >= required.volume() - 0.01mm3, \"both sides need a full 5 mm gusset\")?\n    }"
26  L60  features  unsupported  "for (x, y) in nema.screw_places() { (stock, y, axis_height - x) }"
27  L62  features  unsupported  "reference(\"bolt-{i}\", screw.solid()?.moved(screw.place(at: seats[i], into: -X)?)?)"
28  L62  features  unsupported  "screw.place(at: seats[i], into: -X)"
29  L62  features  unsupported  "screw.solid()"
30  L62  features  unsupported  "screw.solid()?.moved(screw.place(at: seats[i], into: -X)?)"
31  L64  features  unsupported  "bolt.seats(mount)"
32  L65  features  unsupported  "motor.press(bolt, overlap: 0.25mm)"
33  L67  features  unsupported  "screws[i]"
34  L67  requirements  unsupported  "check_fastener(screw, at: seats[i], into: -X, under: mount, last: motor, medium: .Metal, thread: 3mm, without: [screws[i]])"
35  L70  features  unsupported  "screw(.HexBolt, .M5, 16mm)"
36  L72  features  unsupported  "for i in 0..4 {\n        let (x, y) = places[i]\n        reference(\"foot-bolt-{i}\", foot_bolt.solid()?.moved(foot_bolt.place(at: (x, y, stock), into: -Z)?)?)?\n    }"
37  L76  features  unsupported  "for bolt in feet { bolt.seats(mount)? }"
38  L77  features  unsupported  "for bolt in feet { clearance(mount, bolt, gap: (printer.hole(5.5mm) - 5mm) / 2, pulled: Z * 1mm)? }"
39  L78  features  unsupported  "design(\n        parts: [mount, motor].concat(screws).concat(feet),\n        fits: [motor.seats(mount)?, clearance(mount, motor, gap: 0.3mm, pulled: -X * 1mm)?].concat(heads).concat(threads).concat(foot_heads).concat(foot_room),\n        requirements: [mass_at_most(mount, 85g, density: 1.24g/cm3)?].concat(fastened),\n    )"
40  L80  requirements  unsupported  "[motor.seats(mount)?, clearance(mount, motor, gap: 0.3mm, pulled: -X * 1mm)?].concat(heads).concat(threads).concat(foot_heads).concat(foot_room)"
41  L81  requirements  unsupported  "mass_at_most(mount, 85g, density: 1.24g/cm3)"
42  L93  features  unsupported  "cylinder_along(radius, from: (-1mm, y, z), to: (stock + 1mm, y, z))"
```

### `models/benchmarks/screw-lid-bin.fcad`

```text
1  L20  sketches  unsupported  "barrel.join(mouth)?.cut(cavity)?.join(lead(neck, false)?)"
2  L30  sketches  unsupported  "blank.cut(recess)?.join(inside)?.join_all(ribs)"
3  L31  features  unsupported  "part(\"bin\", body, least_width: 1.6mm, most_overhang: 1mm2)"
4  L32  features  unsupported  "part(\"lid\", cap, print: turn(180deg, around: X), least_width: 1.6mm, most_overhang: 1mm2)"
5  L40  requirements  unsupported  "clearance(bin, lid, gap: play, pulled: Z * play, within: 0.03mm)"
6  L40  requirements  unsupported  "lid.rests_on(bin)"
7  L41  requirements  unsupported  "lid.stops_at(1.2mm, along: Z)"
8  L41  requirements  unsupported  "opening.keeps_clear(0mm)"
```

### `models/bracket.fcad`

```text
1  L25  sketches  unsupported  "bracket.chamfer(edges().at((reach, thick, width / 2)), size: bevel)"
2  L26  features  unsupported  "part(\"bracket\", bracket)"
```

### `models/calibration.fcad`

```text
1  L32  features  unsupported  "part(\"gauge\", gauge()?, least_width: 0mm)"
2  L32  sketches  unsupported  "gauge()"
3  L36  features  unsupported  "part(\"foot-{5 * i}\", foot(i)?, least_width: 0mm)"
4  L36  sketches  unsupported  "part(\"foot-{5 * i}\", foot(i)?, least_width: 0mm)"
5  L44  features  unsupported  "rectangle(width: side, height: side, at: slot_at(i))"
6  L47  features  unsupported  "circle(radius: (rod + hundredths(5 * i)) / 2, at: hole_at(i))"
7  L64  features  unsupported  "(1.5 - i.div(columns)) * row"
8  L83  features  unsupported  "(from + to) / 2"
9  L83  features  unsupported  "box(width: side, depth: side, height: to - from, center: (x, behind, (from + to) / 2))"
```

### `models/channel.fcad`

```text
1  L16  equations  unsupported  "tails"
2  L22  features  unsupported  "sector(inner: inner + wall, outer: outer - wall, from: floor, to: height)?"
3  L30  features  unsupported  "if tails {\n        .Dovetails(slide: -Z, width: 14mm, depth: 4mm, count: 2)\n    } else {\n        .Pins(diameter: 5mm, depth: 12mm, count: 2)\n    }"
4  L36  features  unsupported  "printer.pieces_for(outer * turn.radians(), joint)"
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
2  L52  features  unsupported  "part(\"base\", base()?)"
3  L54  features  unsupported  "part(\"rod\", rod_between()?)"
4  L55  features  unsupported  "part(\"slider\", slider()?)"
5  L61  requirements  unsupported  "clearance(base, disc, gap: around_pins)"
6  L62  requirements  unsupported  "clearance(disc, rod, gap: around_pins)"
7  L63  requirements  unsupported  "clearance(rod, slider, gap: around_pins)"
8  L64  requirements  unsupported  "clearance(base, slider, gap: min(play, rail_from - slider_side))"
9  L75  sketches  unsupported  "block(from: (-behind, -half_depth, 0mm), to: (end, half_depth, plate))?\n        .join(upright(radius: post, x: 0mm, from: plate - overlap, to: plate + rail)?)?\n        .join_all(rails)"
10  L93  sketches  unsupported  "rounded_rectangle(width: rod + 2 * rod_end, height: 2 * rod_end, radius: rod_end)?\n        .extrude(rod_height)?\n        .moved((throw + rod / 2, 0mm, high))?\n        .cut_all(holes)"
11  L101  sketches  unsupported  "block(from: (far - half_slider, -slider_side, low), to: (far + half_slider, slider_side, low + disc_height))?\n        .join(upright(radius: pin, x: far, from: low + overlap, to: pin_top)?)"
```

### `models/duct.fcad`

```text
1  L18  equations  unsupported  "fit"
2  L21  features  unsupported  "circle(radius: hose / 2 - printer.gap(fit))"
3  L23  features  unsupported  "rounded_rectangle(width: height, height: width, radius: height / 6)"
4  L27  equations  unsupported  "collar / path.length()"
5  L34  features  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
6  L34  sketches  unsupported  "match sweep_between(outlines, path, change: .Eased, up: Y, wall: .Inside(wall)) {\n        Ok(duct) => duct\n        Err(fault) => match fault.code {\n            .BendTooTight => return Err(fault(\"a duct this thick needs a larger bend: {fault.reason}\"))\n            .NoWallRoom => return Err(fault(\"the duct changes its shape too fast for an even wall. A larger bend or turn makes the way longer, and so does a mouth closer to the size of the hose\"))\n            _ => return Err(fault)\n        }\n    }"
7  L42  features  unsupported  "part(\"duct\", duct)"
8  L51  features  unsupported  "joined_wires([wire([start, low])?, wire_tangent_arc(from: low, leave: Z, to: high)?, wire([high, end])?])"
9  L51  features  unsupported  "wire([high, end])"
10  L51  features  unsupported  "wire([start, low])"
11  L51  features  unsupported  "wire_tangent_arc(from: low, leave: Z, to: high)"
```

### `models/funnel.fcad`

```text
1  L21  sketches  unsupported  "loft([\n        section(mouth.drawing().cut(throat.drawing())?, on: GROUND),\n        section(ring, on: plane(at: (0mm, 0mm, slope), facing: Z)?),\n        section(ring, on: plane(at: (0mm, 0mm, slope + neck), facing: Z)?),\n    ])"
2  L26  features  unsupported  "part(\"funnel\", funnel)"
```

### `models/handle.fcad`

```text
1  L20  features  unsupported  "Oval(up: 0, size: 0.8)"
2  L22  features  unsupported  "Oval(up: 0.28, size: 1)"
3  L22  features  unsupported  "Oval(up: 0.56, size: 0.84)"
4  L22  features  unsupported  "Oval(up: 0.82, size: 0.94)"
5  L22  features  unsupported  "foot"
6  L29  equations  unsupported  "foot.size * min(width, depth) - 2 * edge"
7  L30  requirements  unsupported  "tang + 2 * around <= least"
8  L34  features  unsupported  "oval.up * length"
9  L39  sketches  unsupported  "grip.chamfer(edges().beside(faces().facing(-Z)), size: edge)?\n        .drill(at: (0mm, 0mm, 0mm), way: Z, radius: tang / 2, depth: reach)"
10  L42  features  unsupported  "part(\"grip\", grip, most_reach: tang / 2)"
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
1  L15  sketches  unsupported  "base.cut(sphere(radius: 10.2mm, center: middle)?)?.cut_all(holes)"
2  L17  sketches  unsupported  "sphere(radius: 10mm, center: middle)?.join(cylinder(radius: 4mm, height: stem, at: middle)?)"
3  L31  sketches  unsupported  "ring.join(ridge(bore, inward: true)?.moved(turn(180deg, around: Z))?)"
4  L33  features  unsupported  "part(\"base\", base)"
5  L34  features  unsupported  "part(\"ball\", ball, print: turn(180deg, around: X), supports: .Everywhere)"
6  L35  features  unsupported  "part(\"ring\", ring, print: turn(180deg, around: X))"
7  L38  requirements  unsupported  "clearance(ball, ring, gap: 0.3mm)"
8  L38  requirements  unsupported  "clearance(base, ball, gap: 0.2mm)"
9  L38  requirements  unsupported  "clearance(base, ring, gap: 0.29mm)"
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
1  L4  equations  unsupported  "blades"
2  L27  sketches  unsupported  "box.join(pipe()?)?.cut_all(holes.concat(motor).concat([shaft]))"
3  L29  features  unsupported  "part(\"housing\", housing, supports: .Everywhere)"
4  L30  features  unsupported  "part(\"cover\", cover(shape.cut(beyond(out - 0.2mm)?)?, screws: screws)?)"
5  L30  features  unsupported  "shape.cut(beyond(out - 0.2mm)?)"
6  L30  sketches  unsupported  "cover(shape.cut(beyond(out - 0.2mm)?)?, screws: screws)"
7  L31  features  unsupported  "part(\"wheel\", wheel()?)"
8  L31  sketches  unsupported  "wheel()"
9  L34  requirements  unsupported  "clearance(wheel, cover, gap: 2mm)"
10  L34  requirements  unsupported  "clearance(wheel, housing, gap: 1mm)"
11  L34  requirements  unsupported  "rests_on(cover, housing)"
12  L49  features  unsupported  "rectangle(width: 200mm, height: 100mm, at: (0mm, y + 50mm))"
13  L50  features  unsupported  "plane(at: (0mm, 0mm, z), facing: Z)"
14  L61  features  unsupported  "circle(radius: half)"
15  L63  features  unsupported  "polygon([(-half, 0mm), (half, 0mm), (0mm, 25mm)])"
16  L64  features  unsupported  "plane(at: (34mm, out, 13.4mm - half), facing: Z)"
17  L64  features  unsupported  "side.extrude(wide, on: plane(at: (34mm, out, 13.4mm - half), facing: Z)?)"
18  L65  features  unsupported  "upright.moved(turn(90deg, around: axis(through: (34mm, out, 13.4mm), along: Y)))"
19  L66  features  unsupported  "end.on(across(out + 25mm)?)"
20  L66  features  unsupported  "loft([end.on(across(out + 25mm)?)], end: .Point((34mm + x, out, 13.4mm + z)))"
21  L66  features  unsupported  "loft([end.on(across(out + 25mm)?)], end: .Point((34mm + x, out, 13.4mm + z)))?.filled()"
22  L67  features  unsupported  "end.extrude(20mm + more, on: across(out + 25mm)?)"
23  L68  features  unsupported  "upright.join(level)"
24  L68  features  unsupported  "upright.join(level)?.join_all(corners)"
25  L68  features  unsupported  "upright.join(level)?.join_all(corners)?.join(behind)"
26  L71  features  unsupported  "plane(at: (34mm, y, 13.4mm), facing: Y)"
27  L74  features  unsupported  "cylinder(radius: 1.7mm, height: 5mm, at: (x, y, top - 1mm))"
28  L75  features  unsupported  "cylinder(radius: 19mm, height: 5mm, at: (0mm, 0mm, top - 1mm))"
29  L75  features  unsupported  "shape.extrude(wall, on: level(top)?)"
30  L75  features  unsupported  "shape.extrude(wall, on: level(top)?)?.cut(cylinder(radius: 19mm, height: 5mm, at: (0mm, 0mm, top - 1mm))?)"
31  L90  features  unsupported  "circle(radius: 19.2mm, at: (24mm, 0mm))"
32  L90  features  unsupported  "circle(radius: 20.8mm, at: (24mm, 0mm))"
33  L90  features  unsupported  "circle(radius: 20.8mm, at: (24mm, 0mm))?.cut(circle(radius: 19.2mm, at: (24mm, 0mm))?)"
34  L91  features  unsupported  "circle(radius: 12mm)"
35  L91  features  unsupported  "circle(radius: 30mm)"
36  L91  features  unsupported  "circle(radius: 30mm)?.cut(circle(radius: 12mm)?)"
37  L91  features  unsupported  "circle(radius: 30mm)?.cut(circle(radius: 12mm)?)?.cut(rectangle(width: 100mm, height: 50mm, at: (0mm, -25mm))?)"
38  L91  features  unsupported  "rectangle(width: 100mm, height: 50mm, at: (0mm, -25mm))"
39  L92  features  unsupported  "ring.common(reach)"
40  L92  features  unsupported  "ring.common(reach)?.extrude(18mm, on: level(4.4mm)?)"
```

### `models/ladder/crank-slider.fcad`

```text
1  L14  sketches  unsupported  "join_all([plate, post, rail, rail.moved(mirror(through: FRONT))?])"
2  L20  sketches  unsupported  "arm.cut(circle(radius: 3.2mm)?)?.cut(circle(radius: 3.2mm, at: (rod_length, 0mm))?)?\n        .extrude(5mm, on: GROUND.moved((throw, 0mm, 11.8mm))?)"
3  L24  features  unsupported  "part(\"base\", base)"
4  L26  features  unsupported  "part(\"rod\", rod)"
5  L31  requirements  unsupported  "clearance(base, crank, gap: 0.2mm)"
6  L32  requirements  unsupported  "clearance(crank, rod, gap: 0.2mm)"
7  L33  requirements  unsupported  "clearance(rod, slider, gap: 0.2mm)"
8  L34  requirements  unsupported  "clearance(base, slider, gap: 0.3mm)"
```

### `models/ladder/crossing-manifold.fcad`

```text
1  L17  features  unsupported  "part(\"part\", block.cut_all(first.concat(second).concat(back))?)"
2  L17  sketches  unsupported  "block.cut_all(first.concat(second).concat(back))"
```

### `models/ladder/duct-transition.fcad`

```text
1  L9  sketches  unsupported  "way(less: 0mm, more: 0mm)?.cut(way(less: wall, more: 1mm)?)"
2  L10  features  unsupported  "part(\"part\", duct)"
```

### `models/ladder/fish-jar.fcad`

```text
1  L4  equations  unsupported  "drawing"
2  L38  sketches  unsupported  "jar.cut(inside)?.join_all(ridges(22mm, low: 75.6mm, inward: false)?)"
3  L45  sketches  unsupported  "lid.join_all(ridges(23.5mm, low: 73.6mm, inward: true)?)"
4  L47  features  unsupported  "part(\"jar\", jar)"
5  L48  features  unsupported  "part(\"lid\", lid, supports: .Everywhere)"
6  L49  requirements  unsupported  "clearance(jar, lid, gap: 0.2mm)"
7  L54  features  unsupported  "thread_ridge(radius: wall, pitch: 8mm, height: 8mm, depth: 1.2mm, half_width: 1.6mm, crest: 0.4mm, inward: inward)"
8  L54  features  unsupported  "thread_ridge(radius: wall, pitch: 8mm, height: 8mm, depth: 1.2mm, half_width: 1.6mm, crest: 0.4mm, inward: inward)?.moved((0mm, 0mm, low))"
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
7  L13  features  unsupported  "first + 4mm"
8  L13  features  unsupported  "second"
9  L14  features  unsupported  "first + 4mm"
10  L14  features  unsupported  "first + 9mm"
11  L14  features  unsupported  "top"
12  L15  features  unsupported  "[(7.5mm, 0mm)].concat(below.flat()).concat(collar).concat(above.flat()).concat(bore)"
13  L16  features  unsupported  "part(\"part\", polygon(corners)?.revolve(around: Z, on: FRONT)?)"
14  L16  sketches  unsupported  "polygon(corners)?.revolve(around: Z, on: FRONT)"
```

### `models/ladder/hose-elbow.fcad`

```text
1  L28  features  unsupported  "part(\"part\", pipe.join(neck)?.join(flange.cut(seal)?)?, print: turn(90deg, around: Y), supports: .Everywhere)"
2  L28  sketches  unsupported  "pipe.join(neck)?.join(flange.cut(seal)?)"
```

### `models/ladder/lattice-panel.fcad`

```text
1  L4  equations  unsupported  "cells"
2  L11  equations  unsupported  "cell * cells"
3  L12  features  unsupported  "wide / 2"
4  L13  features  unsupported  "for i in 0..cells {\n        for j in 0..cells {\n            for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {\n                let low = (cell * (i + a), cell * (j + b), skin)\n                let up = (cell * (i + 1 - a), cell * (j + 1 - b), high - skin)\n                bar(from: low, to: up, radius: 1.2mm)\n            }\n        }.flat()\n    }.flat()"
5  L22  features  unsupported  "wide / 2"
6  L24  features  unsupported  "part(\"part\", core.join(join_all(skins)?)?)"
7  L24  sketches  unsupported  "core.join(join_all(skins)?)"
```

### `models/ladder/lidded-box.fcad`

```text
1  L9  sketches  unsupported  "between(outside, low: 0mm, high: height)?.cut(room)"
2  L14  sketches  unsupported  "plate.join(between(rim, low: height - 6mm, high: height + 1mm)?)?.cut(hollow)"
3  L15  features  unsupported  "part(\"box\", base)"
4  L16  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
5  L17  requirements  unsupported  "clearance(base, lid, gap: 0.2mm, pulled: (0mm, 0mm, 1mm))"
```

### `models/ladder/lock-clamp.fcad`

```text
1  L23  features  unsupported  "strip(from: arm_on_base, to: polar(50mm, 156deg), width: 10mm)?"
2  L24  features  unsupported  "jaw.join(strip(from: arm_on_base, to: link_on_arm, width: 8mm)?)"
3  L24  features  unsupported  "socketed(jaw.join(strip(from: arm_on_base, to: link_on_arm, width: 8mm)?)?, [\n        Socket(at: arm_on_base, from: 220deg, to: 295deg),\n        Socket(at: link_on_arm, from: 288deg, to: 385deg),\n    ])?"
4  L25  features  unsupported  "Socket(at: arm_on_base, from: 220deg, to: 295deg)"
5  L26  features  unsupported  "Socket(at: link_on_arm, from: 288deg, to: 385deg)"
6  L28  features  unsupported  "strip(from: lever_on_base, to: (lever_on_base.x + handle, 0mm), width: 10mm)?"
7  L29  features  unsupported  "grip.join(strip(from: link_on_lever, to: lever_on_base, width: 8mm)?)"
8  L29  features  unsupported  "socketed(grip.join(strip(from: link_on_lever, to: lever_on_base, width: 8mm)?)?, [\n        Socket(at: link_on_lever, from: 87deg, to: 205deg),\n        Socket(at: lever_on_base, from: 200deg, to: 295deg),\n    ])?"
9  L30  features  unsupported  "Socket(at: link_on_lever, from: 87deg, to: 205deg)"
10  L31  features  unsupported  "Socket(at: lever_on_base, from: 200deg, to: 295deg)"
11  L33  features  unsupported  "arm"
12  L33  features  unsupported  "lever"
13  L33  features  unsupported  "part(\"part\", join_all([base, link, arm, lever])?, pieces: 4)"
14  L33  sketches  unsupported  "join_all([base, link, arm, lever])"
15  L42  features  unsupported  "all.join(circle(radius: 13mm, at: socket.at)?)"
16  L42  features  unsupported  "circle(radius: 13mm, at: socket.at)"
17  L45  features  unsupported  "all.cut(mouth(socket)?)"
```

### `models/ladder/marble-track.fcad`

```text
1  L11  equations  unsupported  "round * 90deg.radians()"
2  L12  equations  unsupported  "2 * bank + bow"
3  L16  features  unsupported  "wire_through(for i in 0..=90 { on_track(bank + bow * i / 90) })"
4  L17  features  unsupported  "wire([(-2mm, 0mm, high + 0.12mm), bend.start()])"
5  L18  features  unsupported  "on_track(whole)"
6  L19  features  unsupported  "last.x"
7  L19  features  unsupported  "last.y + 2mm"
8  L19  features  unsupported  "last.z - 0.12mm"
9  L19  features  unsupported  "wire([bend.end(), (last.x, last.y + 2mm, last.z - 0.12mm)])"
10  L20  features  unsupported  "joined_wires([before, bend, after])"
11  L22  features  unsupported  "circle(radius: 9mm)"
12  L22  features  unsupported  "circle(radius: 9mm)?.join(rectangle(width: 18mm, height: 9mm, at: (0mm, 4.5mm))?)"
13  L22  features  unsupported  "rectangle(width: 18mm, height: 9mm, at: (0mm, 4.5mm))"
14  L23  features  unsupported  "rectangle(width: 36mm, height: 16mm, at: (0mm, -4mm))"
15  L23  features  unsupported  "rectangle(width: 36mm, height: 16mm, at: (0mm, -4mm))?.cut(groove)"
16  L25  features  unsupported  "bank + bow"
17  L25  features  unsupported  "bank + bow * 2 / 3"
18  L25  features  unsupported  "bank + bow / 3"
19  L25  features  unsupported  "whole + 2mm"
20  L28  features  unsupported  "channel.sweep(way, frame: .Upright(Z), twist: .EvenStops(stops))"
21  L29  features  unsupported  "box(width: 5mm, depth: 60mm, height: 80mm, center: (-2.5mm, 0mm, high + 10mm))"
22  L29  features  unsupported  "track.cut(box(width: 5mm, depth: 60mm, height: 80mm, center: (-2.5mm, 0mm, high + 10mm))?)"
23  L30  features  unsupported  "box(width: 60mm, depth: 5mm, height: 80mm, center: (250mm, 252.5mm, 40mm))"
24  L30  features  unsupported  "track.cut(box(width: 60mm, depth: 5mm, height: 80mm, center: (250mm, 252.5mm, 40mm))?)"
25  L31  features  unsupported  "for s in [40mm, 190mm, 267mm, 417mm] with all = track {\n        let at = on_track(s)\n        let foot = cylinder(radius: 20mm, height: 4mm, at: (at.x, at.y, 0mm))?\n        let post = circle(radius: 7mm)?.extrude_to(track, into: 0.5mm, on: plane(at: (at.x, at.y, 4mm), facing: Z)?)?\n        all.join(foot)?.join(post)?\n    }"
26  L38  features  unsupported  "on_track(whole / 2)"
27  L39  features  unsupported  "direction((1mm, 1mm, 0mm))"
28  L39  features  unsupported  "plane(at: middle, facing: direction((1mm, 1mm, 0mm))?)"
29  L39  features  unsupported  "track.halved(plane(at: middle, facing: direction((1mm, 1mm, 0mm))?)?)"
30  L43  features  unsupported  "middle.x - left"
31  L43  features  unsupported  "middle.y + left"
32  L43  features  unsupported  "middle.z - 4mm * cos(18deg) - side * sin(18deg)"
33  L45  features  unsupported  "for at in holes with all = halves.back.ok_or(\"the upper piece is missing\")? { all.drill(at: at, way: direction((-1mm, -1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
34  L45  sketches  unsupported  "for at in holes with all = halves.back.ok_or(\"the upper piece is missing\")? { all.drill(at: at, way: direction((-1mm, -1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
35  L46  features  unsupported  "for at in holes with all = halves.front.ok_or(\"the lower piece is missing\")? { all.drill(at: at, way: direction((1mm, 1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
36  L46  sketches  unsupported  "for at in holes with all = halves.front.ok_or(\"the lower piece is missing\")? { all.drill(at: at, way: direction((1mm, 1mm, 0mm))?, radius: 2.6mm, depth: 8.2mm)? }"
37  L48  features  unsupported  "part(\"upper\", upper, supports: .Everywhere, most_overhang: 20000mm2)"
38  L49  features  unsupported  "part(\"lower\", lower, supports: .Everywhere, most_overhang: 20000mm2)"
```

### `models/ladder/meter-case.fcad`

```text
1  L14  features  unsupported  "part(\"case\", case()?, supports: .Everywhere)"
2  L15  features  unsupported  "part(\"lid\", lid()?, print: turn(180deg, around: X), supports: .Everywhere)"
3  L16  requirements  unsupported  "rests_on(lid, case)"
4  L35  sketches  unsupported  "case.cut(holes)?.cut_all(left)?.cut_all(right)"
5  L51  features  unsupported  "4mm - 14mm * (i / 3).floor()"
6  L56  sketches  unsupported  "all.drill(at: (p.x, p.y, 37mm), way: -Z, radius: 1.7mm, head: .Countersink(radius: 3.4mm, angle: 90deg))"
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
1  L14  sketches  unsupported  "leaf(sections: [1, 3], others: [0, 2, 4])?.moved(turn(180deg, around: Z))"
2  L18  features  unsupported  "part(\"left\", left)"
3  L19  features  unsupported  "part(\"right\", right)"
4  L23  requirements  unsupported  "clearance(left, pin, gap: 0.2mm)"
5  L23  requirements  unsupported  "clearance(left, right, gap: 0.5mm)"
6  L23  requirements  unsupported  "clearance(right, pin, gap: 0.2mm)"
7  L33  sketches  unsupported  "plate.cut_all(gaps.concat(screws))?.join(join_all(barrel)?)?.cut(rod(radius: 2.7mm, from: -31mm, to: 31mm)?)"
```

### `models/ladder/pipe-saddle.fcad`

```text
1  L17  features  unsupported  "part(\"part\", saddle.cut_all(holes)?, print: turn(90deg, around: X))"
2  L17  sketches  unsupported  "saddle.cut_all(holes)"
```

### `models/ladder/planetary-gearbox.fcad`

```text
1  L12  equations  unsupported  "atan(module * sun_teeth / 2 * 10deg.radians() / (thick / 2))"
2  L13  features  unsupported  "planetary_gears(\n        sun_teeth: sun_teeth,\n        planet_teeth: 15,\n        planets: 3,\n        module: module,\n        backlash: 0.25mm,\n        thickness: thick,\n        rim: 37mm - 30mm - 1.25 * module,\n        lean: .Herringbone(lean, .Right),\n        measured: .Transverse,\n        planet_bore: 5mm,\n        // fewer than 18 teeth lose a part of their feet, which a toy can do without\n        undercut: .Allowed,\n        gives_way: .InnerFeet,\n    )"
3  L29  features  unsupported  "polygon(for i in 0..6 { (corner * sin(60deg * i), corner * cos(60deg * i)) }.reversed())"
4  L30  features  unsupported  "hexagon.extrude(thick + 2mm)"
5  L30  features  unsupported  "hexagon.extrude(thick + 2mm)?.moved((0mm, 0mm, -1mm))"
6  L31  features  unsupported  "gears.sun().solid()"
7  L31  features  unsupported  "gears.sun().solid().cut(hole)"
8  L32  features  unsupported  "gears.ring().solid()"
9  L32  features  unsupported  "gears.ring().solid().moved(gears.ring_place())"
10  L33  features  unsupported  "for place in gears.planet_places() { gears.planet().solid().moved(place)? }"
11  L34  features  unsupported  "part(\"part\", join_all(planets.concat([sun, ring]))?, pieces: 5)"
12  L34  sketches  unsupported  "join_all(planets.concat([sun, ring]))"
```

### `models/ladder/printed-chain.fcad`

```text
1  L4  equations  unsupported  "links"
2  L10  features  unsupported  "rounded_rectangle(width: 32mm, height: 20mm, radius: 10mm)?"
3  L11  features  unsupported  "rounded_rectangle(width: 24mm, height: 12mm, radius: 6mm)?"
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
3  L15  sketches  unsupported  "left.join(join_all(cones.flat())?)?.join(right.cut_all(rooms.flat())?)"
4  L16  features  unsupported  "part(\"part\", whole, pieces: 2)"
```

### `models/ladder/pull-handle.fcad`

```text
1  L19  features  unsupported  "part(\"part\", whole.cut_all(screws)?, supports: .Everywhere, most_overhang: 2000mm2)"
2  L19  sketches  unsupported  "whole.cut_all(screws)"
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
10  L21  features  unsupported  "rectangle(width: 0.8mm, height: 25mm - low, at: (0mm, (25mm + low) / 2))"
11  L29  features  unsupported  "groove()?"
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
1  L22  sketches  unsupported  "inside.cut_all(pins.concat([slot]))"
2  L28  features  unsupported  "part_of_bodies(\"handle\", bodies, supports: .Everywhere, least_contact: 0mm2, most_overhang: 4000mm2)"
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
1  L20  sketches  unsupported  "outside.cut(inside)?.join_all(posts)?.cut_all(screws)?.cut_all(slots)?.cut_all(windows)"
2  L28  features  unsupported  "part(\"housing\", housing, supports: .Everywhere)"
```

### `models/ladder/snap-cover.fcad`

```text
1  L19  requirements  unsupported  "clearance(frame, cover, gap: 0.2mm)"
```

### `models/ladder/split-wrist-rest.fcad`

```text
1  L17  features  unsupported  "part(\"left\", left.join(join_all(keys)?)?)"
2  L17  sketches  unsupported  "left.join(join_all(keys)?)"
3  L18  features  unsupported  "part(\"right\", right.cut_all(pockets)?)"
4  L18  sketches  unsupported  "right.cut_all(pockets)"
5  L19  requirements  unsupported  "clearance(left, right, gap: gap)"
```

### `models/ladder/spring-button.fcad`

```text
1  L12  sketches  unsupported  "base.drill(at: (p.x, p.y, 0mm), way: Z, radius: 1.7mm, depth: 5mm, head: .Countersink(radius: 3.4mm, angle: 90deg))"
2  L24  sketches  unsupported  "button.join(cylinder(radius: 6.5mm, height: 4.4mm, at: (0mm, 0mm, 22mm))?)"
3  L26  features  unsupported  "part(\"base\", base)"
4  L27  features  unsupported  "part(\"spring\", spring()?, supports: .Everywhere, most_overhang: 1000mm2)"
5  L28  features  unsupported  "part(\"button\", button, supports: .Everywhere)"
6  L33  requirements  unsupported  "clearance(base, spring, gap: 0.1mm)"
7  L34  requirements  unsupported  "clearance(spring, button, gap: 0.1mm)"
8  L35  requirements  unsupported  "clearance(button, housing, gap: 0.2mm)"
9  L36  requirements  unsupported  "clearance(base, button, gap: 22mm - stop)"
10  L50  sketches  unsupported  "wire.common(cylinder(radius: 20mm, height: 21.2mm, at: (0mm, 0mm, 4.1mm))?)"
```

### `models/ladder/step-drive.fcad`

```text
1  L10  features  unsupported  "part(\"wheel\", wheel()?)"
2  L11  features  unsupported  "part(\"crank\", crank()?, supports: .Everywhere, most_overhang: 1000mm2)"
3  L16  requirements  unsupported  "clearance(base, wheel, gap: 0.2mm)"
4  L17  requirements  unsupported  "clearance(base, crank, gap: 0.2mm)"
5  L18  requirements  unsupported  "clearance(wheel, crank, gap: 0.4mm)"
6  L19  requirements  unsupported  "clearance(crank, cover, gap: 0.4mm)"
7  L57  sketches  unsupported  "upright(shape, low: 4.4mm, high: 10.4mm)?.cut_all(dots.flat())?.moved((apart, 0mm, 0mm))"
8  L74  sketches  unsupported  "join_all(solids)?.cut(rod((0mm, 0mm), radius: 4.2mm, low: 4mm, high: 14mm)?)"
```

### `models/ladder/t-grip.fcad`

```text
1  L22  features  unsupported  "part(\"part\", grip.cut(bit)?, supports: .Everywhere, most_overhang: 4000mm2)"
2  L22  sketches  unsupported  "grip.cut(bit)"
```

### `models/ladder/tool-grip.fcad`

```text
1  L19  sketches  unsupported  "whole.cut(pad)?.cut(hole)"
2  L21  features  unsupported  "part_of_bodies(\"grip\", [handle, pad])"
3  L29  features  unsupported  "bow(ends: 0mm, halfway: 5mm, z)?"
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

### `models/ladder/vented-shell.fcad`

```text
1  L12  features  unsupported  "tub(length: length - 2 * wall, depth: depth - 2 * wall, bottom: wall, radius: 10mm - wall, foot: 4mm - wall)?"
2  L15  features  unsupported  "part(\"part\", outside.cut(inside)?.cut_all(slots)?)"
3  L15  sketches  unsupported  "outside.cut(inside)?.cut_all(slots)"
```

### `models/ladder/wall-plate.fcad`

```text
1  L13  sketches  unsupported  "body.cut(screw(at: (x * apart / 2, y * 17mm))?)"
2  L15  features  unsupported  "part(\"part\", plate)"
```

### `models/ladder/worm-box.fcad`

```text
1  L12  features  unsupported  "Bearing(outside: 22mm, wide: 7mm)"
2  L13  equations  unsupported  "bearing.outside / 2 + 0.1mm"
3  L28  features  unsupported  "part(\"worm\", worm(gears)?, supports: .Everywhere, most_overhang: 2000mm2, least_contact: 0mm2)"
4  L29  features  unsupported  "part(\"wheel\", wheel(gears.first())?, supports: .Everywhere, most_overhang: 2000mm2)"
5  L30  features  unsupported  "part(\"bottom\", bottom()?)"
6  L31  features  unsupported  "part(\"top\", top()?, print: turn(180deg, around: X))"
7  L34  requirements  unsupported  "clearance(worm, wheel, gap: backlash)"
8  L49  features  unsupported  "Step(3.95mm, from: -29mm, to: 50mm)"
9  L49  features  unsupported  "Step(5.5mm, from: -22mm, to: 22mm)"
10  L51  sketches  unsupported  "home(gears.second().moved(gears.place())?)?.join_all(for step in shaft { along(step)? })?.cut(flat)"
11  L55  features  unsupported  "Step(3.95mm, from: 3.5mm, to: 45mm)"
12  L55  features  unsupported  "Step(5.5mm, from: 10.2mm, to: 21.8mm)"
13  L57  sketches  unsupported  "home(gear)?.join_all(for step in shaft { upright(step)? })?.cut(flat)"
14  L64  features  unsupported  "rounded_rectangle(width: 64mm, height: 90mm, radius: 6mm, at: (0mm, -13mm))"
15  L64  features  unsupported  "rounded_rectangle(width: 64mm, height: 90mm, radius: 6mm, at: (0mm, -13mm))?.extrude(split)"
16  L83  sketches  unsupported  "half()?.cut_all(for at in screws { nut.moved(at)?.extrude(5.4mm)? })"
17  L89  sketches  unsupported  "half()?.moved(mirror(through: GROUND.moved((0mm, 0mm, split))?))?.cut_all(heads.concat([shaft]))"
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
7  L25  features  unsupported  "rounded_rectangle(\n        width: around.width + 2 * margin,\n        height: around.height + 2 * margin,\n        radius: 3mm,\n    )?.extrude(thick)"
8  L32  features  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
9  L32  sketches  unsupported  "match lettering {\n        .Raised => part(\"plate\", plate.join(standing(words, from: thick - 1mm, to: thick + relief)?)?)?,\n        .Engraved => part(\"plate\", engraved(plate, words)?)?,\n        // flush with the face, in a filament of their own\n        .Inlaid => part_of_bodies(\"plate\", [\n            body(\"base\", engraved(plate, words)?, filament(slot: 1, name: \"white\", color: rgb(240, 240, 240))?)?,\n            body(\"letters\", standing(words, from: thick - relief, to: thick)?, filament(slot: 2, name: \"blue\", color: rgb(30, 80, 180))?)?,\n        ])?,\n    }"
10  L41  features  unsupported  "plate"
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
4  L37  features  unsupported  "rounded_rectangle(width: 8mm, height: 12mm, radius: 4mm, at: (0mm, height))?"
5  L38  sketches  unsupported  "box.punch(notch, on: FRONT.moved((0mm, -depth / 2, 0mm))?, depth: wall + more)"
6  L39  features  unsupported  "part(\"box\", box)"
7  L66  features  unsupported  "GROUND.moved((0mm, 0mm, -more))"
```

### `models/starter.fcad`

```text
1  L12  equations  unsupported  "fit"
2  L22  equations  unsupported  "2 * (wall + printer.gap(fit))"
3  L24  features  unsupported  "block(width: width - inset, depth: depth - inset, height: lip + wall / 2, from: height - lip)?"
4  L25  sketches  unsupported  "block(width, depth, height: wall, from: height)?.join(tongue)"
5  L29  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
6  L31  requirements  unsupported  "fit_of(base, lid, fit, pulled: Z * (lip / 2))"
```

### `models/tube-clamp.fcad`

```text
1  L24  features  unsupported  "half(base_side()?)?"
2  L24  sketches  unsupported  "half(base_side()?)"
3  L27  features  unsupported  "part(\"base\", base, print: turn(90deg, around: X))"
4  L28  features  unsupported  "part(\"cap\", cap, print: turn(90deg, around: X))"
5  L29  requirements  unsupported  "clearance(base, cap, squeeze)"
6  L35  features  unsupported  "rounded_rectangle(width: 2 * end, height: top, radius: 2mm, at: (0mm, top / 2))"
7  L57  sketches  unsupported  "solid.cut(room)?.cut_all(holes)"
```

### `models/vase.fcad`

```text
1  L31  features  unsupported  "faces()"
2  L31  features  unsupported  "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)"
3  L33  features  unsupported  "hollow.whole_skin_at(at: (0mm, -foot * width / 2, 0.001mm), up: Z)"
4  L34  features  unsupported  "hollow.engraved_texture(\n        height_map(picture())?,\n        on: side.skin,\n        span: .Around(1),\n        height: side.length - 2 * border,\n        relief,\n        cell,\n        // the edge of the picture leans out over the vase, so a deep one takes a longer way to run out\n        fade: 2 * relief,\n    )"
5  L35  features  unsupported  "height_map(picture())"
6  L44  features  unsupported  "part(\"vase\", lit.solid)"
7  L44  sketches  unsupported  "lit.solid"
8  L50  features  unsupported  "path(from: (0mm, 0mm))"
9  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))"
10  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))"
11  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))"
12  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))"
13  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))"
14  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()"
15  L50  features  unsupported  "path(from: (0mm, 0mm))?\n        .line(to: (foot * belly, 0mm))?\n        .curve(leave: (0.8 * belly, 0.14 * height), arrive: (belly, 0.24 * height), to: (belly, 0.4 * height))?\n        .curve(leave: (belly, 0.6 * height), arrive: (neck * belly, 0.66 * height), to: (neck * belly, 0.82 * height))?\n        .curve(leave: (neck * belly, 0.9 * height), arrive: (0.7 * belly, 0.96 * height), to: (rim * belly, height))?\n        .line(to: (0mm, height))?\n        .close()?\n        .revolve(around: Z, on: FRONT)"
```

### `site/demos/barrel-hinge/model.fcad`

```text
1  L16  features  unsupported  "leaf(knuckles: [0, 2, 4], way: -1)?"
2  L17  features  unsupported  "leaf(knuckles: [1, 3], way: 1)?"
3  L24  features  unsupported  "part(\"hinge\", left.join(right)?, pieces: 2, body_gap: 0.35mm)"
4  L24  sketches  unsupported  "left.join(right)"
5  L32  features  unsupported  "rounded_rectangle(width: reach - 5.5mm, height: length, radius: 3mm, at: (way * (reach + 5.5mm) / 2, 0mm))"
6  L33  features  unsupported  "plate.extrude(4mm)"
```

### `site/demos/battery-tray/model.fcad`

```text
1  L7  equations  unsupported  "battery"
2  L10  equations  unsupported  "cols"
3  L13  equations  unsupported  "rows"
4  L20  equations  unsupported  "match battery {\n        .AAA => 11.1mm,\n        .AA => 15.1mm,\n        .C => 26.9mm,\n        .Li18650 => 19.2mm,\n    }"
5  L26  equations  unsupported  "match battery {\n        .AAA => 26mm,\n        .AA => 30mm,\n        .C => 30mm,\n        .Li18650 => 36mm,\n    }"
6  L33  equations  unsupported  "cell_dia / 2"
7  L34  equations  unsupported  "cell_dia + wall"
8  L35  equations  unsupported  "cols * pitch + wall"
9  L36  equations  unsupported  "rows * pitch + wall"
10  L37  equations  unsupported  "pocket_depth + wall"
11  L38  equations  unsupported  "cell_r * 0.7 + wall"
12  L41  features  unsupported  "plane(at: (0mm, 0mm, wall), facing: Z)"
13  L42  features  unsupported  "for col in 0..cols {\n        for row in 0..rows {\n            let at = (pitch * (2 * col + 1 - cols) / 2, pitch * (2 * row + 1 - rows) / 2)\n            let hole = circle(radius: cell_r, at)?.extrude(pocket_depth + 1mm, on: floor)?\n            // 45-degree entry bevel at each cell mouth eases insertion\n            let lead = cone(\n                bottom: cell_r - 0.1mm,\n                top: cell_r + 0.7mm,\n                height: 0.8mm,\n                at: (at.x, at.y, height - 0.7mm),\n            )?\n            hole.join(lead)?\n        }\n    }"
14  L56  features  unsupported  "part(\"tray\", blank.cut_all(cells.flat())?)"
15  L56  sketches  unsupported  "blank.cut_all(cells.flat())"
```

### `site/demos/cable-organizer/model.fcad`

```text
1  L7  equations  unsupported  "count"
2  L27  equations  unsupported  "count * cable_dia + (count - 1) * rib + 2 * end_wall"
3  L37  features  unsupported  "FRONT.moved((0mm, depth / 2 + 1mm, 0mm))"
4  L38  features  unsupported  "for i in 0..count {\n        let x = pitch * (2 * i + 1 - count) / 2\n        let channel = circle(radius: r, at: (x, cz))?\n        let mouth = polygon([\n            (x - mw, cz),\n            (x + mw, cz),\n            (x + mw, z_throat),\n            (x + mw + lead + 1mm, height + 1mm),\n            (x - mw - lead - 1mm, height + 1mm),\n            (x - mw, z_throat),\n        ])?\n        channel.join(mouth)?.extrude(depth + 2mm, on: cut_plane)?\n    }"
5  L51  features  unsupported  "part(\"organizer\", body.cut_all(slots)?)"
6  L51  sketches  unsupported  "body.cut_all(slots)"
```

### `site/demos/drawer-organizer/model.fcad`

```text
1  L13  equations  unsupported  "cols"
2  L16  equations  unsupported  "rows"
3  L23  equations  unsupported  "(width - wall) / cols"
4  L24  equations  unsupported  "(depth - wall) / rows"
5  L26  features  unsupported  "plane(at: (0mm, 0mm, wall), facing: Z)"
6  L27  features  unsupported  "for col in 0..cols {\n        for row in 0..rows {\n            let at = (dx * (2 * col + 1 - cols) / 2, dy * (2 * row + 1 - rows) / 2)\n            rounded_rectangle(width: dx - wall, height: dy - wall, radius: 4mm, at)?.extrude(height, on: floor)?\n        }\n    }"
7  L33  features  unsupported  "part(\"tray\", blank.cut_all(pockets.flat())?)"
8  L33  sketches  unsupported  "blank.cut_all(pockets.flat())"
```

### `site/demos/phone-stand/model.fcad`

```text
1  L30  features  unsupported  "part(\"base\", deck.cut(bore()?.moved(Z * pivot)?)?)"
2  L30  sketches  unsupported  "deck.cut(bore()?.moved(Z * pivot)?)"
3  L35  sketches  unsupported  "panel.cut(window)?.join(barrel(span)?)?.cut(bore()?)"
4  L37  features  unsupported  "part(\"arm\", arm, print: turn(180deg, around: X), place)"
5  L42  requirements  unsupported  "assembly_order(base: [base], steps: [insert_step(arm, -Z, 110mm)?])"
6  L43  requirements  unsupported  "tilt.keeps_clear(0.2mm)"
```

### `site/demos/planetary-gearbox/model.fcad`

```text
1  L19  requirements  unsupported  "train.gap() > 0.05mm"
2  L20  equations  unsupported  "train.center_distance()"
3  L29  features  unsupported  "part(\"carrier\", disk.cut(shaft)?.cut_all(windows)?.join_all(pins)?)"
4  L29  sketches  unsupported  "disk.cut(shaft)?.cut_all(windows)?.join_all(pins)"
5  L30  features  unsupported  "part(\"sun\", train.sun().solid())"
6  L30  sketches  unsupported  "train.sun().solid()"
7  L31  features  unsupported  "part(\"ring\", train.ring().solid(), place: train.ring_place())"
8  L31  sketches  unsupported  "train.ring().solid()"
9  L33  sketches  unsupported  "train.planet().solid()"
10  L34  features  unsupported  "part(\"planet-a\", planet, place: places[0])"
11  L35  features  unsupported  "part(\"planet-b\", planet, place: places[1])"
12  L36  features  unsupported  "part(\"planet-c\", planet, place: places[2])"
13  L39  equations  unsupported  "1 / train.reduction()"
14  L45  requirements  unsupported  "assembly_order(base: [carrier], steps: [\n        insert_step(ring, -Z, 30mm)?, insert_step(sun, -Z, 30mm)?, insert_step(a, -Z, 30mm)?,\n        insert_step(b, -Z, 30mm)?, insert_step(c, -Z, 30mm)?,\n    ])"
15  L49  requirements  unsupported  "run.stays_down(held: [carrier, ring], ways: [way_up(\"upright\", up: Z)], climb: 0.1mm)"
16  L53  features  unsupported  "radius * cos(angle)"
17  L53  features  unsupported  "radius * sin(angle)"
```

### `site/demos/plant-pot/model.fcad`

```text
1  L67  requirements  unsupported  "assembly_order(base: [tray], steps: [insert_step(pot, -Z, height + 20mm)?])"
2  L71  requirements  unsupported  "rests_on(pot, tray)"
3  L72  requirements  unsupported  "clearance(tray, pot, gap: seat_gap, pulled: Z * 1mm)"
```

### `site/demos/sensor-enclosure/model.fcad`

```text
1  L19  equations  unsupported  "(board_x + 7mm, board_y + 6mm, room + wall)"
2  L24  equations  unsupported  "(board_x / 2 - 3mm, board_y / 2 - 3mm)"
3  L25  features  unsupported  "-x"
4  L25  features  unsupported  "-y"
5  L25  features  unsupported  "x"
6  L25  features  unsupported  "y"
7  L33  features  unsupported  "1mm + wall - depth / 2"
8  L35  features  unsupported  "height - 7mm"
9  L36  features  unsupported  "part(\"base\", shell.join_all(posts)?.cut_all([plug, windows])?)"
10  L36  sketches  unsupported  "shell.join_all(posts)?.cut_all([plug, windows])"
11  L39  features  unsupported  "hook(inner: width / 2 - wall - gap, top: height + gap)?"
12  L40  features  unsupported  "arm"
13  L40  sketches  unsupported  "plate.join_all([arm, arm.moved(turn(180deg, around: Z))?])"
14  L41  features  unsupported  "part(\"lid\", lid, print: turn(180deg, around: X))"
15  L42  requirements  unsupported  "clearance(base, lid, gap)"
```

### `site/demos/spur-gears/model.fcad`

```text
1  L4  equations  unsupported  "teeth"
2  L18  features  unsupported  "small.mesh(large)"
3  L19  equations  unsupported  "mesh.center_distance"
4  L22  equations  unsupported  "bore / 2 - printer.gap(.Loose)"
5  L23  features  unsupported  "far"
6  L24  features  unsupported  "x"
7  L27  features  unsupported  "far / 2"
8  L28  features  unsupported  "part(\"frame\", frame.join_all(pins)?)"
9  L28  sketches  unsupported  "frame.join_all(pins)"
10  L31  equations  unsupported  "teeth * 1mm / 2 + 1mm"
11  L36  features  unsupported  "part(\"pinion\", small.solid().moved(up)?)"
12  L36  sketches  unsupported  "small.solid().moved(up)"
13  L37  features  unsupported  "part(\"wheel\", wheel.moved(up)?)"
14  L37  sketches  unsupported  "wheel.moved(up)"
15  L38  features  unsupported  "far"
16  L45  requirements  unsupported  "assembly_order(\n        base: [frame],\n        steps: [\n            insert_step(pinion, -Z, thickness + 15mm)?,\n            insert_step(wheel, -Z, thickness + 15mm)?,\n        ],\n    )"
17  L54  requirements  unsupported  "rests_on(pinion, frame)"
18  L54  requirements  unsupported  "rests_on(wheel, frame)"
19  L55  requirements  unsupported  "spin.keeps_clear(0.05mm)"
```

### `site/demos/wall-bracket/model.fcad`

```text
1  L26  equations  unsupported  "printer.hole(4.3mm) / 2"
2  L27  features  unsupported  "DrillHead.Countersink(radius: 4.2mm, angle: 90deg)"
3  L31  sketches  unsupported  "body.drill(at: (x, inset - reach, thick), way: -Z, radius: hole, head)"
4  L34  features  unsupported  "part(\"bracket\", body, print: turn(-90deg, around: X))"
```

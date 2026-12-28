# Shared IR baseline

| Scope | Total | Complete | Partial | Fixed only | Failed |
|---|---:|---:|---:|---:|---:|
| Whole models | 87 | 0 | 1 | 0 | 86 |
| Part selections | 177 | 1 | 0 | 0 | 176 |

Each case counts once per missing intent kind. Categories overlap.

| Missing intent | Models | Selections |
|---|---:|---:|
| features | 87 | 176 |
| sketches | 83 | 134 |
| equations | 44 | 35 |
| requirements | 39 | 119 |

| Model | Selection | Result | Reported omissions |
|---|---|---|---|
| examples/bassinet.fcad | (whole) | CaptureFailed | features × 4, sketches × 3, equations × 2, requirements × 4 |
| examples/bassinet.fcad | basket | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| examples/bassinet.fcad | frame-left | CaptureFailed | features × 2, sketches × 1, requirements × 4 |
| examples/bassinet.fcad | frame-right | CaptureFailed | features × 2, sketches × 1, requirements × 4 |
| examples/bracket.fcad | (whole) | CaptureFailed | features × 3, sketches × 1 |
| examples/bracket.fcad | bracket | CaptureFailed | features × 3, sketches × 1 |
| examples/channel.fcad | (whole) | CaptureFailed | features × 10, sketches × 1, equations × 1 |
| examples/channel.fcad | channel | CaptureFailed | features × 1, sketches × 1 |
| examples/crank.fcad | (whole) | CaptureFailed | features × 4, sketches × 4, requirements × 4 |
| examples/crank.fcad | base | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| examples/crank.fcad | disc | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| examples/crank.fcad | rod | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| examples/crank.fcad | slider | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| examples/duct.fcad | (whole) | CaptureFailed | features × 5, sketches × 1, equations × 2 |
| examples/duct.fcad | duct | CaptureFailed | features × 5, sketches × 1, equations × 2 |
| examples/funnel.fcad | (whole) | CaptureFailed | features × 1, sketches × 1 |
| examples/funnel.fcad | funnel | CaptureFailed | features × 1, sketches × 1 |
| examples/handle.fcad | (whole) | CaptureFailed | features × 3, sketches × 1, equations × 1, requirements × 1 |
| examples/handle.fcad | grip | CaptureFailed | features × 3, sketches × 1, requirements × 1 |
| examples/knob.fcad | (whole) | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 3 |
| examples/knob.fcad | knob | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 3 |
| examples/label.fcad | (whole) | CaptureFailed | features × 3, sketches × 2, equations × 4, requirements × 2 |
| examples/label.fcad | label-engraved | CaptureFailed | features × 2, sketches × 1, equations × 4, requirements × 2 |
| examples/label.fcad | label-raised | CaptureFailed | features × 2, sketches × 1, equations × 4, requirements × 2 |
| examples/measure.fcad | (whole) | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 6 |
| examples/measure.fcad | part | CaptureFailed | features × 1, sketches × 1, equations × 1, requirements × 6 |
| examples/nameplate.fcad | (whole) | CaptureFailed | features × 7, sketches × 1, equations × 3 |
| examples/nameplate.fcad | plate | CaptureFailed | features × 1, sketches × 1 |
| examples/screw.fcad | (whole) | CaptureFailed | features × 2, sketches × 2, requirements × 1 |
| examples/screw.fcad | nut | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| examples/screw.fcad | screw | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| examples/sensorbox.fcad | (whole) | CaptureFailed | features × 5, sketches × 1, equations × 3 |
| examples/sensorbox.fcad | box | CaptureFailed | features × 5, sketches × 1 |
| examples/starter.fcad | (whole) | CaptureFailed | features × 4, sketches × 2, equations × 2, requirements × 1 |
| examples/starter.fcad | base | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| examples/starter.fcad | lid | CaptureFailed | features × 2, sketches × 1, equations × 2, requirements × 1 |
| examples/vase.fcad | (whole) | CaptureFailed | features × 6, sketches × 1 |
| examples/vase.fcad | vase | CaptureFailed | features × 6, sketches × 1, requirements × 1 |
| models/bassinet.fcad | (whole) | CaptureFailed | features × 4, sketches × 3, equations × 2, requirements × 4 |
| models/bassinet.fcad | basket | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/bassinet.fcad | frame-left | CaptureFailed | features × 2, sketches × 1, requirements × 4 |
| models/bassinet.fcad | frame-right | CaptureFailed | features × 2, sketches × 1, requirements × 4 |
| models/benchmarks/filter-wheel.fcad | (whole) | CaptureFailed | features × 23, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | base | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | collar | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | end-bolt | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | filter-0 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | filter-1 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | filter-2 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | filter-3 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | index-pin | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | light | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | shaft | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/filter-wheel.fcad | wheel | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/geared-drive-housing.fcad | (whole) | CaptureFailed | features × 44, equations × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | bolt-0 | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | bolt-1 | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | cover | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-0 | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-1 | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-2 | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | cover-bolt-3 | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | housing | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | motor | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | output | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | pinion | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/geared-drive-housing.fcad | shuttle | CaptureFailed | features × 1, requirements × 8 |
| models/benchmarks/gusseted-motor-bracket.fcad | (whole) | CaptureFailed | features × 33, requirements × 4 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-0 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-1 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-2 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | bolt-3 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-0 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-1 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-2 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | foot-bolt-3 | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | motor | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/gusseted-motor-bracket.fcad | mount | CaptureFailed | features × 1, requirements × 7 |
| models/benchmarks/screw-lid-bin.fcad | (whole) | CaptureFailed | features × 3, sketches × 2, requirements × 4 |
| models/benchmarks/screw-lid-bin.fcad | bin | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/benchmarks/screw-lid-bin.fcad | lid | CaptureFailed | features × 2, sketches × 1, requirements × 4 |
| models/bracket.fcad | (whole) | CaptureFailed | features × 3, sketches × 1 |
| models/bracket.fcad | bracket | CaptureFailed | features × 3, sketches × 1 |
| models/calibration.fcad | (whole) | CaptureFailed | features × 6 |
| models/calibration.fcad | foot-0 | CaptureFailed | features × 1 |
| models/calibration.fcad | foot-10 | CaptureFailed | features × 1 |
| models/calibration.fcad | foot-15 | CaptureFailed | features × 1 |
| models/calibration.fcad | foot-20 | CaptureFailed | features × 1 |
| models/calibration.fcad | foot-25 | CaptureFailed | features × 1 |
| models/calibration.fcad | foot-30 | CaptureFailed | features × 1 |
| models/calibration.fcad | foot-5 | CaptureFailed | features × 1 |
| models/calibration.fcad | gauge | CaptureFailed | features × 1 |
| models/calibration.fcad | key | CaptureFailed | features × 1 |
| models/channel.fcad | (whole) | CaptureFailed | features × 10, sketches × 1, equations × 1 |
| models/channel.fcad | channel | CaptureFailed | features × 1, sketches × 1 |
| models/crank.fcad | (whole) | CaptureFailed | features × 4, sketches × 4, requirements × 4 |
| models/crank.fcad | base | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| models/crank.fcad | disc | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| models/crank.fcad | rod | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| models/crank.fcad | slider | CaptureFailed | features × 1, sketches × 1, requirements × 5 |
| models/duct.fcad | (whole) | CaptureFailed | features × 5, sketches × 1, equations × 2 |
| models/duct.fcad | duct | CaptureFailed | features × 5, sketches × 1, equations × 2 |
| models/funnel.fcad | (whole) | CaptureFailed | features × 1, sketches × 1 |
| models/funnel.fcad | funnel | CaptureFailed | features × 1, sketches × 1 |
| models/handle.fcad | (whole) | CaptureFailed | features × 3, sketches × 1, equations × 1, requirements × 1 |
| models/handle.fcad | grip | CaptureFailed | features × 3, sketches × 1, requirements × 1 |
| models/knob.fcad | (whole) | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 3 |
| models/knob.fcad | knob | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 3 |
| models/label.fcad | (whole) | CaptureFailed | features × 3, sketches × 2, equations × 4, requirements × 2 |
| models/label.fcad | label-engraved | CaptureFailed | features × 2, sketches × 1, equations × 4, requirements × 2 |
| models/label.fcad | label-raised | CaptureFailed | features × 2, sketches × 1, equations × 4, requirements × 2 |
| models/ladder/ball-mount.fcad | (whole) | CaptureFailed | features × 4, sketches × 3, requirements × 3 |
| models/ladder/ball-mount.fcad | ball | CaptureFailed | features × 1, sketches × 1, requirements × 3 |
| models/ladder/ball-mount.fcad | base | CaptureFailed | features × 2, sketches × 1, requirements × 3 |
| models/ladder/ball-mount.fcad | ring | CaptureFailed | features × 1, sketches × 1, requirements × 3 |
| models/ladder/bike-fender.fcad | (whole) | CaptureFailed | features × 4, sketches × 3, requirements × 2 |
| models/ladder/bike-fender.fcad | front | CaptureFailed | features × 1, sketches × 1, requirements × 2 |
| models/ladder/bike-fender.fcad | middle | CaptureFailed | features × 2, sketches × 1, requirements × 2 |
| models/ladder/bike-fender.fcad | rear | CaptureFailed | features × 1, sketches × 1, requirements × 2 |
| models/ladder/blower.fcad | (whole) | CaptureFailed | features × 11, sketches × 3, equations × 1, requirements × 3 |
| models/ladder/blower.fcad | cover | CaptureFailed | features × 6, sketches × 1, requirements × 3 |
| models/ladder/blower.fcad | housing | CaptureFailed | features × 9, sketches × 1, requirements × 3 |
| models/ladder/blower.fcad | wheel | CaptureFailed | features × 1, sketches × 1, requirements × 3 |
| models/ladder/crank-slider.fcad | (whole) | CaptureFailed | features × 4, sketches × 4, requirements × 4 |
| models/ladder/crank-slider.fcad | base | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/crank-slider.fcad | crank | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/crank-slider.fcad | rod | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/crank-slider.fcad | slider | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/crossing-manifold.fcad | (whole) | CaptureFailed | features × 10, sketches × 1 |
| models/ladder/crossing-manifold.fcad | part | CaptureFailed | features × 10, sketches × 1 |
| models/ladder/duct-transition.fcad | (whole) | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/duct-transition.fcad | part | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/electronics-box.fcad | (whole) | CaptureFailed | features × 6, sketches × 1 |
| models/ladder/electronics-box.fcad | part | CaptureFailed | features × 6, sketches × 1 |
| models/ladder/fish-jar.fcad | (whole) | CaptureFailed | features × 3, sketches × 2, equations × 2, requirements × 1 |
| models/ladder/fish-jar.fcad | jar | CaptureFailed | features × 1, sketches × 1, equations × 2, requirements × 1 |
| models/ladder/fish-jar.fcad | lid | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/ladder/flanged-hub.fcad | (whole) | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/flanged-hub.fcad | part | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/gear-pair.fcad | (whole) | CaptureFailed | features × 3, sketches × 2, equations × 1 |
| models/ladder/gear-pair.fcad | large | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/gear-pair.fcad | small | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/honeycomb-grille.fcad | (whole) | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/honeycomb-grille.fcad | part | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/hose-adapter.fcad | (whole) | CaptureFailed | features × 4, sketches × 1, equations × 4 |
| models/ladder/hose-adapter.fcad | part | CaptureFailed | features × 4, sketches × 1, equations × 4 |
| models/ladder/hose-elbow.fcad | (whole) | CaptureFailed | features × 3, sketches × 1, equations × 1 |
| models/ladder/hose-elbow.fcad | part | CaptureFailed | features × 3, sketches × 1, equations × 1 |
| models/ladder/lattice-panel.fcad | (whole) | CaptureFailed | features × 3, sketches × 1, equations × 2 |
| models/ladder/lattice-panel.fcad | part | CaptureFailed | features × 3, sketches × 1, equations × 2 |
| models/ladder/lidded-box.fcad | (whole) | CaptureFailed | features × 7, sketches × 2, requirements × 1 |
| models/ladder/lidded-box.fcad | box | CaptureFailed | features × 3, sketches × 1, requirements × 1 |
| models/ladder/lidded-box.fcad | lid | CaptureFailed | features × 5, sketches × 1, requirements × 1 |
| models/ladder/lock-clamp.fcad | (whole) | CaptureFailed | features × 5, sketches × 1 |
| models/ladder/lock-clamp.fcad | part | CaptureFailed | features × 5, sketches × 1 |
| models/ladder/marble-track.fcad | (whole) | PartialEditableIr | features × 26, sketches × 2, equations × 2 |
| models/ladder/marble-track.fcad | lower | CaptureFailed | features × 24, sketches × 1, equations × 2 |
| models/ladder/marble-track.fcad | pin | CompleteEditableIr |  |
| models/ladder/marble-track.fcad | upper | CaptureFailed | features × 24, sketches × 1, equations × 2 |
| models/ladder/meter-case.fcad | (whole) | CaptureFailed | features × 2, sketches × 2, equations × 1, requirements × 1 |
| models/ladder/meter-case.fcad | case | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/meter-case.fcad | lid | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/name-tag.fcad | (whole) | CaptureFailed | features × 1, sketches × 1, equations × 2, requirements × 2 |
| models/ladder/name-tag.fcad | part | CaptureFailed | features × 1, sketches × 1, equations × 2, requirements × 2 |
| models/ladder/parts-tray.fcad | (whole) | CaptureFailed | features × 2, sketches × 1, equations × 4 |
| models/ladder/parts-tray.fcad | part | CaptureFailed | features × 2, sketches × 1, equations × 4 |
| models/ladder/picture-vase.fcad | (whole) | CaptureFailed | features × 6, sketches × 1 |
| models/ladder/picture-vase.fcad | part | CaptureFailed | features × 6, sketches × 1 |
| models/ladder/pin-hinge.fcad | (whole) | CaptureFailed | features × 7, sketches × 3, requirements × 3 |
| models/ladder/pin-hinge.fcad | left | CaptureFailed | features × 2, sketches × 1, requirements × 3 |
| models/ladder/pin-hinge.fcad | pin | CaptureFailed | features × 4, sketches × 1, requirements × 3 |
| models/ladder/pin-hinge.fcad | right | CaptureFailed | features × 1, sketches × 1, requirements × 3 |
| models/ladder/pipe-saddle.fcad | (whole) | CaptureFailed | features × 2, sketches × 1 |
| models/ladder/pipe-saddle.fcad | part | CaptureFailed | features × 2, sketches × 1 |
| models/ladder/planetary-gearbox.fcad | (whole) | CaptureFailed | features × 10, sketches × 1, equations × 2 |
| models/ladder/planetary-gearbox.fcad | part | CaptureFailed | features × 10, sketches × 1, equations × 2 |
| models/ladder/printed-chain.fcad | (whole) | CaptureFailed | features × 8, sketches × 1, equations × 1 |
| models/ladder/printed-chain.fcad | part | CaptureFailed | features × 8, sketches × 1, equations × 1 |
| models/ladder/printed-hinge.fcad | (whole) | CaptureFailed | features × 5, sketches × 1 |
| models/ladder/printed-hinge.fcad | part | CaptureFailed | features × 5, sketches × 1 |
| models/ladder/pull-handle.fcad | (whole) | CaptureFailed | features × 2, sketches × 1 |
| models/ladder/pull-handle.fcad | part | CaptureFailed | features × 2, sketches × 1 |
| models/ladder/ribbed-cover.fcad | (whole) | CaptureFailed | features × 5, sketches × 1 |
| models/ladder/ribbed-cover.fcad | part | CaptureFailed | features × 5, sketches × 1 |
| models/ladder/rounded-corner.fcad | (whole) | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/rounded-corner.fcad | part | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/scale-ring.fcad | (whole) | CaptureFailed | features × 12, sketches × 1 |
| models/ladder/scale-ring.fcad | part | CaptureFailed | features × 12, sketches × 1 |
| models/ladder/scalloped-knob.fcad | (whole) | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/scalloped-knob.fcad | part | CaptureFailed | features × 2, sketches × 1, equations × 1 |
| models/ladder/scraper-handle.fcad | (whole) | CaptureFailed | features × 3, sketches × 1, equations × 1 |
| models/ladder/scraper-handle.fcad | handle | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/screw-jar.fcad | (whole) | CaptureFailed | features × 2, sketches × 2, requirements × 1 |
| models/ladder/screw-jar.fcad | jar | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/screw-jar.fcad | lid | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/sensor-housing.fcad | (whole) | CaptureFailed | features × 13, sketches × 2 |
| models/ladder/sensor-housing.fcad | housing | CaptureFailed | features × 9, sketches × 1 |
| models/ladder/sensor-housing.fcad | plate | CaptureFailed | features × 4, sketches × 1 |
| models/ladder/shelf-bracket.fcad | (whole) | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/shelf-bracket.fcad | part | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/snap-cover.fcad | (whole) | CaptureFailed | features × 3, sketches × 2, requirements × 1 |
| models/ladder/snap-cover.fcad | cover | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/snap-cover.fcad | frame | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/ladder/split-wrist-rest.fcad | (whole) | CaptureFailed | features × 6, sketches × 2, requirements × 1 |
| models/ladder/split-wrist-rest.fcad | left | CaptureFailed | features × 3, sketches × 1, requirements × 1 |
| models/ladder/split-wrist-rest.fcad | right | CaptureFailed | features × 3, sketches × 1, requirements × 1 |
| models/ladder/spring-button.fcad | (whole) | CaptureFailed | features × 15, sketches × 4, requirements × 4 |
| models/ladder/spring-button.fcad | base | CaptureFailed | features × 11, sketches × 1, requirements × 4 |
| models/ladder/spring-button.fcad | button | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/spring-button.fcad | housing | CaptureFailed | features × 3, sketches × 1, requirements × 4 |
| models/ladder/spring-button.fcad | spring | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/step-drive.fcad | (whole) | CaptureFailed | features × 4, sketches × 4, requirements × 4 |
| models/ladder/step-drive.fcad | base | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/step-drive.fcad | cover | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/step-drive.fcad | crank | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/step-drive.fcad | wheel | CaptureFailed | features × 1, sketches × 1, requirements × 4 |
| models/ladder/t-grip.fcad | (whole) | CaptureFailed | features × 1, sketches × 1, equations × 1 |
| models/ladder/t-grip.fcad | part | CaptureFailed | features × 1, sketches × 1, equations × 1 |
| models/ladder/tool-grip.fcad | (whole) | CaptureFailed | features × 2, sketches × 1 |
| models/ladder/tool-grip.fcad | grip | CaptureFailed | features × 1, sketches × 1 |
| models/ladder/tube-holder.fcad | (whole) | CaptureFailed | features × 13, sketches × 2, equations × 1, requirements × 1 |
| models/ladder/tube-holder.fcad | cap | CaptureFailed | features × 4, sketches × 1, equations × 1, requirements × 1 |
| models/ladder/tube-holder.fcad | holder | CaptureFailed | features × 11, sketches × 1, equations × 1, requirements × 1 |
| models/ladder/twisted-impeller.fcad | (whole) | CaptureFailed | features × 5, sketches × 1, equations × 1 |
| models/ladder/twisted-impeller.fcad | part | CaptureFailed | features × 5, sketches × 1, equations × 1 |
| models/ladder/vent-grille.fcad | (whole) | CaptureFailed | features × 3, sketches × 1 |
| models/ladder/vent-grille.fcad | part | CaptureFailed | features × 3, sketches × 1 |
| models/ladder/vented-shell.fcad | (whole) | CaptureFailed | features × 7, sketches × 1 |
| models/ladder/vented-shell.fcad | part | CaptureFailed | features × 7, sketches × 1 |
| models/ladder/wall-plate.fcad | (whole) | CaptureFailed | features × 6, sketches × 1 |
| models/ladder/wall-plate.fcad | part | CaptureFailed | features × 6, sketches × 1 |
| models/ladder/worm-box.fcad | (whole) | CaptureFailed | features × 6, sketches × 4, equations × 1, requirements × 1 |
| models/ladder/worm-box.fcad | bottom | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/worm-box.fcad | top | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/ladder/worm-box.fcad | wheel | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/ladder/worm-box.fcad | worm | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/measure.fcad | (whole) | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 6 |
| models/measure.fcad | part | CaptureFailed | features × 1, sketches × 1, equations × 1, requirements × 6 |
| models/nameplate.fcad | (whole) | CaptureFailed | features × 7, sketches × 1, equations × 3 |
| models/nameplate.fcad | plate | CaptureFailed | features × 1, sketches × 1 |
| models/screw.fcad | (whole) | CaptureFailed | features × 2, sketches × 2, requirements × 1 |
| models/screw.fcad | nut | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/screw.fcad | screw | CaptureFailed | features × 1, sketches × 1, requirements × 1 |
| models/sensorbox.fcad | (whole) | CaptureFailed | features × 5, sketches × 1, equations × 3 |
| models/sensorbox.fcad | box | CaptureFailed | features × 5, sketches × 1 |
| models/starter.fcad | (whole) | CaptureFailed | features × 4, sketches × 2, equations × 2, requirements × 1 |
| models/starter.fcad | base | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/starter.fcad | lid | CaptureFailed | features × 2, sketches × 1, equations × 2, requirements × 1 |
| models/tube-clamp.fcad | (whole) | CaptureFailed | features × 4, sketches × 2, requirements × 1 |
| models/tube-clamp.fcad | base | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/tube-clamp.fcad | cap | CaptureFailed | features × 2, sketches × 1, requirements × 1 |
| models/vase.fcad | (whole) | CaptureFailed | features × 6, sketches × 1 |
| models/vase.fcad | vase | CaptureFailed | features × 6, sketches × 1, requirements × 1 |
| site/demos/barrel-hinge/model.fcad | (whole) | CaptureFailed | features × 5, sketches × 1 |
| site/demos/barrel-hinge/model.fcad | hinge | CaptureFailed | features × 5, sketches × 1 |
| site/demos/sensor-enclosure/model.fcad | (whole) | CaptureFailed | features × 4, sketches × 2, equations × 2, requirements × 1 |
| site/demos/sensor-enclosure/model.fcad | base | CaptureFailed | features × 2, sketches × 1, equations × 2, requirements × 1 |
| site/demos/sensor-enclosure/model.fcad | lid | CaptureFailed | features × 2, sketches × 1, equations × 1, requirements × 1 |
| site/demos/spur-gears/model.fcad | (whole) | CaptureFailed | features × 7, sketches × 3, equations × 4, requirements × 2 |
| site/demos/spur-gears/model.fcad | frame | CaptureFailed | features × 3, sketches × 1, equations × 3, requirements × 2 |
| site/demos/spur-gears/model.fcad | pinion | CaptureFailed | features × 2, sketches × 1, requirements × 2 |
| site/demos/spur-gears/model.fcad | wheel | CaptureFailed | features × 4, sketches × 1, equations × 2, requirements × 2 |
| site/demos/wall-bracket/model.fcad | (whole) | CaptureFailed | features × 7, sketches × 1, equations × 1 |
| site/demos/wall-bracket/model.fcad | bracket | CaptureFailed | features × 7, sketches × 1, equations × 1 |

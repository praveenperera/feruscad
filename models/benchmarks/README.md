# Printable assembly benchmarks

These four designs use millimeters and the default printer profile. Print the
parts in the model 3MF. The STEP assembly also includes reference parts and
the light path used to check the filter wheel.

| Model | Printed parts | STEP solids | Assembly |
| --- | ---: | ---: | --- |
| [Screw-lid bin](screw-lid-bin.fcad) | 2 | 2 | Print the bin upright and the lid upside down. Turn the lid down to the shoulder. |
| [Gusseted motor bracket](gusseted-motor-bracket.fcad) | 1 | 10 | Print on the base with supports in the horizontal bores. Fit a NEMA 17 motor with a 22 mm pilot and four M3 × 10 screws on a 31 mm square, into threads 4.5 mm deep. The base takes four M5 × 16 hex bolts, for a mounting surface with M5 threads. |
| [Filter wheel](filter-wheel.fcad) | 3 | 11 | Print the pockets up. Fit four 20 mm filters and an externally supported 8 mm D shaft. Secure the collar with an M3 × 8 button head screw in the end of the shaft, tapped M3 to a depth of 8 mm. Lift out the 4.4 mm index pin, turn the wheel 90°, then put the pin back. |
| [Geared drive](geared-drive-housing.fcad) | 5 | 12 | Print the cover upside down. Use two M3 × 6 button head screws on 24 mm centers for the motor, into threads 5 mm deep. The motor needs a 5 mm D shaft, 4.5 mm across the flat, that reaches 10 mm out of its face. Push the pinion onto the shaft with the flats in line. Fit the output gear pin up, put the shuttle over the pin, then fasten the cover with four M3 × 10 button head screws. They pass through 3.4 mm holes and cut their threads in the 2.6 mm pilot holes of the bosses. |

## What the checks cover

- The lid must stop within 1.2 mm when pulled straight up. The opening check
  turns it three times at 5 mm per turn to lift it clear of the neck. It
  permits contact at the shoulder and uses the 0.02 mm contact tolerance
  throughout the motion. A separate check measures the gap after a 0.4 mm lift.
- The bracket and drive use the motor and screw solids to check the mounting
  holes. Each motor screw must hold by at least 3 mm of thread in the motor
  and stop at least 0.5 mm short of the end of its hole. Four M5 bolts must
  sit on the base of the bracket and pass through their holes with room on
  every side. The bracket must contain a 5 mm gusset on each side and 6 mm
  of stock across a section of both legs. These checks give no load rating.
- The filters must sit on their seats. At each index position, a 13.6 mm
  cylinder must pass through the window and wheel to the glass. The pin
  must stop the wheel within 2°. With the pin out, the wheel, filters,
  shaft, collar and end screw must clear the base through a quarter turn.
  The end screw must pass through the collar and hold in the shaft.
- The flat of the motor shaft must stop the pinion within 5° either way
  without help from the output gear. The housing below and a boss on the
  cover above must keep the pinion within 0.55 mm along the shaft.
- The finished 18 and 30 tooth gears turn together through a full turn of
  the output, with at least 0.2 mm between them and to the housing. At 150
  places of that turn, the output gear is turned 1° ahead and 1° behind. Its
  teeth must run into those of the pinion each time, so a missing tooth on
  either gear fails. The 150 places are samples.
- The full shuttle stroke must clear the housing and cover. A second motion
  takes the drive pin from one end of its slot to the other with at least
  0.28 mm of room. Each of these two motions moves the shuttle alone, and no
  check turns the gears and the shuttle together. At full extension the pin
  must enter the slot by at least 3 mm and stop the shuttle within 0.5 mm.
- Ledges must reach under both ends of the shuttle for the full stroke and
  stop it within 0.45 mm when it drops. The journal must reach through at
  least 5 mm of the output gear.
- The four cover screws must pass freely through the cover, hold by at least
  4.5 mm of thread in the bosses and stop short of the bottom of the pilot
  holes. A hex key must reach each head.

Measure fits on your printer and test the bracket under the intended load
before use.

## Run the checks

From the repository root, run the suite or inspect one model.

```sh
cargo test -p feruscad-cli --test benchmarks -- --test-threads=2

model=models/benchmarks/filter-wheel.fcad
feruscad check "$model" --ends
feruscad test "$model"
feruscad export "$model" --out out/filter-wheel --step out/filter-wheel.step
```

The suite reads both exports back and checks part names, counts and volumes.
It checks for smooth STEP surfaces and makes vertical and horizontal cuts
through each imported solid with the Rust kernel. Each cut must leave 44% to
56% of the volume. The suite also changes one feature at a time and checks
that `feruscad check` rejects the fault for the expected reason.

## STEP cuts in Open Cascade

In OCP 7.9.3.1, all 33 solids in the bracket, wheel and drive assemblies
passed both cuts. Horizontal cuts and side holes also worked on the bin and
lid. Vertical cuts through the multi-turn thread cylinders still need the
STEP thread-band export fix. A cut can return a valid solid with almost
no change in volume.

For five vertical cuts that should remove material on the positive X side,
all five failed on the bin. On the lid, cuts at −9.3 and −4.3 mm failed,
and cuts at 0.137, 4.3 and 9.3 mm worked. Check the volume after each cut.

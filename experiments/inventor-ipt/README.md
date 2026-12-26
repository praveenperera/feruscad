# Native Inventor files, a feasibility trial

This crate writes Autodesk Inventor parts (`.ipt`) and assemblies (`.iam`) without Inventor. It also takes real files
apart and builds them again. **No program of Autodesk has opened what it writes**, so nothing here is a feature of
FerusCAD.

It is its own workspace. Nothing else in the repository depends on it.

```sh
cd experiments/inventor-ipt
cargo run -- write plate.ipt --assembly stack.iam   # the test plate, and two of them held by three constraints
cargo run -- write big.ipt --width 80 --round 5     # another size
cargo run -- survey some.ipt some.iam               # take real files apart, rebuild them, count what is known
cargo run -- set in.ipt out.ipt Width 75            # change one length in a file that Inventor saved
cargo test -- --test-threads=2
```

## How it is built

| Module | What it does |
| --- | --- |
| `graph` | The feature graph a part starts from: parameters, constrained sketches, features. Nothing in it is about Inventor |
| `design`, `records` | Turns a graph into design records in the layout of Inventor 2021 |
| `solid`, `sab` | The solid that belongs to the graph, as a kernel stream |
| `assembly`, `links` | Placed parts, constraints, and `UFRxDoc`, which names the files an assembly needs |
| `package`, `part`, `properties` | Identities, segment tables, property sets and the compound file |
| `document`, `rse` | Codecs that read a file, and refuse it if they would not write back the same bytes |
| `edit` | Changes one size in a real file and leaves every other record alone |
| `survey`, `tables` | Reports on real files |

## What is missing

`write` prints the list. In short: the graphics, browser, style and result segments of a part, and the names that tie
the fillet to its four edges. Independent readers see the fillet and its radius, but not which edges it rounds.

`set` does not update what depends on the size: other parameters that use it, the solid, and the graphics keep their
old values until Inventor updates the file.

## Which files it reads

`survey` rebuilt 512 real files (504 distinct), 391 parts and 121 assemblies, without losing a byte of content. They were
saved by Inventor 2014 to 2026. Files of 2026 pack their segments with Zstandard and older ones with zlib, and a
rebuilt file keeps its packing. `set` changed one length in 262 real parts of the same releases. `write` makes files of
Inventor 2021 only.

## Sources

The record layouts come from the public notes of [cadmpeg](https://github.com/cadmpeg/cadmpeg) (code under Apache-2.0,
notes under CC-BY-4.0), and from files that Inventor saved. `src/known_classes.rs` lists class identifiers from those
notes. No code was copied from GPL projects, and no Autodesk software, SDK or document that needs a licence was used.

Autodesk and Inventor are trademarks of Autodesk, Inc., which has nothing to do with this trial.

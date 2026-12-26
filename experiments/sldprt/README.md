# SLDPRT writer trial

Can FerusCAD write a native SOLIDWORKS part with sketches, dimensions and features that a person can edit? This crate writes one kind of part, so that somebody with SOLIDWORKS can find out. It isn't part of the FerusCAD workspace, and no other crate uses it.

**No file from this crate has been opened in SOLIDWORKS yet.** The checks below only show that the bytes have the right shape.

## Make the files

```sh
cargo run -- out
```

Open them in SOLIDWORKS 2021 SP5 or later, in this order. The first one that fails shows which part of the format is wrong.

| File | What is new in it | Volume after a rebuild |
|---|---|---|
| `0-seed-repacked.SLDPRT` | the seed, taken apart and packed again | that of the seed |
| `1-seed-without-padding.SLDPRT` | no gaps between the streams | that of the seed |
| `2-plate-hole.SLDPRT` | a new tree: a 60 × 40 × 12 mm plate with a 10 mm hole | 27,857.5 mm³ |
| `3-plate-hole-fillet.SLDPRT` | a 3 mm fillet on the four upright edges | 27,764.8 mm³ |
| `4-other-sizes.SLDPRT` | other sizes, and two rounded edges | 13,790.1 mm³ |

Press Ctrl+Q for a full rebuild first. Until then, SOLIDWORKS may show the body of the seed, because the file still holds it.

## How it works

- `ir.rs` has the plate: sketches with relations and driving dimensions, then the features in a fixed order
- `sketch.rs` and `feature.rs` write each feature as SOLIDWORKS does, with the names of the faces and edges that it uses
- `archive.rs` keeps the numbers of classes and objects, which every reference in the file depends on
- `container.rs` reads and writes the outer file, which is a ZIP file with changed signatures and names
- `author.rs` puts the new tree into a seed file and updates the streams that list the features

## What still comes from the seed

- the file id and the signatures. Nobody has published how one follows from the other
- the document settings, planes, views and materials
- the solid body, the triangles and the previews. They show the shape of the seed until SOLIDWORKS rebuilds the part

## Checks

`cargo test` compares the sketch and the boss with bytes that SOLIDWORKS wrote for the same features. It lists each byte that differs, with the reason. There is no free part with the same cut or fillet, so these were compared by hand with public parts that can't be copied here. One test keeps the length of the cut at that of the real ones.

## Sources

- The parts in `seeds` come from the [cadmpeg corpus](https://github.com/cadmpeg/cadmpeg) under CC0-1.0. Its contributor made them with SOLIDWORKS 2021
- The `.classes` files list the class numbers in those parts. They were read with a changed copy of cadmpeg (Apache-2.0)
- The order of many fields follows [`docs/formats/sldprt.md`](https://github.com/cadmpeg/cadmpeg/blob/main/docs/formats/sldprt.md) by the cadmpeg contributors, under CC-BY-4.0. This crate states it in its own words and code

SOLIDWORKS is a trademark of Dassault Systèmes. This project has no connection with them.

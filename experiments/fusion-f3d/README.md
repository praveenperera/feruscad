# Fusion `.f3d` writer experiment

Can FerusCAD write an Autodesk Fusion part that keeps its sketch, sizes and timeline, in Rust alone?
Partly. No file from here has been opened in Fusion yet, so treat every result as unproven there.

The test part is a 60 x 40 x 12 mm plate with a 10 mm hole and 3 mm round corners.

| Variant | What the file keeps |
|---|---|
| `one-sketch` | One sketch with 23 rules and seven named sizes, one extrusion, and the right solid |
| `cut-after-marker` | The block. The rolled back cut is left out |
| `features` | Either the right solid as one item without a recipe, or a recipe without hole, fillet and solid |
| `features-after-marker` | The block and the sketch of the hole. Hole and fillet are left out |

Each variant is written twice. `solid` keeps the finished shape when a step cannot be stored, and
`recipe` keeps the timeline.

## Run it

```sh
cd experiments/fusion-f3d
cargo run -- write out
cargo run -- inspect out/one-sketch.recipe.f3d
cargo test
```

The first build is slow, as it fetches and compiles [cadmpeg](https://github.com/cadmpeg/cadmpeg)
(Apache-2.0), which does the encoding. This crate has its own workspace, so no FerusCAD crate
depends on it.

## How it works

- `recipe.rs` holds sketches, rules, sizes and steps as typed data
- `benchmark.rs` states the plate in the four ways above
- `lower.rs` turns a recipe and a FerusCAD solid into cadmpeg's model
- `archive.rs` writes the file, reads it back and measures its solid

## What stands in the way

- cadmpeg writes no hole or fillet items, and no item that changes an earlier solid
- It writes no joints and no placed parts
- It leaves the table that finds parameters by name empty, without a warning. Files from Fusion list
  every parameter there, so named sizes may be missing or broken in Fusion
- Autodesk's terms restrict study of its file format. Get legal advice before shipping a writer

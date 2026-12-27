# Experimental formats in the browser converter

The [converter](convert.md) also opens and writes some formats that only have a tested subset. They need no setting.
The page marks them as experimental and shows their limits beside each plan and report.

Parasolid is the first of these formats. It has a module of its own, which loads when you open an XT or XB file, or
choose one as the output for a STEP file. Opening the page loads no module. Parasolid is a trademark of Siemens, which
has no connection to FerusCAD.
**No licensed Parasolid kernel has read or checked these files.** Open an output in your own CAD program and
check it there before you rely on it.

| Input | Output | What changes |
| --- | --- | --- |
| STEP or STP | XT (`.x_t`) or XB (`.x_b`) | Lengths become meters. Repeated parts share one body. Nested groups become placed parts. |
| XT or XB | STEP (`.step`) | AP242 with exact surfaces. Lengths become millimeters. |
| XT or XB | GLB or binary STL | Curved surfaces become triangles, with the same limits as [STEP input](convert.md). |

## What is tested

- **Reading:** closed solids in schemas 12006, 13006 and 38101, and newer files that embed their changes to schema
  13006. Faces can be planes, cylinders, cones, spheres, tori and B-splines. Assemblies, names and plain colors are read
- **Writing:** closed solids with exact edges, as schema 13006 or 12006. Schema 12006 only has ASCII names, so other
  letters become `_`

## What is never in the output

- Feature history, parameters and sketches
- Mates between parts
- PMI, tolerances, materials and notes
- Sheet, wire and general bodies
- Attributes other than names and colors
- Exact intersection, offset, blend and foreign geometry

A body that needs one of these shapes is listed as **Incomplete** with the reason. The converter then refuses the
whole file. **Use all available items** leaves the incomplete bodies out, and the report names each one. The plan
and `report.json` also list every other change, such as a changed name or a flattened group.

STEP, XT and XB only get exact surfaces. Some rounds, such as one around the rim of a rod, lose their exact borders
when they are read. The converter refuses such a part by name instead of writing thousands of flat faces. Leave it
out of the selection, or make a GLB or STL.

After it writes a file, the converter reads it back and compares the number of bodies and copies and the
total volume. The preview shows the file that came back. This check uses FerusCAD's own reader, so the report says
`"native_kernel": "not_run"`.

Everything runs in a worker in your browser, with the same limits of 25 MiB and 500,000 triangles as other files.
**Cancel** stops the worker. The page sends no file contents, and there is no server fallback. The FerusCAD
command line does not have these formats yet, so the page shows no command for them.

## Build and check it

```sh
site/build-convert.sh
node crates/wasm/tests/browser_experimental.mjs
```

The browser check needs `playwright-core` and Chromium. Name a folder after the script to keep every download, so you
can open the files in other programs. The script makes two modules. `feruscad_wasm.wasm` has the standard formats
and no Parasolid code. `feruscad_parasolid.wasm` is the same crate with the Cargo feature `experimental-parasolid`.

## Add a format

1. Put an adapter under `crates/wasm/src/adapters/` that implements `ExperimentalAdapter`. A reader returns
   solids with their placements. It gets STEP, GLB, STL, selection, reports and the preview without more code
2. Give it a feature in `crates/wasm/Cargo.toml` that turns on `experimental`
3. List it in `ADAPTERS` and `FAMILIES` in `crates/wasm/src/experimental.rs`
4. Build its module in `site/build-convert.sh`, and add its endings and outputs to `families` in
   `site/convert/experimental.js` and to the page

`init` lists each format under `experimental_formats` with its endings, targets, tested subset and omissions. The page
takes the limits it shows from that list. `open` takes `"experimental": true`, which the page sets for these modules.
Without it, the files are refused as `experimental_disabled`, or as `experimental_unavailable` if the build has no
reader for them.

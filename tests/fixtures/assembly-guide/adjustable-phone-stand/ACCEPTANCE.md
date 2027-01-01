# Adjustable phone stand assembly guide

**Native automatic assembly guides and PDF export are planned features. The current CLI implements neither.** These acceptance criteria describe how to evaluate them using [the stand](stand.fcad).

A maker should be able to print the parts, buy the hardware and follow the checked order from one optional guide. Generate it from the evaluated design, placements, fits, hardware specifications, procedure and verification report used for export. Regenerate it when any of those inputs change. The snapshots are expected results only. Generation must work with those files removed.

## What a guide must show

1. Identify the design and evaluated sizes. Show each printed part once with its bed face and rotation. Keep reference parts in the assembly and off the print plate.
2. Show a labeled exploded overview. Give every instance a distinct callout, including identical washers. Each leader must reach the right part. Repeat the same numbers in the inventory and illustrations.
3. List purchased hardware by specification and quantity. Include thread and under-head length for the stand bolt, washer bore, outside diameter and thickness, and locknut thread, height and width across flats. List each tool with its size and the fastener it fits.
4. Show the initial base, then one numbered instruction and illustration per insertion. Highlight the incoming part, its direction of travel and its seat among the parts already installed. Keep later parts out of the way. Show applicable tools and any unresolved questions at the step where they matter.
5. Offer a downloadable `application/pdf` file for the same build. Open it offline and compare the sizes, illustrations, labels, order, print orientations, shopping list, tools, provenance and warnings with the guide. Text must be selectable and callouts readable at page size, without clipping or overlapping labels. An earlier PDF must never appear current after a change or failed build.

## Reproduce the design

From this directory, run the following command for each variant in [cases.json](cases.json), replacing `narrow` with its name.

```sh
feruscad export stand.fcad --file cases.json --variant narrow --out out --json
```

Read resolved sizes from **`out/narrow/report.json`** (substitute the variant name). Map each `inputs[].name` to its corresponding `inputs[].value`, including defaults. Keep unit strings. For the `incomplete` switch convert the strings `"false"` and `"true"` to JSON booleans `false` and `true` respectively. The CLI response on stdout describes input defaults and ranges. Use that response for part names, roles, procedure coverage and answers.

| Variant | Clamp width (mm) | Arm thickness (mm) | M6 length (mm) | Step 7 stroke (mm) |
| --- | ---: | ---: | ---: | ---: |
| [narrow](narrow.json) | 64 | 6 | 90 | 100 |
| [wide](wide.json) | 74 | 6 | 100 | 110 |
| `thicker` | 64 | 8 | 100 | 110 |
| `wide-thick` | 74 | 8 | 110 | 120 |
| `threshold` | 65.8 | 6 | 90 | 100 |
| `above` | 65.81 | 6 | 100 | 110 |
| [incomplete](incomplete.json) | 64 | 6 | 90 | 100 |

Choose the shortest of 90, 100 and 110 mm covering `width + 2 × thickness + 2 × 0.5 + 2 × 1.6 + 6 + 2` mm. The final terms are the retainer height and a design allowance. Measure from under the head. The modeled head adds 6 mm to overall length.

## Compare the guide

The linked snapshots define the version 1 comparison fields and types, separate from the CLI response. Compare JSON values ignoring object key order. Preserve array order. Use millimetres and degrees, with numeric dimensions within 0.001 of the expected value. Compare stock choices, quantities, identifiers and flags exactly.

| Field | Rule |
| --- | --- |
| `version`, `sizes` | Version 1. Compare top-level `sizes` with the resolved `inputs[].value` entries in `report.json` as described above. The design does not assign inputs to individual steps. |
| `parts`, `part_counts` | Keep design order and CLI `name` and `role`. Join to `parts.json` by `id`. Count each `printed` or `reference` instance once. The one-based position gives its `callout`. |
| `parts[].print` | For printed parts only, compare the evaluated local rotation before bed placement. Identity has no axis (`{"angle_deg": 0}`). Keep the axis and signed angle for nonzero quarter turns. Apply the rotation to the original solid independently of its assembly pose. Exported meshes may already include this rotation. |
| `report` | Copy stdout's `report.procedure_coverage` and project the matching `report.answers` order entry to `id`, `verdict` and `excepted`. Preserve warnings and limitations alongside the guide. |
| `steps` | Compare the ordered instruction facts below. |
| `stack` | Axial order from bolt head to retainer, independent of insertion order. |
| `hardware` | Group purchased instances by full specification in first occurrence order. Each name belongs to one row and `quantity` equals the length of its `parts`. Keep unidentified items separate. |
| `shopping_list`, `tools` | Resolve zero-based hardware row indices to sized purchase lines with quantities. List only identified purchases and tools used by at least one instruction. Resolve each tool by part name and show its kind, size, source and basis. |
| `missing_information` | Each entry identifies a missing fact by `code`, affected `parts` and one-based `step`. Omit unknown values and explain the flags in plain language. |

### Instruction facts

Compare each step and its `instruction` object with the snapshot. Check that the illustrated instruction and PDF convey those facts. Wording may vary.

- Match `part` to `ordered_parts` at the same index and resolve its callout. Number steps from one. Verify `direction` and `distance_mm` against the insertion. The start is the final position minus the distance times the direction unit vector.
- Check `action` and every `rests_on` or `seats_against` target against the authored fits with already installed parts. A seat can be declared in either order. For `stop`, show the intended target and motion as context only.
- For each reference part, resolve `hardware` as a zero-based row index, verify membership and show the known specification and per-step `quantity`. Sum quantities by row, including the pending retainer.
- At step 7, slide the bolt by hand through the 6.8 mm clearance holes in the arms and clamp. There is nothing to thread into yet.
- Resolve each `tool` index from zero in `tools`. At step 9, hold the bolt with the 5 mm hex key while tightening the identified locknut with the 10 mm wrench. Require confirmation of torque, engagement and tool clearance before tightening.

### Exploded view

Check the generated translations separately from the snapshots. Apply them only to the assembled poses in the overview. Preserve rotations, checked transforms and insertion paths.

- Along the hinge axis (+X), require strictly increasing X offsets in `stack` order, with the bolt on the left and retainer on the right. Keep the hinge parts coaxial. Separate the base below the arms along Z. Require a positive gap between every pair of translated world-space bounding boxes on at least one axis, including the entire bolt shaft.
- Match each exploded instance to its step by callout. Reveal parts in insertion order in the step views, starting with the base. Use the checked approach direction even when it differs from the overview displacement.
- Derive spacing deterministically from evaluated bounds. Measure the X span of the exploded hinge minus its assembled X span. This added span must increase from narrow to wide and from narrow to thicker, then increase again from either to wide-thick. Repeating identical inputs must reproduce all translations.

### Evidence and limits

`provenance` groups field paths by source. Paths through arrays apply wherever present. Hardware rows group specifications under their own tags. Tools carry their own `source`.

- **Supplied** facts come from inputs, authored procedure and print settings, explicit metadata or typed constructor arguments. Take standard hardware kinds from the typed helpers. Retain the evaluated `screw(.SocketHeadCap, .M6, length)` and `washer(.M6)` specifications alongside their solids. The ISO 7089 washer table supplies the 6.4 mm bore, 12 mm outside diameter and 1.6 mm thickness. A plain `reference(...)` carries no typed purchase specification.
- Until FerusCAD has a native `locknut(...)` helper, the locknut follows the same rule as other custom parts. Use explicit metadata or leave the specification unresolved. Never parse arbitrary part names to guess a kind or thread. For this fixture, supply explicit metadata identifying `left-friction-washer` and `right-friction-washer` as friction washers and `m6-locknut` as an M6 locknut. Leave `retainer` unresolved in `incomplete.json`.
- **Inferred** dimensions for custom solids come from geometry. Measure bore, outside diameter and axial thickness for both friction rings and the unidentified retainer, and flats and height for the hex body. A matching bore alone cannot identify a purchase. Other inferences include stack order from coaxial seats, M6 coarse pitch and the hex key from the socket head specification, and wrench size from the flats. Keep the basis visible.
- The authored fits are supplied. Infer each `rests_on` and `seats_against` target by combining those fits with the evaluated step order. Only already installed parts qualify.
- **Checked** fields record the verifier's results. Preserve the reported coverage and verdicts. Require `base_parts = ["base"]`, nine steps matching `ordered_parts`, empty `unlisted_parts` and `short_stroke_steps`, and an unexcepted `holds` order answer. Unknown coverage (`null`), omitted parts, short strokes or a failed order cannot yield a fully checked procedure. Preserve rigid groups and resolve playback indices through the actual scene parts.
- **Missing** facts include `torque`, `thread_engagement` and `tool_clearance` in every case. The smooth nut bore represents clearance. Bolt projection cannot establish thread engagement. Straight insertion checks cover neither driver swing nor wrench access. Never invent a setting or claim compression, tightening, removal, holding strength or continuous tilt from these checks.

## Refresh and failure cases

- Change narrow → wide → thicker → narrow without editing guide data. Recompute sizes, placements, exploded offsets, hardware, shopping list, strokes, instructions and PDF together. Keep counts, callouts, order and print orientations stable. Print the base down, left arm on its +X face, right arm on its −X face and clamp on its +Y back. Returning to narrow must reproduce the original comparison data.
- Set `incomplete=true`. Keep the retainer in the checks and drawing. Keep its quantity and measured dimensions, remove the locknut purchase, flag `hardware_spec` and `tool_size`, and stop at step 9 pending identification. No step uses a known tool, so return `tools: []`. Restoring the locknut clears only those two flags.
- Move the bolt step ahead of the clamp in a temporary copy. The descending clamp must clash with the shaft and block a verified export. Preserve overlap, clearance, insertion and export-order checks.

Guide generation imposes no part-count or mass caps. Keep the viewer declarative, with no JavaScript plugin API in `viewer.html` and no built-in AI reviewer.

# Convert CAD files in your browser

Open [the converter](https://feruscad.com/convert/) and choose one file, or drop it anywhere on the page.
Dropping another file replaces the current job and its downloads.
You can also try the sample drawing without a file.

| Input | Output | What changes |
| --- | --- | --- |
| STEP or STP | GLB | Curved surfaces become triangles. Repeated parts share a mesh. Nested groups become placed parts. GLB uses meters with Y up. |
| STEP or STP | Binary STL | Each placement contributes triangles to one file. Parts are not joined by a Boolean union. Names, colors and units are lost. Read the coordinates as millimeters with Z up. |
| DXF | SVG | Choose **Cut** for paths or **Picture** for display. The page origin and direction of the Y axis change. |
| SVG | DXF | The writer uses millimeters. Styles can change and some elements can be omitted. |

## Check the plan

1. Check the scale. STEP supplies its own units. If a drawing has no scale, choose the unit of one coordinate. For example, choose **in** if a distance of 1 means one inch.
2. Check the counts. A part can have several placements. **Incomplete** means the reader found an item it cannot use. **Unknown** means the reader could not determine the contents. Missing references stay unresolved.
3. Choose a target. To export a subset, select parts, individual placements or layers. If a whole assembly is incomplete, use **Use all available items** to leave out the missing items. Review any STEP repairs before you accept them.
4. Read the plan. It lists where each property came from, what will change, and any available remedy. Select **Convert** to write and check the result.
5. Drag to turn a mesh or move a drawing. Use the wheel or the zoom buttons to change the view. Download the file and **report.json** separately.

The report uses `feruscad.exchange` version 1. A plan has no output. A written report includes the result of reading the output back. This check does not verify design requirements or printability. The mesh preview uses neutral shading. For DXF the preview is an SVG made from the output. The drawing preview darkens the lines for visibility. The downloaded SVG keeps the original stroke widths and colors.

## Privacy and limits

The browser requests the page, fonts, scripts and WebAssembly module from the same site.
Conversion runs in a local worker. The converter sends no file contents, names, previews or analytics.
It does not fetch external parts. The report can include file and part names. The command you copy includes the file name.

The browser accepts up to 25 MiB and 500,000 triangles across the selected placements.
A complex file can exhaust browser memory before either limit. During a job, **Cancel** stops the worker and clears the job.
If the worker stops unexpectedly, you can still copy the local command.
The local CLI accepts files up to 64 MiB. For larger files, export a smaller selection from the source application first.
There is no server fallback.

## Use the local command

With [FerusCAD installed](install.md), open a shell in the folder with the file.
Copy the command on the page or use these examples.

```sh
feruscad inspect motor.step --json
feruscad convert motor.step --to glb -o motor.glb
feruscad convert motor.step --to stl -o plug.stl --select body-2 --report report.json
feruscad convert plate.dxf --to svg -o plate.svg --unit mm --svg-look cut
feruscad convert plate.svg --to dxf -o plate.dxf
```

Use `--dry-run --json` to read the plan first. The CLI has its own limits and uses the same readers and writers.
It cannot recover a missing part.

To serve a local copy, install the Rust target with `rustup target add wasm32-unknown-unknown`
and run `site/build-convert.sh` from the repository root. Serve the whole `site/` folder over HTTP.
The generated module is excluded from Git. See [the site instructions](../site/README.md).

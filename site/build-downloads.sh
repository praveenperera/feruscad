#!/usr/bin/env bash
# FERUSCAD=/path/to/feruscad site/build-downloads.sh site/demos/phone-stand out/phone-stand
# Requires Bash and jq. Use a separate output folder for each demo.
set -euo pipefail
export LC_ALL=C
[[ $# == 2 ]] || { echo "usage: $0 DEMO_DIR OUTPUT_DIR" >&2; exit 2; }
bin=${FERUSCAD:-${FERUSCAD_BIN:-feruscad}}
demo=$(cd -- "$1" && pwd -P)
slug=${demo##*/}
[[ $slug =~ ^[a-zA-Z0-9_-]+$ && -f $demo/model.fcad ]] || exit 2
mkdir -p -- "$2"
out=$(cd -- "$2" && pwd -P)
[[ $demo != "$out" ]] || { echo "use a separate output directory" >&2; exit 2; }
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/files"
source_file=$work/$slug.fcad
cp "$demo/model.fcad" "$source_file"
if [[ -f $demo/printer.json ]]; then cp "$demo/printer.json" "$work"; fi

# A successful inspect can still describe missing shapes. Require complete occurrences.
readback() {
    local file=$1 format=$2 count=$3
    local -a args=()
    if [[ $format == stl ]]; then args=(--unit mm); fi
    [[ -s $file ]] && "$bin" inspect "$file" --json "${args[@]}" |
        jq -e --arg format "$format" --argjson n "$count" '
            .format == $format and .occurrences == {known:$n,incomplete:0,unknown:0}
            and (.items | length > 0 and all(.missing == null))' >/dev/null
}

record() {
    local file=$1 format=$2 class=$3 part=${4:-}
    cp "$file" "$work/files/"
    jq -cn --arg file "${file##*/}" --arg format "$format" --arg edit "$class" --arg part "$part" '
        {file:$file,format:$format,editability:$edit,native_verified:false}
        + (if $part != "" then {part:$part} else {} end)
        + (if $format == "step" then {schema:"AP242"} else {} end)' >> "$work/entries"
}

# Use a fresh export directory for each attempt, including retries after a refusal.
export_design() {
    local folder
    folder=$(mktemp -d "$work/export.XXXXXX")
    "$bin" export "$source_file" --json --out "$folder/model" "$@" > "$work/result" &&
        jq -e '.ok == true' "$work/result" >/dev/null
}

export_design
cp "$work/result" "$work/model.json"
model=$(jq -er '.export.folder' "$work/model.json")
jq -e '.parts | length > 0 and all(.role == "printed" and (.name | test("^[a-zA-Z0-9_-]+$")))' "$work/model.json" >/dev/null
mapfile -t parts < <(jq -r '.parts[].name' "$work/model.json")
count=${#parts[@]}
# Count occurrences, not distinct STEP definitions. Four gears can share one definition,
# while both leaves of a print-in-place hinge belong to a single printable part.
body_counts=$(jq -ec '
    (.report.answers | map(select(.verdict=="holds" and (.id | startswith("bodies:"))))
        | map({key:.id, value:(.measured | tonumber)}) | from_entries) as $counts
    | .parts | map({key:.name,value:$counts["bodies:" + .name]}) | from_entries
    | select(all(.[]; type=="number" and . > 0))' "$work/model.json")
bodies=$(jq -er 'add' <<< "$body_counts")
cmp "$source_file" "$demo/model.fcad"
record "$source_file" fcad source
plate_3mf=$(jq -r '
    .export.files[]? | select(endswith(".3mf") and (endswith("/assembly.3mf") | not) and (test("/plate-[0-9]+\\.3mf$") | not))
' "$work/model.json" | head -n 1)
if [[ -z $plate_3mf ]]; then plate_3mf=$model/$slug.3mf; fi
if [[ -f $plate_3mf ]]; then
    cp "$plate_3mf" "$work/$slug.3mf"
    if readback "$work/$slug.3mf" 3mf "$count"; then
        record "$work/$slug.3mf" 3mf mesh
    else
        echo "warn: $slug 3mf failed readback ($plate_3mf)" >&2
    fi
else
    echo "warn: $slug build-plate 3mf missing ($plate_3mf)" >&2
fi

# Conversion reports describe geometry instead of using the CAD history field.
convert_whole() {
    local input=$1 format=$2 file=$3 expected=$4
    local n=$expected
    if [[ $format == stl ]]; then n=1; fi # STL flattens the complete selection
    "$bin" convert "$input" --to "$format" --out "$file" --json > "$work/converted" &&
        jq -e --arg format "$format" --argjson n "$expected" '
            .status == "written" and .target.format == $format and
            .selection.kind == "whole" and .selection.occurrences == $n and .selection.excluded == [] and
            ($format == "stl" or .target.geometry == "fixed_brep")' "$work/converted" >/dev/null &&
        readback "$file" "$format" "$n"
}

# Export bed-oriented printable STLs from parts/<part>.stl instead of flattening assembly.3mf.
if ((count == 1)); then
    part_stl=$model/parts/${parts[0]}.stl
    if [[ -f $part_stl ]]; then
        cp "$part_stl" "$work/$slug.stl"
        if readback "$work/$slug.stl" stl 1; then
            record "$work/$slug.stl" stl mesh
        else
            echo "warn: $slug stl failed readback ($part_stl)" >&2
        fi
    else
        echo "warn: $slug printable stl missing ($part_stl)" >&2
    fi
else
    for part in "${parts[@]}"; do
        part_stl=$model/parts/$part.stl
        if [[ -f $part_stl ]]; then
            if readback "$part_stl" stl 1; then
                record "$part_stl" stl mesh "$part"
            else
                echo "warn: $slug $part stl failed readback ($part_stl)" >&2
            fi
        else
            echo "warn: $slug $part printable stl missing ($part_stl)" >&2
        fi
    done
fi

step=$work/$slug.step
fcstd=$work/$slug.FCStd
if export_design --step "$step" --step-schema ap242 &&
    jq -e '.export.step | .schema=="AP242" and .bodies > 0' "$work/result" >/dev/null &&
    readback "$step" step "$bodies"; then
    record "$step" step fixed_solid
    for ext in xt xb; do
        file=$work/$slug.x_${ext#x}
        if convert_whole "$step" "$ext" "$file" "$bodies"; then
            record "$file" "$ext" fixed_solid
        else
            echo "warn: $slug $ext conversion or readback failed" >&2
        fi
    done
else
    echo "warn: $slug step export or readback failed" >&2
fi

# FreeCAD feature documents can require a native recompute before any shape is readable.
if export_design --fcstd "$fcstd" &&
    class=$(jq -er '.export.fcstd_history.editability | select(.=="editable_history" or .=="editable_history_with_lost_sizes" or .=="numeric_features" or .=="numeric_and_fixed" or .=="fixed_solid")' "$work/result") &&
    readback "$fcstd" fcstd "$bodies"; then
    record "$fcstd" fcstd "$class"
elif [[ -f $work/files/$slug.step ]]; then
    rm -f "$fcstd"
    if convert_whole "$step" fcstd "$fcstd" "$bodies"; then
        record "$fcstd" fcstd fixed_solid
    else
        echo "warn: $slug fcstd fallback conversion or readback failed" >&2
    fi
fi

# A writer can refuse a multi-solid part. Retry separately so one refusal cannot hide another format.
part_files() {
    local part=$1 stem=$2 solids=$3 format file class label=
    shift 3
    local -a args=(--cad-part "$part")
    if ((count > 1)); then label=$part; fi
    for format in "$@"; do args+=("--$format" "$work/$stem.$format"); done
    if ! export_design "${args[@]}"; then
        if (($# > 1)); then
            for format in "$@"; do part_files "$part" "$stem" "$solids" "$format"; done
        else
            jq -r --arg part "$part" --arg fmt "$1" '
                (.problems[]?, .export.problem) | select(.message)
                | "\($part) \($fmt): \(.message)"' "$work/result" >&2
        fi
        return 0
    fi
    for format in "$@"; do
        file=$work/$stem.$format
        if class=$(jq -er --arg part "$part" --arg format "$format" --arg file "$file" '
            .export.cad[] | select(.part==$part and .format==$format and .path==$file)
            | .editability | select(.=="editable_history" or .=="editable_history_with_lost_sizes" or .=="checked_intermediate_solid" or .=="fixed_solid")' "$work/result") &&
            readback "$file" "$format" "$solids"; then
            record "$file" "$format" "$class" "$label"
        else
            echo "warn: $slug $part $format failed editability filter or readback" >&2
        fi
    done
}
for part in "${parts[@]}"; do
    stem=$slug
    if ((count > 1)); then stem=$part; fi
    solids=$(jq -er --arg part "$part" '.[$part]' <<< "$body_counts")
    part_files "$part" "$stem" "$solids" f3d sldprt ipt
done

jq -s --arg slug "$slug" --args '
    map(if .format == "fcad" then . + {scope:"source"}
        elif .part then . + {scope:"part"}
        elif ($ARGS.positional | length) == 1 then . + {scope:"part",part:$ARGS.positional[0]}
        else . + {scope:"assembly"} end)
    | {slug:$slug,native_verified:false,downloads:.}' "${parts[@]}" < "$work/entries" > "$work/downloads.json"
find "$out" -mindepth 1 -maxdepth 1 -type f -delete
cp "$work/files/"* "$out/"
cp "$work/downloads.json" "$out/"

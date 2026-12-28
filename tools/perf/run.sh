#!/usr/bin/env bash
# compare two frozen CLI binaries on identical inputs
set -euo pipefail
export LC_ALL=C CUDA_VISIBLE_DEVICES="" RAYON_NUM_THREADS=2
root=$(cd "$(dirname "$0")/../.." && pwd)
tools=$root/tools/perf
ref=$(realpath "${1:?reference binary}")
candidate=$(realpath "${2:?candidate binary}")
out=$(realpath -m "${3:?new results directory}")
corpus=$(realpath "${4:?local cadmpeg corpus directory}")
pairs=${5:-10}
[[ $pairs =~ ^[1-9][0-9]*$ ]] || exit 2
pool_sizes=(1 2)
[[ ${PERF_MAX_WORKERS:-2} =~ ^(2|4)$ ]] || exit 2
if [[ ${PERF_MAX_WORKERS:-2} == 4 ]]; then
    [[ $(hostname -s) != forge && $(nproc) -ge 4 ]] ||
        { echo 'Four workers require four available CPUs outside Forge' >&2; exit 2; }
    pool_sizes+=(4)
fi
if [[ $(hostname -s) == forge ]]; then
    group=/sys/fs/cgroup$(awk -F: '$1 == 0 { print $3; exit }' /proc/self/cgroup)
    [[ $(<"$group/memory.max") == 6442450944 && $(<"$group/memory.swap.max") == 0 ]] ||
        { echo 'Run under the 6 GiB memory wrapper' >&2; exit 2; }
fi
mkdir "$out"
cd "$out"
sha256sum "$ref" "$candidate" > binaries.sha256
mkdir inputs A B
(cd inputs && bash "$tools/fixtures.sh" "$ref" "$root" "$corpus")
sha256sum inputs/* > inputs.sha256
cat /proc/loadavg /proc/self/status > host.txt
uname -a >> host.txt
lscpu >> host.txt
# a separate working directory keeps the CLI paths in each report identical
for version in A B; do cp -l inputs/* "$version/"; done

digest() { sha256sum "$1" | cut -d' ' -f1; }

measure() (
    local version=$1 bin=$ref status=0 expected=0 artifact=none
    shift
    [[ $version == A ]] || bin=$candidate
    cd "$version"
    if [[ $kind == edit || $kind == invalid ]]; then
        cp "$source" edit.fcad
    fi
    if [[ $kind == invalid || $kind == unsupported ]]; then expected=1; fi
    if [[ $kind == convert ]]; then rm -f "$target"; fi
    export RAYON_NUM_THREADS=$workers
    # keep microseconds for short checks. Bash TIMEFORMAT can print a colon on rollover
    start=${EPOCHREALTIME/./}
    /usr/bin/time -q -f '%U %S %M' -o usage "$bin" "$@" --json >reply.json 2>error || status=$?
    elapsed=$((${EPOCHREALTIME/./} - start))
    if (( status != expected )) || [[ -s error ]]; then
        cat error >&2
        head -c 500 reply.json >&2
        exit 1
    fi
    read -r user sys rss <usage
    (( elapsed > 0 && rss > 0 ))
    case "$kind" in
        check|edit)
            jq -e --argjson n "$parts" '.ok and (.parts|length)==$n and (.report.digest|test("^[0-9a-f]{64}$"))' reply.json >/dev/null ;;
        invalid)
            jq -e '.ok==false and .report==null and any(.problems[]; .code=="refused" and .message=="corner clearance")' reply.json >/dev/null ;;
        test)
            jq -e '.ok and .counts=={pass:2,fail:0,not_clear:0} and (.tests|length)==2 and all(.tests[]; .status=="pass")' reply.json >/dev/null ;;
        convert)
            [[ -s $target ]]
            jq -e --argjson size "$(stat -c %s "$target")" '.status=="written" and .checks.output_readback=="passed" and .artifact.bytes==$size' reply.json >/dev/null
            artifact=$(digest "$target") ;;
        unsupported)
            [[ ! -e unsupported.stl ]]
            jq -e '.status=="refused" and .code=="invalid_input" and (.message|contains("unsupported partition schema")) and .artifact==null' reply.json >/dev/null ;;
    esac
    # preserve every non-timing byte, including float spellings and field order
    sed -E 's/"(check|build|verify)_ms":[0-9.eE+-]+/"\1_ms":0/g' reply.json > stable.json
    if (( pair == 0 )) && [[ $version == A ]]; then
        cp stable.json "../$name.json"
        echo "$artifact" > "../$name.sha256"
    fi
    cmp "../$name.json" stable.json
    [[ $artifact == "$(<"../$name.sha256")" ]]
    jq -c --arg case "$name" --arg version "$version" --argjson pair "$pair" \
        --argjson workers "$workers" --argjson elapsed "$elapsed" --argjson user "$user" \
        --argjson sys "$sys" --argjson rss "$rss" --arg result "$(digest stable.json)" --arg artifact "$artifact" \
        '{case:$case,version:$version,pair:$pair,workers:$workers,ms:($elapsed/1000),
          user_ms:($user*1000),system_ms:($sys*1000),rss_kib:$rss,build_ms,verify_ms,
          design:.report.digest,result:$result,artifact:$artifact}' reply.json >> ../runs.jsonl
)

run_case() {
    local name=$1 kind=$2 workers=$3 count=$pairs
    shift 3
    echo "$name" >&2
    # the short stroke is the primary comparison on the busy build host
    if [[ $name == gear-edit ]]; then count=$((3 * pairs)); fi
    for ((pair=0; pair<=count; pair++)); do
        order=(A B)
        if (( pair > 0 && pair % 2 == 0 )); then order=(B A); fi
        for version in "${order[@]}"; do measure "$version" "$@"; done
        if [[ $name == gear-edit ]] && (( pair % 3 == 0 )); then
            (
                candidate=$ref
                name=gear-control
                pair=$((pair / 3))
                for version in "${order[@]}"; do measure "$version" "$@"; done
            )
        fi
    done
}

for row in 'wheel filter-wheel 11 pocket=3mm' 'gear geared-drive-housing 12 throw=7mm' \
           'track marble-track 3 high=65mm' 'plate plate 1 width=63mm'; do
    read -r model file parts change <<< "$row"
    run_case "$model-base" check 2 check "$file.fcad"
    run_case "$model-edit" check 2 check "$file.fcad" "$change"
    jq -es '.[0].report.digest != .[1].report.digest' "$model-base.json" "$model-edit.json" >/dev/null
done
cmp gear-edit.json gear-control.json
parts=2
for variant in original comment spare; do
    source=$variant.fcad
    run_case "$variant" edit 2 check edit.fcad
done
source=original.fcad
run_case affected edit 2 check edit.fcad corner=3.25mm
run_case invalid invalid 2 check edit.fcad corner=4mm
jq -es '.[0].report.digest==.[1].report.digest and
    .[0].parts[0]==.[2].parts[0] and .[0].parts[1]!=.[2].parts[1] and
    .[0].parts[0]!=.[3].parts[0] and
    ([.[0,2,3].report.digest]|unique|length)==3' original.json comment.json spare.json affected.json >/dev/null

kind="test"
for ((pair=0; pair<=pairs; pair++)); do
    order=(A B)
    if (( pair > 0 && pair % 2 == 0 )); then order=(B A); fi
    for version in "${order[@]}"; do
        # reverse pool order on the second side to balance warm caches
        for i in "${!pool_sizes[@]}"; do
            index=$i
            if [[ $version != "${order[0]}" ]]; then index=$((${#pool_sizes[@]} - 1 - i)); fi
            workers=${pool_sizes[index]}
            name=wheel-test-$workers
            measure "$version" test filter-wheel.fcad
            cmp wheel-test-1.json "$name.json"
        done
    done
done
for row in 'ipt-step part.ipt out.step' 'step-ipt part.step out.ipt' 'sldprt-stl bracket.sldprt out.stl' \
           'f3d-step torus.f3d out.step' 'stl-3mf grid.stl out.3mf' '3mf-stl grid.3mf out.stl'; do
    read -r conversion input target <<< "$row"
    unit=()
    if [[ $input == grid.stl ]]; then unit=(--unit mm); fi
    run_case "$conversion" convert 2 convert "$input" "${unit[@]}" -o "$target"
done
run_case schema-refusal unsupported 2 convert schema.sldprt -o unsupported.stl
sha256sum --check --status inputs.sha256
sha256sum --check --status binaries.sha256
cat /proc/loadavg >> host.txt
jq -s --argjson count "$pairs" --argjson cases "$((21 + ${#pool_sizes[@]}))" \
    -f "$tools/summary.jq" runs.jsonl > summary.json

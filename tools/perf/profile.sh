#!/usr/bin/env bash
# collect samples separately so profiling overhead stays out of the paired results
set -euo pipefail
export LC_ALL=C CUDA_VISIBLE_DEVICES="" RAYON_NUM_THREADS=2
ref=$(realpath "${1:?reference binary}")
candidate=$(realpath "${2:?candidate binary}")
if [[ $(hostname -s) == forge ]]; then
    group=/sys/fs/cgroup$(awk -F: '$1 == 0 { print $3; exit }' /proc/self/cgroup)
    [[ $(<"$group/memory.max") == 6442450944 && $(<"$group/memory.swap.max") == 0 ]] ||
        { echo 'Run under the 6 GiB memory wrapper' >&2; exit 2; }
fi
cd "${3:?completed comparison directory}"
[[ -s summary.json ]]
sha256sum --check --status inputs.sha256
cmp <(awk '{print $1}' binaries.sha256) <(sha256sum "$ref" "$candidate" | awk '{print $1}')
mkdir profiles
cd profiles
cp -l ../inputs/* .
cp original.fcad edit.fcad
"$ref" test geared-drive-housing.fcad --filter short --json > short.json
jq -e '.ok and .counts.pass==1 and .tests[0].name=="short stroke"' short.json >/dev/null

profile() {
    local name=$1 expected=$2
    shift 2
    local prefix=$version-$name
    MIMALLOC_SHOW_STATS=1 gprofng collect app -a off -p 2 -o "$prefix.er" \
        "$bin" "$@" --json > "$prefix.log" 2> "$prefix.stats"
    # gprofng prints a setup message before the one-line CLI report
    tail -n 1 "$prefix.log" | sed -E 's/"(check|build|verify)_ms":[0-9.eE+-]+/"\1_ms":0/g' | cmp - "$expected"
    gprofng display text -limit 300 -functions -metrics i.totalcpu -functions "$prefix.er" > "$prefix.cpu"
}
for version in A B; do
    bin=$ref
    if [[ $version == B ]]; then bin=$candidate; fi
    profile housing short.json test geared-drive-housing.fcad --filter short
    profile plate ../affected.json check edit.fcad corner=3.25mm
    profile wheel ../wheel-test-2.json test filter-wheel.fcad
    profile grid ../stl-3mf.json convert grid.stl --unit mm -o "$version.3mf"
    cmp grid.3mf "$version.3mf"
done

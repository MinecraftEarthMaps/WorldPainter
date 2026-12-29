#!/usr/bin/env bash
# Run from rust/ with MCEM imports available to PYTHON and nbtlib available to VERIFY.
set -eu
cache=${1:?Provide a populated MC Earth Maps cache directory}
base=$(mktemp -d target/complete-XXXXXXXX)
echo "$base"
for profile in bundled custom; do
    settings=()
    if [[ $profile == custom ]]; then settings+=(--custom); fi
    for i in 0 1; do
        order=(java hybrid)
        if ((i)); then order=(hybrid java); fi
        for mode in "${order[@]}"; do
            root="$base/$profile-$i-$mode"
            options=()
            if [[ $mode == hybrid ]]; then options+=(--native); fi
            "${PYTHON:-python3}" -u mcem/project.py "$root" --cache "$cache" --offline \
                "${settings[@]}" "${options[@]}" > "$root.log" 2>&1
            echo "$root"
        done
        "${VERIFY:-python3}" mcem/check.py "$base/$profile-$i-java" "$base/$profile-$i-hybrid"
    done
done

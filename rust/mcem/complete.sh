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
        order=(java rust)
        if ((i)); then order=(rust java); fi
        for mode in "${order[@]}"; do
            root="$base/$profile-$i-$mode"
            driver=project
            if [[ $mode == java ]]; then driver=reference; fi
            "${PYTHON:-python3}" -u mcem/"$driver".py "$root" --cache "$cache" --offline \
                "${settings[@]}" > "$root.log" 2>&1
            echo "$root"
        done
        "${VERIFY:-python3}" mcem/diff.py "$base/$profile-$i-java" "$base/$profile-$i-rust"
    done
done

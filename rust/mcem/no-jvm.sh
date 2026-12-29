#!/usr/bin/env bash
# Linux smoke test of the complete, authenticated MCEM generation path.
set -euo pipefail
cache=${1:?Supply a populated MCEM cache}
shift
python=$(command -v "${PYTHON:-python3}")
root=$(mktemp -d target/no-jvm-XXXXXXXX)
echo "$root"
mkdir "$root/empty"
strace -f -s 1024 -e trace=execve,execveat,openat -o "$root/trace" \
    -E "PATH=$PWD/$root/empty" -E "JAVA_HOME=$PWD/$root/empty" \
    "$python" -u mcem/project.py "$root/project" --cache "$cache" --offline "$@" \
    > "$root/generate.log" 2>&1
grep -Eq 'execve\("[^"]*/mcem-native",.* = 0$' "$root/trace"
if grep -Eq 'execve(at)?\([^"]*"([^"]*/)?java(w)?(\.exe)?"|libjvm\.so|\.jar"' "$root/trace"; then
    echo "Unexpected Java access in generation trace" >&2
    exit 1
fi
test -s "$root/project/saves/Sogndal/dimensions/minecraft/overworld/region/r.0.0.mca"
echo "Native process observed, no Java executable, libjvm or JAR access"

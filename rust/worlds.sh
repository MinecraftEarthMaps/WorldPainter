#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
lib=${WP_LIB:-../../MCEarthMaps/src/mc_earth_maps/resources/worldpainter/lib}
[[ -f "$lib/JNBT.jar" ]] || { echo 'Set WP_LIB to the MC Earth Maps WorldPainter lib directory' >&2; exit 1; }
cargo build --locked --release --bin wp-export
fetch() {
    if [[ ! -f "target/$1.jar" ]]; then
        curl -fsSL "https://repo.maven.apache.org/maven2/$2.jar" -o "target/$1.jar"
    fi
    echo "$3  target/$1.jar" | sha256sum -c -
}
fetch annotations org/jetbrains/annotations/24.1.0/annotations-24.1.0 27a770dc7ce50500918bb8c3c0660c98290630ec796b5e3cf6b90f403b3033c6
fetch lombok org/projectlombok/lombok/1.18.42/lombok-1.18.42 3488a4e9994c26596baaceebee58cad36a50e3bdaec5be72b5834d3c3b560306
fetch utils org/pepsoft/utils/Utils/2.2.0/Utils-2.2.0 676efc58aff259503757f63fcdc74bd6d20ef2000802d04b10e8b0e9b8f7b780
core=$(mktemp -d target/core.XXXXXX)
cp="$core:target/utils.jar"
for f in "$lib"/*.jar; do
    case "${f##*/}" in
        WPCore.jar|Utils.jar|WPGUI.jar|WPDynmapPreviewer.jar|WPPrivateContext.jar|MCEMSupport.jar) continue;;
    esac
    cp="$cp:$f"
done
src=../WorldPainter/WPCore/src/main
find "$src/java" -name '*.java' > "$core/sources"
"${JAVAC:-javac}" --release 17 -cp "$cp:target/annotations.jar:target/lombok.jar" -processorpath target/lombok.jar -d "$core" @"$core/sources" ExportWorld.java
cp -r "$src/resources/." "$core/"
version=$(sed -n 's/.*<version>\([^<]*\)<\/version>.*/\1/p' ../WorldPainter/pom.xml | head -1 || true)
sed -i "s/\${project.version}/$version/g;s/\${timestamp}/local/g" "$core"/org.pepsoft.worldpainter.*
echo '<configuration><root level="WARN"/></configuration>' > "$core/logback.xml"
export CLASSPATH="$cp"
"${PYTHON:-python3}" worlds.py "$@"

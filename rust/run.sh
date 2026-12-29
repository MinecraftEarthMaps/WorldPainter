#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
lib=${WP_LIB:-../../MCEarthMaps/src/mc_earth_maps/resources/worldpainter/lib}
src=${WP_SRC:-..}/WorldPainter/WPCore/src/main/java/org/pepsoft/worldpainter
mkdir -p target/classes
if [ ! -f target/annotations.jar ]; then
    curl -fsSL https://repo.maven.apache.org/maven2/org/jetbrains/annotations/24.1.0/annotations-24.1.0.jar -o target/annotations.jar
fi
echo '27a770dc7ce50500918bb8c3c0660c98290630ec796b5e3cf6b90f403b3033c6  target/annotations.jar' | sha256sum -c -
export CLASSPATH="target/classes:target/annotations.jar:$lib/*"
"${JAVAC:-javac}" --release 17 -cp "target/annotations.jar:$lib/*" -d target/classes "$src/Tile.java" "$src/Dimension.java" "$src/DimensionSnapshot.java" "$src/TileSnapshot.java" Bench.java
cargo build --release
python3 bench.py "$@"

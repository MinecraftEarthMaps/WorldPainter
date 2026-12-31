#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Regenerate platform definitions and serialization constants from this checkout.
# Run from rust/ with a WorldPainter installation's lib directory as argument.
set -eu
lib=${1:?expected WorldPainter lib directory}
src=../WorldPainter/WPCore/src/main
pkg=$src/java/org/pepsoft
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
# Older SDKs lack this resource reader. Use the checkout's descriptor files.
cat >"$out/ClassPathUtils.java" <<'JAVA'
package org.pepsoft.util;
import java.io.*;
import java.nio.charset.Charset;
public final class ClassPathUtils {
    public static String loadStringFromClasspath(String path, Charset encoding) {
        try (var in = ClassPathUtils.class.getClassLoader().getResourceAsStream(path)) {
            return new String(in.readAllBytes(), encoding);
        } catch (IOException ex) { throw new UncheckedIOException(ex); }
    }
}
JAVA
javac -proc:none -cp "$lib/*" -d "$out" "$out/ClassPathUtils.java" \
    "$pkg/minecraft/Constants.java" "$pkg/worldpainter/Constants.java" "$pkg/worldpainter/Platform.java" \
    "$pkg/worldpainter/DefaultPlugin.java" "$pkg/worldpainter/Generator.java"
mkdir -p "$out/org/pepsoft/worldpainter"
cp -R "$src/resources/org/pepsoft/worldpainter/datapack" "$out/org/pepsoft/worldpainter/"
version=$(sed -n 's|.*<version>\([^<]*\)</version>.*|\1|p' "$src/../../pom.xml" | head -n 1)
build=$(date -u +%Y%m%d%H%M%S)
sed -e "s/\${project.version}/$version/" -e "s/\${timestamp}/$build/" \
    "$src/resources/org.pepsoft.worldpainter.properties" >"$out/org.pepsoft.worldpainter.properties"
cp="$out:$lib/*"
java -Djava.awt.headless=true -cp "$cp" tools/ScriptCatalog.java "$out"
java -Djava.awt.headless=true -cp "$cp" tools/WorldSchemas.java "$out/schemas.gz"
cp "$out/platforms.json" "$out/schemas.gz" src/world_io/

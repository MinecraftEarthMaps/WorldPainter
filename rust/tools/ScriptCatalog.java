// SPDX-License-Identifier: GPL-3.0-or-later
// Extract the public names and indices from WPCore, without running scripts.
// java -Djava.awt.headless=true -cp 'lib/*' tools/ScriptCatalog.java src/bin/wpscript
import java.nio.file.*;
import org.pepsoft.worldpainter.Terrain;
import org.pepsoft.worldpainter.biomeschemes.StaticBiomeInfo;

class ScriptCatalog {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        var scheme = StaticBiomeInfo.INSTANCE;
        try (var out = Files.newBufferedWriter(dir.resolve("biomes.tsv"))) {
            for (int i = 0; i < scheme.getBiomeCount(); i++) {
                if (scheme.isBiomePresent(i)) {
                    out.write(i + "\t" + scheme.getBiomeName(i) + "\t" + scheme.getStringId(i) + "\n");
                }
            }
        }
        try (var out = Files.newBufferedWriter(dir.resolve("terrain.tsv"))) {
            for (var terrain : Terrain.values()) {
                int biome = terrain.isCustom() ? -1 : terrain.getDefaultBiome();
                int pickIndex = java.util.Arrays.asList(Terrain.PICK_LIST).indexOf(terrain);
                out.write(terrain.name() + "\t" + terrain.getName() + "\t" + biome + "\t" + pickIndex + "\n");
            }
        }
    }
}

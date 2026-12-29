// SPDX-License-Identifier: GPL-3.0-or-later
// Offline extraction of WPCore's static preview colours and pattern masks.
// java -Djava.awt.headless=true -cp 'lib/*' tools/PreviewCatalog.java src/bin/wpscript/preview.tsv path/to/mc-materials.csv
import java.nio.file.*;
import java.util.TreeSet;
import org.pepsoft.minecraft.Material;
import org.pepsoft.worldpainter.biomeschemes.StaticBiomeInfo;
import org.pepsoft.worldpainter.colourschemes.HardcodedColourScheme;
import org.pepsoft.worldpainter.layers.Annotations;
import org.pepsoft.worldpainter.layers.renderers.*;

class PreviewCatalog {
    public static void main(String[] args) throws Exception {
        var scheme = new HardcodedColourScheme();
        var biomes = StaticBiomeInfo.INSTANCE;
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            var names = new TreeSet<>(Material.getAllNames());
            for (var line : Files.readAllLines(Path.of(args[1]))) if (line.startsWith("minecraft:")) names.add(line.split(",", 2)[0]);
            for (var name : names) {
                var m = Material.getPrototype(name);
                if (m != null) out.write(name + "\t" + Integer.toHexString(m.colour & 0xffffff) + "\n");
            }
            for (int id = 0; id < 255; id++) {
                if (!biomes.isBiomePresent(id)) continue;
                var mask = biomes.getPattern(id);
                out.write("biome\t" + id + "\t" + Integer.toHexString(biomes.getColour(id,scheme) & 0xffffff));
                for (int y = 0; y < 16; y++) {
                    int row = 0;
                    for (int x = 0; x < 16; x++) if (mask != null && mask[x][y]) row |= 1 << x;
                    out.write("\t" + Integer.toHexString(row));
                }
                out.newLine();
            }
            for (int i = 1; i < 16; i++)
                out.write("annotation\t" + i + "\t" + Integer.toHexString(Annotations.getColour(i,scheme) & 0xffffff) + "\n");
            for (var renderer : new ColouredPatternRenderer[]{new DeciduousForestRenderer(), new PineForestRenderer(), new SwampLandRenderer(), new JungleRenderer()}) {
                long bits = 0;
                for (int y = 0; y < 8; y++) for (int x = 0; x < 8; x++)
                    if (renderer.getPixelColour(x,y,0,15) != 0) bits |= 1L << (y*8+x);
                out.write("trees\t" + Long.toHexString(bits) + "\t" + Integer.toHexString((int)field(renderer,"colour")) + "\n");
            }
        }
    }
    static Object field(Object o, String key) throws Exception {
        var f = ColouredPatternRenderer.class.getDeclaredField(key);
        f.setAccessible(true);
        return f.get(o);
    }
}

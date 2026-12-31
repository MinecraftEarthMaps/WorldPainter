// SPDX-License-Identifier: GPL-3.0-or-later
// Offline WPCore metadata extraction. No projects or game saves are opened.
// java -Djava.awt.headless=true -cp 'lib/*' tools/BiomeCatalog.java src/bin/wpscript/biome_info.tsv
import java.lang.reflect.Modifier;
import java.nio.file.*;
import java.util.*;
import org.pepsoft.minecraft.Material;
import org.pepsoft.worldpainter.BiomeScheme;
import org.pepsoft.worldpainter.biomeschemes.*;

class BiomeCatalog {
    public static void main(String[] args) throws Exception {
        var fields = new IdentityHashMap<Material,String>();
        for (var field : Material.class.getFields()) {
            if (Modifier.isStatic(field.getModifiers()) && field.getType() == Material.class)
                fields.putIfAbsent((Material) field.get(null), field.getName());
        }
        var schemes = List.<BiomeScheme>of(Minecraft1_1BiomeInfo.INSTANCE, Minecraft1_12BiomeInfo.INSTANCE,
                Minecraft1_17BiomeInfo.INSTANCE, StaticBiomeInfo.INSTANCE);
        var versions = List.of("1.1", "1.12", "1.17", "1.21");
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            for (int i = 0; i < schemes.size(); i++) {
                var scheme = schemes.get(i);
                for (int id = 0; id < scheme.getBiomeCount(); id++) {
                    if (!scheme.isBiomePresent(id)) continue;
                    // Preserve the material lookup so user-defined colour schemes work.
                    var material = new Material[1];
                    int colour = scheme.getColour(id, m -> { material[0] = m; return 0; });
                    String source = material[0] == null ? Integer.toString(colour)
                            : Objects.requireNonNull(fields.get(material[0]), material[0].toString());
                    var mask = scheme.getPattern(id);
                    var row = new StringJoiner("\t").add(versions.get(i)).add(Integer.toString(id))
                            .add(scheme.getBiomeName(id)).add(source);
                    if (mask != null) for (int y = 0; y < 16; y++) {
                        int bits = 0;
                        for (int x = 0; x < 16; x++) if (mask[x][y]) bits |= 1 << x;
                        row.add(Integer.toHexString(bits));
                    }
                    out.write(row + "\n");
                }
            }
        }
    }
}

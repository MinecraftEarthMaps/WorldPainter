// SPDX-License-Identifier: GPL-3.0-or-later
// Extract the public names and indices from WPCore, without running scripts.
// java -Djava.awt.headless=true -cp 'lib/*' tools/ScriptCatalog.java src/bin/wpscript
import java.nio.file.*;
import java.lang.reflect.Modifier;
import java.util.*;
import org.pepsoft.minecraft.Material;
import org.pepsoft.worldpainter.Terrain;
import org.pepsoft.worldpainter.layers.plants.*;
import org.pepsoft.worldpainter.biomeschemes.StaticBiomeInfo;

class ScriptCatalog {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        try (var out = Files.newBufferedWriter(dir.resolve("bo3.tsv"))) {
            for (var m: com.khorn.terraincontrol.util.minecraftTypes.DefaultMaterial.values()) {
                out.write(m.name() + "\t" + m.id + "\n");
            }
        }
        try (var out = Files.newBufferedWriter(dir.resolve("materials.tsv"))) {
            var fields = Material.class.getFields();
            Arrays.sort(fields, Comparator.comparing(java.lang.reflect.Field::getName));
            for (var field : fields) {
                if (!Modifier.isStatic(field.getModifiers()) || field.getType() != Material.class) continue;
                var material = (Material)field.get(null);
                if (material == null) continue;
                var properties = new StringJoiner(",");
                if (material.getProperties() != null) {
                    new TreeMap<>(material.getProperties()).forEach((k,v) -> properties.add(k + "=" + v));
                }
                out.write(String.join("\t",field.getName(),material.name,properties.toString(),
                        Integer.toString(material.blockType), Integer.toString(material.data),
                        Integer.toString(material.colour),material.toString(),material.toLegacyString()) + "\n");
            }
        }
        try (var out = Files.newBufferedWriter(dir.resolve("plants.tsv"))) {
            var symbols = new IdentityHashMap<Plant,String>();
            for (var field: Plants.class.getFields()) {
                if (field.getType() == Plant.class && Modifier.isStatic(field.getModifiers()))
                    symbols.put((Plant)field.get(null),field.getName());
            }
            var categories = new StringJoiner(",");
            for (var c: Category.values()) categories.add(c.name());
            out.write(categories.toString()+"\n");
            for (var plant: Plants.ALL_PLANTS) {
                var groups = new StringJoiner(",");
                for (var c: plant.getCategories()) groups.add(c.name());
                out.write(String.join("\t",Objects.requireNonNull(symbols.get(plant)),plant.getName(),
                        Integer.toString(plant.getMaxGrowth()),Integer.toString(plant.getDefaultGrowth()),
                        Integer.toString(plant.getDimensions().z),groups.toString())+"\n");
            }
        }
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

// SPDX-License-Identifier: GPL-3.0-or-later
// Extract the public names and indices from WPCore, without running scripts.
// java -Djava.awt.headless=true -cp 'lib/*' tools/ScriptCatalog.java src/bin/wpscript
// Use tools/platform-catalog.sh for platform metadata, which must match the checkout.
import java.nio.file.*;
import java.lang.reflect.Modifier;
import java.util.*;
import org.pepsoft.minecraft.Material;
import org.pepsoft.worldpainter.Terrain;
import org.pepsoft.worldpainter.Platform;
import org.pepsoft.worldpainter.DefaultPlugin;
import org.pepsoft.worldpainter.Generator;
import org.pepsoft.util.Version;
import com.fasterxml.jackson.databind.ObjectMapper;
import org.pepsoft.worldpainter.layers.plants.*;
import org.pepsoft.worldpainter.biomeschemes.StaticBiomeInfo;

class ScriptCatalog {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        var catalog = new LinkedHashMap<String,Object>();
        catalog.put("build", org.pepsoft.worldpainter.Version.BUILD);
        var reserved = new ArrayList<Integer>();
        var names = org.pepsoft.worldpainter.biomeschemes.Minecraft1_17Biomes.BIOME_NAMES;
        for (int i=0; i<=org.pepsoft.worldpainter.biomeschemes.Minecraft1_17Biomes.HIGHEST_BIOME_ID; i++) {
            if (names[i] != null) reserved.add(i);
        }
        catalog.put("reservedBiomeIds",reserved);
        catalog.put("capabilities", Platform.Capability.values());
        var generators = new LinkedHashMap<String,String>();
        for (var generator : Generator.values()) generators.put(generator.name(), generator.getDisplayName());
        catalog.put("generators", generators);
        catalog.put("structures",org.pepsoft.minecraft.SuperflatPreset.Structure.values());
        var constants = new TreeMap<String,Object>();
        for (var field : org.pepsoft.worldpainter.Constants.class.getFields()) {
            if (!Modifier.isStatic(field.getModifiers()) || !Modifier.isFinal(field.getModifiers())) continue;
            var type = field.getType();
            if (type == Version.class) constants.put(field.getName(), field.get(null).toString());
            else if (type == int.class || type == String.class || type == boolean.class || type == float.class || type == double.class)
                constants.put(field.getName(), field.get(null));
        }
        catalog.put("constants", constants);
        var platforms = new ArrayList<Map<String,Object>>();
        for (var platform : DefaultPlugin.DEFAULT_JAVA_PLATFORMS) {
            var row = new TreeMap<String,Object>();
            for (var field : DefaultPlugin.class.getFields()) {
                if (field.getType() == Platform.class && field.get(null) == platform) row.put("symbol",field.getName());
            }
            for (var field : Platform.class.getFields()) {
                if (Modifier.isStatic(field.getModifiers()) || field.getName().equals("attributes")) continue;
                row.put(field.getName(),field.get(platform));
            }
            var attributes = new TreeMap<String,Object>();
            if (platform.attributes != null) platform.attributes.forEach((key,value) ->
                attributes.put(key,value instanceof Version ? value.toString() : value));
            row.put("attributes",attributes);
            platforms.add(row);
        }
        catalog.put("platforms",platforms);
        new ObjectMapper().writerWithDefaultPrettyPrinter().writeValue(dir.resolve("platforms.json").toFile(),catalog);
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

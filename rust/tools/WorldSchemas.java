// SPDX-License-Identifier: GPL-3.0-or-later
// Development only. Regenerate with tools/platform-catalog.sh to include the checkout's platform definitions.
// No world, dimension or tiles are generated. Only Java serialization
// descriptors, SDK constants and default settings are included.
import java.io.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;
import org.pepsoft.worldpainter.*;
import org.pepsoft.worldpainter.heightMaps.*;
import org.pepsoft.worldpainter.exporting.WorldExportSettings;

class WorldSchemas {
    static final String WP = "org.pepsoft.worldpainter.";
    static ObjectOutputStream out;
    static void emit(String key, Object value) throws IOException {
        out.writeObject(key);
        out.writeObject(value);
    }
    public static void main(String[] args) throws Exception {
        try (var stream = new ObjectOutputStream(new GZIPOutputStream(new FileOutputStream(args[0])))) {
            out = stream;
            for (Class<?> c : new Class<?>[] {HashMap.class, LinkedHashMap.class, HashSet.class, LinkedHashSet.class, TreeMap.class, ArrayList.class, BitSet.class, Date.class,
                    WorldExportSettings.class, World2.BorderSettings.class, GameType.class, Generator.class, Dimension.Anchor.class, Dimension.Role.class,
                    Dimension.Border.class, Dimension.WallType.class, Dimension.LayerAnchor.class, Overlay.class,
                    UUID.class, File.class, Serializable[].class, Integer.class, Float.class, Double.class, Long.class, Short.class, Byte.class, Terrain.class, Boolean.class, java.awt.Point.class, javax.vecmath.Point3i.class,
                    byte[].class, short[].class, int[].class, long[].class, float[].class, double[].class, Object[].class,
                    MixedMaterial[].class, MixedMaterial.Row[].class, Terrain[].class,
                    org.pepsoft.minecraft.Material[].class,
                    org.pepsoft.worldpainter.layers.plants.PlantLayer.PlantSettings[].class}) {
                emit(c.getName(), c);
            }
            for (String name : ("themes.impl.fancy.RiverNode themes.SimpleTheme themes.impl.fancy.FancyTheme themes.impl.fancy.FancyPostGenerationTheme themes.HeightFilter biomeschemes.CustomBiome World2 Dimension Tile NoiseSettings history.HistoryEntry MixedMaterial MixedMaterial$Row MixedMaterial$Mode "
                    + "layers.tunnel.TunnelLayer layers.tunnel.TunnelLayer$LayerSettings layers.tunnel.TunnelLayer$Mode layers.tunnel.TunnelLayer$LayerMode layers.tunnel.TunnelLayer$FillMode layers.tunnel.TunnelLayer$EdgeShape "
                    + "layers.Layer$DataSize layers.CliffCarver layers.CustomAnnotationLayer layers.pockets.UndergroundPocketsLayer layers.CombinedLayer layers.plants.PlantLayer layers.plants.PlantLayer$PlantSettings "
                    + "layers.groundcover.GroundCoverLayer layers.groundcover.GroundCoverLayer$LayerAnchor "
                    + "layers.groundcover.GroundCoverLayer$EdgeShape layers.Bo2Layer layers.bo2.Bo2ObjectTube layers.bo2.Schematic layers.bo2.Structure layers.bo2.Schem "
                    + "layers.bo2.Bo2Object layers.bo2.Bo2BlockSpec layers.bo2.Bo3Object layers.bo2.Bo3BlockSpec "
                    + "layers.exporters.RiverExporter$RiverSettings layers.exporters.FrostExporter$FrostSettings layers.exporters.AnnotationsExporter$AnnotationsSettings layers.exporters.TreesExporter$TreeLayerSettings "
                    + "layers.exporters.CavesExporter$CavesSettings layers.exporters.CavernsExporter$CavernsSettings layers.exporters.ChasmsExporter$ChasmsSettings "
                    + "layers.exporters.AbstractCavesExporter$CaveDecorationSettings "
                    + "layers.exporters.ResourcesExporter$ResourcesExporterSettings layers.exporters.ResourcesExporter$ResourceSettings "
                    + "objects.GenericObject objects.RotatedObject objects.MirroredObject objects.SkewedObject platforms.JavaExportSettings platforms.JavaExportSettings$FloatMode").split(" ")) {
                emit(WP + name, Class.forName(WP + name));
            }
            for (String name : "Material Material$Identity TileEntity Entity Painting Mob Villager Player Chest Sign MapGenerator MapGenerator$1 SeededGenerator CustomGenerator SuperflatGenerator SuperflatPreset SuperflatPreset$Layer SuperflatPreset$Structure".split(" ")) {
                var c = Class.forName("org.pepsoft.minecraft." + name);
                emit(c.getName(),c);
            }
            for (String kind : "Byte Short Int Long Float Double ByteArray String List Compound IntArray LongArray".split(" ")) {
                var c = Class.forName("org.jnbt." + kind + "Tag");
                emit(c.getName(), c);
            }
            for (var field : DefaultPlugin.class.getFields()) {
                if (field.getType() == Platform.class) {
                    var p = (Platform)field.get(null);
                    emit(p.id, p);
                }
            }
            for (String name : ("Biome GardenCategory Annotations Caves Caverns Chasms Frost Resources River FloodWithLava "
                    + "PineForest DeciduousForest SwampLand Jungle ReadOnly NotPresent NotPresentBlock Populate Void SelectionBlock SelectionChunk").split(" ")) {
                var c = Class.forName(WP + (name.startsWith("Selection") ? "selection." : "layers.") + name);
                emit("layer."+name, c.getField("INSTANCE").get(null));
            }
            for (var decoration : org.pepsoft.worldpainter.layers.exporters.AbstractCavesExporter.CaveDecorationSettings.Decoration.values())
                emit("decoration." + decoration.name(), decoration);
            var frost = new org.pepsoft.worldpainter.layers.exporters.FrostExporter.FrostSettings();
            frost.setMode(org.pepsoft.worldpainter.layers.exporters.FrostExporter.FrostSettings.MODE_FLAT);
            emit("flatSnow",frost);
            for (Terrain terrain : new Terrain[]{Terrain.GRASS,Terrain.PERMADIRT,Terrain.STONE_MIX,Terrain.DEEP_SNOW}) emit(terrain.name(),terrain);
            emit("border",new World2.BorderSettings());
            emit("north",org.pepsoft.minecraft.Direction.NORTH);
            emit("survival",GameType.SURVIVAL);
            emit("exportEverything", WorldExportSettings.EXPORT_EVERYTHING);
            for (var step : WorldExportSettings.Step.values()) emit("step." + step.name(), step);
            emit("surface",Dimension.Anchor.NORMAL_DETAIL);
            emit("bedrock",Dimension.LayerAnchor.BEDROCK);
            emit("terrainAnchor",Dimension.LayerAnchor.TERRAIN);
            emit("subsurface",Terrain.STONE_MIX);
            emit("everywhere",org.pepsoft.worldpainter.themes.Filter.EVERYWHERE);
            // Preserve SDK-specific superclass descriptors, child roles and indices.
            emit("map.Bicubic",new BicubicHeightMap(new ConstantHeightMap(0),false));
            emit("map.Constant",new ConstantHeightMap(0));
            emit("map.Noise",new NoiseHeightMap(1,1,1,0L));
            emit("map.NinePatch",new NinePatchHeightMap(1,1,1,1));
            emit("map.Banded",new BandedHeightMap(1,0,1,1,false));
            emit("map.Mandelbrot",new MandelbrotHeightMap());
            emit("map.Shelving",new ShelvingHeightMap(new ConstantHeightMap(0)));
            emit("map.Slope",new SlopeHeightMap(new ConstantHeightMap(0)));
            emit("map.Transforming",new TransformingHeightMap(null,new ConstantHeightMap(0),2,2,0,0,0));
            emit("map.Displacement",new DisplacementHeightMap(new ConstantHeightMap(0),new ConstantHeightMap(0),new ConstantHeightMap(0)));
            emit("map.Sum",new SumHeightMap(new ConstantHeightMap(0),new ConstantHeightMap(0)));
            emit("map.Product",new ProductHeightMap(new ConstantHeightMap(0),new ConstantHeightMap(0)));
            emit("map.Difference",new DifferenceHeightMap(new ConstantHeightMap(0),new ConstantHeightMap(0)));
            emit("map.Minimising",new MinimisingHeightMap(new ConstantHeightMap(0),new ConstantHeightMap(0)));
            emit("map.Maximising",new MaximisingHeightMap(new ConstantHeightMap(0),new ConstantHeightMap(0)));
            emit("factory",TileFactoryFactory.createNoiseTileFactory(0L,Terrain.GRASS,-64,320,58,62,false,true,20,1.0));
            for (var structure : org.pepsoft.minecraft.SuperflatPreset.Structure.values())
                emit("structure."+structure.name(), structure);
            emit("generator",new org.pepsoft.minecraft.SeededGenerator(Generator.LARGE_BIOMES,World2.DEFAULT_OCEAN_SEED));
            emit("version",Version.VERSION);
            emit("build",Version.BUILD);
        }
    }
}

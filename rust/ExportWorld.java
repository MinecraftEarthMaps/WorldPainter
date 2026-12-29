// SPDX-License-Identifier: GPL-3.0-or-later
import java.awt.Point;
import java.io.File;
import java.nio.file.*;
import java.util.Set;
import org.pepsoft.worldpainter.*;
import org.pepsoft.worldpainter.exporting.*;
import org.pepsoft.worldpainter.layers.Biome;
import static org.pepsoft.worldpainter.exporting.WorldExportSettings.Step.*;

public class ExportWorld extends AbstractTool {
    public static void main(String[] args) throws Exception {
        initialisePlatform();
        if (Files.exists(Path.of(args[1], "Island"))) throw new IllegalArgumentException("World already exists");
        byte[] data = Files.readAllBytes(Path.of(args[0]));
        int size = (int)Math.sqrt(data.length);
        if (size == 0 || size % 128 != 0 || size*size != data.length)
            throw new IllegalArgumentException("Expected square byte raster, side divisible by 128");
        var factory = TileFactoryFactory.createFlatTileFactory(42, Terrain.STONE, -64, 320, 64, 62, false, false);
        var world = new World2(DefaultPlugin.JAVA_ANVIL_1_18, 42, factory);
        world.setName("Island");
        world.setCreateGoodiesChest(false);
        world.setSpawnPoint(new Point(size/2,size/2));
        world.setGameType(GameType.CREATIVE);
        var d = world.getDimension(Dimension.Anchor.NORMAL_DETAIL);
        d.setSubsurfaceMaterial(Terrain.STONE);
        d.setTopLayerMinDepth(3);
        d.setTopLayerVariation(0);
        d.setCoverSteepTerrain(false);
        d.setPopulate(false);
        for (int z=0; z<size; z+=128) for (int x=0; x<size; x+=128) {
            var tile = new Tile(x/128,z/128,-64,320);
            for (int j=0; j<128; j++) for (int i=0; i<128; i++) {
                int h = Byte.toUnsignedInt(data[(z+j)*size+x+i]);
                tile.setHeight(i,j,h);
                tile.setWaterLevel(i,j,62);
                tile.setTerrain(i,j,h<=64 ? Terrain.SAND : h<88 ? Terrain.BARE_GRASS : Terrain.STONE);
                tile.setLayerValue(Biome.INSTANCE,i,j,1);
            }
            d.addTile(tile);
        }
        var settings = new WorldExportSettings(null,null,Set.of(CAVES,RESOURCES,LEAVES));
        new JavaWorldExporter(world,settings).export(new File(args[1]), "Island", null, null);
    }
}

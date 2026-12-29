"""Compile isolated adapters against MCEM's runtime without modifying the installed jars."""

import os
import subprocess
from pathlib import Path

base = Path(__file__).resolve().parent.parent
mc = Path(os.environ.get("MCEM", base.parents[1] / "MCEarthMaps"))
wp = mc / "src/mc_earth_maps/resources/worldpainter"
src = base.parent / "WorldPainter/WPCore/src/main/java/org/pepsoft/worldpainter"
out = Path(os.getenv("MCEM_BUILD", base / "target/mcem")).resolve()
out.mkdir(parents=True, exist_ok=True)


def patch(name, before, after):
    text = (src / name).read_text()
    if text.count(before) != 1:
        raise RuntimeError(f"Unexpected upstream source in {name}")
    path = out / Path(name).name
    path.write_text(text.replace(before, after))
    return path


start = "        final int tileX1 = extentInTiles.x;"
importer = patch(
    "importing/HeightMapImporter.java",
    start,
    """
        if (mayBeScaled || useVoidBelow || onlyRaise || extent.width%128!=0 || extent.height%128!=0)
            throw new IllegalArgumentException("Expected aligned MCEM DEM");
        int[] samples = new int[extent.width*extent.height];
        for (int i=0;i<samples.length;i++)
            samples[i]=(int)heightMap.getHeight(x1+i%extent.width,y1+i/extent.width);
        float[] dem = org.pepsoft.worldpainter.panels.NativeMap.elevation(samples,
            imageLowLevel+((oneOnOne && !highRes)?0.4375:0),levelScale,worldLowLevel,minHeight,maxZ);
        System.out.println("Native DEM cells="+dem.length);
"""
    + start,
)
importer.write_text(
    importer.read_text()
    .replace(
        "final float height = calculateHeight(imageLevel);",
        "final float height = dem[(imageY-y1)*extent.width+imageX-x1];",
    )
    .replace(
        "final double imageLevel = heightMap.getHeight(imageX, imageY);",
        "final double imageLevel = samples[(imageY-y1)*extent.width+imageX-x1];",
    )
)

anchor = "        final int x1 = extent.x, y1 = extent.y;"
mapping = patch(
    "tools/scripts/MappingOp.java",
    anchor,
    """
        if (Boolean.getBoolean("mcem.native")) {
            if (scale != 100 || colourMapPresent || (mode != Mode.SET && mode != Mode.SET_TERRAIN))
                throw new ScriptException("Unsupported MCEM mapping mode");
            org.pepsoft.worldpainter.panels.NativeMap.apply(dimension, heightMap, layer, mapping,
                layer == null ? terrainIndex : layerValue, filter, offsetX, offsetY);
            return null;
        }
"""
    + anchor,
)


def adapt(name, start, stop, body):
    path = out / name
    text = (mc / "tools" / name).read_text()
    a = text.index(start)
    b = text.index(stop, a)
    path.write_text(text[:a] + body + text[b:])
    return path


support = adapt(
    "WorldPainterSupport.java",
    "        int[] landRow",
    "    private static GroundCoverLayer profile",
    """
        int[] empty = {};
        int[] decisions = org.pepsoft.worldpainter.panels.NativeMap.route(0,
            surface.getSamples(0,0,width,surface.getHeight(),0,(int[])null),
            beds.getSamples(0,0,width,beds.getHeight(),0,(int[])null),empty,empty);
        for (int i=0;i<decisions.length;i++) {
            int wx=shiftX+i%width, wz=shiftZ+i/width;
            int terrain=decisions[i]>>8, code=decisions[i]&255;
            if(terrain>=0) dimension.setTerrainAt(wx,wz,Terrain.VALUES[terrain]);
            if(code!=0) {
                if(profiles[code]==null) profiles[code]=profile(code,sediment);
                dimension.setBitLayerValueAt(profiles[code],wx,wz,true);
            }
        }
    }
""",
)
s = support.read_text()
support.write_text(
    s[: s.index("        return (x, z, strength)")]
    + """
        return org.pepsoft.worldpainter.panels.NativeMap.mask(raster,shiftX,shiftZ);
    }
"""
    + s[s.index("    public static Map<Point") :]
)
floor = adapt(
    "ForestFloor.java",
    "        int[] pr =",
    "    private static Raster read",
    """
        int[] pr=plants.getSamples(0,0,width,height,0,(int[])null);
        int[] gr=ground.getSamples(0,0,width,height,0,(int[])null);
        int[] dr=props.getSamples(0,0,width,height,0,(int[])null);
        int[] substrate=new int[pr.length];
        for(int i=0;i<pr.length;i++) {
            if((pr[i]|gr[i]|dr[i])==0) continue;
            int x=shiftX+i%width, z=shiftZ+i/width;
            substrate[i]=dimension.getWaterLevelAt(x,z)>dimension.getIntHeightAt(x,z)
                ? -1 : switch(dimension.getTerrainAt(x,z).name()) { case "GRASS","BARE_GRASS","DIRT","PODZOL" -> 1; default -> 0; };
        }
        int[] decisions=org.pepsoft.worldpainter.panels.NativeMap.route(1,pr,gr,dr,substrate);
        for(int i=0;i<decisions.length;i++) {
            int v=decisions[i];
            if(v==0) continue;
            int x=shiftX+i%width,z=shiftZ+i/width;
            if((v&255)!=0) dimension.setBitLayerValueAt(soils[v&255],x,z,true);
            if((v&65280)!=0) dimension.setLayerValueAt(details,x,z,(v>>8)&255);
            if((v>>16)!=0) dimension.setBitLayerValueAt(flora[v>>16],x,z,true);
        }
    }
""",
)
for mode in ("vanilla", "terralith", "biomesoplenty"):
    name = "worldpainter_p6.js"
    text = (wp / "scripts" / mode / name).read_text()
    a = text.index("var _imageField = bathymetryMask")
    b = text.index("java.lang.System.gc()", text.index("_imageField = null", a))
    (out / (mode + ".js")).write_text(
        text[:a]
        + """
        Java.type('org.pepsoft.worldpainter.panels.NativeMap').ocean(
            world.getDimension(0),bathymetryMask,parseInt(shift_x),parseInt(shift_y),parseInt(waterlevel));
    """
        + text[b:]
    )
script = (wp / "scripts/common/worldpainter_combined.js").read_text()
(out / "combined.js").write_text(
    script.replace(
        'load("worldpainter_p6.js");',
        "load(String(java.lang.System.getenv('MCEM_NATIVE_P6')));",
    )
)
objects = out / "Bo2LayerExporter.java"
text = (src / "layers/bo2/Bo2LayerExporter.java").read_text()
a = text.index("            final int density =")
b = text.index("            return fixups;", a)
objects.write_text(text[:a] + (base / "mcem/objects.java.inc").read_text() + text[b:])
voxels = out / "WPObjectExporter.java"
text = (src / "layers/exporters/WPObjectExporter.java").read_text()
a = text.index("            for (int dx = 0; dx < dim.x; dx++)")
b = text.index("            List<Entity> entities", a)
text = text[:a] + (base / "mcem/stamp.java.inc").read_text() + text[b:]
a = text.index("        if ((placement == Placement.ON_LAND)")
b = text.index("    private static boolean wouldConnect", a)
voxels.write_text(text[:a] + (base / "mcem/collision.java.inc").read_text() + text[b:])
subprocess.run(
    ["cargo", "build", "--release", "--lib", "--features", "hybrid", "--locked"], cwd=base, check=True
)
subprocess.run(
    [
        os.getenv("JAVAC", "javac"),
        "--release",
        "17",
        "-cp",
        str(wp / "lib/*"),
        "-d",
        out,
        importer,
        mapping,
        support,
        floor,
        objects,
        voxels,
        base / "mcem/NativeObjects.java",
        base / "mcem/NativeMap.java",
    ],
    check=True,
)

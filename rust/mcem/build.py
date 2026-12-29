"""Compile isolated adapters against MCEM's runtime without modifying the installed jars."""
from pathlib import Path
import os
import subprocess

base = Path(__file__).resolve().parent.parent
mc = Path(os.environ.get('MCEM', base.parents[1] / 'MCEarthMaps'))
wp = mc / 'src/mc_earth_maps/resources/worldpainter'
src = base.parent / 'WorldPainter/WPCore/src/main/java/org/pepsoft/worldpainter'
out = base / 'target/mcem'
out.mkdir(parents=True, exist_ok=True)


def patch(name, before, after):
    text = (src / name).read_text()
    if text.count(before) != 1:
        raise RuntimeError(f'Unexpected upstream source in {name}')
    path = out / Path(name).name
    path.write_text(text.replace(before, after))
    return path


anchor = '        final int x1 = extent.x, y1 = extent.y;'
mapping = patch('tools/scripts/MappingOp.java', anchor, '''
        if (Boolean.getBoolean("mcem.native")) {
            if (scale != 100 || colourMapPresent || (mode != Mode.SET && mode != Mode.SET_TERRAIN))
                throw new ScriptException("Unsupported MCEM mapping mode");
            org.pepsoft.worldpainter.panels.NativeMap.apply(dimension, heightMap, layer, mapping,
                layer == null ? terrainIndex : layerValue, filter, offsetX, offsetY);
            return null;
        }
''' + anchor)
subprocess.run(['cargo','build','--release','--lib'], cwd=base, check=True)
subprocess.run([os.getenv('JAVAC','javac'),'--release','17','-cp',str(wp/'lib/*'),
                '-d',out,mapping,base/'mcem/NativeMap.java'],check=True)

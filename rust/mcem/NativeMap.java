// SPDX-License-Identifier: GPL-3.0-or-later
package org.pepsoft.worldpainter.panels;

import org.pepsoft.worldpainter.*;
import org.pepsoft.worldpainter.heightMaps.BitmapHeightMap;
import org.pepsoft.worldpainter.layers.*;
import org.pepsoft.worldpainter.operations.Filter;

import java.awt.image.Raster;
import java.util.Arrays;

/** One instance per ScriptingTool job. All state is owned by that job's Dimension. */
public final class NativeMap {
    static {
        System.loadLibrary("wp_slope");
    }

    private static native int[] compose(
            int width,
            int count,
            int[] samples,
            int[] table,
            int constant,
            int[] selector,
            int match,
            boolean invert,
            float[] heights,
            int below,
            float slope,
            int[] allowed);

    public static native float[] elevation(
            int[] samples, double low, double scale, int worldLow, int min, int max);

    public static native int[] route(int mode, int[] a, int[] b, int[] c, int[] ground);

    private static final int[] EMPTY = {};

    private static final class SlopeMask implements Filter {
        final int[] allowed;
        final int x, z, width;

        SlopeMask(Raster mask, int x, int z) {
            this.x = x;
            this.z = z;
            width = mask.getWidth();
            allowed = mask.getSamples(0, 0, width, mask.getHeight(), 0, (int[]) null);
        }

        public float modifyStrength(int xx, int zz, float strength) {
            int i = (zz - z) * width + xx - x;
            return xx >= x && xx < x + width && i >= 0 && i < allowed.length && allowed[i] != 0
                    ? strength
                    : 0;
        }
    }

    public static Filter mask(Raster r, int x, int z) {
        return new SlopeMask(r, x, z);
    }

    public static void ocean(Dimension d, BitmapHeightMap bitmap, int x, int z, int water) {
        int w = bitmap.getWidth(), h = bitmap.getHeight();
        int[] samples = bitmap.getImage().getRaster().getSamples(0, 0, w, h, 0, (int[]) null);
        int[] table = new int[256];
        Arrays.fill(table, 1);
        table[0] = -1;
        int[] out =
                compose(
                        w,
                        w * h,
                        samples,
                        table,
                        0,
                        EMPTY,
                        0,
                        false,
                        new float[0],
                        Integer.MIN_VALUE,
                        -1,
                        EMPTY);
        for (int i = 0; i < out.length; i++)
            if (out[i] > 0) d.setWaterLevelAt(x + i % w, z + i / w, water);
    }

    // MCEM paints a single dimension per process. Height does not change after import.
    private static float[] elevations;
    private static int[] biomes;
    private static int passes;
    private static long writes;

    static {
        Runtime.getRuntime()
                .addShutdownHook(
                        new Thread(
                                () ->
                                        System.out.println(
                                                "Native compositor passes="
                                                        + passes
                                                        + " writes="
                                                        + writes)));
    }

    private static boolean bit(Layer l) {
        return l != null
                && (l.getDataSize() == Layer.DataSize.BIT
                        || l.getDataSize() == Layer.DataSize.BIT_PER_CHUNK);
    }

    public static void apply(
            Dimension d,
            HeightMap map,
            Layer layer,
            int[] mapping,
            int value,
            Filter filter,
            int dx,
            int dz) {
        int w = d.getWidth() * 128,
                h = d.getHeight() * 128,
                x0 = d.getLowestX() * 128,
                z0 = d.getLowestY() * 128;
        int[] samples = new int[0];
        if (map != null) {
            BitmapHeightMap bitmap = (BitmapHeightMap) map;
            if (bitmap.getWidth() != w || bitmap.getHeight() != h || dx != x0 || dz != z0)
                throw new IllegalArgumentException("Raster must cover the entire MCEM batch");
            samples =
                    bitmap.getImage()
                            .getRaster()
                            .getSamples(0, 0, w, h, bitmap.getChannel(), (int[]) null);
        }
        int below = Integer.MIN_VALUE, match = 0;
        float slope = -1;
        boolean invert = false;
        float[] heights = new float[0];
        int[] selector = new int[0];
        int[] allowed = EMPTY;
        if (filter instanceof CombinedFilter combined) {
            if (combined.getFilters().size() != 2)
                throw new IllegalArgumentException("Unexpected filter");
            int index = combined.getFilters().get(0) instanceof SlopeMask ? 0 : 1;
            allowed = ((SlopeMask) combined.getFilters().get(index)).allowed;
            filter = combined.getFilters().get(1 - index);
        } else if (filter instanceof SlopeMask mask) {
            allowed = mask.allowed;
            filter = null;
        }
        if (filter != null) {
            DefaultFilter f = (DefaultFilter) filter;
            if (f.feather
                    || f.inSelection
                    || f.outsideSelection
                    || f.aboveLevel != Integer.MIN_VALUE
                    || (f.checkSlope && !f.slopeIsAbove)
                    || (f.onlyOn && f.exceptOn))
                throw new IllegalArgumentException("Unsupported MCEM filter: " + f);
            below = f.belowLevel;
            if (f.checkSlope) slope = f.slope;
            if (f.checkLevel || f.checkSlope) {
                if (elevations == null) {
                    elevations = new float[w * h];
                    for (int i = 0; i < w * h; i++)
                        elevations[i] = d.getHeightAt(x0 + i % w, z0 + i / w);
                }
                heights = elevations;
            }
            invert = f.exceptOn;
            TerrainOrLayerFilter test =
                    (TerrainOrLayerFilter) (invert ? f.exceptOnFilter : f.onlyOnFilter);
            if (test != null) {
                selector = new int[w * h];
                Layer source;
                switch (test.getObjectType()) {
                    case TERRAIN -> {
                        source = null;
                        match = test.getTerrain().ordinal();
                    }
                    case BIOME -> {
                        source = Biome.INSTANCE;
                        match = test.getValue();
                    }
                    case BIT_LAYER, INT_LAYER_ANY -> {
                        source = test.getLayer();
                        match = 0;
                        invert = !invert;
                    }
                    default -> throw new IllegalArgumentException("Unknown predicate " + test);
                }
                if (source == Biome.INSTANCE && biomes != null) selector = biomes;
                else {
                    boolean bits = bit(source);
                    for (int i = 0; i < w * h; i++) {
                        int x = x0 + i % w, z = z0 + i / w;
                        selector[i] =
                                source == null
                                        ? d.getTerrainAt(x, z).ordinal()
                                        : bits
                                                ? (d.getBitLayerValueAt(source, x, z) ? 1 : 0)
                                                : d.getLayerValueAt(source, x, z);
                    }
                    if (source == Biome.INSTANCE) biomes = selector;
                }
            }
        }
        int[] out =
                compose(
                        w, w * h, samples, mapping, value, selector, match, invert, heights, below,
                        slope, allowed);
        passes++;
        boolean bits = bit(layer);
        for (int i = 0; i < out.length; i++) {
            int v = out[i];
            if (v < 0) continue;
            int x = x0 + i % w, z = z0 + i / w;
            if (layer == null) d.setTerrainAt(x, z, Terrain.VALUES[v]);
            else if (bits) d.setBitLayerValueAt(layer, x, z, v != 0);
            else d.setLayerValueAt(layer, x, z, v);
            if (layer == Biome.INSTANCE && biomes != null) biomes[i] = v;
            writes++;
        }
    }
}

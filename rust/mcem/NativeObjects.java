// SPDX-License-Identifier: GPL-3.0-or-later
package org.pepsoft.worldpainter.layers.bo2;

import static org.pepsoft.worldpainter.objects.WPObject.*;

import org.pepsoft.worldpainter.Dimension;
import org.pepsoft.worldpainter.exporting.MinecraftWorld;
import org.pepsoft.worldpainter.layers.Bo2Layer;
import org.pepsoft.worldpainter.layers.FloodWithLava;
import org.pepsoft.worldpainter.objects.WPObject;

import java.util.List;
import java.util.concurrent.atomic.LongAdder;

/** The Rust sampler calls back synchronously because each tree can affect subsequent collisions. */
abstract class NativeObjects {
    static final LongAdder rendered = new LongAdder(), deferred = new LongAdder();

    static {
        System.loadLibrary("wp_slope");
        Runtime.getRuntime()
                .addShutdownHook(
                        new Thread(
                                () ->
                                        System.out.println(
                                                "Native objects rendered="
                                                        + rendered.sum()
                                                        + " deferred="
                                                        + deferred.sum())));
    }

    final Dimension dim;
    final MinecraftWorld world;
    final Bo2Layer source;
    final List<WPObject> models;
    final int[] attributes;
    final int[] coverage = new int[256];

    NativeObjects(Dimension dim, MinecraftWorld world, Bo2Layer source) {
        this.dim = dim;
        this.world = world;
        this.source = source;
        if (!(source.getObjectProvider() instanceof Bo2ObjectTube tube))
            throw new IllegalArgumentException(
                    "Unsupported object provider: " + source.getObjectProvider().getClass());
        models = tube.getAllObjects();
        attributes = new int[models.size() * 4];
        int i = 0;
        for (WPObject m : models) {
            attributes[i++] = m.getAttribute(ATTRIBUTE_FREQUENCY);
            attributes[i++] = m.getAttribute(ATTRIBUTE_VERTICAL_OFFSET);
            attributes[i++] = m.getAttribute(ATTRIBUTE_Y_VARIATION);
            attributes[i++] =
                    (m.getAttribute(ATTRIBUTE_HEIGHT_MODE) == HEIGHT_MODE_TERRAIN ? 1 : 0)
                            | (m.getAttribute(ATTRIBUTE_SPAWN_ON_LAND) ? 2 : 0)
                            | (m.getAttribute(ATTRIBUTE_NEEDS_FOUNDATION) ? 4 : 0)
                            | (m.getAttribute(ATTRIBUTE_SPAWN_IN_WATER) ? 8 : 0)
                            | (m.getAttribute(ATTRIBUTE_SPAWN_ON_WATER) ? 16 : 0)
                            | (m.getAttribute(ATTRIBUTE_SPAWN_IN_LAVA) ? 32 : 0)
                            | (m.getAttribute(ATTRIBUTE_SPAWN_ON_LAVA) ? 64 : 0)
                            | (m.getAttribute(ATTRIBUTE_RANDOM_ROTATION) ? 128 : 0)
                            | (m.getAttribute(ATTRIBUTE_RANDOM_ROTATION_ONLY) ? 256 : 0)
                            | (m.getAttribute(ATTRIBUTE_RANDOM_MIRRORING_ONLY) ? 512 : 0);
        }
    }

    final void chunk(int x, int y, int min, int max) {
        boolean empty = true;
        for (int i = 0; i < 256; i++) {
            coverage[i] = dim.getLayerValueAt(source, x + i / 16, y + i % 16);
            if (coverage[i] > 0) empty = false;
        }
        if (!empty)
            generate(
                    dim.getSeed(),
                    x,
                    y,
                    min,
                    max,
                    source.getDensity(),
                    source.getGridX(),
                    source.getGridY(),
                    source.getRandomDisplacement(),
                    coverage,
                    attributes);
    }

    private native void generate(
            long seed,
            int x,
            int y,
            int min,
            int max,
            int density,
            int gx,
            int gy,
            int displacement,
            int[] coverage,
            int[] attributes);

    private int terrain(int x, int y) {
        if (dim.getLayerValueAt(source, x, y) <= 0) return Integer.MIN_VALUE;
        return dim.getIntHeightAt(x, y);
    }

    private long site(int x, int y, int z) {
        boolean airy =
                z <= world.getMinHeight() || world.getMaterialAt(x, y, z - 1).veryInsubstantial;
        return ((long) dim.getWaterLevelAt(x, y) << 2)
                | (airy ? 1 : 0)
                | (dim.getBitLayerValueAt(FloodWithLava.INSTANCE, x, y) ? 2 : 0);
    }

    abstract void stamp(int index, int x, int y, int z, int orientation, boolean floating);
}

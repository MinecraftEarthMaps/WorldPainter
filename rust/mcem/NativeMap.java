// SPDX-License-Identifier: GPL-3.0-or-later
package org.pepsoft.worldpainter.panels;

import org.pepsoft.worldpainter.*;
import org.pepsoft.worldpainter.heightMaps.BitmapHeightMap;
import org.pepsoft.worldpainter.layers.*;
import org.pepsoft.worldpainter.operations.Filter;

/** One instance per ScriptingTool job. All state is owned by that job's Dimension. */
public final class NativeMap {
    static { System.loadLibrary("wp_slope"); }
    private static native int[] compose(int width, int count, int[] samples, int[] table, int constant,
        int[] selector, int match, boolean invert, float[] heights, int below, float slope);
    private static int passes;
    private static long writes;
    static {
        Runtime.getRuntime().addShutdownHook(new Thread(() ->
            System.out.println("Native compositor passes=" + passes + " writes=" + writes)));
    }
    private static boolean bit(Layer l) {
        return l != null && (l.getDataSize() == Layer.DataSize.BIT || l.getDataSize() == Layer.DataSize.BIT_PER_CHUNK);
    }
    public static void apply(Dimension d, HeightMap map, Layer layer, int[] mapping, int value,
                             Filter filter, int dx, int dz) {
        int w=d.getWidth()*128, h=d.getHeight()*128, x0=d.getLowestX()*128, z0=d.getLowestY()*128;
        int[] samples = new int[0];
        if (map != null) {
            BitmapHeightMap bitmap = (BitmapHeightMap)map;
            if (bitmap.getWidth()!=w || bitmap.getHeight()!=h || dx!=x0 || dz!=z0)
                throw new IllegalArgumentException("Raster must cover the entire MCEM batch");
            samples=bitmap.getImage().getRaster().getSamples(0,0,w,h,bitmap.getChannel(),(int[])null);
        }
        int below=Integer.MIN_VALUE, match=0;
        float slope=-1;
        boolean invert=false;
        float[] heights=new float[0];
        int[] selector=new int[0];
        if (filter != null) {
            DefaultFilter f=(DefaultFilter)filter;
            if (f.feather || f.inSelection || f.outsideSelection || f.aboveLevel!=Integer.MIN_VALUE ||
                (f.checkSlope && !f.slopeIsAbove) || (f.onlyOn && f.exceptOn))
                throw new IllegalArgumentException("Unsupported MCEM filter: " + f);
            below=f.belowLevel;
            if (f.checkSlope) slope=f.slope;
            if (f.checkLevel || f.checkSlope) {
                heights=new float[w*h];
                for(int i=0;i<w*h;i++) heights[i]=d.getHeightAt(x0+i%w,z0+i/w);
            }
            invert=f.exceptOn;
            TerrainOrLayerFilter test=(TerrainOrLayerFilter)(invert ? f.exceptOnFilter : f.onlyOnFilter);
            if(test!=null) {
                selector=new int[w*h];
                Layer source;
                switch(test.getObjectType()) {
                    case TERRAIN -> {source=null; match=test.getTerrain().ordinal();}
                    case BIOME -> {source=Biome.INSTANCE; match=test.getValue();}
                    case BIT_LAYER, INT_LAYER_ANY -> {source=test.getLayer(); match=0; invert=!invert;}
                    default -> throw new IllegalArgumentException("Unknown predicate " + test);
                }
                boolean bits=bit(source);
                for(int i=0;i<w*h;i++){
                    int x=x0+i%w,z=z0+i/w;
                    selector[i]=source==null ? d.getTerrainAt(x,z).ordinal() :
                        bits ? (d.getBitLayerValueAt(source,x,z)?1:0) : d.getLayerValueAt(source,x,z);
                }
            }
        }
        int[] out=compose(w,w*h,samples,mapping,value,selector,match,invert,heights,below,slope);
        passes++;
        boolean bits=bit(layer);
        for(int i=0;i<out.length;i++){
            int v=out[i];
            if(v<0) continue;
            int x=x0+i%w,z=z0+i/w;
            if(layer==null) d.setTerrainAt(x,z,Terrain.VALUES[v]);
            else if(bits) d.setBitLayerValueAt(layer,x,z,v!=0);
            else d.setLayerValueAt(layer,x,z,v);
            writes++;
        }
    }
}

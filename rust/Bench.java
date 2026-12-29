// SPDX-License-Identifier: GPL-3.0-or-later
import java.nio.*;
import java.nio.file.*;
import org.pepsoft.worldpainter.*;

class Bench {
    static final float ROOT = (float)Math.sqrt(8);
    static void flat(float[] h, float[] out, int n) {
        for (int y=1; y<n-1; y++) {
            for (int i=y*n+1; i<(y+1)*n-1; i++) {
                out[i] = Math.max(
                    Math.max(Math.abs(h[i+1]-h[i-1])/2, Math.abs(h[i+n+1]-h[i-n-1])/ROOT),
                    Math.max(Math.abs(h[i+n]-h[i-n])/2, Math.abs(h[i+n-1]-h[i-n+1])/ROOT));
            }
        }
    }

    static Dimension build(float[] h, int n) {
        var factory = TileFactoryFactory.createFlatTileFactory(1, Terrain.GRASS, -64, 320, 64, 62, false, false);
        var world = new World2(DefaultPlugin.JAVA_ANVIL_1_18, -64, 320);
        var d = new Dimension(world, "Bench", 1, factory, Dimension.Anchor.NORMAL_DETAIL);
        for (int y=0; y<n; y+=128) {
            for (int x=0; x<n; x+=128) {
                Tile t = new Tile(x/128, y/128, -64, 320);
                for (int j=0; j<128; j++)
                    for (int i=0; i<128; i++)
                        t.setRawHeight(i,j,(int)((h[(y+j)*n+x+i]+64)*256));
                d.addTile(t);
            }
        }
        return d;
    }

    public static void main(String[] args) throws Exception {
        int n = Integer.parseInt(args[1]);
        float[] h = new float[n*n], out = new float[n*n];
        ByteBuffer.wrap(Files.readAllBytes(Path.of(args[2]))).order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer().get(h);
        Dimension d = args[0].equals("wp") ? build(h,n) : null;
        for (int r=-10; r<15; r++) {
            long start = System.nanoTime();
            if (d == null) flat(h,out,n);
            else for (int y=1; y<n-1; y++)
                for (int x=1; x<n-1; x++) out[y*n+x] = d.getSlope(x,y);
            long elapsed = System.nanoTime()-start;
            if (r>=0) System.out.println("ns "+elapsed);
            // Consume every element outside the timed section.
            sink = java.util.Arrays.hashCode(out);
        }
        var buf = ByteBuffer.allocate(n*n*4).order(ByteOrder.LITTLE_ENDIAN);
        buf.asFloatBuffer().put(out);
        Files.write(Path.of(args[3]),buf.array());
    }
    static volatile int sink;
}

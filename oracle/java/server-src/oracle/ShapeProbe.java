package oracle;

import java.io.IOException;
import java.io.Writer;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;

import net.minecraft.block.Block;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.math.Box;
import net.minecraft.util.math.Vec3d;
import net.minecraft.world.HitResult;

/**
 * Block shape oracle (suite worldshapes), run on the real ServerWorld right after spawn-area generation: a stone
 * platform at y 199 under a grid of small block set-ups at y 200 (stairs alone and beside every other stair,
 * cake, walls, slabs, fences, panes, snow layers, torches), each probed directly:
 *
 *   shapeplat <x0> <z0> <x1> <z1>                       platform (stone, flags 3), y 199
 *   shapecfg <index> <n> then n x (<x> <y> <z> <id> <meta>)   blocks set (flags 3) in this order; the first is the "origin"
 *   shaperay <fx> <fy> <fz> <tx> <ty> <tz> -> n | h <x> <y> <z> <face> <px> <py> <pz>     World.rayTrace(from, to)
 *   shapebox <6 doubles> -> <count> then 6 doubles each                                    World.getBlockCollisions(box)
 *   shapeleft -> n | <6 doubles>      the origin block's Block.getCollisionShape (the bounds vanilla leaves on the shared
 *                                     block object), after the rays and again after the boxes
 *
 * Doubles are written as hex bits (d:...). The Rust side replays the recorded set-ups, rays and boxes, so the shapes
 * (Block.rayTrace after updateShape, StairsBlock's octants, addCollisions) are compared directly, not through the
 * coarse blast density.
 */
final class ShapeProbe {

    private final Writer out;
    private final ServerWorld world;
    private final List<int[][]> configs = new ArrayList<int[][]>();

    ShapeProbe(Writer out, ServerWorld world) {
        this.out = out;
        this.world = world;
    }

    private static String d(double v) {
        return "d:" + Long.toHexString(Double.doubleToRawLongBits(v));
    }

    private void cfg(int[]... blocks) {
        configs.add(blocks);
    }

    private static int[] b(int dx, int dz, int id, int meta) {
        return new int[]{dx, 0, dz, id, meta};
    }

    void run() throws Exception {
        // set-ups
        for (int m = 0; m < 8; m++) cfg(b(0, 0, 53, m));
        int[][] dirs = {{1, 0}, {-1, 0}, {0, 1}, {0, -1}};
        for (int a = 0; a < 8; a++)
            for (int[] dd : dirs)
                for (int c = 0; c < 8; c++) cfg(b(0, 0, 53, a), b(dd[0], dd[1], 53, c));
        for (int m = 0; m < 6; m++) cfg(b(0, 0, 92, m));
        cfg(b(0, 0, 139, 0));
        cfg(b(0, 0, 139, 1));
        cfg(b(0, 0, 139, 0), b(0, 1, 139, 0));
        cfg(b(0, 0, 139, 0), b(0, -1, 139, 0));
        cfg(b(0, 0, 139, 0), b(1, 0, 139, 0));
        cfg(b(0, 0, 139, 0), b(-1, 0, 139, 0));
        cfg(b(0, 0, 139, 0), b(0, 1, 139, 0), b(0, -1, 139, 0));
        cfg(b(0, 0, 139, 0), b(1, 0, 139, 0), b(-1, 0, 139, 0));
        cfg(b(0, 0, 139, 0), b(1, 0, 139, 0), b(0, 1, 139, 0));
        cfg(b(0, 0, 139, 0), b(1, 0, 1, 0));
        cfg(b(0, 0, 139, 0), b(0, 1, 107, 0));
        cfg(b(0, 0, 139, 0), b(0, 1, 139, 0), b(1, 0, 139, 0), b(-1, 0, 139, 0), b(0, -1, 139, 0));
        cfg(b(0, 0, 44, 0)); cfg(b(0, 0, 44, 8)); cfg(b(0, 0, 43, 0)); cfg(b(0, 0, 126, 0)); cfg(b(0, 0, 126, 8)); cfg(b(0, 0, 125, 0));
        cfg(b(0, 0, 85, 0));
        cfg(b(0, 0, 85, 0), b(1, 0, 85, 0));
        cfg(b(0, 0, 85, 0), b(0, 1, 85, 0), b(0, -1, 85, 0));
        cfg(b(0, 0, 85, 0), b(1, 0, 1, 0));
        cfg(b(0, 0, 85, 0), b(-1, 0, 86, 0));
        cfg(b(0, 0, 85, 0), b(0, 1, 107, 0));
        cfg(b(0, 0, 113, 0), b(1, 0, 113, 0), b(0, 1, 113, 0));
        cfg(b(0, 0, 101, 0));
        cfg(b(0, 0, 102, 0));
        cfg(b(0, 0, 101, 0), b(1, 0, 101, 0));
        cfg(b(0, 0, 102, 0), b(0, 1, 102, 0), b(1, 0, 1, 0));
        cfg(b(0, 0, 102, 0), b(0, 1, 20, 0), b(-1, 0, 101, 0));
        for (int m = 0; m < 8; m++) cfg(b(0, 0, 78, m));
        for (int m = 1; m <= 5; m++) cfg(b(0, 0, 50, m));
        cfg(b(0, 0, 50, 0));

        int cols = 20;
        int sx = world.getSpawnPoint().x, sz = world.getSpawnPoint().z;
        int rows = (configs.size() + cols - 1) / cols;
        int x0 = sx - 4, z0 = sz - 4, x1 = sx + 5 * cols + 4, z1 = sz + 5 * rows + 4;
        out.write("shapeplat i:" + x0 + " i:" + z0 + " i:" + x1 + " i:" + z1 + "\n");
        for (int x = x0; x <= x1; x++)
            for (int z = z0; z <= z1; z++) world.setBlockWithMetadata(x, 199, z, 1, 0, 3);

        for (int i = 0; i < configs.size(); i++) {
            int ox = sx + 5 * (i % cols), oz = sz + 5 * (i / cols), oy = 200;
            int[][] blocks = configs.get(i);
            StringBuilder sb = new StringBuilder("shapecfg i:" + i + " i:" + blocks.length);
            for (int[] bl : blocks) {
                sb.append(" i:").append(ox + bl[0]).append(" i:").append(oy + bl[1]).append(" i:").append(oz + bl[2])
                        .append(" i:").append(bl[3]).append(" i:").append(bl[4]);
            }
            out.write(sb.toString() + "\n");
            for (int[] bl : blocks) world.setBlockWithMetadata(ox + bl[0], oy + bl[1], oz + bl[2], bl[3], bl[4], 3);
            Random r = new Random(1000 + i);
            for (int k = 0; k < 100; k++) {
                double[] p = new double[6];
                for (int j = 0; j < 6; j++) {
                    int axis = j % 3;
                    double base = axis == 0 ? ox : axis == 1 ? oy : oz;
                    p[j] = base - 1.4 + 3.8 * r.nextDouble();
                }
                // some rays aim at the block's interior from outside, some start inside
                if (k % 4 == 0) {
                    p[3] = ox + 0.5 + (r.nextDouble() - 0.5) * 0.9;
                    p[4] = oy + 0.5 + (r.nextDouble() - 0.5) * 0.9;
                    p[5] = oz + 0.5 + (r.nextDouble() - 0.5) * 0.9;
                }
                Vec3d from = world.getVec3dPool().create(p[0], p[1], p[2]);
                Vec3d to = world.getVec3dPool().create(p[3], p[4], p[5]);
                HitResult h = world.rayTrace(from, to);
                out.write("shaperay " + d(p[0]) + " " + d(p[1]) + " " + d(p[2]) + " " + d(p[3]) + " " + d(p[4]) + " " + d(p[5]) + " ");
                if (h == null) out.write("n\n");
                else out.write("h i:" + h.x + " i:" + h.y + " i:" + h.z + " i:" + h.face + " " + d(h.facePos.x) + " " + d(h.facePos.y) + " " + d(h.facePos.z) + "\n");
            }
            left(ox, oy, oz, blocks[0][3]);
            for (int k = 0; k < 40; k++) {
                double mx = ox - 1 + 3.0 * r.nextDouble(), my = oy - 0.5 + 2.0 * r.nextDouble(), mz = oz - 1 + 3.0 * r.nextDouble();
                double sx2 = 0.2 + r.nextDouble(), sy2 = 0.2 + r.nextDouble(), sz2 = 0.2 + r.nextDouble();
                Box box = Box.of(mx, my, mz, mx + sx2, my + sy2, mz + sz2);
                List<Box> list = new ArrayList<Box>(world.getBlockCollisions(box));
                StringBuilder s2 = new StringBuilder("shapebox " + d(mx) + " " + d(my) + " " + d(mz) + " " + d(mx + sx2) + " " + d(my + sy2) + " " + d(mz + sz2) + " i:" + list.size());
                for (Box c : list) s2.append(' ').append(d(c.minX)).append(' ').append(d(c.minY)).append(' ').append(d(c.minZ)).append(' ').append(d(c.maxX)).append(' ').append(d(c.maxY)).append(' ').append(d(c.maxZ));
                out.write(s2 + "\n");
            }
            left(ox, oy, oz, blocks[0][3]);
        }
    }

    private void left(int x, int y, int z, int id) throws IOException {
        Box c = Block.BY_ID[id].getCollisionShape(world, x, y, z);
        if (c == null) out.write("shapeleft n\n");
        else out.write("shapeleft " + d(c.minX) + " " + d(c.minY) + " " + d(c.minZ) + " " + d(c.maxX) + " " + d(c.maxY) + " " + d(c.maxZ) + "\n");
    }
}

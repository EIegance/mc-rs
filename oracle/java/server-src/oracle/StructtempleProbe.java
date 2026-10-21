package oracle;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.Writer;
import java.util.Random;

import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.world.gen.structure.StructurePiece;
import net.minecraft.world.gen.structure.TemplePieces;

/**
 * Suite "structtemple" (COV3e; no world): the three scattered temple pieces made from a seeded Random, as {@code StructurePiece.toNbt}
 * writes them (what {@code SavedFeatureData} keeps for a start), with every combination of their "placed" flags and a height set by
 * {@code readNbt} (the way a saved piece comes back). The desert pyramid is the kind that no start of the other structure suites
 * (seed 42 and the large-biomes world) holds.
 * <pre>
 * tpiece &lt;kind&gt; l:seed i:x i:z i:flags i:hpos x:nbt l:Random.nextLong() after
 * </pre>
 * kind is Desert, Jungle or Witch; flags is the bit set of the piece's booleans (bit 0: first), hpos the {@code HPos} read back.
 */
public final class StructtempleProbe {
    static byte[] bytes(NbtCompound c) throws Exception {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        NbtIo.write(c, new DataOutputStream(bo));
        return bo.toByteArray();
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1);
        }
    }

    private static void run(String[] args) throws Exception {
        File golden = new File(args[0]).getAbsoluteFile();
        Names.init(net.minecraft.block.Block.class); // Block before Item, as in the game
        TemplePieces.register();
        String[] kinds = {"Desert", "Jungle", "Witch"};
        String[][] flagNames = {
            {"hasPlacedChest0", "hasPlacedChest1", "hasPlacedChest2", "hasPlacedChest3"},
            {"placedMainChest", "placedHiddenChest", "placedTrap1", "placedTrap2"},
            {"Witch"},
        };
        Random g = new Random(20261020L);
        try (Writer out = ServerProbe.openGolden(golden)) {
            for (int kind = 0; kind < 3; kind++) {
                int combos = 1 << flagNames[kind].length;
                for (int k = 0; k < 40; k++) {
                    long seed = g.nextLong();
                    int x = (g.nextInt(2001) - 1000) * 16, z = (g.nextInt(2001) - 1000) * 16;
                    Random rnd = new Random(seed);
                    StructurePiece p = kind == 0 ? new TemplePieces.DesertPyramid(rnd, x, z) : kind == 1 ? new TemplePieces.JungleTemple(rnd, x, z) : new TemplePieces.WitchHut(rnd, x, z);
                    int flags = k % combos;
                    int hpos = k < 10 ? -1 : 64 + g.nextInt(60);
                    if (k >= 4) {
                        // a piece read back from a tag with these flags and this height
                        NbtCompound t = p.toNbt();
                        for (int b = 0; b < flagNames[kind].length; b++) t.putBoolean(flagNames[kind][b], (flags >> b & 1) != 0);
                        t.putInt("HPos", hpos);
                        // (protected in the original jar)
                        Names.method(p.getClass(), "readNbt", NbtCompound.class).invoke(p, t);
                    } else {
                        flags = 0;
                        hpos = -1;
                    }
                    out.write("tpiece " + kinds[kind] + " l:" + seed + " i:" + x + " i:" + z + " i:" + flags + " i:" + hpos + " " + ServerProbe.hex(bytes(p.toNbt())) + " l:" + rnd.nextLong() + "\n");
                }
            }
        }
    }
}

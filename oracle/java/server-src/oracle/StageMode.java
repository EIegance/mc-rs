package oracle;

import net.minecraft.world.WorldSettings;

/**
 * The part of the D193 stage scenarios (creativeplace, adventure, namedcont, armortag) on top of {@link StageBase}: the
 * game mode of the player ({@code gamemode i:tick i:mode}, the real {@code ServerPlayerEntity.setGameMode}, which sends
 * game event 3) and stacks given at any tick ({@code give} records, replayed by the stage test at their tick).
 */
abstract class StageMode extends StageBase {
    /** {tick, slot, id, count, damage}. */
    final java.util.List<int[]> gives = new java.util.ArrayList<int[]>();

    void giveAt(int tick, int slot, int id, int count, int damage) {
        gives.add(new int[]{tick, slot, id, count, damage});
    }

    /** Gives the stacks due at this tick. */
    void runGives(Ctx c) {
        for (int[] g : gives) {
            if (g[0] == c.i) give(c, g[1], g[2], g[3], g[4]);
        }
    }

    /** {tick, slot, id, count, damage, name} of the named stacks. */
    final java.util.List<Object[]> namedGives = new java.util.ArrayList<Object[]>();

    void giveNamedAt(int tick, int slot, int id, int count, int damage, String name) {
        namedGives.add(new Object[]{tick, slot, id, count, damage, name});
    }

    /** Gives the named stacks due at this tick: {@code givenamed i:tick i:slot i:id i:count i:damage u:<UTF-16 hex>}. */
    void runNamedGives(Ctx c) {
        for (Object[] g : namedGives) {
            if ((Integer) g[0] != c.i) continue;
            net.minecraft.item.ItemStack s = new net.minecraft.item.ItemStack((Integer) g[2], (Integer) g[3], (Integer) g[4]);
            String name = (String) g[5];
            s.setName(name);
            c.p.inventory.items[(Integer) g[1]] = s;
            StringBuilder u = new StringBuilder("u:");
            for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
            c.lines.add("givenamed i:" + c.i + " i:" + g[1] + " i:" + g[2] + " i:" + g[3] + " i:" + g[4] + " " + u);
        }
    }

    private static java.lang.reflect.Method writeMethod;

    /** The chunk column (cx, cz) as the server saves it (no entities), recorded as {@code bechunk i:tick i:cx i:cz <hex>}. */
    void saveChunk(Ctx c, int cx, int cz) throws Exception {
        net.minecraft.world.chunk.WorldChunk ch = c.world.getChunkAt(cx, cz);
        net.minecraft.nbt.NbtCompound root = new net.minecraft.nbt.NbtCompound();
        net.minecraft.nbt.NbtCompound level = new net.minecraft.nbt.NbtCompound();
        root.put("Level", level);
        if (writeMethod == null) {
            writeMethod = Names.method(net.minecraft.world.chunk.storage.AnvilChunkStorage.class, "writeChunkToNbt", net.minecraft.world.chunk.WorldChunk.class, net.minecraft.world.World.class, net.minecraft.nbt.NbtCompound.class);
        }
        writeMethod.invoke(new net.minecraft.world.chunk.storage.AnvilChunkStorage(new java.io.File("unused")), ch, c.world, level);
        level.put("Entities", new net.minecraft.nbt.NbtList());
        java.io.ByteArrayOutputStream b = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(root, new java.io.DataOutputStream(b));
        c.lines.add("bechunk i:" + c.i + " i:" + cx + " i:" + cz + " " + ServerProbe.hex(b.toByteArray()));
    }

    void gameMode(Ctx c, int mode) {
        c.p.setGameMode(WorldSettings.GameMode.byId(mode));
        c.lines.add("gamemode i:" + c.i + " i:" + mode);
    }

    /** A right-click in the air with the held stack (the client's x = -1, y = -1, z = -1, face 255 packet). */
    void useAir(int tick) {
        click(tick, -1, -1, -1, 255);
    }
}

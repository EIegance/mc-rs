package oracle;

import java.io.ByteArrayOutputStream;

import net.minecraft.nbt.NbtCompound;

/**
 * Variant "forcegm" (S4, suites worldforcegm with {@code force-gamemode=true} and worldforcegm0 with the default): the second player's saved
 * data (players/probe2.dat, the first player's own with {@code playerGameType} 1) is written just before it joins at 40. A server that
 * forces the game mode ({@code ServerPlayerEntity.readCustomNbt}: {@code shouldForceGameMode()} puts the saved player in
 * {@code getDefaultGameMode()}) logs it in as a survival player (the {@code gamemode} property); the default keeps its creative mode (the
 * login packet's mode, the abilities). Recorded as {@code playerdat i:tick <gzip hex>} (the Rust test writes the file).
 */
final class ScenarioForcegm extends CmdBase {
    void before(Ctx c) throws Exception {
        start(c);
        if (c.i == 40) {
            NbtCompound tag = new NbtCompound();
            c.p.writeNbtWithoutId(tag);
            tag.putInt("playerGameType", 1);
            EntityNbtProbe.zeroUuids(tag);
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.writeCompressed(tag, bo);
            byte[] bytes = bo.toByteArray();
            java.lang.reflect.Field sf = Names.field(net.minecraft.server.PlayerManager.class, "dataStorage");
            sf.setAccessible(true);
            Object st = sf.get(c.server.getPlayerManager());
            java.lang.reflect.Field df = Names.field(net.minecraft.world.storage.AlphaWorldStorage.class, "playerDataDir");
            df.setAccessible(true);
            java.io.File dir = (java.io.File) df.get(st);
            dir.mkdirs();
            java.io.FileOutputStream fo = new java.io.FileOutputStream(new java.io.File(dir, "probe2.dat"));
            fo.write(bytes);
            fo.close();
            c.lines.add("playerdat i:" + c.i + " " + ServerProbe.hex(bytes));
        }
    }
}

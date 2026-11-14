package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;

/**
 * Variant "fwdye" (parity: firework recipes with a dye whose damage is outside 0..15). {@code DyeItem.COLORS[damage]} is an
 * ArrayIndexOutOfBoundsException, thrown inside {@code FireworksRecipe.matches} while a client packet sets a crafting slot
 * (the creative-menu packet, which any creative client can send): {@code ConnectionListener.tick} catches it, logs "Failed to handle
 * packet" and kicks the sender ("Internal server error"); the server goes on. (The first player's connection is the integrated
 * kind, where the same exception is a crash of the server: the probe keeps it legal.) The first player (creative from 3) builds legal
 * stars, a faded star and a rocket (dye damage up to 15) and puts dye 16 beside leather armour (legal: the armour recipe clamps the
 * index with {@code ~damage & 15}). The second player (joined at 40, creative from 44, given an address for the log line, which the
 * probe's connection lacks) is kicked at 52 by a star with a dye of damage 40 (a creative packet refuses negative damage);
 * {@link ScenarioFwdyef} makes it a faded star.
 */
class ScenarioFwdye extends StageMode {
    /** The second player's offending set: the star case here (gunpowder, then a dye of damage 40), the fade case in {@link ScenarioFwdyef}. */
    void offence(Ctx c) throws Exception {
        set2(c, 48, 1, gp());
        set2(c, 52, 2, dye(40));
    }

    /**
     * The probe's connection (PlayerProbe.Fake) answers {@code getAddress()} with null: {@code ConnectionListener.tick}'s log line of a
     * failed packet ("Failed to handle packet for NAME/IP") reads the address and would throw out of the tick. The second player gets this
     * wrapper (the same stream, an address) before the offence.
     */
    static final class AddrConn implements net.minecraft.network.Connection {
        final PlayerProbe.Fake f;

        AddrConn(PlayerProbe.Fake f) {
            this.f = f;
        }

        @Override public void setListener(net.minecraft.network.PacketHandler l) { f.setListener(l); }
        @Override public void send(net.minecraft.network.packet.Packet p) { f.send(p); }
        @Override public void interrupt() { f.interrupt(); }
        @Override public void tick() { f.tick(); }
        @Override public java.net.SocketAddress getAddress() { return new java.net.InetSocketAddress("127.0.0.1", 25565); }
        @Override public void close() { f.close(); }
        @Override public int getBlockDataSendQueueSize() { return 0; }
        @Override public void disconnect(String reason, Object... args) { f.disconnect(reason, args); }
    }

    void giveAddress(Ctx c) throws Exception {
        for (Object o : c.server.getPlayerManager().players) {
            net.minecraft.server.entity.living.player.ServerPlayerEntity sp = (net.minecraft.server.entity.living.player.ServerPlayerEntity) o;
            if (!"probe2".equals(sp.getName())) continue;
            java.lang.reflect.Field f = Names.field(net.minecraft.server.network.handler.ServerPlayNetworkHandler.class, "connection");
            f.setAccessible(true);
            f.set(sp.networkHandler, new AddrConn(c.conn2));
        }
    }

    void console(Ctx c, int tick, String line) {
        if (c.i != tick) return;
        c.server.queueCommand(line, c.server);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        c.lines.add("console i:" + c.i + " " + u);
    }

    void set(Ctx c, int tick, int slot, ItemStack s) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioCreativeslot.pk107(slot, s));
    }

    void set2(Ctx c, int tick, int slot, ItemStack s) throws Exception {
        if (c.i == tick) PlayerProbe.queue2(c.conn2, c.lines, c.i, ScenarioCreativeslot.pk107(slot, s));
    }

    static ItemStack gp() {
        return new ItemStack(289, 1, 0);
    }

    static ItemStack dye(int d) {
        return new ItemStack(351, 1, d);
    }

    /** A firework star with an Explosion tag (one colour, type 1). */
    static ItemStack star() {
        ItemStack st = new ItemStack(402, 1, 0);
        NbtCompound tag = new NbtCompound();
        NbtCompound ex = new NbtCompound("Explosion");
        ex.putIntArray("Colors", new int[]{0xFF0000});
        ex.putByte("Type", (byte) 1);
        tag.put("Explosion", ex);
        st.setNbt(tag);
        return st;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        console(c, 3, "gamemode 1 probe");
        console(c, 44, "gamemode 1 probe2");
        if (c.i == 47) giveAddress(c);
        // a legal star: gunpowder + dye 15 + fire charge
        set(c, 5, 1, gp());
        set(c, 6, 2, dye(15));
        set(c, 7, 3, new ItemStack(385, 1, 0));
        set(c, 9, 1, null);
        set(c, 9, 2, null);
        set(c, 9, 3, null);
        // a rocket: paper + gunpowder
        set(c, 12, 1, new ItemStack(339, 1, 0));
        set(c, 13, 2, gp());
        set(c, 15, 1, null);
        set(c, 15, 2, null);
        // a faded star: the star with its tag + dye 15
        set(c, 17, 1, star());
        set(c, 18, 2, dye(15));
        set(c, 19, 1, null);
        set(c, 19, 2, null);
        // dye 16 beside leather armour (DyeArmorRecipe, not the firework recipe)
        set(c, 20, 1, new ItemStack(298, 1, 0));
        set(c, 21, 2, dye(16));
        set(c, 22, 1, null);
        set(c, 22, 2, null);
        // the second player: kicked at 52
        offence(c);
    }
}

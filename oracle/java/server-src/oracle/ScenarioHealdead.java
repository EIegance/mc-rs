package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "healdead" (H1): healing that must not bring the dead back. {@code LivingEntity.heal} is {@code if (getHealth() > 0) setHealth(h + f)}.
 * <ol>
 * <li>Two pigs under a splash potion of regeneration II, killed with a sword: the effect keeps ticking (in {@code baseTick}) through the
 *     20 ticks of the death animation and heals nothing.</li>
 * <li>Peaceful: the player is killed ({@code /kill}) and stays dead for 140 ticks; {@code PlayerEntity.mobTick}'s peaceful regeneration
 *     ({@code ticks % 20 * 12 == 0}) calls {@code heal(1)} on the dead body every 20 ticks; then it asks to respawn.</li>
 * <li>Easy, full food: the respawned player splashes itself with regeneration II, is killed, and stays dead for 90 ticks with the effect
 *     running and food 20 ({@code HungerManager.tick}: {@code needsHealing} is false for the dead); then it respawns.</li>
 * </ol>
 */
final class ScenarioHealdead extends CmdBase {
    private net.minecraft.entity.living.mob.MobEntity pigA, pigB;

    void respawn(Ctx c, int tick) throws Exception {
        if (c.i != tick) return;
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(1);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }

    boolean pnbt() {
        return true;
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            give(c, 0, 276, 1, 0);
            give(c, 1, 373, 3, 16417);
        }
        console(c, 3, "op probe");
        // ---- 1: the pigs
        if (i == 10) {
            pigA = D157.place(c, 90, px + 0.5, py, pz + 2.5, 0.0F);
            pigB = D157.place(c, 90, px - 1.5, py, pz + 2.5, 0.0F);
        }
        if (i == 12) selectSlot(c, 1);
        if (i == 13) throwHeld(c);
        if (i == 20) selectSlot(c, 0);
        if (i == 24 || i == 36) interact(c, pigA.networkId, 1);
        if (i == 30 || i == 43) interact(c, pigB.networkId, 1);
        // ---- 2: peaceful, dead for 140 ticks
        chat(c, 70, "/difficulty peaceful");
        chat(c, 72, "/kill");
        respawn(c, 212);
        // ---- 2b: the respawned player, hurt, on Peaceful: it regenerates every 20 ticks
        if (i == 214) {
            // (c.p is the player that died: the live one is the respawned entity)
            net.minecraft.entity.living.player.PlayerEntity pl = ScenarioDims.me(c);
            pl.setHealth(8.0F);
            c.lines.add("health i:" + i + " f:" + Integer.toHexString(Float.floatToRawIntBits(8.0F)));
        }
        // ---- 3: easy, the player splashes itself and is killed (hurt, it regenerated on Peaceful for 36 ticks before)
        chat(c, 250, "/difficulty easy");
        chat(c, 251, "/give probe 373 2 16417");
        if (i == 254) {
            net.minecraft.entity.living.player.PlayerEntity p = ScenarioDims.me(c);
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, 90.0F, true));
        }
        if (i == 256) throwHeld(c);
        chat(c, 262, "/kill");
        respawn(c, 352);
    }

    /** A right-click in the air with the held stack of the live player. */
    void throwHeld(Ctx c) throws Exception {
        net.minecraft.entity.living.player.PlayerEntity p = ScenarioDims.me(c);
        net.minecraft.item.ItemStack held = p.inventory.items[p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, -1, -1, 255, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 0.5F, 0.5F));
    }
}

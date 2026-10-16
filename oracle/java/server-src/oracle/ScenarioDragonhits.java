package oracle;

import net.minecraft.entity.living.mob.monster.boss.EnderDragonEntity;

/**
 * Variant "dragonhits": throwables, burning arrows and fishing bobbers against the parts of the ender dragon (the ports of D224's arrows
 * and D238's fireballs left them unported). The {@link ScenarioEndenter} journey to the End; the player is made invulnerable ({@code
 * invul}) and given a fishing rod in slot 0 ({@code held}). The dragon (health 100: {@code dhealth}) is put next to the platform at the
 * second tick after the arrival and every 30 ticks ({@code dmove}).
 * <ul>
 * <li>Every 4 ticks from the 6th to the 150th a missile is made 1.2 blocks above the top of one of the seven parts in turn ({@code hthrow i:tick
 *     i:kind i:thrower d:x d:y d:z i:damage}: kind 0 snowball, 1 egg, 3 splash potion (a potion of {@code damage}), 4 experience bottle;
 *     the thrower 1 the player ({@code new X(world, player)}, then its place and {@code dispense} set), 0 none (a dispenser's
 *     {@code new X(world, x, y, z)}); {@code hbarrow i:tick d:x d:y d:z i:shooter}: an arrow, burning ({@code setOnFireFor(100)}) in every other run of five,
 *     shot by the player (1) or nobody (0)). {@code ThrownEntity.tick} finds the part as an entity of its search and
 *     {@code onCollision} makes {@code part.takeDamage(source, 0)} reach {@code EnderDragonEntity.takeDamage(part, source, amount)};
 *     a splash potion also affects the dragon itself (the part is no living entity); a burning arrow sets the part on fire (the
 *     dragon ticks its parts: the fire hurts the part every 20 ticks, which turns the dragon).</li>
 * <li>Two ender pearls thrown by the player (the dragon is put over the platform first, the pearl is made over its body: the player is
 *     teleported to where the pearl hit, and put back on the platform by the server a few ticks later: {@code ptp}).</li>
 * <li>Three fishing bobbers cast by the player at a part ({@code hbobber i:tick d:x d:y d:z}: {@code new FishingBobberEntity(world,
 *     player)}, its place, {@code thrown(0, -1, 0, 1.5F, 1.0F)}): the part's {@code takeDamage} is true, so it is the hooked entity and the
 *     bobber follows it; two are reeled in 20 ticks later (the rod takes 3 wear), the third stays out.</li>
 * </ul>
 * 270 ticks.
 */
final class ScenarioDragonhits extends ScenarioEndenter {
    int shot = 0;
    int bobbers = 0;
    double homeX, homeY, homeZ;

    EnderDragonEntity dragon(Ctx c) {
        for (Object o : c.server.worlds[2].entities) {
            if (o instanceof EnderDragonEntity) return (EnderDragonEntity) o;
        }
        return null;
    }

    void dmove(Ctx c, EnderDragonEntity d, double x, double y, double z, float yaw) {
        d.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.lines.add("dmove i:" + c.i + " i:" + d.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " f:" + f(0.0F));
    }

    void endTick(Ctx c, int since) throws Exception {
        EnderDragonEntity d = dragon(c);
        net.minecraft.world.World xw = c.server.worlds[2];
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
            held(c, 0, 346, 1, 0);
            homeX = c.p.x;
            homeY = c.p.y;
            homeZ = c.p.z;
        }
        if (d == null || d.removed) return;
        if (since == 2) {
            d.setHealth(100.0F);
            c.lines.add("dhealth i:" + c.i + " i:" + d.networkId + " f:" + f(100.0F));
        }
        boolean pearlPhase = since >= 150 && since < 175;
        if (since == 2 || (since % 30 == 0 && !pearlPhase)) {
            dmove(c, d, 97.5 + (since % 7), 50.5, 3.5 + (since % 5), 210.0F + since);
        }
        if (since >= 6 && since <= 150 && since % 4 == 2) {
            net.minecraft.entity.Entity part = d.parts[shot % d.parts.length];
            double x = part.x, y = part.shape.maxY + 1.2, z = part.z;
            int kind = shot % 5;
            int thrower = (shot / 5) % 2;
            if (kind == 2) {
                // the burning arrow
                net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(xw, x, y, z);
                a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
                boolean fire = (shot / 10) % 2 == 0;
                if (fire) a.setOnFireFor(100);
                if (thrower == 1) a.shooter = c.p;
                xw.addEntity(a);
                c.lines.add("hbarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + thrower + " i:" + (fire ? 1 : 0));
            } else {
                int dmg = new int[]{16386, 16388, 16389, 16396, 16393}[(shot / 5) % 5];
                net.minecraft.entity.projectile.ThrownEntity t;
                int k = kind == 0 ? 0 : kind == 1 ? 1 : kind == 3 ? 3 : 4;
                if (thrower == 1) {
                    t = k == 0 ? new net.minecraft.entity.projectile.SnowballEntity(xw, c.p)
                            : k == 1 ? new net.minecraft.entity.projectile.EggEntity(xw, c.p)
                            : k == 3 ? new net.minecraft.entity.projectile.PotionEntity(xw, c.p, dmg)
                            : new net.minecraft.entity.projectile.ExperienceBottleEntity(xw, c.p);
                } else {
                    t = k == 0 ? new net.minecraft.entity.projectile.SnowballEntity(xw, x, y, z)
                            : k == 1 ? new net.minecraft.entity.projectile.EggEntity(xw, x, y, z)
                            : k == 3 ? new net.minecraft.entity.projectile.PotionEntity(xw, x, y, z, new net.minecraft.item.ItemStack(net.minecraft.item.Item.POTION, 1, dmg))
                            : new net.minecraft.entity.projectile.ExperienceBottleEntity(xw, x, y, z);
                }
                t.setPosition(x, y, z);
                t.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
                xw.addEntity(t);
                c.lines.add("hthrow i:" + c.i + " i:" + k + " i:" + thrower + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + (k == 3 ? dmg : 0));
            }
            shot++;
        }
        // two pearls: the dragon over the platform first (its parts follow in that tick), the pearl over its body in the next
        if (since == 152 || since == 164) dmove(c, d, 100.5, 50.5, 0.5, 0.0F);
        if (since == 153 || since == 165) {
            net.minecraft.entity.Entity part = d.parts[1];
            double x = part.x, y = part.shape.maxY + 1.2, z = part.z;
            net.minecraft.entity.projectile.EnderPearlEntity t = new net.minecraft.entity.projectile.EnderPearlEntity(xw, c.p);
            t.setPosition(x, y, z);
            t.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
            xw.addEntity(t);
            c.lines.add("hthrow i:" + c.i + " i:2 i:1 d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:0");
        }
        // the pearl's teleport put the player over the platform: the server puts it back (a standing client would float and be kicked)
        if (since == 157 || since == 169) {
            c.p.networkHandler.teleport(homeX, homeY, homeZ, c.p.yaw, c.p.pitch);
            c.lines.add("ptp i:" + c.i + " d:" + d(homeX) + " d:" + d(homeY) + " d:" + d(homeZ) + " f:" + f(c.p.yaw) + " f:" + f(c.p.pitch));
        }
        // the bobbers
        if (since == 178 || since == 206 || since == 234) {
            net.minecraft.entity.Entity part = d.parts[new int[]{0, 3, 5}[bobbers]];
            double x = part.x, y = part.shape.maxY + 1.2, z = part.z;
            net.minecraft.entity.FishingBobberEntity b = new net.minecraft.entity.FishingBobberEntity(xw, c.p);
            b.setPosition(x, y, z);
            b.thrown(0.0, -1.0, 0.0, 1.5F, 1.0F);
            xw.addEntity(b);
            c.lines.add("hbobber i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
            bobbers++;
        }
        if (since == 200 || since == 228) {
            click(c, -1, -1, -1, 255, c.p.inventory.items[c.p.inventory.selectedSlot]);
        }
    }
}

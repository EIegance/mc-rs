package oracle;

/**
 * Variant "b4qpet" (B4): a pet and its owner and the portals. A tame wolf (from NBT) stands beside the client, which walks away east for
 * 16 blocks (the wolf follows from more than 10 blocks: {@code FollowOwnerGoal}) and a lone portal block is set in its cell: the owner (invulnerable: no portal time)
 * leaves for the Nether while the wolf runs up to the cell - it touches the portal and follows, or stays: the owner is "in another
 * world" for {@code TameableEntity.getOwner} ({@code world.getPlayer(name)}). Back in the overworld the owner finds the wolf again.
 */
final class ScenarioB4qpet extends ScenarioB4q {
    int wolf = -1;

    int portalTick() {
        return -1;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) {
            // a tame wolf of the player's, made from its NBT (taming by bones is a roll of the wolf's own Random)
            net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity w = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) net.minecraft.entity.Entities.create(95, c.world);
            w.setPositionAndAngles(bx + 1.5, by, bz + 0.5, 90.0F, 0.0F);
            w.setTamed(true);
            w.setOwnerName("probe");
            w.setHealth(20.0F);
            wolf = entNbt(c, 0, w).networkId;
        }
        if (i == 84) put(c, 0, net.minecraft.util.math.MathHelper.floor(me(c).x), net.minecraft.util.math.MathHelper.floor(me(c).y), net.minecraft.util.math.MathHelper.floor(me(c).z), 90, 0, 2);
        if (i >= 10 && i < 74) {
            // 16 blocks east, a quarter of a block a tick: the wolf follows from 10 blocks
            step(c, 0.25, 0, true);
            return true;
        }
        return false;
    }
}

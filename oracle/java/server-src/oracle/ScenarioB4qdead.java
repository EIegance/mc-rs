package oracle;

/**
 * Variant "b4qdead" (B4): a survival player that dies while standing in a nether portal block (health 0 at tick 20) and does not
 * respawn at once: after the 80 ticks the base tick's portal step calls {@code changeDimension} for a dead player (the Respawn packet
 * with the game mode, the body in the Nether's chunk map). It asks to respawn 10 ticks after the arrival.
 */
final class ScenarioB4qdead extends ScenarioB4q {
    boolean invul() {
        return false;
    }

    int portalTick() {
        return 5;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 20) {
            boolean took = me(c).takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("dkill i:" + c.i + " i:" + (took ? 1 : 0));
        }
        // a dead client sends nothing
        return i >= 20;
    }

    boolean otherTick(Ctx c, int dim) throws Exception {
        if (hops == 1 && dim == -1) {
            if (since == 10) requestRespawn(c);
            return true;
        }
        return false;
    }
}

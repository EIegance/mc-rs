package oracle;

/**
 * Variant "np7pdead" (NP7): a dead player in a nether portal. As "portal" (no pigman): at 40 the player, who has stood in the
 * portal since about 20, takes 100 void damage and dies there (recorded as {@code pdmg i:tick z:took}); the client keeps sending
 * its standing packets. {@code Entity.baseTick} changes the dimension of a player in a portal 80 ticks after he entered it, dead or
 * not: {@code PlayerManager.changeDimension(entity, ..)} then neither adds the dead player to the Nether nor places him with the
 * {@code PortalForcer} ({@code entity.isAlive()} is false). 40 ticks after the arrival the client asks to respawn.
 */
final class ScenarioNp7pdead extends ScenarioPortal {
    ScenarioNp7pdead() {
        spawnPig = false;
        dumpNetherAt98 = false;
        respawnAt = 40;
    }

    void before(Ctx c) throws Exception {
        if (c.i == 40) {
            boolean took = c.p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("pdmg i:" + c.i + " z:" + (took ? 1 : 0));
        }
        super.before(c);
    }
}

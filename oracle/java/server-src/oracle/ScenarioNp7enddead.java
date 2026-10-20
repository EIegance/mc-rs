package oracle;

/**
 * Variant "np7enddead" (NP7): a dead player on an end portal. As {@link ScenarioEndenter} (the portal is built around the standing
 * player at 5, whose move of that tick calls {@code changeDimension(1)}), but the player takes 100 void damage at 4 and is dead
 * when it happens (recorded as {@code pdmg i:tick z:took}). {@code PlayerManager.changeDimension} then neither adds him to the End
 * nor builds the platform ({@code entity.isAlive()} is false).
 */
final class ScenarioNp7enddead extends ScenarioEndenter {
    void script(Ctx c) throws Exception {
        if (c.i == 4) {
            boolean took = c.p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("pdmg i:" + c.i + " z:" + (took ? 1 : 0));
        }
        super.script(c);
    }
}

package oracle;

/**
 * Variant "np7endlow" (NP7, T10b): a player with almost no health on an end portal. As {@link ScenarioNp7enddead} (the {@link
 * ScenarioEndenter} journey, the portal built around the standing player at 5, whose move of that tick calls {@code
 * changeDimension(1)}), but the player takes 19.95 void damage at 4 and is alive with 0.05 health when it happens (recorded as {@code pdmg2
 * i:tick f:amount z:took}). {@code PlayerManager.changeDimension} runs the End's forcer for him ({@code entity.isAlive()} is true for any
 * health above 0): the platform stops his motion in the middle of the move, as for a healthy player.
 */
final class ScenarioNp7endlow extends ScenarioEndenter {
    void script(Ctx c) throws Exception {
        if (c.i == 4) {
            boolean took = c.p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 19.95F);
            c.lines.add("pdmg2 i:" + c.i + " f:" + f(19.95F) + " z:" + (took ? 1 : 0));
        }
        super.script(c);
    }
}

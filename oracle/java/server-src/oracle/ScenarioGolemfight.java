package oracle;

/**
 * Variant "golemfight" (D157): an iron golem defends a village at night (the dusk of "villagenight", so the zombies do not
 * burn). The five huts, five villagers, an iron golem placed at tick 3 among them ({@code mobat}); the players stand in
 * a closed stone box at the west end (nothing sees them, so zombies go for the villagers); two zombies arrive at tick 100
 * from the south-east (the platform reaches z + 14) and one at 400 ({@code mobat}). The golem (a village has formed) targets
 * the zombies ({@code TrackIronGolemTargetGoal}, {@code ActiveTargetGoal} on monsters, {@code RevengeGoal}), walks up
 * and throws them (damage 7 + nextInt(15), up by 0.4); the zombies go for the villagers (who flee and hide) and the golem
 * (revenge), so there is damage in both directions. 880 ticks.
 */
final class ScenarioGolemfight extends ScenarioVillage {
    long timeOfDay() {
        return 12600L;
    }

    int zmax() {
        return 14;
    }

    double[][] spots() {
        return new double[][]{{px + 6.5, pz + 5.5}, {px + 13.5, pz - 4.5}, {px + 20.5, pz + 5.5}, {px + 27.5, pz - 4.5}, {px + 14.5, pz + 7.5}};
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 879) D157.dumpAll(c);
        if (c.i == 2) D157.box(this, c);
        if (c.i == 3) D157.place(c, 99, px + 10.5, py, pz + 6.5, 270.0F);
        if (c.i == 100) {
            D157.place(c, 54, px + 24.5, py, pz + 12.5, 90.0F);
            D157.place(c, 54, px + 26.5, py, pz + 12.5, 90.0F);
        }
        if (c.i == 400) D157.place(c, 54, px + 30.5, py, pz + 11.5, 90.0F);
    }
}

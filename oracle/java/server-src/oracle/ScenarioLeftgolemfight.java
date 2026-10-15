package oracle;

/**
 * Variant "leftgolemfight" (D225): {@link ScenarioGolemfight} (copied: that class is final) in which the zombies the golem
 * and the village are fighting leave the world: the first two arrive at 100, the first is removed ({@code remove()},
 * {@code mkill i:tick i:networkId}) at 140 and the second at 175, the third arrives at 400 and is removed at 430. The village
 * has noted them as aggressors (they hit villagers) and the golem's defend-the-village targeting and attack goals still hold
 * the dead objects. 880 ticks.
 */
final class ScenarioLeftgolemfight extends ScenarioVillage {
    int z1, z2, z3;

    long timeOfDay() {
        return 12600L;
    }

    int zmax() {
        return 14;
    }

    double[][] spots() {
        return new double[][]{{px + 6.5, pz + 5.5}, {px + 13.5, pz - 4.5}, {px + 20.5, pz + 5.5}, {px + 27.5, pz - 4.5}, {px + 14.5, pz + 7.5}};
    }

    void kill(Ctx c, int nid) {
        net.minecraft.entity.Entity e = entity(c, nid);
        if (e != null) {
            e.remove();
            c.lines.add("mkill i:" + c.i + " i:" + nid);
        }
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 2) D157.box(this, c);
        if (c.i == 3) D157.place(c, 99, px + 10.5, py, pz + 6.5, 270.0F);
        if (c.i == 100) {
            z1 = D157.place(c, 54, px + 24.5, py, pz + 12.5, 90.0F).networkId;
            z2 = D157.place(c, 54, px + 26.5, py, pz + 12.5, 90.0F).networkId;
        }
        if (c.i == 140) kill(c, z1);
        if (c.i == 175) kill(c, z2);
        if (c.i == 400) z3 = D157.place(c, 54, px + 30.5, py, pz + 11.5, 90.0F).networkId;
        if (c.i == 430) kill(c, z3);
    }
}

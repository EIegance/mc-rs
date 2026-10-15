package oracle;

import net.minecraft.entity.living.mob.passive.VillagerEntity;

/**
 * Variant "leftvillager" (D225): {@link ScenarioVillagemate}'s village (copied: that class is final) in which the mate of a mating
 * villager leaves the world. Every iteration the villagers that began to mate since the last one are noticed
 * ({@code getMating()}); the nearest villager within the mating goal's box (8, 3, 8: the one it chose as its mate) is
 * removed ({@code remove()}, {@code mkill i:tick i:networkId}) 60 ticks later, once per mating villager and at most twice. The mating goal goes on
 * with the object that left (look at it, walk to its last position, breed with it when the timer runs out and its flag is
 * still up). 880 ticks.
 */
final class ScenarioLeftvillager extends ScenarioVillage {
    final java.util.Set<Integer> seen = new java.util.HashSet<Integer>();
    final java.util.List<int[]> pending = new java.util.ArrayList<int[]>();
    int scheduled = 0;

    int huts() {
        return 7;
    }

    int spacing() {
        return 6;
    }

    int rows() {
        return 2;
    }

    int zmin() {
        return -18;
    }

    double[][] spots() {
        return new double[][]{{px + 24.5, pz + 5.5}, {px + 26.5, pz + 7.5}, {px + 22.5, pz + 6.5}, {px + 24.5, pz + 3.5}, {px + 27.5, pz + 4.5}, {px + 21.5, pz + 4.5}, {px + 28.5, pz + 6.5}, {px + 25.5, pz + 7.5}};
    }

    void extra(Ctx c) throws Exception {
        for (int k = pending.size() - 1; k >= 0; k--) {
            int[] p = pending.get(k);
            if (p[0] != c.i) continue;
            pending.remove(k);
            net.minecraft.entity.Entity e = entity(c, p[1]);
            if (e != null) {
                e.remove();
                c.lines.add("mkill i:" + c.i + " i:" + p[1]);
            }
        }
        if (scheduled >= 2) return;
        java.util.List<VillagerEntity> mating = new java.util.ArrayList<VillagerEntity>();
        for (Object o : c.world.entities) {
            if (o instanceof VillagerEntity && ((VillagerEntity) o).getMating() && seen.add(((VillagerEntity) o).networkId)) mating.add((VillagerEntity) o);
        }
        for (VillagerEntity v : mating) {
            if (scheduled >= 2) break;
            VillagerEntity mate = c.world.<VillagerEntity>getNearestEntity(VillagerEntity.class, v.shape.grown(8.0, 3.0, 8.0), v);
            if (mate == null) continue;
            pending.add(new int[]{c.i + 60, mate.networkId});
            scheduled++;
        }
    }
}

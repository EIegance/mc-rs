package oracle;

/**
 * Variant "crowdsoak3" (a mob farm): a dark sealed room 12 blocks above the pit with three spawners (zombies, skeletons, spiders;
 * up to 12 nearby, 3 or 4 at a time) and a water source whose current carries the mobs over a hole in the floor; they fall 12 blocks
 * into the pit (fall damage, the reinforcements roll of a hurt zombie), where the player and the second player fight them among
 * the usual friends, TNT and furniture. Hard, night, 900 ticks.
 */
final class ScenarioCrowdsoak3 extends ScenarioCrowdsoak {
    long seed() {
        return 3131L;
    }

    int waveEvery() {
        return 100000;
    }

    int waveSize() {
        return 0;
    }

    void pit(Ctx c) {
        int y = py + 12;
        D172.fill(c, px - 5, y - 1, pz - 5, px + 5, y + 4, pz + 5, 1, 0);
        D172.fill(c, px - 4, y, pz - 4, px + 4, y + 3, pz + 4, 0, 0);
        // the hole at the east end of the room's floor (the shaft below it is open air down to the pit)
        D172.fill(c, px + 4, y - 1, pz, px + 4, y - 1, pz, 0, 0);
        ScenarioCavespider.spawner(c, px, y, pz, 54, 40, 80, 4, 12, 40, 4);
        ScenarioCavespider.spawner(c, px - 2, y, pz + 2, 51, 40, 80, 3, 12, 40, 4);
        ScenarioCavespider.spawner(c, px - 2, y, pz - 2, 52, 40, 80, 3, 12, 40, 4);
        // the water source at the west wall: the current carries what stands on the floor towards the hole
        D172.fill(c, px - 4, y, pz, px - 4, y, pz, 9, 0);
    }
}

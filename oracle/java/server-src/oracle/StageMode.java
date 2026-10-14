package oracle;

import net.minecraft.world.WorldSettings;

/**
 * The part of the D193 stage scenarios (creativeplace, adventure, namedcont, armortag) on top of {@link StageBase}: the
 * game mode of the player ({@code gamemode i:tick i:mode}, the real {@code ServerPlayerEntity.setGameMode}, which sends
 * game event 3) and stacks given at any tick ({@code give} records, replayed by the stage test at their tick).
 */
abstract class StageMode extends StageBase {
    /** {tick, slot, id, count, damage}. */
    final java.util.List<int[]> gives = new java.util.ArrayList<int[]>();

    void giveAt(int tick, int slot, int id, int count, int damage) {
        gives.add(new int[]{tick, slot, id, count, damage});
    }

    /** Gives the stacks due at this tick. */
    void runGives(Ctx c) {
        for (int[] g : gives) {
            if (g[0] == c.i) give(c, g[1], g[2], g[3], g[4]);
        }
    }

    void gameMode(Ctx c, int mode) {
        c.p.setGameMode(WorldSettings.GameMode.byId(mode));
        c.lines.add("gamemode i:" + c.i + " i:" + mode);
    }

    /** A right-click in the air with the held stack (the client's x = -1, y = -1, z = -1, face 255 packet). */
    void useAir(int tick) {
        click(tick, -1, -1, -1, 255);
    }
}

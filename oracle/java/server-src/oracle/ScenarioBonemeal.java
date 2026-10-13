package oracle;

import java.util.ArrayList;
import java.util.List;

/**
 * Variant "bonemeal" (D145): bone meal (dye 15) on saplings (every type, one already at its second stage, a 2 x 2 of
 * jungle saplings), wheat / carrots / potatoes / stems (until fully grown, then refused), mushrooms, cocoa, grass (the
 * scatter of tall grass and flowers, with obstacles) and things it cannot fertilize. Same machinery as
 * {@link ScenarioTooluse}.
 */
final class ScenarioBonemeal extends ScenarioTooluse {
    List<T> tests() {
        List<T> l = new ArrayList<T>();
        int[] dirt = {0, -1, 0, 3, 0};
        // ---- saplings: oak, spruce, birch, jungle, a lone jungle (no giant tree), the 2 x 2, one already at its second stage
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 6, 0).clicks(12, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 6, 1).clicks(12, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 6, 2).clicks(12, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 6, 3).clicks(12, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(-1, -1, -1, 3, 0, 0, -1, -1, 3, 0, -1, -1, 0, 3, 0, 0, -1, 0, 3, 0, -1, 0, -1, 6, 3, 0, 0, -1, 6, 3, -1, 0, 0, 6, 3, 0, 0, 0, 6, 3)
                .clicks(14, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 6, 8).clicks(8, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 2, 0, 0, 0, 0, 6, 9).clicks(8, 351, 15, 64, 1, 0, 0, 0).tail(12));
        // ---- crops and stems on farmland
        l.add(t().puts(0, -1, 0, 60, 7, 0, 0, 0, 59, 0).clicks(5, 351, 15, 64, 1, 0, 0, 0));
        l.add(t().puts(0, -1, 0, 60, 7, 0, 0, 0, 141, 2).clicks(5, 351, 15, 3, 1, 0, 0, 0));
        l.add(t().puts(0, -1, 0, 60, 7, 0, 0, 0, 142, 1).clicks(5, 351, 15, 1, 1, 0, 0, 0));
        l.add(t().puts(0, -1, 0, 60, 7, 0, 0, 0, 104, 0).clicks(5, 351, 15, 64, 1, 0, 0, 0));
        l.add(t().puts(0, -1, 0, 60, 7, 0, 0, 0, 105, 3).clicks(5, 351, 15, 64, 1, 0, 0, 0));
        // ---- mushrooms on mycelium and dirt (a huge mushroom with 40 %), many tries
        l.add(t().puts(0, -1, 0, 110, 0, 0, 0, 0, 39, 0).clicks(10, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 110, 0, 0, 0, 0, 40, 0).clicks(10, 351, 15, 64, 1, 0, 0, 0).tail(12));
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 40, 0, 0, 1, 0, 1, 0).clicks(6, 351, 15, 64, 1, 0, 0, 0));
        // ---- cocoa (two stages, then refused) and a jungle log it hangs on (not fertilizable)
        l.add(t().puts(0, 0, 0, 17, 3, 1, 0, 0, 127, 1).clicks(4, 351, 15, 64, 5, 1, 0, 0).click(351, 15, 5, 0, 0, 0));
        // ---- grass: the scatter over a grass floor, with obstacles, twice; at the edge of a dirt patch
        int[] g = new int[0];
        List<Integer> gl = new ArrayList<Integer>();
        for (int x = -4; x <= 4; x++) for (int z = -4; z <= 4; z++) { gl.add(x); gl.add(-1); gl.add(z); gl.add(2); gl.add(0); }
        gl.add(1); gl.add(0); gl.add(0); gl.add(1); gl.add(0);
        gl.add(-1); gl.add(0); gl.add(1); gl.add(1); gl.add(0);
        gl.add(0); gl.add(0); gl.add(-1); gl.add(18); gl.add(0);
        g = new int[gl.size()];
        for (int k = 0; k < g.length; k++) g[k] = gl.get(k);
        l.add(t().puts(g).clicks(2, 351, 15, 64, 1, 0, -1, 0).tail(12));
        l.add(t().puts(g).clicks(1, 351, 15, 64, 1, 2, -1, 1).clicks(1, 351, 15, 64, 1, -3, -1, -2).tail(12));
        // ---- nothing to fertilize: stone, air, a full-grown crop, a grass-less dirt block, a tall grass, a flower
        l.add(t().puts(1, 0, 0, 59, 7, 1, -1, 0, 60, 7, 2, 0, 0, 31, 1, 3, 0, 0, 38, 0, -1, -1, 0, 3, 0)
                .click(351, 15, 1, 0, -1, 0).click(351, 15, 1, 0, 0, 0).click(351, 15, 1, 1, 0, 0).click(351, 15, 1, -1, -1, 0)
                .click(351, 15, 1, 2, 0, 0).click(351, 15, 1, 3, 0, 0));
        // ---- other dye is not bone meal: a red dye on a sapling
        l.add(t().puts(0, -1, 0, 3, 0, 0, 0, 0, 6, 0).click(351, 1, 1, 0, 0, 0));
        return l;
    }
}

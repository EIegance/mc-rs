package oracle;

import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;

import net.minecraft.block.Block;
import net.minecraft.world.biome.Biome;
import net.minecraft.world.gen.feature.decorator.FeatureDecorator;

/**
 * Golden data for the biome decorators (suite decorators): per registered Biome.BY_ID entry, its class and its
 * FeatureDecorator's settings after Biome.<clinit>.
 *
 * decorator <biome id> <class u:> <lilyPad> <tree> <flower> <grass> <deadBush> <mushroom> <sugarcane> <cactus>
 *           <gravelPatch> <sandPatch> <clayPatch> <hugeMushroom> <placeLakes>
 */
final class DecoratorProbe {

    private final Writer out;

    DecoratorProbe(Writer out) {
        this.out = out;
    }

    private static String u(String s) {
        StringBuilder sb = new StringBuilder("u:");
        for (char c : s.toCharArray()) sb.append(String.format("%04x", (int) c));
        return sb.toString();
    }

    private static int i(Object o, String field) throws Exception {
        return Names.field(FeatureDecorator.class, field).getInt(o);
    }

    void decorators() throws Exception {
        Names.init(Block.class);
        Names.init(Biome.class);
        Field dec = Names.field(Biome.class, "decorator");
        for (int id = 0; id < Biome.BY_ID.length; id++) {
            Biome b = Biome.BY_ID[id];
            if (b == null) continue;
            Object d = dec.get(b);
            out.write("decorator i:" + id + " " + u(Names.simpleName(b.getClass())) + " i:" + i(d, "lilyPadAttempts") + " i:"
                    + i(d, "treeAttempts") + " i:" + i(d, "flowerAttempts") + " i:" + i(d, "grassAttempts") + " i:"
                    + i(d, "deadBushAttempts") + " i:" + i(d, "mushroomAttempts") + " i:" + i(d, "sugarcaneAttempts") + " i:"
                    + i(d, "cactusAttempts") + " i:" + i(d, "gravelPatchAttempts") + " i:" + i(d, "sandPatchAttempts") + " i:"
                    + i(d, "clayPatchAttempts") + " i:" + i(d, "hugeMushroomAttempts") + " z:"
                    + (Names.field(FeatureDecorator.class, "placeLakes").getBoolean(d) ? 1 : 0) + "\n");
        }
    }
}

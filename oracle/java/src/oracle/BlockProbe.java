package oracle;

import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.util.IdentityHashMap;
import java.util.Map;

import net.minecraft.block.Block;
import net.minecraft.block.material.Material;

/**
 * Golden data for the static block registry (suite blocks): every Material constant and every registered Block's
 * properties after Block.<clinit> (incl. the USES_NEIGHBOR_LIGHT pass and IS_TRANSLUCENT[0] = true at its end).
 *
 * material <name> <liquid> <solid> <opaque> <blocksMovement> <flammable> <replaceable> <solidBlocking>
 *          <toolNotRequired> <pistonMoveBehavior> <canBeBrokenInAdventureMode> <mapColorId>
 * block <id> <key u:> <spriteName u: or "null"> <class u:> <material name> <isSolidRender[]> <opacity> <translucent>
 *       <light> <usesNeighborLight> <miningTime f> <blastResistance f> <ticksRandomly> <hasBlockEntity>
 *       <minX d> <minY d> <minZ d> <maxX d> <maxY d> <maxZ d> <slipperiness f> <gravity f> <isCube> <renderType>
 *       <canRayTrace> <isSignalSource> <pistonMoveBehavior> <Block.isSolid(id)> <hasStats> <acceptsImmediateTicks>
 *       <isAnalogSignalSource> <renderLayer> <sounds key u:> <volume f> <pitch f> <break u:> <step u:> <place u:>
 *       <isSolidRender()> <f_12284928>
 * unregistered <id> <isSolidRender[]> <opacity> <translucent> <light> <usesNeighborLight>   (non-default entries only)
 */
final class BlockProbe {

    private final Writer out;

    BlockProbe(Writer out) {
        this.out = out;
    }

    private void rec(String op, String... values) throws IOException {
        out.write(op);
        for (String v : values) {
            out.write(' ');
            out.write(v);
        }
        out.write('\n');
    }

    private static String u(String s) {
        return s == null ? "null" : NbtProbe.u(s);
    }

    private static Object field(Object o, String name) throws Exception {
        Field f = Block.class.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    void blocks() throws Exception {
        Class.forName("net.minecraft.block.Block"); // Block before Item, as in the game
        Map<Material, String> names = new IdentityHashMap<Material, String>();
        for (Field f : Material.class.getDeclaredFields()) {
            if (Modifier.isStatic(f.getModifiers()) && f.getType() == Material.class) {
                Material m = (Material) f.get(null);
                names.put(m, f.getName());
                rec("material", f.getName(), Probe.z(m.isLiquid()), Probe.z(m.isSolid()), Probe.z(m.isOpaque()),
                        Probe.z(m.blocksMovement()), Probe.z(m.isFlammable()), Probe.z(m.isReplaceable()),
                        Probe.z(m.isSolidBlocking()), Probe.z(m.isToolNotRequired()), Probe.i(m.getPistonMoveBehavior()),
                        Probe.z(m.canBeBrokenInAdventureMode()), Probe.i(m.color.id));
            }
        }
        for (int id = 0; id < 4096; id++) {
            Block b = Block.BY_ID[id];
            if (b == null) {
                // unregistered ids: record any static-array entry that is not the default
                if (Block.IS_SOLID_RENDER[id] || Block.OPACITIES[id] != 0 || Block.IS_TRANSLUCENT[id] || Block.LIGHT[id] != 0
                        || Block.USES_NEIGHBOR_LIGHT[id]) {
                    rec("unregistered", Probe.i(id), Probe.z(Block.IS_SOLID_RENDER[id]), Probe.i(Block.OPACITIES[id]),
                            Probe.z(Block.IS_TRANSLUCENT[id]), Probe.i(Block.LIGHT[id]), Probe.z(Block.USES_NEIGHBOR_LIGHT[id]));
                }
                continue;
            }
            String mat = names.get(b.material);
            if (mat == null) throw new IllegalStateException("unknown material for block " + id);
            Block.Sounds s = b.sounds;
            rec("block", Probe.i(id), u((String) field(b, "key")), u(b.spriteName), u(b.getClass().getSimpleName()), mat,
                    Probe.z(Block.IS_SOLID_RENDER[id]), Probe.i(Block.OPACITIES[id]), Probe.z(Block.IS_TRANSLUCENT[id]),
                    Probe.i(Block.LIGHT[id]), Probe.z(Block.USES_NEIGHBOR_LIGHT[id]), Probe.f(b.miningTime),
                    Probe.f(b.blastResistance), Probe.z(b.ticksRandomly()), Probe.z(b.hasBlockEntity()),
                    Probe.d(b.minX), Probe.d(b.minY), Probe.d(b.minZ), Probe.d(b.maxX), Probe.d(b.maxY), Probe.d(b.maxZ),
                    Probe.f(b.slipperiness), Probe.f(b.gravity), Probe.z(b.isCube()), Probe.i(b.getRenderType()),
                    Probe.z(b.canRayTrace()), Probe.z(b.isSignalSource()), Probe.i(b.getPistonMoveBehavior()),
                    Probe.z(Block.isSolid(id)), Probe.z(b.hasStats()), Probe.z(b.acceptsImmediateTicks()),
                    Probe.z(b.isAnalogSignalSource()), Probe.i(b.getRenderLayer()), u(s.key), Probe.f(s.getVolume()),
                    Probe.f(s.getPitch()), u(s.getBreakSound()), u(s.getStepSound()), u(s.getPlaceSound()),
                    Probe.z(b.isSolidRender()), Probe.z(b.f_12284928));
        }
    }
}

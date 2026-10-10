package oracle;

import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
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


    /** A field read by its named name on {@code owner} (the original's access may be narrower than the named jar's). */
    private static Object fv(Object o, Class<?> owner, String name) throws Exception {
        return Names.field(owner, name).get(o);
    }

    /** A no-argument method by its named name, found on the object's class or a superclass. */
    private static Object call(Object o, String name) throws Exception {
        for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) {
            try {
                return Names.method(c, name).invoke(o);
            } catch (NoSuchMethodException e) {
                // declared higher up
            }
        }
        throw new NoSuchMethodException(Names.named(o.getClass()) + "." + name);
    }

    private static boolean zb(Object o, String name) throws Exception {
        return (Boolean) call(o, name);
    }

    private static int ib(Object o, String name) throws Exception {
        return (Integer) call(o, name);
    }

    private static float fl(Object o, Class<?> owner, String name) throws Exception {
        return (Float) fv(o, owner, name);
    }

    private static double db(Object o, String name) throws Exception {
        return (Double) fv(o, Block.class, name);
    }

    void blocks() throws Exception {
        Names.init(Block.class); // Block before Item, as in the game
        Map<Object, String> names = new IdentityHashMap<Object, String>();
        for (Field f : Material.class.getDeclaredFields()) {
            if (Modifier.isStatic(f.getModifiers()) && f.getType() == Material.class) {
                f.setAccessible(true);
                Object m = f.get(null);
                names.put(m, Names.fieldName(f));
                Object color = fv(m, Material.class, "color");
                rec("material", Names.fieldName(f), Probe.z(zb(m, "isLiquid")), Probe.z(zb(m, "isSolid")),
                        Probe.z(zb(m, "isOpaque")), Probe.z(zb(m, "blocksMovement")), Probe.z(zb(m, "isFlammable")),
                        Probe.z(zb(m, "isReplaceable")), Probe.z(zb(m, "isSolidBlocking")),
                        Probe.z(zb(m, "isToolNotRequired")), Probe.i(ib(m, "getPistonMoveBehavior")),
                        Probe.z(zb(m, "canBeBrokenInAdventureMode")),
                        Probe.i((Integer) fv(color, net.minecraft.block.material.MapColor.class, "id")));
            }
        }
        boolean[] solidRender = (boolean[]) fv(null, Block.class, "IS_SOLID_RENDER");
        int[] opacities = (int[]) fv(null, Block.class, "OPACITIES");
        boolean[] translucent = (boolean[]) fv(null, Block.class, "IS_TRANSLUCENT");
        int[] light = (int[]) fv(null, Block.class, "LIGHT");
        boolean[] neighborLight = (boolean[]) fv(null, Block.class, "USES_NEIGHBOR_LIGHT");
        Object[] byId = (Object[]) fv(null, Block.class, "BY_ID");
        Method isSolidStatic = Names.method(Block.class, "isSolid", int.class);
        for (int id = 0; id < 4096; id++) {
            Object b = byId[id];
            if (b == null) {
                // unregistered ids: record any static-array entry that is not the default
                if (solidRender[id] || opacities[id] != 0 || translucent[id] || light[id] != 0 || neighborLight[id]) {
                    rec("unregistered", Probe.i(id), Probe.z(solidRender[id]), Probe.i(opacities[id]),
                            Probe.z(translucent[id]), Probe.i(light[id]), Probe.z(neighborLight[id]));
                }
                continue;
            }
            String mat = names.get(fv(b, Block.class, "material"));
            if (mat == null) throw new IllegalStateException("unknown material for block " + id);
            Object s = fv(b, Block.class, "sounds");
            Class<?> sc = Block.Sounds.class;
            rec("block", Probe.i(id), u((String) fv(b, Block.class, "key")), u((String) fv(b, Block.class, "spriteName")),
                    u(Names.simpleName(b.getClass())), mat,
                    Probe.z(solidRender[id]), Probe.i(opacities[id]), Probe.z(translucent[id]),
                    Probe.i(light[id]), Probe.z(neighborLight[id]), Probe.f(fl(b, Block.class, "miningTime")),
                    Probe.f(fl(b, Block.class, "blastResistance")), Probe.z(zb(b, "ticksRandomly")), Probe.z(zb(b, "hasBlockEntity")),
                    Probe.d(db(b, "minX")), Probe.d(db(b, "minY")), Probe.d(db(b, "minZ")), Probe.d(db(b, "maxX")),
                    Probe.d(db(b, "maxY")), Probe.d(db(b, "maxZ")),
                    Probe.f(fl(b, Block.class, "slipperiness")), Probe.f(fl(b, Block.class, "gravity")),
                    Probe.z(zb(b, "isCube")), Probe.i(ib(b, "getRenderType")),
                    Probe.z(zb(b, "canRayTrace")), Probe.z(zb(b, "isSignalSource")), Probe.i(ib(b, "getPistonMoveBehavior")),
                    Probe.z((Boolean) isSolidStatic.invoke(null, id)), Probe.z(zb(b, "hasStats")),
                    Probe.z(zb(b, "acceptsImmediateTicks")), Probe.z(zb(b, "isAnalogSignalSource")),
                    Probe.i(ib(b, "getRenderLayer")), u((String) fv(s, sc, "key")), Probe.f((Float) call(s, "getVolume")),
                    Probe.f((Float) call(s, "getPitch")), u((String) call(s, "getBreakSound")),
                    u((String) call(s, "getStepSound")), u((String) call(s, "getPlaceSound")),
                    Probe.z(zb(b, "isSolidRender")), Probe.z((Boolean) fv(b, Block.class, "f_12284928")));
        }
    }
}

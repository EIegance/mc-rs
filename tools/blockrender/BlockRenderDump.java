package blockrender;

import java.io.FileOutputStream;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.Set;

import net.minecraft.block.Block;
import net.minecraft.client.render.texture.Sprite;
import net.minecraft.client.render.texture.SpriteRegistry;
import net.minecraft.item.Item;

/**
 * Dumps what the block renderer of the ORIGINAL client knows statically about blocks (run by
 * tools/scripts/gen_block_render_table.py: compiled against the named jar, remapped to official names and run
 * against Mojang's client.jar, like the oracle probes - DECISIONS D30):
 *
 * sprite name                                       every name registered on the block atlas, in registration order
 * block  id class renderType renderLayer isCube isSolidRender material minX minY minZ maxX maxY maxZ then 96
 *        sprite names: getSprite(face, meta) for meta 0..15, face 0..5 ("-" where it throws or is null)
 *
 * Sprites are the names given to SpriteRegistry.registerSprite (a recording registry: no textures are loaded); a
 * FlippedSprite (doors) reports its source's name with a "~" prefix. The atlas registration follows
 * TextureAtlas.registerSprites for type 0: blocks, the world renderer's mining sprites, the entity renderers' (the
 * item frame's background), the items of atlas type 0, then "missingno".
 */
public final class BlockRenderDump {

    private static final Map<Object, String> NAMES = new java.util.IdentityHashMap<Object, String>();
    private static final Set<String> REGISTERED = new LinkedHashSet<String>();

    private static Sprite sprite(final String name) {
        Object p = Proxy.newProxyInstance(Sprite.class.getClassLoader(), new Class<?>[] {Sprite.class}, new InvocationHandler() {
            public Object invoke(Object proxy, Method m, Object[] args) {
                String n = m.getName();
                Class<?> r = m.getReturnType();
                if (r == String.class) return name;
                if (r == int.class) return 16;
                if (r == float.class) return 0.0F;
                if (r == boolean.class) return proxy == args[0];
                if (n.equals("hashCode")) return System.identityHashCode(proxy);
                return null;
            }
        });
        NAMES.put(p, name);
        return (Sprite) p;
    }

    private static String name(Sprite s) {
        if (s == null) return "-";
        String n = NAMES.get(s);
        if (n != null) return n;
        // a FlippedSprite wraps one of ours: its getName delegates
        try {
            return "~" + s.getName();
        } catch (RuntimeException e) {
            return "?";
        }
    }

    public static void main(String[] args) throws Exception {
        Writer out = new OutputStreamWriter(new FileOutputStream(args[0]), "UTF-8");
        Block.class.getName();
        Item.class.getName();
        SpriteRegistry reg = (SpriteRegistry) Proxy.newProxyInstance(SpriteRegistry.class.getClassLoader(),
                new Class<?>[] {SpriteRegistry.class}, new InvocationHandler() {
            public Object invoke(Object proxy, Method m, Object[] a) {
                if (m.getName().equals("hashCode")) return 0;
                if (m.getName().equals("equals")) return proxy == a[0];
                if (m.getName().equals("toString")) return "registry";
                String n = (String) a[0];
                REGISTERED.add(n);
                return sprite(n);
            }
        });
        for (Block b : Block.BY_ID) if (b != null) b.registerSprites(reg);
        // WorldRenderer.registerSprites (the mining progress) and ItemFrameRenderer.registerSprites
        for (int i = 0; i < 10; i++) reg.registerSprite("destroy_stage_" + i);
        reg.registerSprite("itemframe_background");
        for (Item i : Item.BY_ID) if (i != null && i.getAtlasType() == 0) i.registerSprites(reg);
        for (String n : REGISTERED) out.write("sprite\t" + n + "\n");
        out.write("sprite\tmissingno\n");
        for (Block b : Block.BY_ID) {
            if (b == null) continue;
            b.resetShape();
            StringBuilder line = new StringBuilder("block\t" + b.id + "\t" + b.getClass().getSimpleName() + "\t" + b.getRenderType()
                    + "\t" + b.getRenderLayer() + "\t" + (b.isCube() ? 1 : 0) + "\t" + (b.isSolidRender() ? 1 : 0) + "\t"
                    + b.material.getClass().getSimpleName() + "\t" + b.getMinX() + "\t" + b.getMinY() + "\t" + b.getMinZ() + "\t"
                    + b.getMaxX() + "\t" + b.getMaxY() + "\t" + b.getMaxZ());
            for (int meta = 0; meta < 16; meta++) {
                for (int f = 0; f < 6; f++) {
                    String n;
                    try {
                        n = name(b.getSprite(f, meta));
                    } catch (RuntimeException e) {
                        n = "-";
                    }
                    line.append('\t').append(n);
                }
            }
            out.write(line + "\n");
        }
        out.close();
    }
}

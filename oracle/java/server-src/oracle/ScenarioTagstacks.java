package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.inventory.Inventory;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "tagstacks" (T1): stacks that carry a tag (fireworks, renamed items, skulls with an owner, written books, enchanted
 * tools) where the server compares tags ({@code ItemStack.matchesNbt}, {@code ItemStack.matches}), and the bat spawn egg.
 * <ol>
 * <li>Pickups (6 .. 258, one case every 14 ticks): the hotbar holds a stack (or two) and an item entity with the same item is
 *     dropped on the player: the same tag (merged), another tag, no tag against a tagged stack and the other way round, a stack
 *     that is nearly full (a part merges, the rest goes to a new slot), items that do not stack (written book, enchanted sword).</li>
 * <li>Hoppers (3 .. 145, lanes of chest / hopper / chest at z + 4, every 3 blocks): a hopper moves a stack into a chest slot that
 *     holds the same item with the same tag / another tag / no tag, enchanted swords (size 1 is not above the maximum), rockets
 *     that fill a slot, a dropper that feeds a hopper (a redstone block pulses it, its Random pinned), a hopper that sucks up item
 *     entities that fall on it. From 120 the containers are broken one per tick: their contents scatter as item entities
 *     (recorded with their tags by the per-tick {@code enbt}).</li>
 * <li>Right-clicks (268 .. 300): an enchanted pickaxe on a block (the client's copy equals the server's: no slot packet), the same
 *     with a client tag that differs only in its name, named stone placed, a written book in the air, a rocket on a block.</li>
 * <li>Bat spawn eggs (312 ..): on a block, on water (looking down), dispensed twice.</li>
 * <li>A chest menu (346 ..): the cursor puts a renamed stack on the same / another tag, shift-clicks both ways, a double-click
 *     collects the stacks with the same tag.</li>
 * </ol>
 * Records: {@code givenbt} (a stack in a slot), {@code itemnbt i:tick d:x d:y d:z hex} (an item entity with a tagged stack),
 * {@code csetn i:tick i:x i:y i:z i:slot hex} (a stack with a tag in a container), {@code dpin}, {@code wfill} (flags given).
 */
final class ScenarioTagstacks extends Scenario {
    int px, py, pz;

    boolean pnbt() {
        return true;
    }

    // ---- stacks ----

    static ItemStack rocket(int flight, int size) {
        ItemStack s = new ItemStack(401, size, 0);
        NbtCompound tag = new NbtCompound();
        NbtCompound fw = new NbtCompound("Fireworks");
        fw.putByte("Flight", (byte) flight);
        tag.put("Fireworks", fw);
        s.nbt = tag;
        return s;
    }

    static ItemStack star(int type, int color, int size) {
        ItemStack s = new ItemStack(402, size, 0);
        NbtCompound tag = new NbtCompound();
        NbtCompound ex = new NbtCompound("Explosion");
        ex.putIntArray("Colors", new int[]{color});
        ex.putByte("Type", (byte) type);
        tag.put("Explosion", ex);
        s.nbt = tag;
        return s;
    }

    static ItemStack named(int id, int meta, int size, String name) {
        ItemStack s = new ItemStack(id, size, meta);
        s.setName(name);
        return s;
    }

    static ItemStack cobble(int size, String name) {
        return name == null ? new ItemStack(4, size, 0) : named(4, 0, size, name);
    }

    static ItemStack skull(String owner, int size) {
        ItemStack s = new ItemStack(397, size, 3);
        NbtCompound t = new NbtCompound();
        t.putString("SkullOwner", owner);
        s.nbt = t;
        return s;
    }

    static ItemStack sword(int level) {
        return ScenarioAnvil.enchanted(276, 0, 16, level);
    }

    static ItemStack[] a(ItemStack... s) {
        return s;
    }

    // ---- the script ----

    static final class Case {
        final ItemStack[] have;
        final ItemStack drop;

        Case(ItemStack[] have, ItemStack drop) {
            this.have = have;
            this.drop = drop;
        }
    }

    final List<Case> cases = new ArrayList<Case>();

    ScenarioTagstacks() {
        cases.add(new Case(a(rocket(1, 3)), rocket(1, 2)));
        cases.add(new Case(a(rocket(1, 3)), rocket(2, 2)));
        cases.add(new Case(a(rocket(1, 3), rocket(2, 4)), rocket(2, 1)));
        cases.add(new Case(a(star(1, 0xFF0000, 2)), star(1, 0xFF0000, 1)));
        cases.add(new Case(a(star(1, 0xFF0000, 2)), star(2, 0xFF0000, 1)));
        cases.add(new Case(a(cobble(3, "A")), cobble(2, "A")));
        cases.add(new Case(a(cobble(3, "A")), cobble(2, "B")));
        cases.add(new Case(a(cobble(3, "A")), cobble(2, null)));
        cases.add(new Case(a(cobble(3, null)), cobble(2, "A")));
        cases.add(new Case(a(cobble(3, null), cobble(3, "A")), cobble(1, null)));
        cases.add(new Case(a(skull("Notch", 2)), skull("Notch", 1)));
        cases.add(new Case(a(skull("Notch", 2)), skull("Jeb", 1)));
        cases.add(new Case(a(named(421, 0, 2, "Bob")), named(421, 0, 1, "Bob")));
        cases.add(new Case(a(ScenarioBook.book(387, new String[]{"p"}, "T", "me", false)), ScenarioBook.book(387, new String[]{"p"}, "T", "me", false)));
        cases.add(new Case(a(sword(2)), sword(2)));
        cases.add(new Case(a(rocket(1, 62)), rocket(1, 5)));
        cases.add(new Case(a(cobble(60, "A")), cobble(10, "A")));
        cases.add(new Case(a(cobble(3, "A"), cobble(3, "B")), cobble(1, "B")));
    }

    // ---- recording helpers ----

    /** The stack's save data ({@code ItemStack.writeNbt}: the tag is renamed "tag"), hex. */
    static String stackHex(ItemStack s) throws Exception {
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        return ServerProbe.hex(bo.toByteArray());
    }

    void give(Ctx c, int slot, ItemStack s) throws Exception {
        String hex = stackHex(s);
        c.p.inventory.items[slot] = s;
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + hex);
    }

    void clearHotbar(Ctx c) {
        for (int k = 0; k < 36; k++) {
            if (c.p.inventory.items[k] != null) PotionUtil.clear(c, k);
        }
    }

    void dropAt(Ctx c, ItemStack s, double x, double y, double z) throws Exception {
        String hex = stackHex(s);
        c.lines.add("itemnbt i:" + c.i + " d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " " + hex);
        c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, y, z, s));
    }

    void cset(Ctx c, int x, int y, int z, int slot, ItemStack s) throws Exception {
        String hex = stackHex(s);
        ((Inventory) c.world.getBlockEntity(x, y, z)).setItem(slot, s);
        c.lines.add("csetn i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " " + hex);
    }

    void pin(Ctx c, int x, int y, int z, long seed) throws Exception {
        java.lang.reflect.Field rf = Names.field(net.minecraft.block.entity.DispenserBlockEntity.class, "random");
        rf.setAccessible(true);
        rf.set(c.world.getBlockEntity(x, y, z), new java.util.Random(seed));
        c.lines.add("dpin i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " l:" + seed);
    }

    /** Blocks with the given flags, recorded as {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags}. */
    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        fill(c, x, y, z, x, y, z, id, meta, 2);
    }

    /** A PlayerUsePacket as the client writes it for a held stack with its tag. */
    static net.minecraft.network.packet.Packet use(int x, int y, int z, int face, ItemStack held) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeInt(x);
        o.write(y);
        o.writeInt(z);
        o.write(face);
        net.minecraft.network.packet.Packet.writeItem(held, o);
        o.write((int) (0.5F * 16.0F));
        o.write((int) (1.0F * 16.0F));
        o.write((int) (0.5F * 16.0F));
        net.minecraft.network.packet.PlayerUsePacket pk = new net.minecraft.network.packet.PlayerUsePacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }

    ItemStack held(Ctx c) {
        return c.p.inventory.items[c.p.inventory.selectedSlot];
    }

    void useBlock(Ctx c, int dx, ItemStack sent) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, use(px + dx, py - 1, pz, 1, sent));
    }

    void useAir(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, use(-1, 255, -1, 255, held(c)));
    }

    // ---- the chest menu ----

    int menuId = 0;

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1 || mode == 6) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    // ---- the lanes ----

    static final int LANES = 9;

    int lx(int k) {
        return px + 2 + 3 * k;
    }

    void lanes(Ctx c) {
        int z = pz + 4;
        for (int k = 0; k < LANES; k++) {
            int x = lx(k);
            put(c, x, py, z, 54, 2);
            put(c, x, py + 1, z, 154, 0);
            if (k < 6 || k == 8) put(c, x, py + 2, z, 54, 2);
            else if (k == 6) put(c, x, py + 2, z, 158, 0);
        }
    }

    void fillLanes(Ctx c) throws Exception {
        int z = pz + 4;
        // 0: the same tag, 1: another tag, 2: no tag into a tagged slot, 3: tagged into a plain slot
        cset(c, lx(0), py, z, 0, cobble(5, "N"));
        cset(c, lx(0), py + 2, z, 0, cobble(3, "N"));
        cset(c, lx(1), py, z, 0, cobble(5, "N"));
        cset(c, lx(1), py + 2, z, 0, cobble(3, "M"));
        cset(c, lx(2), py, z, 0, cobble(5, "N"));
        cset(c, lx(2), py + 2, z, 0, cobble(3, null));
        cset(c, lx(3), py, z, 0, cobble(5, null));
        cset(c, lx(3), py + 2, z, 0, cobble(3, "N"));
        // 4: enchanted swords (size 1 against the maximum 1: the merge adds nothing)
        cset(c, lx(4), py, z, 0, sword(2));
        cset(c, lx(4), py + 2, z, 0, sword(2));
        cset(c, lx(4), py + 2, z, 1, sword(3));
        // 5: rockets that fill a slot and go on into the next
        cset(c, lx(5), py, z, 0, rocket(1, 62));
        cset(c, lx(5), py + 2, z, 0, rocket(1, 5));
        // 6: a dropper over a hopper over a chest
        cset(c, lx(6), py + 1, z, 0, cobble(10, "N"));
        cset(c, lx(6), py + 2, z, 0, cobble(3, "N"));
        cset(c, lx(6), py + 2, z, 1, cobble(2, "M"));
        pin(c, lx(6), py + 2, z, 4242);
        // 7: a hopper that sucks up item entities
        cset(c, lx(7), py + 1, z, 0, cobble(10, "N"));
        // 8: the same tag on another damage value (wool of two colours): not the same stack
        cset(c, lx(8), py, z, 0, named(35, 1, 5, "N"));
        cset(c, lx(8), py + 2, z, 0, named(35, 2, 3, "N"));
    }

    int[][] breaks() {
        int z = pz + 4;
        List<int[]> l = new ArrayList<int[]>();
        for (int k = 0; k < LANES; k++) {
            l.add(new int[]{lx(k), py + 1, z});
            if (k <= 6 || k == 8) l.add(new int[]{lx(k), py + 2, z});
            l.add(new int[]{lx(k), py, z});
        }
        return l.toArray(new int[0][]);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 8, py, pz - 2, px + 30, py + 10, pz + 7, 0, 0, 2);
            fill(c, px - 8, py - 3, pz - 2, px + 30, py - 1, pz + 7, 1, 0, 2);
            // water in the floor two blocks ahead (the egg row looks down at it)
            fill(c, px, py - 1, pz + 2, px, py - 1, pz + 2, 9, 0, 2);
            // the dispenser that throws eggs, facing -x
            put(c, px - 3, py, pz, 23, 4);
        }
        if (i == 3) {
            lanes(c);
            // the chest of the menu rows, two blocks ahead and one to the left
            put(c, px - 1, py, pz + 2, 54, 2);
        }
        if (i < 6) return;
        // the pickups
        for (int k = 0; k < cases.size(); k++) {
            int t0 = 6 + 14 * k;
            Case cs = cases.get(k);
            if (i == t0) {
                clearHotbar(c);
                for (int j = 0; j < cs.have.length; j++) give(c, j, cs.have[j]);
            }
            if (i == t0 + 1) dropAt(c, cs.drop, c.p.x, c.p.y + 0.5, c.p.z);
        }
        // the hoppers
        if (i == 10) fillLanes(c);
        int z = pz + 4;
        if (i == 30) {
            dropAt(c, cobble(2, "N"), lx(7) + 0.5, py + 4.0, z + 0.5);
            dropAt(c, cobble(2, "M"), lx(7) + 0.5, py + 5.0, z + 0.5);
        }
        if (i == 60) {
            dropAt(c, cobble(1, null), lx(7) + 0.5, py + 4.0, z + 0.5);
            dropAt(c, cobble(3, "N"), lx(7) + 0.5, py + 5.0, z + 0.5);
        }
        // the dropper of lane 6 pulses five times (a redstone block next to it)
        for (int j = 0; j < 5; j++) {
            if (i == 40 + 12 * j) fill(c, lx(6) + 1, py + 2, z, lx(6) + 1, py + 2, z, 152, 0, 3);
            if (i == 46 + 12 * j) fill(c, lx(6) + 1, py + 2, z, lx(6) + 1, py + 2, z, 0, 0, 3);
        }
        int[][] br = breaks();
        if (i >= 120 && i - 120 < br.length) {
            int[] b = br[i - 120];
            fill(c, b[0], b[1], b[2], b[0], b[1], b[2], 0, 0, 3);
        }
        // the right-clicks
        if (i == 268) {
            give(c, 0, ScenarioAnvil.enchanted(257, 0, 32, 3));
            give(c, 1, named(1, 0, 3, "Rock"));
            give(c, 2, ScenarioBook.book(387, new String[]{"p"}, "T", "me", false));
            give(c, 3, rocket(1, 2));
            PotionUtil.give(c, 4, 383, 4, 65);
        }
        if (i == 270) selectSlot(c, 0);
        if (i == 272) useBlock(c, 1, held(c));
        if (i == 276) {
            // the client's copy with a tag named otherwise: not the same stack
            ItemStack cp = held(c).copy();
            cp.nbt.setName("");
            useBlock(c, 1, cp);
        }
        if (i == 280) selectSlot(c, 1);
        if (i == 282) useBlock(c, 1, held(c));
        if (i == 286) selectSlot(c, 2);
        if (i == 288) useAir(c);
        if (i == 292) selectSlot(c, 3);
        if (i == 294) useBlock(c, 2, held(c));
        if (i == 300) useAir(c);
        // the bat eggs
        if (i == 312) selectSlot(c, 4);
        if (i == 314) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 3, py - 1, pz + 1, 1, 383, held(c).size, 65, 0.5F, 1.0F, 0.5F));
        if (i == 318) ScenarioBow.look(c, 0.0F, 45.0F);
        if (i == 320) PotionUtil.use(c, 383, held(c).size, 65);
        if (i == 322) ScenarioBow.look(c, 0.0F, 0.0F);
        if (i == 324) {
            cset(c, px - 3, py, pz, 0, new ItemStack(383, 3, 65));
            pin(c, px - 3, py, pz, 777);
        }
        // the chest menu: container slots 0-26, the hotbar from 54
        if (i == 346) {
            cset(c, px - 1, py, pz + 2, 0, named(4, 0, 10, "A"));
            cset(c, px - 1, py, pz + 2, 1, named(4, 0, 5, "B"));
            give(c, 0, named(4, 0, 3, "A"));
            give(c, 1, named(4, 0, 2, "A"));
            give(c, 2, named(4, 0, 2, "B"));
            give(c, 3, cobble(2, null));
        }
        if (i == 348) {
            PlayerProbe.queue(c.conn, c.lines, c.i, use(px - 1, py, pz + 2, 1, held(c)));
            menuId = menuId % 100 + 1;
        }
        if (i == 350) click(c, 54, 0, 0);
        if (i == 351) click(c, 0, 0, 0);
        if (i == 352) click(c, 55, 0, 0);
        if (i == 353) click(c, 1, 0, 0);
        if (i == 354) click(c, 56, 0, 0);
        if (i == 356) click(c, 57, 0, 1);
        if (i == 358) click(c, 1, 0, 1);
        if (i == 360) click(c, 0, 0, 0);
        if (i == 362) click(c, 0, 0, 6);
        if (i == 364) click(c, 4, 0, 0);
        if (i == 366) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId));
        // an egg with a name: the bat carries it
        if (i == 316) give(c, 5, named(383, 65, 2, "Bruce"));
        if (i == 326) selectSlot(c, 5);
        if (i == 328) PlayerProbe.queue(c.conn, c.lines, c.i, use(px + 3, py - 1, pz + 1, 1, held(c)));
        for (int j = 0; j < 2; j++) {
            if (i == 330 + 12 * j) fill(c, px - 3, py + 1, pz, px - 3, py + 1, pz, 152, 0, 3);
            if (i == 336 + 12 * j) fill(c, px - 3, py + 1, pz, px - 3, py + 1, pz, 0, 0, 3);
        }
    }
}

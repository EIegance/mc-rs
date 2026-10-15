package oracle;

/**
 * Variant "cartmenu" (D22x, the menus of inventory minecarts): a chest minecart with stacks (one enchanted, one named) and a
 * hopper minecart, both made by the probe on a row of rails. A right-click on the chest cart opens a 27-slot chest menu
 * ("container.minecart", type 0), a stack is shift-clicked out and another in, one picked up with the cursor, put down,
 * split with the right button and dropped outside the window; the menu is closed. The hopper cart opens a 5-slot hopper
 * menu (type 9; the cart has a custom name) with a shift-click in and out. Then the chest cart is opened again and broken
 * by a sword hit while the menu is open (the menu is closed by the server; the contents scatter), and the same with the hopper
 * cart. 90 ticks; a second player joins at 40.
 */
final class ScenarioCartmenu extends CartBase {
    int k = -1, h = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            stage(c);
            for (int x = px - 3; x <= px + 3; x++) put(c, x, py, pz + 2, 66, 1);
        }
        if (i == 4) {
            cart(c, 1, px + 2.5, py, pz + 2.5);
            cart(c, 5, px - 1.5, py, pz + 2.5);
            item(c, 0, 0, 4, 64, 0);
            item(c, 0, 1, 5, 32, 0);
            item(c, 0, 4, 280, 12, 0);
            item(c, 0, 9, 257, 1, 30, 32, 3);
            item(c, 0, 12, 297, 17, 0);
            named(c, 0, 12, "Rations");
            item(c, 0, 26, 264, 3, 0);
            item(c, 1, 0, 280, 10, 0);
            item(c, 1, 2, 1, 3, 0);
            cartName(c, 1, "Sorter");
            give(c, 0, 4, 20, 0);
            give(c, 1, 5, 40, 0);
            give(c, 2, 276, 1, 0);
            give(c, 3, 280, 30, 0);
            k = cartId(c, 0);
            h = cartId(c, 1);
        }
        if (i == 8) interact(c, k, 0);
        // the chest menu: 27 chest slots, 27 inventory, the hotbar from 54
        if (i == 11) menuClick(c, 0, 0, 1);
        if (i == 13) menuClick(c, 55, 0, 1);
        if (i == 15) menuClick(c, 1, 0, 0);
        if (i == 17) menuClick(c, 7, 0, 0);
        if (i == 19) menuClick(c, 7, 1, 0);
        if (i == 21) menuClick(c, 12, 0, 0);
        if (i == 23) menuClick(c, -999, 0, 0);
        if (i == 25) menuClose(c);
        if (i == 28) interact(c, h, 0);
        // the hopper menu: 5 hopper slots, 27 inventory, the hotbar from 32
        if (i == 31) menuClick(c, 32 + 3, 0, 1);
        if (i == 33) menuClick(c, 0, 0, 1);
        if (i == 35) menuClose(c);
        if (i == 44) selectSlot(c, 2);
        if (i == 45) interact(c, k, 0);
        if (i == 48) interact(c, k, 1);
        if (i == 55) interact(c, h, 0);
        if (i == 58) interact(c, h, 1);
    }
}

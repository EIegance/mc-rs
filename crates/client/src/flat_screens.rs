//! `CustomizeFlatWorldScreen` ("Superflat Customization": the layer list of a superflat world, opened by the Create World screen's
//! "Customize" button) and `FlatWorldPresetsScreen` ("Select a Preset": the preset list and the editable generator string, opened by
//! the first one's "Presets" button). The generator-settings string they produce is `FlatWorldGeneratorSettings.toString()`
//! ([`mc_core::flat::FlatSettings::to_java_string`]); Done hands it to the Create World screen's `generatorOptions`.
//!
//! In 1.6.4 the Add Layer and Edit Layer buttons are unfinished ("(NYI)") and never shown (`visible = false`, `active = false`), so
//! a layer can only be removed; the rest of the editing is the presets and the text field.

use crate::gui::{self, Button};
use crate::item_render::{hover_name, lighting, ItemRenderer, RESCALE_NORMAL};
use crate::screen::{render_background, Action, Base, Screen};
use crate::widgets::{ListWidget, TextField};
use crate::Ctx;
use mc_core::flat::{flat_presets, FlatPreset, FlatSettings};
use render_gl::gl;
use std::cell::RefCell;
use std::rc::Rc;

/// `CreateWorldScreen.generatorOptions`, shared with the screens it opens.
pub type SharedOptions = Rc<RefCell<String>>;

/// `renderIcon(x, y)` of both lists: the 18x18 slot of the stats icons sheet (`GuiElement.STATS_ICONS_LOCATION`, u v 0 0).
fn render_slot(ctx: &mut Ctx, x: i32, y: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/stats_icons.png");
    let s = 0.0078125f32;
    let t = &mut ctx.tess;
    t.begin();
    t.vertex_uv(x as f64, (y + 18) as f64, 0.0, 0.0, (18.0 * s) as f64);
    t.vertex_uv((x + 18) as f64, (y + 18) as f64, 0.0, (18.0 * s) as f64, (18.0 * s) as f64);
    t.vertex_uv((x + 18) as f64, y as f64, 0.0, (18.0 * s) as f64, 0.0);
    t.vertex_uv(x as f64, y as f64, 0.0, 0.0, 0.0);
    t.end();
}

/// `renderIcon(x, y, item)`: the slot, then the item (when there is one) with the GUI lighting.
pub(crate) fn render_icon(ctx: &mut Ctx, x: i32, y: i32, item: Option<&mc_core::item::ItemStack>) {
    render_slot(ctx, x + 1, y + 1);
    unsafe { gl::Enable(RESCALE_NORMAL) };
    if let Some(stack) = item {
        lighting::turn_on_gui();
        ItemRenderer::default().render_gui_item(ctx, stack, x + 2, y + 2);
        lighting::turn_off();
    }
    unsafe { gl::Disable(RESCALE_NORMAL) };
}

/// `textRenderer.draw(text, x, y, color)`: no shadow.
pub(crate) fn draw_plain(ctx: &mut Ctx, text: &str, x: i32, y: i32, color: i32) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, text, x, y, color, false);
}

/// Java's `String.length()`.
fn java_len(s: &str) -> usize {
    s.encode_utf16().count()
}

// ---- CustomizeFlatWorldScreen

/// `isActive()`: a layer of the list is selected.
fn layer_selected(focused: i32, layers: usize) -> bool {
    focused > -1 && (focused as usize) < layers
}

/// Remove Layer (button 4): list entry `focused` (the list shows the layers top first, the settings keep them bottom first) goes, the
/// selection stays on the entry at its place or moves to the last one; `processLayers` follows. False when nothing is selected.
fn remove_layer(generator: &mut FlatSettings, focused: &mut i32) -> bool {
    if !layer_selected(*focused, generator.layers.len()) {
        return false;
    }
    let at = generator.layers.len() as i32 - *focused - 1;
    generator.layers.remove(at as usize);
    *focused = (*focused).min(generator.layers.len() as i32 - 1);
    generator.process_layers();
    true
}

pub struct CustomizeFlatWorldScreen {
    base: Base,
    /// `parent.generatorOptions`.
    parent_options: SharedOptions,
    /// `generator`: shared with the presets screen (`parent.getGeneratorOptions()` / `setGeneratorOptions`).
    generator: Rc<RefCell<FlatSettings>>,
    title: String,
    block_text: String,
    height_text: String,
    list: ListWidget,
    /// `LayerListWidget.focusedEntry`.
    focused: i32,
    /// A scene's pinned selection and scroll position, applied when the screen is initialised.
    pinned: Option<(i32, f32)>,
}

impl CustomizeFlatWorldScreen {
    /// `new CustomizeFlatWorldScreen(parent, generatorOptions)`: `setGeneratorOptions` parses the string.
    pub fn new(parent_options: SharedOptions) -> Self {
        let generator = Rc::new(RefCell::new(FlatSettings::of(&parent_options.borrow())));
        Self {
            base: Base::default(),
            parent_options,
            generator,
            title: String::new(),
            block_text: String::new(),
            height_text: String::new(),
            list: ListWidget::new(0, 0, 0, 0, 24),
            focused: -1,
            pinned: None,
        }
    }

    /// A scene's screen: layer `selected` (-1: none) is focused and the list scrolled to `scroll`.
    pub fn pin(mut self, selected: i32, scroll: f32) -> Self {
        self.pinned = Some((selected, scroll));
        self
    }

    /// The settings the screen edits (a scene opens the presets screen on them).
    pub fn generator(&self) -> Rc<RefCell<FlatSettings>> {
        self.generator.clone()
    }

    /// `getGeneratorOptions()`.
    pub fn generator_options(&self) -> String {
        self.generator.borrow().to_java_string()
    }

    /// `isActive()`.
    fn is_active(&self) -> bool {
        layer_selected(self.focused, self.generator.borrow().layers.len())
    }

    /// `setActive()`: Add and Edit stay inactive whatever the selection.
    fn set_active(&mut self) {
        let active = self.is_active();
        self.base.button(4).active = active;
        self.base.button(3).active = false;
        self.base.button(2).active = false;
    }

    fn button_clicked(&mut self, id: i32) -> Action {
        let mut action = Action::None;
        if id == 1 {
            action = Action::Back;
        } else if id == 0 {
            *self.parent_options.borrow_mut() = self.generator_options();
            action = Action::Back;
        } else if id == 5 {
            action = Action::Open(Box::new(FlatWorldPresetsScreen::new(self.generator.clone())));
        } else if id == 4 {
            remove_layer(&mut self.generator.borrow_mut(), &mut self.focused);
        }
        self.generator.borrow_mut().process_layers();
        self.set_active();
        action
    }
}

impl Screen for CustomizeFlatWorldScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.title = t("createWorld.customize.flat.title");
        self.block_text = t("createWorld.customize.flat.tile");
        self.height_text = t("createWorld.customize.flat.height");
        self.list = ListWidget::new(width, height, 43, height - 60, 24);
        self.list.scrollbar_x = Some(width - 70);
        self.focused = -1;
        let w2 = width / 2;
        let mut add = Button::sized(2, w2 - 154, height - 52, 100, 20, &(t("createWorld.customize.flat.addLayer") + " (NYI)"));
        let mut edit = Button::sized(3, w2 - 50, height - 52, 100, 20, &(t("createWorld.customize.flat.editLayer") + " (NYI)"));
        let remove = Button::sized(4, w2 - 155, height - 52, 150, 20, &t("createWorld.customize.flat.removeLayer"));
        add.visible = false;
        edit.visible = false;
        self.base.buttons.push(add);
        self.base.buttons.push(edit);
        self.base.buttons.push(remove);
        self.base.buttons.push(Button::sized(0, w2 - 155, height - 28, 150, 20, &t("gui.done")));
        self.base.buttons.push(Button::sized(5, w2 + 5, height - 52, 150, 20, &t("createWorld.customize.presets")));
        self.base.buttons.push(Button::sized(1, w2 + 5, height - 28, 150, 20, &t("gui.cancel")));
        self.generator.borrow_mut().process_layers();
        self.set_active();
        if let Some((selected, scroll)) = self.pinned {
            self.focused = selected;
            self.set_active();
            self.list.set_scroll_amount(scroll);
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        render_background(ctx, w, h);
        // `layers.render`: a press on an entry selects it, then the list is drawn
        let size = self.generator.borrow().layers.len();
        let content = size as i32 * 24;
        if let Some((index, _double)) = self.list.input(ctx, mouse_x, mouse_y, size, content) {
            self.focused = index as i32;
            self.set_active();
        }
        let generator = self.generator.clone();
        let focused = self.focused;
        let mut entry = |ctx: &mut Ctx, index: usize, x: i32, y: i32, _h: i32| {
            let g = generator.borrow();
            let layer = &g.layers[g.layers.len() - index - 1];
            let stack = (layer.block != 0).then(|| mc_core::item::ItemStack::new(layer.block, 1, layer.metadata));
            let name = stack.as_ref().map_or_else(|| "Air".to_string(), |s| hover_name(s, &ctx.lang));
            render_icon(ctx, x, y, stack.as_ref());
            draw_plain(ctx, &name, x + 18 + 5, y + 3, 16777215);
            let key = if index == 0 {
                "createWorld.customize.flat.layer.top"
            } else if index == g.layers.len() - 1 {
                "createWorld.customize.flat.layer.bottom"
            } else {
                "createWorld.customize.flat.layer"
            };
            let text = ctx.lang.translate_format(key, &[&layer.size.to_string()]);
            let tw = ctx.font.width(&text);
            draw_plain(ctx, &text, x + 2 + 213 - tw, y + 3, 16777215);
        };
        self.list.draw(ctx, size, content, (focused >= 0).then_some(focused as usize), &mut entry);
        let (title, block_text, height_text) = (self.title.clone(), self.block_text.clone(), self.height_text.clone());
        gui::draw_centered_string(ctx, &title, w / 2, 8, 16777215);
        let x = w / 2 - 92 - 16;
        gui::draw_string(ctx, &block_text, x, 32, 16777215);
        let hw = ctx.font.width(&height_text);
        gui::draw_string(ctx, &height_text, x + 2 + 213 - hw, 32, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let action = self.button_clicked(id);
            if !matches!(action, Action::None) {
                return action;
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }
}

// ---- FlatWorldPresetsScreen

pub struct FlatWorldPresetsScreen {
    base: Base,
    /// The Customize screen's `generator` (`parent.getGeneratorOptions()`, `parent.setGeneratorOptions(...)`).
    parent: Rc<RefCell<FlatSettings>>,
    presets: Vec<FlatPreset>,
    title: String,
    share: String,
    list_text: String,
    list: ListWidget,
    /// `PresetsListWidget.selectedEntryIndex`.
    selected: i32,
    field: TextField,
    pinned: Option<(i32, f32)>,
}

impl FlatWorldPresetsScreen {
    pub fn new(parent: Rc<RefCell<FlatSettings>>) -> Self {
        Self {
            base: Base::default(),
            parent,
            presets: flat_presets(),
            title: String::new(),
            share: String::new(),
            list_text: String::new(),
            list: ListWidget::new(0, 0, 0, 0, 24),
            selected: -1,
            field: TextField::new(0, 0, 0, 0),
            pinned: None,
        }
    }

    /// A scene's screen: entry `selected` (-1: none) is clicked (its string in the text field) and the list scrolled to `scroll`.
    pub fn pin(mut self, selected: i32, scroll: f32) -> Self {
        self.pinned = Some((selected, scroll));
        self
    }

    /// `isPresetSelected()`.
    fn is_preset_selected(&self) -> bool {
        (self.selected > -1 && (self.selected as usize) < self.presets.len()) || java_len(&self.field.text()) > 1
    }

    /// `activateSelectButtonIfPresetSelected()`.
    fn activate_select_button(&mut self) {
        let active = self.is_preset_selected();
        self.base.button(0).active = active;
    }

    /// `PresetsListWidget.entryClicked(index, doubleClick)`.
    fn entry_clicked(&mut self, ctx: &Ctx, index: i32) {
        self.selected = index;
        self.activate_select_button();
        let text = self.presets[index as usize].layers.clone();
        self.field.set_text(&ctx.font, &text);
    }

    fn button_clicked(&mut self, id: i32) -> Action {
        if id == 0 && self.is_preset_selected() {
            *self.parent.borrow_mut() = FlatSettings::of(&self.field.text());
            Action::Back
        } else if id == 1 {
            Action::Back
        } else {
            Action::None
        }
    }
}

impl Screen for FlatWorldPresetsScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.title = t("createWorld.customize.presets.title");
        self.share = t("createWorld.customize.presets.share");
        self.list_text = t("createWorld.customize.presets.list");
        self.field = TextField::new(50, 40, width - 100, 20);
        self.list = ListWidget::new(width, height, 80, height - 37, 24);
        self.selected = -1;
        self.field.set_max_length(1230);
        let options = self.parent.borrow().to_java_string();
        self.field.set_text(&ctx.font, &options);
        self.base.buttons.push(Button::sized(0, width / 2 - 155, height - 28, 150, 20, &t("createWorld.customize.presets.select")));
        self.base.buttons.push(Button::sized(1, width / 2 + 5, height - 28, 150, 20, &t("gui.cancel")));
        self.activate_select_button();
        if let Some((selected, scroll)) = self.pinned {
            if selected >= 0 {
                self.entry_clicked(ctx, selected);
            }
            self.list.set_scroll_amount(scroll);
        }
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        render_background(ctx, w, h);
        let size = self.presets.len();
        let content = size as i32 * 24;
        if let Some((index, _double)) = self.list.input(ctx, mouse_x, mouse_y, size, content) {
            self.entry_clicked(ctx, index as i32);
        }
        let presets = &self.presets;
        let mut entry = |ctx: &mut Ctx, index: usize, x: i32, y: i32, _h: i32| {
            let preset = &presets[index];
            let stack = mc_core::item::ItemStack::new(preset.icon, 1, 0);
            render_icon(ctx, x, y, Some(&stack));
            draw_plain(ctx, preset.name, x + 18 + 5, y + 6, 16777215);
        };
        self.list.draw(ctx, size, content, (self.selected >= 0).then_some(self.selected as usize), &mut entry);
        let (title, share, list_text) = (self.title.clone(), self.share.clone(), self.list_text.clone());
        gui::draw_centered_string(ctx, &title, w / 2, 8, 16777215);
        gui::draw_string(ctx, &share, 50, 30, 10526880);
        gui::draw_string(ctx, &list_text, 50, 70, 10526880);
        self.field.render(ctx);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let action = self.button_clicked(id);
            if !matches!(action, Action::None) {
                return action;
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if !self.field.key_pressed(ctx, chr, key) && key == crate::keys::ESCAPE {
            return Action::Close;
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Customize screen's state to the string Done hands to the Create World screen.
    #[test]
    fn remove_layer_changes_the_generator_string() {
        let mut g = FlatSettings::of("2;7,230x1,5x3,2;3;biome_1,dungeon,decoration,stronghold,mineshaft");
        let mut focused = -1;
        // nothing selected: Remove Layer does nothing
        assert!(!remove_layer(&mut g, &mut focused));
        assert_eq!(g.to_java_string(), "2;7,230x1,5x3,2;3;biome_1,decoration,stronghold,mineshaft,dungeon");
        // the second row (the dirt) goes; the selection stays on the row now at its place (the stone)
        focused = 1;
        assert!(remove_layer(&mut g, &mut focused));
        assert_eq!((focused, g.to_java_string().as_str()), (1, "2;7,230x1,2;3;biome_1,decoration,stronghold,mineshaft,dungeon"));
        // the last row (bedrock) goes: the selection moves up to the new last row
        focused = 2;
        assert!(remove_layer(&mut g, &mut focused));
        assert_eq!((focused, g.to_java_string().as_str()), (1, "2;230x1,2;3;biome_1,decoration,stronghold,mineshaft,dungeon"));
        assert_eq!(g.layers.iter().map(|l| l.y).collect::<Vec<_>>(), vec![0, 230]);
        // every layer removed: the string has none (the next parse is the default flat world)
        focused = 0;
        assert!(remove_layer(&mut g, &mut focused));
        focused = 0;
        assert!(remove_layer(&mut g, &mut focused));
        assert_eq!(focused, -1);
        assert_eq!(g.to_java_string(), "2;;3;biome_1,decoration,stronghold,mineshaft,dungeon");
        assert!(!layer_selected(focused, 0));
    }

    #[test]
    fn java_lengths_count_utf16_units() {
        assert_eq!(java_len("2;"), 2);
        assert_eq!(java_len("\u{1F600}"), 2);
    }
}

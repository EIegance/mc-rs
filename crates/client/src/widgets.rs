//! `TextFieldWidget` and `ListWidget`, bug-for-bug where it is visible.

use crate::font::TextRenderer;
use crate::gui;
use crate::Ctx;
use render_gl::gl;

/// `SharedConstants.isValidChatChar`.
pub fn is_valid_chat_char(c: char) -> bool {
    c != '\u{a7}' && c >= ' '
}

/// `TextFieldWidget`. The text is kept as chars (Java indexes UTF-16 units; the font only draws the BMP).
pub struct TextField {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    text: Vec<char>,
    max_length: usize,
    focused_ticks: i32,
    focused: bool,
    first_char: usize,
    selection_start: usize,
    selection_end: usize,
    /// `hasBorder` (`setHasBorder`).
    pub has_border: bool,
    /// `setVisible`.
    pub visible: bool,
    /// `setEditableColor`.
    pub editable_color: i32,
    /// `setUneditableColor` (used while the field is not editable).
    pub uneditable_color: i32,
    editable: bool,
    /// `setFocusUnlocked`: whether a click may change the focus.
    pub focus_unlocked: bool,
    /// The text is drawn as stars (a password field); the text itself is kept and returned as typed.
    pub masked: bool,
    /// The colour of each character of the text (the chat's command line colours its arguments); `None`: all of `editable_color`.
    pub char_colors: Option<Vec<i32>>,
}

impl TextField {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            text: Vec::new(),
            max_length: 32,
            focused_ticks: 0,
            focused: false,
            first_char: 0,
            selection_start: 0,
            selection_end: 0,
            has_border: true,
            visible: true,
            editable_color: 14737632,
            uneditable_color: 7368816,
            editable: true,
            focus_unlocked: true,
            char_colors: None,
            masked: false,
        }
    }

    /// Moves the field (a screen that shows it at another place on another tab).
    pub fn set_pos(&mut self, x: i32, y: i32) {
        self.x = x;
        self.y = y;
    }

    pub fn tick(&mut self) {
        self.focused_ticks += 1;
    }

    /// A scene sets `focusedTicks` (the cursor's blink) as the oracle does after every tick.
    pub fn set_focused_ticks(&mut self, n: i32) {
        self.focused_ticks = n;
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn set_text(&mut self, font: &TextRenderer, text: &str) {
        let mut chars: Vec<char> = text.chars().collect();
        chars.truncate(self.max_length);
        self.text = chars;
        self.set_cursor(font, self.text.len() as i32);
    }

    pub fn set_max_length(&mut self, max: usize) {
        self.max_length = max;
        self.text.truncate(max);
    }

    /// `setEditable(editable)`: a field that is not editable takes no keys and no focus.
    pub fn set_editable(&mut self, editable: bool) {
        self.editable = editable;
    }

    pub fn set_focused(&mut self, focused: bool) {
        if focused && !self.focused {
            self.focused_ticks = 0;
        }
        self.focused = focused;
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    fn sel(&self) -> (usize, usize) {
        (self.selection_start.min(self.selection_end), self.selection_start.max(self.selection_end))
    }

    /// `write(text)`: replaces the selection, limited to `maxLength`.
    pub fn write(&mut self, font: &TextRenderer, text: &str) {
        let insert: Vec<char> = text.chars().filter(|&c| is_valid_chat_char(c)).collect();
        let (lo, hi) = self.sel();
        let room = self.max_length as i32 - self.text.len() as i32 - (lo as i32 - self.selection_end as i32);
        let mut out: Vec<char> = Vec::new();
        if !self.text.is_empty() {
            out.extend_from_slice(&self.text[..lo]);
        }
        let added = if room < insert.len() as i32 {
            let n = room.max(0) as usize;
            out.extend_from_slice(&insert[..n]);
            room
        } else {
            out.extend_from_slice(&insert);
            insert.len() as i32
        };
        if !self.text.is_empty() && hi < self.text.len() {
            out.extend_from_slice(&self.text[hi..]);
        }
        self.text = out;
        self.move_cursor(font, lo as i32 - self.selection_end as i32 + added);
    }

    fn erase_words(&mut self, font: &TextRenderer, offset: i32) {
        if !self.text.is_empty() {
            if self.selection_end != self.selection_start {
                self.write(font, "");
            } else {
                let to = self.word_skip(offset, self.selection_start);
                self.erase_chars(font, to as i32 - self.selection_start as i32);
            }
        }
    }

    /// `eraseCharacters(offset)`.
    pub fn erase_chars(&mut self, font: &TextRenderer, offset: i32) {
        if self.text.is_empty() {
            return;
        }
        if self.selection_end != self.selection_start {
            self.write(font, "");
            return;
        }
        let back = offset < 0;
        let start = self.selection_start as i32;
        let a = if back { start + offset } else { start };
        let b = if back { start } else { start + offset };
        let mut out = Vec::new();
        if a >= 0 {
            out.extend_from_slice(&self.text[..a as usize]);
        }
        if (b as usize) < self.text.len() {
            out.extend_from_slice(&self.text[b as usize..]);
        }
        self.text = out;
        if back {
            self.move_cursor(font, offset);
        }
    }

    /// `getWordSkipPosition(offset, cursor, true)`.
    fn word_skip(&self, offset: i32, cursor: usize) -> usize {
        self.word_skip_position(offset, cursor, true)
    }

    /// `getCursor()`.
    pub fn cursor(&self) -> usize {
        self.selection_start
    }

    /// Drops the selection and keeps the cursor and the text: an edit that works on the characters before the cursor (a Tab's command suggestion)
    /// must not take the selection with it.
    pub fn collapse_selection(&mut self) {
        self.selection_end = self.selection_start;
    }

    /// `getWordSkipPosition(offset, cursor, skipOverSpaces)`.
    pub fn word_skip_position(&self, offset: i32, cursor: usize, skip_spaces: bool) -> usize {
        let mut p = cursor;
        for _ in 0..offset.abs() {
            if offset >= 0 {
                let n = self.text.len();
                match self.text[p.min(n)..].iter().position(|&c| c == ' ') {
                    None => p = n,
                    Some(i) => {
                        p += i;
                        while skip_spaces && p < n && self.text[p] == ' ' {
                            p += 1;
                        }
                    }
                }
            } else {
                while skip_spaces && p > 0 && self.text[p - 1] == ' ' {
                    p -= 1;
                }
                while p > 0 && self.text[p - 1] != ' ' {
                    p -= 1;
                }
            }
        }
        p
    }

    fn move_cursor(&mut self, font: &TextRenderer, offset: i32) {
        self.set_cursor(font, self.selection_end as i32 + offset);
    }

    fn set_cursor(&mut self, font: &TextRenderer, cursor: i32) {
        self.selection_start = cursor.clamp(0, self.text.len() as i32) as usize;
        self.set_selection_end(font, self.selection_start as i32);
    }

    /// `getInnerWidth()`.
    fn inner_width(&self) -> i32 {
        if self.has_border { self.width - 8 } else { self.width }
    }

    fn trimmed_from(&self, font: &TextRenderer, from: usize) -> String {
        let rest: String = self.text[from.min(self.text.len())..].iter().collect();
        font.trim(&rest, self.inner_width(), false)
    }

    /// `setSelectionEnd`: also scrolls the visible part.
    fn set_selection_end(&mut self, font: &TextRenderer, index: i32) {
        let len = self.text.len() as i32;
        let index = index.clamp(0, len);
        self.selection_end = index as usize;
        let mut first = self.first_char as i32;
        if first > len {
            first = len;
        }
        let visible = self.trimmed_from(font, first as usize).chars().count() as i32;
        let last = visible + first;
        if index == first {
            let all: String = self.text.iter().collect();
            first -= font.trim(&all, self.inner_width(), true).chars().count() as i32;
        }
        if index > last {
            first += index - last;
        } else if index <= first {
            first = index; // firstCharacterIndex -= firstCharacterIndex - index
        }
        self.first_char = first.clamp(0, len) as usize;
    }

    /// `getSelectedText()`.
    pub fn selected_text(&self) -> String {
        let (lo, hi) = self.sel();
        self.text[lo..hi].iter().collect()
    }

    /// `keyPressed(chr, code)`: editing keys, Ctrl+A/C/V/X (through `Screen.getClipboard` / `setClipboard`).
    pub fn key_pressed(&mut self, ctx: &Ctx, chr: char, code: i32) -> bool {
        if !self.editable || !self.focused {
            return false;
        }
        let font = &ctx.font;
        match chr {
            '\u{1}' => {
                self.set_cursor(font, self.text.len() as i32);
                self.set_selection_end(font, 0);
                return true;
            }
            '\u{3}' => {
                crate::clipboard::set(&self.selected_text());
                return true;
            }
            '\u{16}' => {
                self.write(font, &crate::clipboard::get());
                return true;
            }
            '\u{18}' => {
                crate::clipboard::set(&self.selected_text());
                self.write(font, "");
                return true;
            }
            _ => {}
        }
        use crate::keys::*;
        match code {
            BACK => {
                if ctx.ctrl {
                    self.erase_words(font, -1)
                } else {
                    self.erase_chars(font, -1)
                }
            }
            HOME => {
                if ctx.shift {
                    self.set_selection_end(font, 0)
                } else {
                    self.set_cursor(font, 0)
                }
            }
            LEFT => {
                if ctx.shift {
                    if ctx.ctrl {
                        let p = self.word_skip(-1, self.selection_start);
                        self.set_selection_end(font, p as i32)
                    } else {
                        self.set_selection_end(font, self.selection_end as i32 - 1)
                    }
                } else if ctx.ctrl {
                    let p = self.word_skip(-1, self.selection_start);
                    self.set_cursor(font, p as i32)
                } else {
                    self.move_cursor(font, -1)
                }
            }
            RIGHT => {
                if ctx.shift {
                    if ctx.ctrl {
                        let p = self.word_skip(1, self.selection_start);
                        self.set_selection_end(font, p as i32)
                    } else {
                        self.set_selection_end(font, self.selection_end as i32 + 1)
                    }
                } else if ctx.ctrl {
                    let p = self.word_skip(1, self.selection_start);
                    self.set_cursor(font, p as i32)
                } else {
                    self.move_cursor(font, 1)
                }
            }
            END => {
                if ctx.shift {
                    self.set_selection_end(font, self.text.len() as i32)
                } else {
                    self.set_cursor(font, self.text.len() as i32)
                }
            }
            DELETE => {
                if ctx.ctrl {
                    self.erase_words(font, 1)
                } else {
                    self.erase_chars(font, 1)
                }
            }
            _ => {
                if is_valid_chat_char(chr) {
                    self.write(font, &chr.to_string());
                } else {
                    return false;
                }
            }
        }
        true
    }

    pub fn mouse_clicked(&mut self, ctx: &Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        let inside = mouse_x >= self.x && mouse_x < self.x + self.width && mouse_y >= self.y && mouse_y < self.y + self.height;
        if self.focus_unlocked {
            self.set_focused(self.editable && inside);
        }
        if self.focused && button == 0 {
            let rel = mouse_x - self.x - if self.has_border { 4 } else { 0 };
            let visible = self.trimmed_from(&ctx.font, self.first_char);
            let n = ctx.font.trim(&visible, rel, false).chars().count();
            self.set_cursor(&ctx.font, (n + self.first_char) as i32);
        }
    }

    /// Draws `text`, the visible characters from `skip` on, in `color` or (with `char_colors`) in the colour of each character: one run per colour.
    fn draw_text(&self, ctx: &mut Ctx, skip: usize, text: &str, mut x: i32, y: i32, color: i32) -> i32 {
        let Some(cols) = self.char_colors.as_deref().filter(|_| !self.masked) else {
            return ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, text, x, y, color);
        };
        let chars: Vec<char> = text.chars().collect();
        let at = |i: usize| cols.get(self.first_char + skip + i).copied().unwrap_or(color);
        let mut i = 0;
        while i < chars.len() {
            let c = at(i);
            let mut j = i + 1;
            while j < chars.len() && at(j) == c {
                j += 1;
            }
            let run: String = chars[i..j].iter().collect();
            x = ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &run, x, y, c);
            i = j;
        }
        x
    }

    pub fn render(&mut self, ctx: &mut Ctx) {
        if !self.visible {
            return;
        }
        if self.has_border {
            gui::fill(&mut ctx.tess, self.x - 1, self.y - 1, self.x + self.width + 1, self.y + self.height + 1, -6250336);
            gui::fill(&mut ctx.tess, self.x, self.y, self.x + self.width, self.y + self.height, -16777216);
        }
        let color = if self.editable { self.editable_color } else { self.uneditable_color };
        let cur = self.selection_start as i32 - self.first_char as i32;
        let mut end = self.selection_end as i32 - self.first_char as i32;
        let visible: Vec<char> = shown_chars(self.trimmed_from(&ctx.font, self.first_char).chars().collect(), self.masked);
        let cursor_in = cur >= 0 && cur <= visible.len() as i32;
        let blink = self.focused && self.focused_ticks / 6 % 2 == 0 && cursor_in;
        let tx = if self.has_border { self.x + 4 } else { self.x };
        let ty = if self.has_border { self.y + (self.height - 8) / 2 } else { self.y };
        let mut x = tx;
        if end > visible.len() as i32 {
            end = visible.len() as i32;
        }
        if !visible.is_empty() {
            let part: String = if cursor_in { visible[..cur as usize].iter().collect() } else { visible.iter().collect() };
            x = self.draw_text(ctx, 0, &part, x, ty, color);
        }
        let insert_mode = self.selection_start < self.text.len() || self.text.len() >= self.max_length;
        let mut caret = x;
        if !cursor_in {
            caret = if cur > 0 { tx + self.width } else { tx };
        } else if insert_mode {
            caret -= 1;
            x -= 1;
        }
        if !visible.is_empty() && cursor_in && (cur as usize) < visible.len() {
            let rest: String = visible[cur as usize..].iter().collect();
            self.draw_text(ctx, cur as usize, &rest, x, ty, color);
        }
        if blink {
            if insert_mode {
                gui::fill(&mut ctx.tess, caret, ty - 1, caret + 1, ty + 1 + 9, -3092272);
            } else {
                ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, "_", caret, ty, color);
            }
        }
        if end != cur {
            let upto: String = visible[..end.max(0) as usize].iter().collect();
            let ex = tx + ctx.font.width(&upto);
            render_selection(ctx, caret, ty - 1, ex - 1, ty + 1 + 9);
        }
    }
}

/// The characters a field draws: its own, or a star for each when it is masked (a password).
fn shown_chars(visible: Vec<char>, masked: bool) -> Vec<char> {
    if masked { vec!['*'; visible.len()] } else { visible }
}

/// `renderSelection`: an inverted (logic-op OR_REVERSE) rectangle.
fn render_selection(ctx: &mut Ctx, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32) {
    if x1 < x2 {
        std::mem::swap(&mut x1, &mut x2);
    }
    if y1 < y2 {
        std::mem::swap(&mut y1, &mut y2);
    }
    unsafe {
        gl::Color4f(0.0, 0.0, 255.0, 255.0);
        gl::Disable(gl::TEXTURE_2D);
        gl::Enable(gl::COLOR_LOGIC_OP);
        gl::LogicOp(gl::OR_REVERSE);
    }
    let t = &mut ctx.tess;
    t.begin();
    t.vertex(x1 as f64, y2 as f64, 0.0);
    t.vertex(x2 as f64, y2 as f64, 0.0);
    t.vertex(x2 as f64, y1 as f64, 0.0);
    t.vertex(x1 as f64, y1 as f64, 0.0);
    t.end();
    unsafe {
        gl::Disable(gl::COLOR_LOGIC_OP);
        gl::Enable(gl::TEXTURE_2D);
    }
}

/// `renderHeader(x, y)` and `renderDecorations(mouseX, mouseY)` of a list.
pub type HeaderFn<'a> = &'a mut dyn FnMut(&mut Ctx, i32, i32);
pub type DecorationsFn<'a> = &'a mut dyn FnMut(&mut Ctx);

/// `ListWidget`: a scrolling list between `min_y` and `max_y`. Split into [`ListWidget::input`] (the click and drag
/// handling at the start of `render`) and [`ListWidget::draw`], so the owner can react to a click in between, as
/// vanilla's `entryClicked` callback does.
pub struct ListWidget {
    pub width: i32,
    pub height: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub entry_height: i32,
    mouse_y_start: f32,
    scroll_speed: f32,
    scroll_amount: f32,
    pos: i32,
    time: i64,
    pub scrollbar_x: Option<i32>,
    /// `setHeader(true, headerHeight)`: the height of the header row (0: none); the stats lists have one.
    pub header_height: i32,
    /// `headerClicked(x, y)`: set by [`ListWidget::input`] when a press landed in the header row (x from the list's left edge).
    pub header_click: Option<(i32, i32)>,
}

impl ListWidget {
    pub fn new(width: i32, height: i32, min_y: i32, max_y: i32, entry_height: i32) -> Self {
        Self {
            width,
            height,
            min_y,
            max_y,
            entry_height,
            mouse_y_start: -2.0,
            scroll_speed: 0.0,
            scroll_amount: 0.0,
            pos: -1,
            time: 0,
            scrollbar_x: None,
            header_height: 0,
            header_click: None,
        }
    }

    pub fn set_bounds(&mut self, width: i32, height: i32, min_y: i32, max_y: i32) {
        self.width = width;
        self.height = height;
        self.min_y = min_y;
        self.max_y = max_y;
    }

    fn scrollbar(&self) -> i32 {
        self.scrollbar_x.unwrap_or(self.width / 2 + 124)
    }

    fn max_scroll(&self, content_height: i32) -> i32 {
        content_height - (self.max_y - self.min_y - 4)
    }

    fn cap(&mut self, content_height: i32) {
        let mut m = self.max_scroll(content_height);
        if m < 0 {
            m /= 2;
        }
        if self.scroll_amount < 0.0 {
            self.scroll_amount = 0.0;
        }
        if self.scroll_amount > m as f32 {
            self.scroll_amount = m as f32;
        }
    }

    /// A scene pins the scroll position (the oracle sets `scrollAmount`; the next `input` caps it).
    pub fn set_scroll_amount(&mut self, amount: f32) {
        self.scroll_amount = amount;
    }

    pub fn scroll(&mut self, amount: i32, content_height: i32) {
        self.scroll_amount += amount as f32;
        self.cap(content_height);
        self.mouse_y_start = -2.0;
    }

    /// The first part of `render`: a press on an entry (index, double click), dragging, the wheel.
    pub fn input(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, size: usize, content_height: i32) -> Option<(usize, bool)> {
        let mut clicked = None;
        let size = size as i32;
        let sb = self.scrollbar();
        if ctx.ui_mouse_down {
            if self.mouse_y_start == -1.0 {
                if mouse_y >= self.min_y && mouse_y <= self.max_y {
                    let left = self.width / 2 - 110;
                    let right = self.width / 2 + 110;
                    let rel = mouse_y - self.min_y - self.header_height + self.scroll_amount as i32 - 4;
                    let idx = rel / self.entry_height;
                    let mut drag = true;
                    if mouse_x >= left && mouse_x <= right && idx >= 0 && rel >= 0 && idx < size {
                        let double = idx == self.pos && ctx.time_ms() - self.time < 250;
                        clicked = Some((idx as usize, double));
                        self.pos = idx;
                        self.time = ctx.time_ms();
                    } else if mouse_x >= left && mouse_x <= right && rel < 0 {
                        // headerClicked(mouseX - left, mouseY - minY + (int) scrollAmount - 4)
                        self.header_click = Some((mouse_x - left, mouse_y - self.min_y + self.scroll_amount as i32 - 4));
                        drag = false;
                    }
                    if mouse_x >= sb && mouse_x <= sb + 6 {
                        self.scroll_speed = -1.0;
                        let m = self.max_scroll(content_height).max(1);
                        let span = self.max_y - self.min_y;
                        let mut bar = ((span * span) as f32 / content_height as f32) as i32;
                        if bar < 32 {
                            bar = 32;
                        }
                        if bar > span - 8 {
                            bar = span - 8;
                        }
                        self.scroll_speed /= (self.max_y - self.min_y - bar) as f32 / m as f32;
                    } else {
                        self.scroll_speed = 1.0;
                    }
                    self.mouse_y_start = if drag { mouse_y as f32 } else { -2.0 };
                } else {
                    self.mouse_y_start = -2.0;
                }
            } else if self.mouse_y_start >= 0.0 {
                self.scroll_amount -= (mouse_y as f32 - self.mouse_y_start) * self.scroll_speed;
                self.mouse_y_start = mouse_y as f32;
            }
        } else {
            if !ctx.options.touchscreen {
                for d in std::mem::take(&mut ctx.wheel) {
                    let d = -d.signum();
                    if d != 0 {
                        self.scroll_amount += (d * self.entry_height / 2) as f32;
                    }
                }
            }
            self.mouse_y_start = -1.0;
        }
        self.cap(content_height);
        clicked
    }

    /// The rest of `render`: the list background, the entries (`render_entry(ctx, index, x, y, height)`), the
    /// "hole" backgrounds above and below, the edge shadows and the scrollbar.
    pub fn draw(
        &mut self,
        ctx: &mut Ctx,
        size: usize,
        content_height: i32,
        selected: Option<usize>,
        render_entry: &mut dyn FnMut(&mut Ctx, usize, i32, i32, i32),
    ) {
        self.draw_ext(ctx, size, content_height, selected, None, render_entry, None);
    }

    /// [`ListWidget::draw`] with a header row (`renderHeader(x, y)`, called before the entries) and decorations
    /// (`renderDecorations(mouseX, mouseY)`, called after the scrollbar).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_ext(
        &mut self,
        ctx: &mut Ctx,
        size: usize,
        content_height: i32,
        selected: Option<usize>,
        render_header: Option<HeaderFn>,
        render_entry: &mut dyn FnMut(&mut Ctx, usize, i32, i32, i32),
        decorations: Option<DecorationsFn>,
    ) {
        let sb = self.scrollbar();
        let sb2 = sb + 6;
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::FOG);
        }
        ctx.bind("textures/gui/options_background.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let f = 32.0f32;
        let (min_x, max_x) = (0.0f64, self.width as f64);
        let sa = self.scroll_amount as i32;
        {
            let t = &mut ctx.tess;
            t.begin();
            t.color_rgb(2105376);
            t.vertex_uv(min_x, self.max_y as f64, 0.0, (min_x as f32 / f) as f64, ((self.max_y + sa) as f32 / f) as f64);
            t.vertex_uv(max_x, self.max_y as f64, 0.0, (max_x as f32 / f) as f64, ((self.max_y + sa) as f32 / f) as f64);
            t.vertex_uv(max_x, self.min_y as f64, 0.0, (max_x as f32 / f) as f64, ((self.min_y + sa) as f32 / f) as f64);
            t.vertex_uv(min_x, self.min_y as f64, 0.0, (min_x as f32 / f) as f64, ((self.min_y + sa) as f32 / f) as f64);
            t.end();
        }
        let x = self.width / 2 - 92 - 16;
        let y0 = self.min_y + 4 - sa;
        if self.header_height > 0 {
            if let Some(h) = render_header {
                h(ctx, x, y0);
            }
        }
        for i in 0..size {
            let y = y0 + i as i32 * self.entry_height + self.header_height;
            let h = self.entry_height - 4;
            if y <= self.max_y && y + h >= self.min_y {
                if selected == Some(i) {
                    let l = (self.width / 2 - 110) as f64;
                    let r = (self.width / 2 + 110) as f64;
                    unsafe {
                        gl::Color4f(1.0, 1.0, 1.0, 1.0);
                        gl::Disable(gl::TEXTURE_2D);
                    }
                    let t = &mut ctx.tess;
                    t.begin();
                    t.color_rgb(8421504);
                    t.vertex_uv(l, (y + h + 2) as f64, 0.0, 0.0, 1.0);
                    t.vertex_uv(r, (y + h + 2) as f64, 0.0, 1.0, 1.0);
                    t.vertex_uv(r, (y - 2) as f64, 0.0, 1.0, 0.0);
                    t.vertex_uv(l, (y - 2) as f64, 0.0, 0.0, 0.0);
                    t.color_rgb(0);
                    t.vertex_uv(l + 1.0, (y + h + 1) as f64, 0.0, 0.0, 1.0);
                    t.vertex_uv(r - 1.0, (y + h + 1) as f64, 0.0, 1.0, 1.0);
                    t.vertex_uv(r - 1.0, (y - 1) as f64, 0.0, 1.0, 0.0);
                    t.vertex_uv(l + 1.0, (y - 1) as f64, 0.0, 0.0, 0.0);
                    t.end();
                    unsafe { gl::Enable(gl::TEXTURE_2D) };
                }
                render_entry(ctx, i, x, y, h);
            }
        }
        unsafe { gl::Disable(gl::DEPTH_TEST) };
        self.hole(ctx, 0, self.min_y);
        self.hole(ctx, self.max_y, self.height);
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Disable(gl::ALPHA_TEST);
            gl::ShadeModel(gl::SMOOTH);
            gl::Disable(gl::TEXTURE_2D);
        }
        let e = 4.0;
        let (top, bottom) = (self.min_y as f64, self.max_y as f64);
        let t = &mut ctx.tess;
        t.begin();
        t.color_rgb_alpha(0, 0);
        t.vertex_uv(min_x, top + e, 0.0, 0.0, 1.0);
        t.vertex_uv(max_x, top + e, 0.0, 1.0, 1.0);
        t.color_rgb_alpha(0, 255);
        t.vertex_uv(max_x, top, 0.0, 1.0, 0.0);
        t.vertex_uv(min_x, top, 0.0, 0.0, 0.0);
        t.end();
        t.begin();
        t.color_rgb_alpha(0, 255);
        t.vertex_uv(min_x, bottom, 0.0, 0.0, 1.0);
        t.vertex_uv(max_x, bottom, 0.0, 1.0, 1.0);
        t.color_rgb_alpha(0, 0);
        t.vertex_uv(max_x, bottom - e, 0.0, 1.0, 0.0);
        t.vertex_uv(min_x, bottom - e, 0.0, 0.0, 0.0);
        t.end();
        let m = self.max_scroll(content_height);
        if m > 0 {
            let span = self.max_y - self.min_y;
            let mut bar = span * span / content_height;
            if bar < 32 {
                bar = 32;
            }
            if bar > span - 8 {
                bar = span - 8;
            }
            let mut by = sa * (span - bar) / m + self.min_y;
            if by < self.min_y {
                by = self.min_y;
            }
            let (a, b) = (sb as f64, sb2 as f64);
            let (by, bh) = (by as f64, bar as f64);
            t.begin();
            t.color_rgb_alpha(0, 255);
            t.vertex_uv(a, bottom, 0.0, 0.0, 1.0);
            t.vertex_uv(b, bottom, 0.0, 1.0, 1.0);
            t.vertex_uv(b, top, 0.0, 1.0, 0.0);
            t.vertex_uv(a, top, 0.0, 0.0, 0.0);
            t.end();
            t.begin();
            t.color_rgb_alpha(8421504, 255);
            t.vertex_uv(a, by + bh, 0.0, 0.0, 1.0);
            t.vertex_uv(b, by + bh, 0.0, 1.0, 1.0);
            t.vertex_uv(b, by, 0.0, 1.0, 0.0);
            t.vertex_uv(a, by, 0.0, 0.0, 0.0);
            t.end();
            t.begin();
            t.color_rgb_alpha(12632256, 255);
            t.vertex_uv(a, by + bh - 1.0, 0.0, 0.0, 1.0);
            t.vertex_uv(b - 1.0, by + bh - 1.0, 0.0, 1.0, 1.0);
            t.vertex_uv(b - 1.0, by, 0.0, 1.0, 0.0);
            t.vertex_uv(a, by, 0.0, 0.0, 0.0);
            t.end();
        }
        if let Some(d) = decorations {
            d(ctx);
        }
        unsafe {
            gl::Enable(gl::TEXTURE_2D);
            gl::ShadeModel(gl::FLAT);
            gl::Enable(gl::ALPHA_TEST);
            gl::Disable(gl::BLEND);
        }
    }

    /// `getEntryAt(x, y)`: the entry under the point (the header row has none).
    pub fn entry_at(&self, x: i32, y: i32, size: usize) -> Option<usize> {
        let (l, r) = (self.width / 2 - 110, self.width / 2 + 110);
        let rel = y - self.min_y - self.header_height + self.scroll_amount as i32 - 4;
        let idx = rel / self.entry_height;
        (x >= l && x <= r && idx >= 0 && rel >= 0 && (idx as usize) < size).then_some(idx as usize)
    }

    /// `renderHoleBackground(top, bottom, 255, 255)`.
    fn hole(&self, ctx: &mut Ctx, top: i32, bottom: i32) {
        ctx.bind("textures/gui/options_background.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let f = 32.0f32;
        let w = self.width as f64;
        let t = &mut ctx.tess;
        t.begin();
        t.color_rgb_alpha(4210752, 255);
        t.vertex_uv(0.0, bottom as f64, 0.0, 0.0, (bottom as f32 / f) as f64);
        t.vertex_uv(w, bottom as f64, 0.0, (self.width as f32 / f) as f64, (bottom as f32 / f) as f64);
        t.color_rgb_alpha(4210752, 255);
        t.vertex_uv(w, top as f64, 0.0, (self.width as f32 / f) as f64, (top as f32 / f) as f64);
        t.vertex_uv(0.0, top as f64, 0.0, 0.0, (top as f32 / f) as f64);
        t.end();
    }
}

#[cfg(test)]
mod tests {
    /// Tab with a selected command (audit 1115, finding 5): collapsing keeps the line; the selection is gone and the characters before the cursor stay.
    #[test]
    fn collapsing_a_selection_keeps_the_text_and_the_cursor() {
        let mut f = super::TextField::new(0, 0, 100, 20);
        f.text = "/give Ste".chars().collect();
        f.selection_start = 0;
        f.selection_end = 9;
        f.collapse_selection();
        assert_eq!(f.text(), "/give Ste");
        assert_eq!(f.selected_text(), "");
        assert_eq!(f.cursor(), 0);
    }

    /// Voice audit 2026-11-11 (10): a masked field draws one star per character and keeps the typed text.
    #[test]
    fn a_masked_field_draws_stars() {
        assert_eq!(super::shown_chars("abc".chars().collect(), true), vec!['*'; 3]);
        assert_eq!(super::shown_chars("abc".chars().collect(), false), vec!['a', 'b', 'c']);
        assert!(super::shown_chars(Vec::new(), true).is_empty());
    }

    use super::*;

    /// `getSelectedText()`: the text between the selection's ends, whichever comes first (Ctrl+C / Ctrl+X copy it to the clipboard).
    #[test]
    fn the_selected_text_is_what_the_clipboard_gets() {
        let mut f = TextField::new(0, 0, 100, 20);
        f.text = "hello world".chars().collect();
        f.selection_start = 6;
        f.selection_end = 11;
        assert_eq!(f.selected_text(), "world");
        f.selection_start = 4;
        f.selection_end = 1;
        assert_eq!(f.selected_text(), "ell");
        f.selection_start = 3;
        f.selection_end = 3;
        assert_eq!(f.selected_text(), "");
        // Ctrl+C: `Screen.setClipboard(getSelectedText())`
        f.selection_start = 0;
        f.selection_end = 5;
        crate::clipboard::set(&f.selected_text());
        assert_eq!(crate::clipboard::get(), "hello");
    }
}

//! `BookEditScreen` (book.png, 192 x 192): a book and quill (386, `unsigned`) is written in, a written book (387) read.
//!
//! The state machine ([`BookState`]) is the screen without the drawing: the pages (`pagesNbt`, a copy of the held stack's
//! "pages"), the current page, the title page of the signing, the buttons (Sign / Done / Sign and Close / Cancel, the page
//! arrows) and what a click or a key does. Done sends the pages as `MC|BEdit` (the held stack as `Packet.writeItem` writes
//! it), signing sends `MC|BSign` (id 387, author, title), both only when something was typed (`dirty`). Escape closes without
//! sending anything. [`BookScreen`] draws it and hands what it produced to the connection.
//!
//! Not ported: a page that is not a string (a ClassCastException in vanilla).

use crate::gui::{self, Button};
use crate::player::{NetOut, SharedPlayer};
use crate::screen::{Action, Screen};
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::nbt::{NamedCompound, Nbt, NbtCompound, NbtList};
use mc_jvm::JString;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/book.png";

/// `SharedConstants.isValidChatChar` for a UTF-16 unit.
fn valid_unit(c: u16) -> bool {
    c != 167 && (mc_core::world::signs::is_valid_chat_character(c) || c > 32)
}

/// `String.trim()`: the units up to and including a space are cut off both ends.
fn java_trim(s: &JString) -> JString {
    let u = s.units();
    let start = u.iter().position(|&c| c > 32).unwrap_or(u.len());
    let end = u.iter().rposition(|&c| c > 32).map_or(start, |p| p + 1);
    JString(u[start..end].to_vec())
}

/// The string of a page (`(NbtString) pages.get(i)`).
fn page_value(pages: &NbtList, i: usize) -> &JString {
    match &pages.elements[i] {
        Nbt::String(s) => s,
        _ => panic!("a book page that is not a string is not ported"),
    }
}

/// The two kinds of button of the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A `ButtonWidget` with a translated label.
    Text(&'static str),
    /// A `BookButton`: the page arrow (clickable: the next page, else the previous one).
    Arrow(bool),
}

/// One button (`ButtonWidget.id`, the box, `visible` and `active`).
#[derive(Clone, Debug)]
pub struct Btn {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub visible: bool,
    pub active: bool,
    pub kind: Kind,
}

impl Btn {
    fn new(id: i32, x: i32, y: i32, width: i32, height: i32, kind: Kind) -> Self {
        Self { id, x, y, width, height, visible: true, active: true, kind }
    }

    /// `ButtonWidget.mouseClicked`.
    fn hit(&self, mouse_x: i32, mouse_y: i32) -> bool {
        self.active && self.visible && mouse_x >= self.x && mouse_y >= self.y && mouse_x < self.x + self.width && mouse_y < self.y + self.height
    }
}

/// What the screen sent: the channel and the data of a `CustomPayloadPacket`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub channel: &'static str,
    pub data: Vec<u8>,
}

/// The screen's state, as `BookEditScreen`'s fields.
pub struct BookState {
    /// `book`: the held stack (the screen changes it in place when it finalizes).
    pub book: ItemStack,
    unsigned: bool,
    dirty: bool,
    signing: bool,
    pub tick_counter: i32,
    current_page: i32,
    pages: Option<NbtList>,
    /// `verticalMargin`: the number of pages the screen counts.
    page_count: i32,
    title: JString,
    reader: String,
    width: i32,
    pub buttons: Vec<Btn>,
    /// `minecraft.openScreen(null)` was asked.
    pub closed: bool,
    /// The packets sent, in order.
    pub sent: Vec<Sent>,
    /// The stack was finalized (changed): the caller puts it back in the hand.
    pub finalized: bool,
    /// The buttons hit by the last click (one click sound each).
    pub hits: u32,
}

impl BookState {
    /// `new BookEditScreen(reader, book, unsigned)`.
    pub fn new(reader: &str, book: ItemStack, unsigned: bool) -> Self {
        let mut pages = None;
        let mut page_count = 1;
        if let Some(tag) = &book.nbt {
            // getList("pages"): a new empty list when missing
            let list = match tag.get("pages") {
                None => NbtList::new(),
                Some(Nbt::List(l)) => l.clone(),
                Some(_) => panic!("a book whose pages are not a list is not ported"),
            };
            page_count = (list.elements.len() as i32).max(1);
            pages = Some(list);
        }
        if pages.is_none() && unsigned {
            let mut list = NbtList::new();
            list.add(Nbt::String(JString::new()));
            pages = Some(list);
            page_count = 1;
        }
        Self {
            book,
            unsigned,
            dirty: false,
            signing: false,
            tick_counter: 0,
            current_page: 0,
            pages,
            page_count,
            title: JString::new(),
            reader: reader.to_string(),
            width: 0,
            buttons: Vec::new(),
            closed: false,
            sent: Vec::new(),
            finalized: false,
            hits: 0,
        }
    }

    /// The pages as strings (what the list holds).
    #[cfg(test)]
    pub fn page_texts(&self) -> Vec<String> {
        self.pages.as_ref().map_or_else(Vec::new, |p| (0..p.elements.len()).map(|i| page_value(p, i).to_string_lossy()).collect())
    }

    /// `tick()`.
    pub fn tick(&mut self) {
        self.tick_counter += 1;
    }

    /// `init()`: the buttons for a screen `width` wide (a fresh list; the state stays).
    pub fn init(&mut self, width: i32) {
        self.width = width;
        self.buttons.clear();
        let y = 4 + 192;
        if self.unsigned {
            self.buttons.push(Btn::new(3, width / 2 - 100, y, 98, 20, Kind::Text("book.signButton")));
            self.buttons.push(Btn::new(0, width / 2 + 2, y, 98, 20, Kind::Text("gui.done")));
            self.buttons.push(Btn::new(5, width / 2 - 100, y, 98, 20, Kind::Text("book.finalizeButton")));
            self.buttons.push(Btn::new(4, width / 2 + 2, y, 98, 20, Kind::Text("gui.cancel")));
        } else {
            self.buttons.push(Btn::new(0, width / 2 - 100, y, 200, 20, Kind::Text("gui.done")));
        }
        let x = (width - 192) / 2;
        let y = 2;
        self.buttons.push(Btn::new(1, x + 120, y + 154, 23, 13, Kind::Arrow(true)));
        self.buttons.push(Btn::new(2, x + 38, y + 154, 23, 13, Kind::Arrow(false)));
        self.update_buttons();
    }

    fn button(&mut self, id: i32) -> Option<&mut Btn> {
        self.buttons.iter_mut().find(|b| b.id == id)
    }

    /// `updateButtons()`.
    fn update_buttons(&mut self) {
        let (signing, unsigned) = (self.signing, self.unsigned);
        let next = !signing && (self.current_page < self.page_count - 1 || unsigned);
        let prev = !signing && self.current_page > 0;
        let finalize_active = !java_trim(&self.title).is_empty();
        if let Some(b) = self.button(1) {
            b.visible = next;
        }
        if let Some(b) = self.button(2) {
            b.visible = prev;
        }
        if let Some(b) = self.button(0) {
            b.visible = !unsigned || !signing;
        }
        if unsigned {
            if let Some(b) = self.button(3) {
                b.visible = !signing;
            }
            if let Some(b) = self.button(4) {
                b.visible = signing;
            }
            if let Some(b) = self.button(5) {
                b.visible = signing;
                b.active = finalize_active;
            }
        }
    }

    /// `finalizeBook(signBook)`: only a book and quill that was typed in. The trailing empty pages go (the first stays), the pages
    /// are put in the stack's tag, a signature adds author and title and makes it a written book; then the stack goes out as
    /// `MC|BEdit` / `MC|BSign`.
    fn finalize_book(&mut self, sign_book: bool) {
        if !(self.unsigned && self.dirty) {
            return;
        }
        let Some(pages) = self.pages.as_mut() else { return };
        while pages.elements.len() > 1 {
            let last = pages.elements.len() - 1;
            if !page_value(pages, last).is_empty() {
                break;
            }
            pages.elements.pop();
        }
        let tag = self.book.nbt.get_or_insert_with(NbtCompound::new);
        tag.put("pages", Nbt::List(pages.clone()));
        let mut channel = "MC|BEdit";
        if sign_book {
            channel = "MC|BSign";
            tag.put("author", Nbt::String(JString::from(self.reader.as_str())));
            tag.put("title", Nbt::String(java_trim(&self.title)));
            self.book.id = 387;
        }
        self.finalized = true;
        let item = mc_net::NetItem {
            id: self.book.id,
            size: self.book.size,
            metadata: self.book.metadata,
            nbt: self.book.nbt.clone().map(|c| NamedCompound { name: c.name.clone(), compound: c }),
        };
        let mut out = mc_net::Out::new();
        // (an exception while writing: printStackTrace, nothing sent)
        if out.item(&Some(item)).is_ok() {
            self.sent.push(Sent { channel, data: out.buf });
        }
    }

    /// `mouseClicked(x, y, button)`: the buttons in order, each one hit is clicked at once (so one that a click made visible and
    /// under the cursor is hit by the same click, as in vanilla).
    pub fn mouse_clicked(&mut self, mouse_x: i32, mouse_y: i32, button: i32) {
        self.hits = 0;
        if button != 0 {
            return;
        }
        let mut i = 0;
        while i < self.buttons.len() {
            if self.buttons[i].hit(mouse_x, mouse_y) {
                self.hits += 1;
                let id = self.buttons[i].id;
                self.button_clicked(id);
            }
            i += 1;
        }
    }

    /// `buttonClicked(button)` (the button is active).
    pub fn button_clicked(&mut self, id: i32) {
        if id == 0 {
            self.closed = true;
            self.finalize_book(false);
        } else if id == 3 && self.unsigned {
            self.signing = true;
        } else if id == 1 {
            if self.current_page < self.page_count - 1 {
                self.current_page += 1;
            } else if self.unsigned {
                self.append_new_page();
                if self.current_page < self.page_count - 1 {
                    self.current_page += 1;
                }
            }
        } else if id == 2 {
            if self.current_page > 0 {
                self.current_page -= 1;
            }
        } else if id == 5 && self.signing {
            self.finalize_book(true);
            self.closed = true;
        } else if id == 4 && self.signing {
            self.signing = false;
        }
        self.update_buttons();
    }

    /// `appendNewPage()`: at most 50 pages.
    fn append_new_page(&mut self) {
        if let Some(pages) = self.pages.as_mut() {
            if pages.elements.len() < 50 {
                pages.add(Nbt::String(JString::new()));
                self.page_count += 1;
                self.dirty = true;
            }
        }
    }

    /// `keyPressed(chr, key)`: Escape closes (nothing is sent); then the keys of a book and quill go to the page or the title.
    /// `split_height(text)` is `splitAndGetHeight(text, 118)`, `clipboard()` is `Screen.getClipboard()`.
    pub fn key_pressed(&mut self, chr: char, key: i32, split_height: &dyn Fn(&str) -> i32, clipboard: &dyn Fn() -> String) {
        if key == 1 {
            self.closed = true;
        }
        if self.unsigned {
            if self.signing {
                self.key_pressed_on_title_page(chr, key);
            } else {
                self.key_pressed_in_book(chr, key, split_height, clipboard);
            }
        }
    }

    fn key_pressed_in_book(&mut self, chr: char, key: i32, split_height: &dyn Fn(&str) -> i32, clipboard: &dyn Fn() -> String) {
        if chr == '\u{16}' {
            self.write(&JString::from(clipboard().as_str()), split_height);
            return;
        }
        match key {
            14 => {
                let mut content = self.page_content();
                if !content.is_empty() {
                    content.0.pop();
                    self.set_page_content(content);
                }
            }
            28 | 156 => self.write(&JString::from("\n"), split_height),
            _ => {
                if chr_valid(chr) {
                    self.write(&JString::from(chr.to_string().as_str()), split_height);
                }
            }
        }
    }

    fn key_pressed_on_title_page(&mut self, chr: char, key: i32) {
        match key {
            14 => {
                if !self.title.is_empty() {
                    self.title.0.pop();
                    self.update_buttons();
                }
            }
            28 | 156 => {
                if !self.title.is_empty() {
                    self.finalize_book(true);
                    self.closed = true;
                }
            }
            _ => {
                if self.title.len() < 16 && chr_valid(chr) {
                    self.title.0.extend(chr.to_string().encode_utf16());
                    self.update_buttons();
                    self.dirty = true;
                }
            }
        }
    }

    /// `getCurrentPageContent()`.
    pub fn page_content(&self) -> JString {
        match &self.pages {
            Some(p) if self.current_page >= 0 && (self.current_page as usize) < p.elements.len() => page_value(p, self.current_page as usize).clone(),
            _ => JString::new(),
        }
    }

    /// `setPageContent(content)`: only a page the list has.
    fn set_page_content(&mut self, content: JString) {
        if let Some(p) = self.pages.as_mut() {
            if self.current_page >= 0 && (self.current_page as usize) < p.elements.len() {
                p.elements[self.current_page as usize] = Nbt::String(content);
                self.dirty = true;
            }
        }
    }

    /// `write(text)`: the text is added to the page if the page (with the cursor) still fits in 118 pixels of height and has
    /// fewer than 256 characters.
    fn write(&mut self, text: &JString, split_height: &dyn Fn(&str) -> i32) {
        let mut content = self.page_content();
        content.0.extend_from_slice(text.units());
        let probe = format!("{}\u{a7}0_", content.to_string_lossy());
        if split_height(&probe) <= 118 && content.len() < 256 {
            self.set_page_content(content);
        }
    }
}

/// `SharedConstants.isValidChatChar(chr)` of a typed character (one that is not in the BMP is above a space in any case).
fn chr_valid(chr: char) -> bool {
    u16::try_from(chr as u32).map_or(true, valid_unit)
}

/// The screen: [`BookState`] on the player's held book.
pub struct BookScreen {
    player: SharedPlayer,
    slot: usize,
    st: BookState,
}

impl BookScreen {
    /// `openEditBookScreen(book)` for the held stack: a written book is read, a book and quill edited; anything else opens nothing.
    pub fn open(player: SharedPlayer, reader: &str) -> Option<Self> {
        let (slot, book) = {
            let p = player.borrow();
            (p.selected, p.selected_stack().cloned()?)
        };
        let unsigned = match book.id {
            386 => true,
            387 => false,
            _ => return None,
        };
        Some(Self { player, slot, st: BookState::new(reader, book, unsigned) })
    }

    /// What the state produced: the finalized stack back in the hand, the packets out.
    fn flush(&mut self) -> Action {
        if std::mem::take(&mut self.st.finalized) {
            let mut p = self.player.borrow_mut();
            if let Some(s) = p.inv.items[self.slot].as_mut() {
                s.id = self.st.book.id;
                s.nbt = self.st.book.nbt.clone();
            }
        }
        let sent = std::mem::take(&mut self.st.sent);
        if !sent.is_empty() {
            let mut p = self.player.borrow_mut();
            if p.net {
                for s in sent {
                    p.net_out.push(NetOut::Payload { channel: s.channel, data: s.data });
                }
            }
        }
        if self.st.closed {
            Action::Close
        } else {
            Action::None
        }
    }
}

impl Screen for BookScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, _height: i32) {
        self.st.init(width);
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.st.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let st = &self.st;
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind(TEXTURE);
        let x0 = (st.width - 192) / 2;
        let y0 = 2;
        gui::draw_texture(&mut ctx.tess, 0.0, x0, y0, 0, 0, 192, 192);
        // the blinking cursor: black for six ticks, grey for six
        let cursor = if st.tick_counter / 6 % 2 == 0 { "\u{a7}0_" } else { "\u{a7}7_" };
        if st.signing {
            let mut title = st.title.to_string_lossy();
            if st.unsigned {
                title.push_str(cursor);
            }
            let edit = ctx.lang.translate("book.editTitle");
            let w = ctx.font.width(&edit);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &edit, x0 + 36 + (116 - w) / 2, y0 + 16 + 16, 0, false);
            let w = ctx.font.width(&title);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &title, x0 + 36 + (116 - w) / 2, y0 + 48, 0, false);
            let by = ctx.lang.translate_format("book.byAuthor", &[st.reader.as_str()]);
            let w = ctx.font.width(&by);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &format!("\u{a7}8{by}"), x0 + 36 + (116 - w) / 2, y0 + 48 + 10, 0, false);
            let warning = ctx.lang.translate("book.finalizeWarning");
            ctx.font.split_and_draw(&mut ctx.res, &mut ctx.tess, &warning, x0 + 36, y0 + 80, 116, 0);
        } else {
            let indicator = ctx.lang.translate_format("book.pageIndicator", &[(st.current_page + 1).to_string().as_str(), st.page_count.to_string().as_str()]);
            let mut text = st.page_content().to_string_lossy();
            if st.unsigned {
                // (a right-to-left language: a plain underscore, `isBidirectional()`)
                text.push_str(if ctx.font.is_bidirectional() { "_" } else { cursor });
            }
            let w = ctx.font.width(&indicator);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &indicator, x0 - w + 192 - 44, y0 + 16, 0, false);
            ctx.font.split_and_draw(&mut ctx.res, &mut ctx.tess, &text, x0 + 36, y0 + 16 + 16, 116, 0);
        }
        // the buttons, in the order of the list
        for b in &self.st.buttons {
            if !b.visible {
                continue;
            }
            match b.kind {
                Kind::Text(key) => {
                    let mut g = Button::sized(b.id, b.x, b.y, b.width, b.height, &ctx.lang.translate(key));
                    g.active = b.active;
                    g.render(ctx, mouse_x, mouse_y);
                }
                Kind::Arrow(clickable) => {
                    let hovered = mouse_x >= b.x && mouse_y >= b.y && mouse_x < b.x + b.width && mouse_y < b.y + b.height;
                    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
                    ctx.bind(TEXTURE);
                    let u = if hovered { 23 } else { 0 };
                    let v = if clickable { 192 } else { 192 + 13 };
                    gui::draw_texture(&mut ctx.tess, 0.0, b.x, b.y, u, v, 23, 13);
                }
            }
        }
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        self.st.mouse_clicked(mouse_x, mouse_y, button);
        for _ in 0..self.st.hits {
            crate::sound::click();
        }
        self.flush()
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        let font = &ctx.font;
        self.st.key_pressed(chr, key, &|t| font.split_and_get_height(t, 118), &crate::clipboard::get);
        self.flush()
    }

    /// `Keyboard.enableRepeatEvents(true)` in `init`.
    fn repeat_events(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::item::ItemStack;

    /// A font of 6-pixel glyphs and a line height of 9: what the screen asks of the font renderer.
    fn height(t: &str) -> i32 {
        9 * crate::font::split_text(t, 118, |_| 6).len() as i32
    }

    fn no_clip() -> String {
        String::new()
    }

    fn quill(pages: Option<&[&str]>) -> ItemStack {
        let mut s = ItemStack::new(386, 1, 0);
        if let Some(pages) = pages {
            let mut l = NbtList::new();
            for p in pages {
                l.add(Nbt::String(JString::from(*p)));
            }
            let mut tag = NbtCompound::new();
            tag.put("pages", Nbt::List(l));
            s.nbt = Some(tag);
        }
        s
    }

    fn open(book: ItemStack, unsigned: bool) -> BookState {
        let mut st = BookState::new("Steve", book, unsigned);
        st.init(320);
        st
    }

    fn type_text(st: &mut BookState, text: &str) {
        for c in text.chars() {
            st.key_pressed(c, 30, &height, &no_clip);
        }
    }

    fn click(st: &mut BookState, id: i32) {
        let b = st.buttons.iter().find(|b| b.id == id).expect("button").clone();
        st.mouse_clicked(b.x + 1, b.y + 1, 0);
    }

    fn sent_item(s: &Sent) -> mc_net::NetItem {
        mc_net::In::new(&s.data).item().expect("an item").expect("a stack")
    }

    fn sent_pages(it: &mc_net::NetItem) -> Vec<String> {
        let tag = &it.nbt.as_ref().expect("a tag").compound;
        let Some(Nbt::List(l)) = tag.get("pages") else { panic!("pages") };
        l.elements.iter().map(|e| if let Nbt::String(s) = e { s.to_string_lossy() } else { panic!("string") }).collect()
    }

    #[test]
    fn a_new_book_has_one_empty_page_and_the_buttons_of_a_book_and_quill() {
        let st = open(quill(None), true);
        assert_eq!((st.current_page, st.page_count), (0, 1));
        assert_eq!(st.page_texts(), vec![String::new()]);
        let vis: Vec<(i32, bool)> = st.buttons.iter().map(|b| (b.id, b.visible)).collect();
        // sign, done, finalize (hidden), cancel (hidden), next (an unsigned book can always add a page), previous (hidden)
        assert_eq!(vis, vec![(3, true), (0, true), (5, false), (4, false), (1, true), (2, false)]);
        assert!(!st.buttons[2].active, "Sign and Close needs a title");
        let b = |id: i32| st.buttons.iter().find(|b| b.id == id).unwrap();
        assert_eq!((b(3).x, b(3).y, b(3).width), (160 - 100, 196, 98));
        assert_eq!((b(0).x, b(0).width), (162, 98));
        assert_eq!((b(1).x, b(1).y, b(1).width, b(1).height), ((320 - 192) / 2 + 120, 156, 23, 13));
        assert_eq!((b(2).x, b(2).y), ((320 - 192) / 2 + 38, 156));
    }

    #[test]
    fn a_written_book_has_only_done_and_arrows_and_ignores_the_keyboard() {
        let mut book = quill(Some(&["one", "two"]));
        book.id = 387;
        let mut st = open(book, false);
        assert_eq!(st.page_count, 2);
        let vis: Vec<(i32, bool)> = st.buttons.iter().map(|b| (b.id, b.visible)).collect();
        assert_eq!(vis, vec![(0, true), (1, true), (2, false)]);
        assert_eq!(st.buttons[0].width, 200);
        type_text(&mut st, "abc");
        assert_eq!(st.page_texts(), vec!["one".to_string(), "two".to_string()]);
        click(&mut st, 1);
        assert_eq!(st.current_page, 1);
        let vis: Vec<(i32, bool)> = st.buttons.iter().map(|b| (b.id, b.visible)).collect();
        assert_eq!(vis, vec![(0, true), (1, false), (2, true)]);
        // the next arrow on the last page of a written book does nothing (no new page)
        st.button_clicked(1);
        assert_eq!((st.current_page, st.page_count), (1, 2));
        click(&mut st, 0);
        assert!(st.closed);
        assert!(st.sent.is_empty(), "a written book sends nothing");
    }

    #[test]
    fn typing_goes_to_the_current_page_backspace_deletes_and_enter_adds_a_line() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "Hi");
        st.key_pressed('\r', 28, &height, &no_clip);
        type_text(&mut st, "x");
        assert_eq!(st.page_content().to_string_lossy(), "Hi\nx");
        st.key_pressed('\u{8}', 14, &height, &no_clip);
        st.key_pressed('\u{8}', 14, &height, &no_clip);
        assert_eq!(st.page_content().to_string_lossy(), "Hi");
        // the keypad enter too
        st.key_pressed('\0', 156, &height, &no_clip);
        assert_eq!(st.page_content().to_string_lossy(), "Hi\n");
        assert!(st.dirty);
        // a section sign and a control character are not typed
        st.key_pressed('\u{a7}', 30, &height, &no_clip);
        st.key_pressed('\u{1}', 30, &height, &no_clip);
        assert_eq!(st.page_content().to_string_lossy(), "Hi\n");
    }

    #[test]
    fn backspace_on_an_empty_page_does_not_make_the_book_dirty() {
        let mut st = open(quill(None), true);
        st.key_pressed('\u{8}', 14, &height, &no_clip);
        assert!(!st.dirty);
        click(&mut st, 0);
        assert!(st.closed);
        assert!(st.sent.is_empty(), "nothing typed, nothing sent");
    }

    #[test]
    fn a_page_holds_what_fits_in_118_pixels_of_height() {
        let mut st = open(quill(None), true);
        // 6-pixel glyphs, 118 wide: 19 characters a line, 9 pixels a line, 13 lines (117) fit but the cursor line counts
        for _ in 0..2000 {
            st.key_pressed('m', 30, &height, &no_clip);
        }
        let n = st.page_content().len();
        assert!(n > 0 && n < 256, "stopped at {n}");
        let probe = format!("{}\u{a7}0_", st.page_content().to_string_lossy());
        assert!(height(&probe) <= 118);
        let more = format!("{}m\u{a7}0_", st.page_content().to_string_lossy());
        assert!(height(&more) > 118 || n + 1 >= 256);
    }

    #[test]
    fn a_page_is_at_most_255_characters() {
        let mut st = open(quill(None), true);
        // a narrow font: lines never fill the page, so only the length limit stops the text
        let tiny = |t: &str| 9 * crate::font::split_text(t, 118, |_| 1).len() as i32;
        for _ in 0..400 {
            st.key_pressed('i', 30, &tiny, &no_clip);
        }
        assert_eq!(st.page_content().len(), 255);
    }

    #[test]
    fn the_clipboard_is_pasted_whole_or_not_at_all() {
        let mut st = open(quill(None), true);
        st.key_pressed('\u{16}', 47, &height, &|| "pasted \u{a7}text".to_string());
        assert_eq!(st.page_content().to_string_lossy(), "pasted \u{a7}text", "no filtering of the clipboard");
        let long = "z".repeat(300);
        st.key_pressed('\u{16}', 47, &height, &|| long.clone());
        assert_eq!(st.page_content().to_string_lossy(), "pasted \u{a7}text", "too long: refused as a whole");
    }

    #[test]
    fn the_next_arrow_adds_pages_up_to_fifty_and_the_previous_goes_back() {
        let mut st = open(quill(None), true);
        for _ in 0..60 {
            st.button_clicked(1);
        }
        assert_eq!((st.current_page, st.page_count), (49, 50));
        assert_eq!(st.page_texts().len(), 50);
        assert!(st.dirty);
        assert!(st.buttons.iter().find(|b| b.id == 1).unwrap().visible, "a book and quill always shows the next arrow");
        st.button_clicked(2);
        assert_eq!(st.current_page, 48);
        for _ in 0..100 {
            st.button_clicked(2);
        }
        assert_eq!(st.current_page, 0);
        assert!(!st.buttons.iter().find(|b| b.id == 2).unwrap().visible);
    }

    #[test]
    fn typed_pages_go_to_the_page_shown() {
        let mut st = open(quill(Some(&["first"])), true);
        assert_eq!(st.page_content().to_string_lossy(), "first");
        type_text(&mut st, "!");
        click(&mut st, 1);
        type_text(&mut st, "second");
        assert_eq!(st.page_texts(), vec!["first!".to_string(), "second".to_string()]);
    }

    #[test]
    fn done_sends_the_pages_as_mc_bedit_without_the_trailing_empty_pages() {
        let mut st = open(quill(Some(&["a"])), true);
        type_text(&mut st, "bc");
        for _ in 0..3 {
            st.button_clicked(1);
        }
        assert_eq!(st.page_count, 4);
        click(&mut st, 0);
        assert!(st.closed && st.finalized);
        assert_eq!(st.sent.len(), 1);
        assert_eq!(st.sent[0].channel, "MC|BEdit");
        let it = sent_item(&st.sent[0]);
        assert_eq!((it.id, it.size, it.metadata), (386, 1, 0));
        assert_eq!(sent_pages(&it), vec!["abc".to_string()]);
        // the held stack itself carries the pages now
        assert_eq!(st.book.id, 386);
    }

    #[test]
    fn an_empty_middle_page_stays_only_the_trailing_ones_go() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "x");
        st.button_clicked(1);
        st.button_clicked(1);
        type_text(&mut st, "z");
        st.button_clicked(1);
        click(&mut st, 0);
        let it = sent_item(&st.sent[0]);
        assert_eq!(sent_pages(&it), vec!["x".to_string(), String::new(), "z".to_string()]);
    }

    #[test]
    fn a_dirty_book_of_only_empty_pages_keeps_its_first_page() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "a");
        st.key_pressed('\u{8}', 14, &height, &no_clip);
        click(&mut st, 0);
        let it = sent_item(&st.sent[0]);
        assert_eq!(sent_pages(&it), vec![String::new()]);
    }

    #[test]
    fn escape_closes_without_sending_even_after_typing() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "lost");
        st.key_pressed('\u{1b}', 1, &height, &no_clip);
        assert!(st.closed);
        assert!(st.sent.is_empty() && !st.finalized);
        assert!(st.book.nbt.is_none(), "the held stack is not changed");
    }

    #[test]
    fn sign_asks_for_a_title_cancel_goes_back_and_the_title_is_at_most_16_characters() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "text");
        click(&mut st, 3);
        assert!(st.signing);
        let vis: Vec<(i32, bool)> = st.buttons.iter().map(|b| (b.id, b.visible)).collect();
        assert_eq!(vis, vec![(3, false), (0, false), (5, true), (4, true), (1, false), (2, false)]);
        assert!(!st.buttons[2].active, "no title yet");
        type_text(&mut st, "0123456789abcdefXYZ");
        assert_eq!(st.title.to_string_lossy(), "0123456789abcdef");
        assert!(st.buttons[2].active);
        st.key_pressed('\u{8}', 14, &height, &no_clip);
        assert_eq!(st.title.len(), 15);
        // the keys no longer go to the page
        assert_eq!(st.page_content().to_string_lossy(), "text");
        click(&mut st, 4);
        assert!(!st.signing);
        assert!(st.buttons.iter().find(|b| b.id == 0).unwrap().visible);
        assert_eq!(st.title.len(), 15, "the title stays");
    }

    #[test]
    fn sign_and_close_sends_mc_bsign_with_the_author_the_trimmed_title_and_id_387() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "Chapter one");
        click(&mut st, 3);
        type_text(&mut st, "  My Book ");
        click(&mut st, 5);
        assert!(st.closed && st.finalized);
        assert_eq!(st.sent.len(), 1);
        assert_eq!(st.sent[0].channel, "MC|BSign");
        let it = sent_item(&st.sent[0]);
        assert_eq!(it.id, 387);
        assert_eq!(sent_pages(&it), vec!["Chapter one".to_string()]);
        let tag = &it.nbt.as_ref().unwrap().compound;
        assert_eq!(tag.get_string("title").unwrap().to_string_lossy(), "My Book");
        assert_eq!(tag.get_string("author").unwrap().to_string_lossy(), "Steve");
        assert_eq!(st.book.id, 387);
    }

    #[test]
    fn enter_on_the_title_page_signs_a_title_of_spaces_is_sent_empty() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "p");
        click(&mut st, 3);
        // Enter with no title does nothing
        st.key_pressed('\r', 28, &height, &no_clip);
        assert!(!st.closed);
        type_text(&mut st, "   ");
        assert!(!st.buttons[2].active, "Sign and Close is off for a title of spaces");
        st.key_pressed('\r', 28, &height, &no_clip);
        assert!(st.closed);
        let it = sent_item(&st.sent[0]);
        assert_eq!(it.nbt.as_ref().unwrap().compound.get_string("title").unwrap().len(), 0);
    }

    #[test]
    fn a_title_typed_before_a_second_click_on_sign_signs_at_once() {
        // vanilla: the click on Sign shows Sign and Close under the cursor, and the same click loop reaches it
        let mut st = open(quill(None), true);
        type_text(&mut st, "p");
        click(&mut st, 3);
        type_text(&mut st, "T");
        click(&mut st, 4);
        assert!(!st.closed);
        click(&mut st, 3);
        assert!(st.closed, "signed by the one click");
        assert_eq!(st.sent[0].channel, "MC|BSign");
        assert_eq!(st.hits, 2);
    }

    #[test]
    fn a_book_with_a_tag_keeps_its_other_entries_and_a_signature_with_no_changes_sends_nothing() {
        let mut book = quill(Some(&["old"]));
        book.nbt.as_mut().unwrap().put("keep", Nbt::Int(7));
        let mut st = open(book, true);
        click(&mut st, 3);
        // the title page: nothing typed, the book is not dirty
        st.button_clicked(5);
        assert!(!st.buttons[2].active);
        assert!(st.sent.is_empty());
        let mut book = quill(Some(&["old"]));
        book.nbt.as_mut().unwrap().put("keep", Nbt::Int(7));
        let mut st = open(book, true);
        type_text(&mut st, "!");
        click(&mut st, 0);
        let it = sent_item(&st.sent[0]);
        assert_eq!(sent_pages(&it), vec!["old!".to_string()]);
        assert_eq!(it.nbt.as_ref().unwrap().compound.get_int("keep"), Some(7));
    }

    #[test]
    fn the_payload_is_the_item_as_packet_write_item_writes_it() {
        let mut st = open(quill(None), true);
        type_text(&mut st, "A");
        click(&mut st, 0);
        let d = &st.sent[0].data;
        // short id 386, byte size 1, short damage 0, then the short length of the gzip-compressed named compound
        assert_eq!(&d[..5], &[0x01, 0x82, 0x01, 0x00, 0x00]);
        let len = i16::from_be_bytes([d[5], d[6]]) as usize;
        assert_eq!(d.len(), 7 + len);
        // gzip magic
        assert_eq!(&d[7..9], &[0x1f, 0x8b]);
    }

    #[test]
    fn the_screen_hands_the_stack_back_and_the_packets_to_the_player() {
        let player: SharedPlayer = std::rc::Rc::new(std::cell::RefCell::new(crate::player::SandboxPlayer::new()));
        player.borrow_mut().net = true;
        player.borrow_mut().inv.items[0] = Some(quill(None));
        player.borrow_mut().select(0);
        let mut screen = BookScreen::open(player.clone(), "Alex").expect("a book");
        screen.st.init(320);
        type_text(&mut screen.st, "hello");
        click(&mut screen.st, 3);
        type_text(&mut screen.st, "Title");
        click(&mut screen.st, 5);
        assert!(matches!(screen.flush(), Action::Close));
        let p = player.borrow();
        assert_eq!(p.inv.items[0].as_ref().unwrap().id, 387);
        assert_eq!(p.net_out.len(), 1);
        match &p.net_out[0] {
            NetOut::Payload { channel, .. } => assert_eq!(*channel, "MC|BSign"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_tag_with_no_pages_counts_one_page_and_a_written_book_with_no_tag_has_none() {
        // getList("pages") is a new empty list: the screen counts max(size, 1) pages and the one it has is not in the list
        let st = open(quill(Some(&[])), true);
        assert_eq!((st.current_page, st.page_count), (0, 1));
        assert!(st.page_texts().is_empty());
        let mut st = st;
        type_text(&mut st, "lost");
        assert_eq!(st.page_content().len(), 0, "a page the list does not have takes no text");
        assert!(!st.dirty);
        // a written book without a tag: no pages at all and nothing to turn to
        let mut book = ItemStack::new(387, 1, 0);
        book.nbt = None;
        let st = open(book, false);
        assert_eq!((st.current_page, st.page_count), (0, 1));
        assert!(st.page_texts().is_empty());
        assert_eq!(st.page_content().len(), 0);
    }

    #[test]
    fn only_the_left_button_clicks() {
        let mut st = open(quill(None), true);
        let b = st.buttons[1].clone();
        st.mouse_clicked(b.x + 1, b.y + 1, 1);
        assert!(!st.closed && st.hits == 0);
        // a click beside the buttons hits nothing
        st.mouse_clicked(0, 0, 0);
        assert_eq!(st.hits, 0);
        st.mouse_clicked(b.x + 1, b.y + 1, 0);
        assert!(st.closed && st.hits == 1);
    }

    #[test]
    fn a_single_player_sandbox_sends_nothing_but_the_hand_keeps_the_signed_book() {
        let player: SharedPlayer = std::rc::Rc::new(std::cell::RefCell::new(crate::player::SandboxPlayer::new()));
        player.borrow_mut().inv.items[2] = Some(quill(None));
        player.borrow_mut().select(2);
        let mut screen = BookScreen::open(player.clone(), "Alex").expect("a book");
        screen.st.init(320);
        type_text(&mut screen.st, "x");
        click(&mut screen.st, 0);
        assert!(matches!(screen.flush(), Action::Close));
        let p = player.borrow();
        assert!(p.net_out.is_empty(), "not a server game");
        assert_eq!(p.inv.items[2].as_ref().unwrap().id, 386);
        assert!(p.inv.items[2].as_ref().unwrap().nbt.is_some(), "the pages are in the held stack");
    }

    #[test]
    fn only_books_open_the_screen() {
        let player: SharedPlayer = std::rc::Rc::new(std::cell::RefCell::new(crate::player::SandboxPlayer::new()));
        player.borrow_mut().inv.items[0] = Some(ItemStack::new(280, 1, 0));
        player.borrow_mut().select(0);
        assert!(BookScreen::open(player.clone(), "x").is_none());
        player.borrow_mut().inv.items[0] = None;
        assert!(BookScreen::open(player, "x").is_none());
    }

    #[test]
    fn java_trim_cuts_the_units_up_to_a_space() {
        assert_eq!(java_trim(&JString::from("\t a b \u{1} ")).to_string_lossy(), "a b");
        assert!(java_trim(&JString::from("   ")).is_empty());
    }
}

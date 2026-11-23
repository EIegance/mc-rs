//! `TextRenderer` (the default font, `textures/font/ascii.png`), bug-for-bug: glyph widths measured from the
//! image's alpha at load, `font.txt` order (`SharedConstants.VALID_CHAT_CHARACTERS`) mapping characters to glyphs
//! 32.., the unicode pages (`glyph_sizes.bin`) for everything else, formatting codes, the shadow pass.
//! Not ported: bidirectional shaping (off by default) and the anaglyph colour table.

// Signatures mirror the original methods (vanilla passes many ints).
#![allow(clippy::too_many_arguments)]

use crate::resources::Resources;
use mc_jvm::JavaRandom;
use render_gl::{gl, Image, Tesselator, Texture};
use std::collections::HashMap;

pub struct TextRenderer {
    character_widths: [i32; 256],
    pub font_height: i32,
    /// `random` (obfuscated text): unseeded in vanilla.
    random: JavaRandom,
    glyph_sizes: Vec<u8>,
    colors: [i32; 32],
    valid_chars: Vec<char>,
    /// CLI-CPU-SMALL: `valid_chars` as a lookup (`index_of` ran a linear search per glyph).
    glyph_index: GlyphIndex,
    font: Texture,
    /// `fontLocation`: where the glyph sheet is read from (again on a reload).
    path: String,
    pages: HashMap<u32, Texture>,
    unicode: bool,
    /// `bidirectional` (`setBidirectional`): the text is reordered right to left before it is drawn ([`crate::font_bidi`]).
    bidirectional: bool,
    x: f32,
    y: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
    obfuscated: bool,
    bold: bool,
    italic: bool,
    underlined: bool,
    strikethrough: bool,
}

thread_local! {
    /// The characters of the text being drawn or wrapped (slice VK-A: one buffer instead of a vector per call).
    static CHARS: std::cell::RefCell<Vec<char>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs `f` over the characters of `text` in a reused buffer (a nested call finds the buffer taken and makes its own).
fn with_chars<R>(text: &str, f: impl FnOnce(&[char]) -> R) -> R {
    let mut buf = CHARS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    buf.clear();
    buf.extend(text.chars());
    let r = f(&buf);
    CHARS.with(|c| {
        let mut c = c.borrow_mut();
        if c.capacity() < buf.capacity() {
            *c = buf;
        }
    });
    r
}

impl TextRenderer {
    pub fn new(res: &mut Resources, seed: i64) -> Result<Self, String> {
        Self::new_from(res, seed, "textures/font/ascii.png")
    }

    /// `new TextRenderer(options, fontTexture, engine, false)`: the default font is `textures/font/ascii.png`, the
    /// enchanting table's `enchantingPhraseRenderer` uses `textures/font/ascii_sga.png`.
    pub fn new_from(res: &mut Resources, seed: i64, path: &str) -> Result<Self, String> {
        let image = Image::decode_png(&res.get(path)?)?;
        let font = Texture::upload(&image);
        let mut colors = [0; 32];
        for (i, c) in colors.iter_mut().enumerate() {
            let i = i as i32;
            let base = (i >> 3 & 1) * 85;
            let mut r = (i >> 2 & 1) * 170 + base;
            let mut g = (i >> 1 & 1) * 170 + base;
            let mut b = (i & 1) * 170 + base;
            if i == 6 {
                r += 85;
            }
            if i >= 16 {
                r /= 4;
                g /= 4;
                b /= 4;
            }
            *c = (r & 0xFF) << 16 | (g & 0xFF) << 8 | b & 0xFF;
        }
        // SharedConstants.getValidChatCharString: font.txt without "#" lines, concatenated
        let text = String::from_utf8_lossy(&res.root("font.txt")?).into_owned();
        let valid_chars: Vec<char> = text.lines().filter(|l| !l.starts_with('#')).flat_map(|l| l.chars()).collect();
        let mut glyph_sizes = res.get("font/glyph_sizes.bin")?;
        glyph_sizes.resize(65536, 0);
        let mut t = Self {
            character_widths: [0; 256],
            font_height: 9,
            random: JavaRandom::new(seed),
            glyph_sizes,
            colors,
            glyph_index: GlyphIndex::new(&valid_chars),
            valid_chars,
            font,
            path: path.to_string(),
            pages: HashMap::new(),
            unicode: false,
            bidirectional: false,
            x: 0.0,
            y: 0.0,
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
            obfuscated: false,
            bold: false,
            italic: false,
            underlined: false,
            strikethrough: false,
        };
        t.measure(&image);
        Ok(t)
    }

    /// `reload(resourceManager)` -> `init()`: the glyph sheet, the widths and the glyph sizes are read again (the texture manager
    /// reloads the sheet and the unicode pages; the colour table, `unicode`, the random and the drawing state stay). The glyph sizes
    /// are read into the array that is there (`InputStream.read(glyphSizes)`): a shorter file leaves the old tail.
    pub fn reload(&mut self, res: &mut Resources) -> Result<(), String> {
        crate::hud_cache::invalidate();
        let image = Image::decode_png(&res.get(&self.path)?)?;
        self.font.delete();
        self.font = Texture::upload(&image);
        for (_, page) in self.pages.drain() {
            page.delete();
        }
        self.measure(&image);
        let sizes = res.get("font/glyph_sizes.bin")?;
        let n = sizes.len().min(self.glyph_sizes.len());
        self.glyph_sizes[..n].copy_from_slice(&sizes[..n]);
        Ok(())
    }

    /// `init()`: each glyph's width from the rightmost column with any non-transparent pixel.
    fn measure(&mut self, img: &Image) {
        let (w, h) = (img.width as i32, img.height as i32);
        let cell_h = h / 16;
        let cell_w = w / 16;
        let spacing = 1;
        let scale = 8.0f32 / cell_w as f32;
        for i in 0..256 {
            let (col, row) = (i % 16, i / 16);
            if i == 32 {
                self.character_widths[i as usize] = 3 + spacing;
            }
            let mut x = cell_w - 1;
            while x >= 0 {
                let px = col * cell_w + x;
                let mut empty = true;
                let mut y = 0;
                while y < cell_h && empty {
                    let py = row * cell_w + y;
                    if img.argb(px as u32, py as u32) >> 24 & 0xFF != 0 {
                        empty = false;
                    }
                    y += 1;
                }
                if !empty {
                    break;
                }
                x -= 1;
            }
            x += 1;
            self.character_widths[i as usize] = (0.5 + (x as f32 * scale) as f64) as i32 + spacing;
        }
    }

    fn index_of(&self, c: char) -> i32 {
        self.glyph_index.get(c)
    }

    fn draw_glyph(&mut self, res: &mut Resources, index: i32, c: char, italic: bool) -> f32 {
        if c == ' ' {
            4.0
        } else if index > 0 && !self.unicode {
            self.draw_basic_glyph(index + 32, italic)
        } else {
            self.draw_unicode_glyph(res, c, italic)
        }
    }

    fn draw_basic_glyph(&mut self, index: i32, italic: bool) -> f32 {
        let u = (index % 16 * 8) as f32;
        let v = (index / 16 * 8) as f32;
        let slant = if italic { 1.0f32 } else { 0.0 };
        let w = self.character_widths[index as usize] as f32 - 0.01;
        crate::gui_sink::sink().glyph(self.font, &[
            [self.x + slant, self.y, 0.0, u / 128.0, v / 128.0],
            [self.x - slant, self.y + 7.99, 0.0, u / 128.0, (v + 7.99) / 128.0],
            [self.x + w - 1.0 + slant, self.y, 0.0, (u + w - 1.0) / 128.0, v / 128.0],
            [self.x + w - 1.0 - slant, self.y + 7.99, 0.0, (u + w - 1.0) / 128.0, (v + 7.99) / 128.0],
        ]);
        self.character_widths[index as usize] as f32
    }

    fn draw_unicode_glyph(&mut self, res: &mut Resources, c: char, italic: bool) -> f32 {
        let ci = c as u32;
        if ci > 0xFFFF || self.glyph_sizes[ci as usize] == 0 {
            return 0.0;
        }
        let page = ci / 256;
        let tex = match self.pages.get(&page) {
            Some(t) => *t,
            None => {
                let path = format!("textures/font/unicode_page_{page:02x}.png");
                let t = match res.get(&path).and_then(|b| Image::decode_png(&b)) {
                    Ok(img) => Texture::upload(&img),
                    Err(_) => Texture::blank(256, 256),
                };
                self.pages.insert(page, t);
                t
            }
        };
        let size = self.glyph_sizes[ci as usize];
        let start = (size >> 4) as f32;
        let end = (size & 15) as f32 + 1.0;
        let u = (ci % 16 * 16) as f32 + start;
        let v = ((ci & 255) / 16 * 16) as f32;
        let w = end - start - 0.02;
        let slant = if italic { 1.0f32 } else { 0.0 };
        crate::gui_sink::sink().glyph(tex, &[
            [self.x + slant, self.y, 0.0, u / 256.0, v / 256.0],
            [self.x - slant, self.y + 7.99, 0.0, u / 256.0, (v + 15.98) / 256.0],
            [self.x + w / 2.0 + slant, self.y, 0.0, (u + w) / 256.0, v / 256.0],
            [self.x + w / 2.0 - slant, self.y + 7.99, 0.0, (u + w) / 256.0, (v + 15.98) / 256.0],
        ]);
        (end - start) / 2.0 + 1.0
    }

    /// `textRenderer.random.setSeed(seed)` (the credits seed the obfuscated characters of each line).
    pub fn set_random_seed(&self, seed: i64) {
        self.random.set_seed(seed);
    }

    /// `setUnicode(unicode)`: every character is drawn from the unicode glyph pages (a language with characters above 255 asks for it).
    pub fn set_unicode(&mut self, unicode: bool) {
        self.unicode = unicode;
        crate::hud_cache::invalidate();
    }

    /// `setBidirectional(bidirectional)`.
    pub fn set_bidirectional(&mut self, bidirectional: bool) {
        self.bidirectional = bidirectional;
        crate::hud_cache::invalidate();
    }

    /// `isBidirectional()`.
    pub fn is_bidirectional(&self) -> bool {
        self.bidirectional
    }

    /// `drawWithShadow(text, x, y, color)`.
    pub fn draw_with_shadow(&mut self, res: &mut Resources, tess: &mut Tesselator, text: &str, x: i32, y: i32, color: i32) -> i32 {
        self.draw(res, tess, text, x, y, color, true)
    }

    /// `draw(text, x, y, color, shadow)`.
    pub fn draw(&mut self, res: &mut Resources, tess: &mut Tesselator, text: &str, x: i32, y: i32, color: i32, shadow: bool) -> i32 {
        // (MC_EMU_PROFILE: the glyph quads are the "text" share of the Vulkan emulator)
        let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Text);
        self.reset();
        let shaped;
        let text = if self.bidirectional {
            shaped = crate::font_bidi::shape(text);
            shaped.as_str()
        } else {
            text
        };
        if shadow {
            let w = self.draw_layer_at(res, tess, text, x + 1, y + 1, color, true);
            w.max(self.draw_layer_at(res, tess, text, x, y, color, false))
        } else {
            self.draw_layer_at(res, tess, text, x, y, color, false)
        }
    }

    fn reset(&mut self) {
        self.obfuscated = false;
        self.bold = false;
        self.italic = false;
        self.underlined = false;
        self.strikethrough = false;
    }

    fn draw_layer_at(&mut self, res: &mut Resources, tess: &mut Tesselator, text: &str, x: i32, y: i32, mut color: i32, shadow: bool) -> i32 {
        if color & -67108864 == 0 {
            color |= -16777216;
        }
        if shadow {
            color = (color & 16579836) >> 2 | (color & 0xFF000000u32 as i32);
        }
        self.r = (color >> 16 & 0xFF) as f32 / 255.0;
        self.g = (color >> 8 & 0xFF) as f32 / 255.0;
        self.b = (color & 0xFF) as f32 / 255.0;
        self.a = (color >> 24 & 0xFF) as f32 / 255.0;
        unsafe { gl::Color4f(self.r, self.g, self.b, self.a) };
        self.x = x as f32;
        self.y = y as f32;
        self.draw_layer(res, tess, text, shadow);
        self.x as i32
    }

    fn draw_layer(&mut self, res: &mut Resources, tess: &mut Tesselator, text: &str, shadow: bool) {
        with_chars(text, |chars| self.draw_chars(res, tess, chars, shadow));
    }

    /// `draw_layer` over the text's characters.
    fn draw_chars(&mut self, res: &mut Resources, tess: &mut Tesselator, chars: &[char], shadow: bool) {
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\u{a7}' && i + 1 < chars.len() {
                let code = chars[i + 1].to_lowercase().next().unwrap_or(chars[i + 1]);
                let mut k = "0123456789abcdefklmnor".find(code).map_or(-1, |p| p as i32);
                if k < 16 {
                    self.obfuscated = false;
                    self.bold = false;
                    self.strikethrough = false;
                    self.underlined = false;
                    self.italic = false;
                    if !(0..=15).contains(&k) {
                        k = 15;
                    }
                    if shadow {
                        k += 16;
                    }
                    let col = self.colors[k as usize];
                    unsafe { gl::Color4f((col >> 16) as f32 / 255.0, (col >> 8 & 0xFF) as f32 / 255.0, (col & 0xFF) as f32 / 255.0, self.a) };
                } else if k == 16 {
                    self.obfuscated = true;
                } else if k == 17 {
                    self.bold = true;
                } else if k == 18 {
                    self.strikethrough = true;
                } else if k == 19 {
                    self.underlined = true;
                } else if k == 20 {
                    self.italic = true;
                } else if k == 21 {
                    self.obfuscated = false;
                    self.bold = false;
                    self.strikethrough = false;
                    self.underlined = false;
                    self.italic = false;
                    unsafe { gl::Color4f(self.r, self.g, self.b, self.a) };
                }
                i += 2;
                continue;
            }
            let mut index = self.index_of(c);
            if self.obfuscated && index > 0 {
                let n = self.valid_chars.len() as i32;
                loop {
                    let k = self.random.next_int_bounded(n);
                    if self.character_widths[(index + 32) as usize] == self.character_widths[(k + 32) as usize] {
                        index = k;
                        break;
                    }
                }
            }
            let shift = if self.unicode { 0.5f32 } else { 1.0 };
            let shadow_shift = (index <= 0 || self.unicode) && shadow;
            if shadow_shift {
                self.x -= shift;
                self.y -= shift;
            }
            let mut w = self.draw_glyph(res, index, c, self.italic);
            if shadow_shift {
                self.x += shift;
                self.y += shift;
            }
            if self.bold {
                self.x += shift;
                if shadow_shift {
                    self.x -= shift;
                    self.y -= shift;
                }
                self.draw_glyph(res, index, c, self.italic);
                self.x -= shift;
                if shadow_shift {
                    self.x += shift;
                    self.y += shift;
                }
                w += 1.0;
            }
            let fh = (self.font_height / 2) as f32;
            if self.strikethrough {
                unsafe { gl::Disable(gl::TEXTURE_2D) };
                tess.begin();
                tess.vertex(self.x as f64, (self.y + fh) as f64, 0.0);
                tess.vertex((self.x + w) as f64, (self.y + fh) as f64, 0.0);
                tess.vertex((self.x + w) as f64, (self.y + fh - 1.0) as f64, 0.0);
                tess.vertex(self.x as f64, (self.y + fh - 1.0) as f64, 0.0);
                tess.end();
                unsafe { gl::Enable(gl::TEXTURE_2D) };
            }
            if self.underlined {
                let fh = self.font_height as f32;
                unsafe { gl::Disable(gl::TEXTURE_2D) };
                tess.begin();
                let start = if self.underlined { -1.0f32 } else { 0.0 };
                tess.vertex((self.x + start) as f64, (self.y + fh) as f64, 0.0);
                tess.vertex((self.x + w) as f64, (self.y + fh) as f64, 0.0);
                tess.vertex((self.x + w) as f64, (self.y + fh - 1.0) as f64, 0.0);
                tess.vertex((self.x + start) as f64, (self.y + fh - 1.0) as f64, 0.0);
                tess.end();
                unsafe { gl::Enable(gl::TEXTURE_2D) };
            }
            self.x += w as i32 as f32;
            i += 1;
        }
    }

    /// `splitAndDraw(text, x, y, width, color)`: the text wrapped at `width`, one line per `fontHeight`, in one colour
    /// (no shadow). A text with formatting codes is wrapped by `split` (the codes carry over to the next line).
    pub fn split_and_draw(&mut self, res: &mut Resources, tess: &mut Tesselator, text: &str, x: i32, y: i32, width: i32, color: i32) {
        self.reset();
        let text = text.trim_end_matches('\n');
        let mut y = y;
        if text.contains('\u{a7}') {
            for line in self.split(text, width) {
                self.draw_layer_aligned(res, tess, &line, x, y, width, color);
                y += self.font_height;
            }
            return;
        }
        for line in self.insert_line_breaks(text, width).split('\n') {
            self.draw_layer_aligned(res, tess, line, x, y, width, color);
            y += self.font_height;
        }
    }

    /// `drawLayerAligned(text, x, y, width, color, false)`: a right-to-left text is reordered and ends at the right edge of `width`.
    fn draw_layer_aligned(&mut self, res: &mut Resources, tess: &mut Tesselator, text: &str, x: i32, y: i32, width: i32, color: i32) -> i32 {
        if self.bidirectional {
            let shaped = crate::font_bidi::shape(text);
            let x = x + width - self.width(&shaped);
            return self.draw_layer_at(res, tess, &shaped, x, y, color, false);
        }
        self.draw_layer_at(res, tess, text, x, y, color, false)
    }

    /// `splitAndGetHeight(text, width)`: `fontHeight` per wrapped line.
    pub fn split_and_get_height(&self, text: &str, width: i32) -> i32 {
        self.font_height * self.split(text, width).len() as i32
    }

    /// `insertLineBreaks(text, width)` for text without formatting codes.
    fn insert_line_breaks(&self, text: &str, width: i32) -> String {
        with_chars(text, |chars| {
            // (the original recurses on the rest of the text; the lines are appended in the same order)
            let mut out = String::with_capacity(text.len() + 4);
            let mut from = 0;
            loop {
                let rest = &chars[from..];
                let at = self.index_at_width(rest, width);
                if rest.len() <= at {
                    out.extend(rest.iter());
                    return out;
                }
                let breaker = rest[at] == ' ' || rest[at] == '\n';
                assert!(at > 0 || breaker, "insertLineBreaks does not advance: the original recurses until its stack overflows");
                out.extend(rest[..at].iter());
                out.push('\n');
                from += at + usize::from(breaker);
            }
        })
    }

    /// `indexAtWidth(text, width)` for text without formatting codes.
    fn index_at_width(&self, chars: &[char], width: i32) -> usize {
        let len = chars.len() as isize;
        let (mut total, mut i, mut space) = (0, 0isize, -1isize);
        while i < len {
            let c = chars[i as usize];
            match c {
                '\n' => i -= 1,
                _ => {
                    if c == ' ' {
                        space = i;
                    }
                    total += self.char_width(c);
                }
            }
            if c == '\n' {
                i += 1;
                space = i;
                break;
            }
            if total > width {
                break;
            }
            i += 1;
        }
        (if i != len && space != -1 && space < i { space } else { i }) as usize
    }

    /// `split(text, width)`: `insertLineBreaks(text, width).split("\n")` - the lines of a text wrapped at `width`, each
    /// line after the first starting with the colour and styles that were active at the break (`isolateFormatting`).
    pub fn split(&self, text: &str, width: i32) -> Vec<String> {
        split_text(text, width, |c| self.char_width(c))
    }

    /// `getWidth(text)`: formatting codes count 0; bold (`§l`) adds 1 per character until `§r`.
    pub fn width(&self, text: &str) -> i32 {
        let mut total = 0;
        let mut bold = false;
        let mut it = text.chars();
        while let Some(c) = it.next() {
            let mut w = self.char_width(c);
            if w < 0 {
                // a formatting code takes the next character (none after the last)
                if let Some(c) = it.next() {
                    if c == 'l' || c == 'L' {
                        bold = true;
                    } else if c == 'r' || c == 'R' {
                        bold = false;
                    }
                    w = 0;
                }
            }
            total += w;
            if bold {
                total += 1;
            }
        }
        total
    }

    /// `trim(text, width, inverse)`: the longest prefix (suffix when `inverse`) that fits in `width`.
    pub fn trim(&self, text: &str, width: i32, inverse: bool) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out: std::collections::VecDeque<char> = Default::default();
        let mut total = 0;
        let mut code = false;
        let mut bold = false;
        let n = chars.len() as i32;
        let mut i = if inverse { n - 1 } else { 0 };
        let step = if inverse { -1 } else { 1 };
        while i >= 0 && i < n && total < width {
            let c = chars[i as usize];
            let w = self.char_width(c);
            if code {
                code = false;
                if c == 'l' || c == 'L' {
                    bold = true;
                } else if c == 'r' || c == 'R' {
                    bold = false;
                }
            } else if w < 0 {
                code = true;
            } else {
                total += w;
                if bold {
                    total += 1;
                }
            }
            if total > width {
                break;
            }
            if inverse {
                out.push_front(c);
            } else {
                out.push_back(c);
            }
            i += step;
        }
        out.into_iter().collect()
    }

    /// `getWidth(char)`.
    pub fn char_width(&self, c: char) -> i32 {
        if c == '\u{a7}' {
            return -1;
        }
        if c == ' ' {
            return 4;
        }
        let i = self.index_of(c);
        if i >= 0 && !self.unicode {
            return self.character_widths[(i + 32) as usize];
        }
        let ci = c as u32;
        if ci <= 0xFFFF && self.glyph_sizes[ci as usize] != 0 {
            let start = (self.glyph_sizes[ci as usize] >> 4) as i32;
            let mut end = (self.glyph_sizes[ci as usize] & 15) as i32;
            let mut start = start;
            if end > 7 {
                end = 15;
                start = 0;
            }
            end += 1;
            return (end - start) / 2 + 1;
        }
        0
    }
}

/// `TextRenderer.split` over a glyph width function (`getWidth(char)`): the wrapped lines. (Java's `String.split` drops trailing
/// empty strings.)
pub fn split_text(text: &str, width: i32, char_width: impl Fn(char) -> i32) -> Vec<String> {
    let mut rest: Vec<char> = text.chars().collect();
    let mut out = String::new();
    loop {
        let at = index_at_width_fmt(&rest, width, &char_width);
        if rest.len() <= at {
            out.extend(rest.iter());
            break;
        }
        let head: String = rest[..at].iter().collect();
        let breaker = rest[at] == ' ' || rest[at] == '\n';
        let mut next: Vec<char> = isolate_formatting(&rest[..at]).chars().collect();
        next.extend_from_slice(&rest[at + usize::from(breaker)..]);
        out.push_str(&head);
        out.push('\n');
        rest = next;
    }
    if !out.contains('\n') {
        return vec![out];
    }
    let mut parts: Vec<String> = out.split('\n').map(String::from).collect();
    while parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    parts
}

/// `indexAtWidth(text, width)` with the formatting codes (`\u{a7}` plus a character: no width, `\u{a7}l` makes the rest bold).
fn index_at_width_fmt(chars: &[char], width: i32, char_width: &impl Fn(char) -> i32) -> usize {
    let len = chars.len() as isize;
    let (mut total, mut i, mut space, mut bold) = (0, 0isize, -1isize, false);
    while i < len {
        let c = chars[i as usize];
        match c {
            '\n' => i -= 1,
            '\u{a7}' => {
                if i < len - 1 {
                    i += 1;
                    let f = chars[i as usize];
                    if f == 'l' || f == 'L' {
                        bold = true;
                    } else if f == 'r' || f == 'R' || is_color_code(f) {
                        bold = false;
                    }
                }
            }
            _ => {
                if c == ' ' {
                    space = i;
                }
                total += char_width(c);
                if bold {
                    total += 1;
                }
            }
        }
        if c == '\n' {
            i += 1;
            space = i;
            break;
        }
        if total > width {
            break;
        }
        i += 1;
    }
    (if i != len && space != -1 && space < i { space } else { i }) as usize
}

fn is_color_code(c: char) -> bool {
    c.is_ascii_digit() || ('a'..='f').contains(&c) || ('A'..='F').contains(&c)
}

fn is_formatting_code(c: char) -> bool {
    ('k'..='o').contains(&c) || ('K'..='O').contains(&c) || c == 'r' || c == 'R'
}

/// `isolateFormatting(text)`: the colour code last given and the style codes after it.
fn isolate_formatting(text: &[char]) -> String {
    let mut out = String::new();
    let len = text.len();
    for (i, &c) in text.iter().enumerate() {
        if c == '\u{a7}' && i + 1 < len {
            let f = text[i + 1];
            if is_color_code(f) {
                out = format!("\u{a7}{f}");
            } else if is_formatting_code(f) {
                out.push('\u{a7}');
                out.push(f);
            }
        }
    }
    out
}

/// CLI-CPU-SMALL: the position of a character in the valid chars (the first one if it is listed twice), -1 when it is not there: a table for the first 256
/// code points (all of the basic sheet) and a map for the rest.
struct GlyphIndex {
    low: [i32; 256],
    high: HashMap<char, i32>,
}

impl GlyphIndex {
    fn new(chars: &[char]) -> Self {
        let mut low = [-1; 256];
        let mut high = HashMap::new();
        for (i, &c) in chars.iter().enumerate() {
            let cp = c as u32;
            if cp < 256 {
                if low[cp as usize] < 0 {
                    low[cp as usize] = i as i32;
                }
            } else {
                high.entry(c).or_insert(i as i32);
            }
        }
        Self { low, high }
    }

    fn get(&self, c: char) -> i32 {
        let cp = c as u32;
        if cp < 256 {
            self.low[cp as usize]
        } else {
            self.high.get(&c).copied().unwrap_or(-1)
        }
    }
}

/// CLI-CPU-SMALL: the lookup answers what the linear search over the valid chars did, for every character (a list with repeats and characters above 255 too).
#[cfg(test)]
mod glyph_index_tests {
    use super::GlyphIndex;

    #[test]
    fn the_lookup_equals_the_linear_search_for_every_character() {
        let lists: Vec<Vec<char>> = vec![
            Vec::new(),
            "ABC abc\u{c7}\u{fc}\u{e9}\u{2302}\u{3b1}\u{3b2}ab\u{3b1}~".chars().collect(),
            (0u32..0x500).filter_map(char::from_u32).chain("hello world".chars()).collect(),
        ];
        for chars in lists {
            let idx = GlyphIndex::new(&chars);
            for cp in 0u32..0x3000 {
                let Some(c) = char::from_u32(cp) else { continue };
                let linear = chars.iter().position(|&v| v == c).map_or(-1, |p| p as i32);
                assert_eq!(idx.get(c), linear, "U+{cp:04X}");
            }
            assert_eq!(idx.get('\u{1F600}'), -1);
        }
    }
}

#[cfg(test)]
mod split_tests {
    use super::split_text;

    /// Glyphs 6 wide, the space 4 (the font's: `a` is 6, the space 4).
    fn w(c: char) -> i32 {
        if c == ' ' {
            4
        } else {
            6
        }
    }

    #[test]
    fn a_short_text_is_one_line() {
        assert_eq!(split_text("hello", 100, w), vec!["hello"]);
        assert_eq!(split_text("", 100, w), vec![""]);
    }

    #[test]
    fn wraps_at_the_last_space_and_drops_it() {
        // "aaa bbb ccc": 6+6+6+4 = 22, +6*3 = 40, ... width 40 fits "aaa bbb" (18 + 4 + 18 = 40)
        assert_eq!(split_text("aaa bbb ccc", 40, w), vec!["aaa bbb", "ccc"]);
    }

    #[test]
    fn a_word_longer_than_the_line_is_cut() {
        assert_eq!(split_text("abcdefghij", 24, w), vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn the_colour_carries_over_the_break() {
        assert_eq!(split_text("\u{a7}aaaa bbb ccc", 40, w), vec!["\u{a7}aaaa bbb", "\u{a7}accc"]);
    }

    #[test]
    fn styles_after_the_colour_are_carried_too() {
        let lines = split_text("\u{a7}c\u{a7}laaa bbb ccc", 47, w);
        assert_eq!(lines[0], "\u{a7}c\u{a7}laaa bbb");
        assert!(lines[1].starts_with("\u{a7}c\u{a7}l"), "{lines:?}");
    }

    #[test]
    fn a_newline_breaks_and_trailing_empty_lines_are_dropped() {
        assert_eq!(split_text("a\nb", 100, w), vec!["a", "b"]);
        assert_eq!(split_text("a\n", 100, w), vec!["a"]);
    }
}

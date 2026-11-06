//! The NBT of the art items (the plan's section 2 and 8): a stack's tag holds one compound `CustomArt`.
//!
//! - Custom Painting: `Hash` (string, the sha256 of the stored PNG, 64 lowercase hex digits), `W`, `H` (ints, blocks), `Title`, `Author`, `Clear` (int 1 for a transparent
//!   painting, absent otherwise).
//! - Custom Disc: `Hash` (the Ogg), `Title`, `Author`, `Seconds` (int), `Signal` (int, 1..=15, the jukebox's comparator output), and its look
//!   (DISC-LOOK-VANILLA): `LookV` (int, [`LOOK_VERSION`]), `Pattern` (int, 0..[`DISC_PATTERNS`]: the label design of one of the twelve vanilla records, in
//!   [`DISC_PATTERN_NAMES`] order), `ColorA`, `ColorB` (ints, dye damage values 0..=15). A disc without them has the default look. A disc from before
//!   `LookV` (LATHE-COLORS: five invented patterns) keeps its colours and gets the default label ([`OLD_LOOK_PATTERN`]).
//!
//! Everything that came from a player is cleaned on the way in (`Title`, `Author`: no control or `§` characters, 32 characters at most), and a tag that
//! fails its checks reads as `None` (the item is then an empty canvas / silent disc), never as a panic.

use super::{size_allowed, DISC_SECONDS_MAX};
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound};
use mc_jvm::JString;

/// The key of the compound in the stack's tag.
pub const KEY: &str = "CustomArt";
/// The longest title or author, in characters.
pub const TEXT_MAX: usize = 32;
/// The comparator signal range and the default of a new disc.
pub const SIGNAL_MIN: i32 = 1;
pub const SIGNAL_MAX: i32 = 15;
pub const SIGNAL_DEFAULT: i32 = 1;

/// The disc patterns the Disc Lathe offers: the label designs of the twelve vanilla records (`client::disc_texture` takes them from the `record_<name>` textures).
pub const DISC_PATTERNS: u8 = 12;
/// The patterns' names: the vanilla records' texture names, in the order of the record ids (2256..=2267).
pub const DISC_PATTERN_NAMES: [&str; DISC_PATTERNS as usize] = ["13", "cat", "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11", "wait"];
/// The version of the look in the tag (`LookV`). Version 1 (no key) had five invented patterns; its pattern numbers mean nothing now.
pub const LOOK_VERSION: i32 = 2;
/// The label a disc of the old look version gets (record "13", the first design).
pub const OLD_LOOK_PATTERN: u8 = 0;
/// The dye colours of a disc, by dye damage value (`ItemDye.dyeColors`: 0 ink black .. 15 bone meal white), as 0xRRGGBB.
pub const DYE_RGB: [u32; 16] = [
    0x1e1b1b, 0xb3312c, 0x3b511a, 0x51301a, 0x253192, 0x7b2fbe, 0x287697, 0xababab, 0x434343, 0xd88198, 0x41cd34, 0xdecf2a, 0x6689d3, 0xc354cd, 0xeb8844, 0xf0f0f0,
];
/// The names of the sixteen dye colours.
pub const DYE_NAMES: [&str; 16] = [
    "Black", "Red", "Green", "Brown", "Blue", "Purple", "Cyan", "Light Gray", "Gray", "Pink", "Lime", "Yellow", "Light Blue", "Magenta", "Orange", "White",
];

/// How a Custom Disc looks: a pattern and two dye colours. Always in range (`new` and `from_ints` clamp; the default is the label pattern, light blue and white).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiscLook {
    pub pattern: u8,
    pub color_a: u8,
    pub color_b: u8,
}

impl Default for DiscLook {
    fn default() -> Self {
        Self { pattern: 0, color_a: 12, color_b: 15 }
    }
}

impl DiscLook {
    /// A look from raw numbers (from a packet or a tag): a pattern or colour out of range is clamped to the last valid one.
    pub fn new(pattern: i32, color_a: i32, color_b: i32) -> Self {
        Self { pattern: pattern.clamp(0, DISC_PATTERNS as i32 - 1) as u8, color_a: color_a.clamp(0, 15) as u8, color_b: color_b.clamp(0, 15) as u8 }
    }

    /// The same, clamped (for a look made of bytes).
    pub fn clamped(self) -> Self {
        Self::new(self.pattern as i32, self.color_a as i32, self.color_b as i32)
    }

    /// The 0xRRGGBB of colour A and B.
    pub fn rgb(self) -> (u32, u32) {
        (DYE_RGB[self.color_a.min(15) as usize], DYE_RGB[self.color_b.min(15) as usize])
    }
}

/// Whether `s` is a blob name: exactly 64 lowercase hex digits (the only thing ever taken from the network as a file name).
pub fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A title or author as stored: control characters and `§` removed, the ends trimmed, at most [`TEXT_MAX`] characters.
pub fn clean_text(s: &str) -> String {
    let kept: String = s.chars().filter(|c| !c.is_control() && *c != '\u{a7}').collect();
    kept.trim().chars().take(TEXT_MAX).collect::<String>().trim_end().to_string()
}

fn put_str(c: &mut NbtCompound, key: &str, v: &str) {
    c.put(key, Nbt::String(JString::from(v)));
}

fn text(c: &NbtCompound, key: &str) -> String {
    c.get_string(key).map(|s| clean_text(&s.to_string())).unwrap_or_default()
}

/// The `CustomArt` compound of a stack, if it has one.
fn compound_of(stack: &ItemStack) -> Option<&NbtCompound> {
    stack.nbt.as_ref()?.get_compound(KEY)
}

/// Puts `art` under [`KEY`] in the stack's tag (made if the stack had none).
fn store(stack: &mut ItemStack, art: NbtCompound) {
    let tag = stack.nbt.get_or_insert_with(NbtCompound::new);
    tag.put(KEY, Nbt::Compound(art));
}

/// What a Custom Painting item carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintingTag {
    pub hash: String,
    /// The size in blocks (one of [`super::SIZES`]).
    pub w: i32,
    pub h: i32,
    pub title: String,
    pub author: String,
    /// A transparent painting (EASEL-SHAPES): its PNG keeps an alpha channel (cut out at one bit), it hangs with no frame and no back, only the picture.
    pub clear: bool,
}

impl PaintingTag {
    /// The compound for the stack's tag.
    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = NbtCompound::new();
        put_str(&mut c, "Hash", &self.hash);
        c.put("W", Nbt::Int(self.w));
        c.put("H", Nbt::Int(self.h));
        put_str(&mut c, "Title", &self.title);
        put_str(&mut c, "Author", &self.author);
        if self.clear {
            // (only written when set: a painting without it is the opaque kind every older world has)
            c.put("Clear", Nbt::Int(1));
        }
        c
    }

    /// Reads and checks a compound: a valid hash and one of the allowed sizes, or `None`. Title and author are cleaned.
    pub fn from_nbt(c: &NbtCompound) -> Option<Self> {
        let hash = c.get_string("Hash")?.to_string();
        let (w, h) = (c.get_int("W")?, c.get_int("H")?);
        if !valid_hash(&hash) || !size_allowed(w, h) {
            return None;
        }
        Some(Self { hash, w, h, title: text(c, "Title"), author: text(c, "Author"), clear: c.get_int("Clear").is_some_and(|v| v != 0) })
    }

    /// The art of a Custom Painting stack (`None` for another item or a missing or bad tag).
    pub fn from_stack(stack: &ItemStack) -> Option<Self> {
        if stack.id != super::CUSTOM_PAINTING {
            return None;
        }
        Self::from_nbt(compound_of(stack)?)
    }

    /// A new Custom Painting stack of this art (title and author cleaned).
    pub fn to_stack(&self) -> ItemStack {
        let mut s = ItemStack::new(super::CUSTOM_PAINTING, 1, 0);
        let clean = Self { title: clean_text(&self.title), author: clean_text(&self.author), ..self.clone() };
        store(&mut s, clean.to_nbt());
        s
    }
}

/// What a Custom Disc item carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscTag {
    pub hash: String,
    pub title: String,
    pub author: String,
    /// The length in seconds, 1..=[`DISC_SECONDS_MAX`].
    pub seconds: i32,
    /// The jukebox's comparator signal, [`SIGNAL_MIN`]..=[`SIGNAL_MAX`].
    pub signal: i32,
    /// The pattern and colours of the item.
    pub look: DiscLook,
}

impl DiscTag {
    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = NbtCompound::new();
        put_str(&mut c, "Hash", &self.hash);
        put_str(&mut c, "Title", &self.title);
        put_str(&mut c, "Author", &self.author);
        c.put("Seconds", Nbt::Int(self.seconds));
        c.put("Signal", Nbt::Int(self.signal));
        let look = self.look.clamped();
        c.put("LookV", Nbt::Int(LOOK_VERSION));
        c.put("Pattern", Nbt::Int(look.pattern as i32));
        c.put("ColorA", Nbt::Int(look.color_a as i32));
        c.put("ColorB", Nbt::Int(look.color_b as i32));
        c
    }

    /// Reads and checks a compound: a valid hash and a length in range, or `None`. A missing signal is the default, one out of range is clamped.
    pub fn from_nbt(c: &NbtCompound) -> Option<Self> {
        let hash = c.get_string("Hash")?.to_string();
        let seconds = c.get_int("Seconds")?;
        if !valid_hash(&hash) || !(1..=DISC_SECONDS_MAX).contains(&seconds) {
            return None;
        }
        let signal = c.get_int("Signal").unwrap_or(SIGNAL_DEFAULT).clamp(SIGNAL_MIN, SIGNAL_MAX);
        let d = DiscLook::default();
        // (a disc of the first look version has no `LookV`: its pattern number is one of the five old ones, which are gone)
        let pattern = if c.get_int("LookV").is_some_and(|v| v >= LOOK_VERSION) { c.get_int("Pattern").unwrap_or(d.pattern as i32) } else { OLD_LOOK_PATTERN as i32 };
        let look = DiscLook::new(pattern, c.get_int("ColorA").unwrap_or(d.color_a as i32), c.get_int("ColorB").unwrap_or(d.color_b as i32));
        Some(Self { hash, title: text(c, "Title"), author: text(c, "Author"), seconds, signal, look })
    }

    pub fn from_stack(stack: &ItemStack) -> Option<Self> {
        if stack.id != super::CUSTOM_DISC {
            return None;
        }
        Self::from_nbt(compound_of(stack)?)
    }

    /// A new Custom Disc stack of this sound.
    pub fn to_stack(&self) -> ItemStack {
        let mut s = ItemStack::new(super::CUSTOM_DISC, 1, 0);
        let clean = Self { title: clean_text(&self.title), author: clean_text(&self.author), signal: self.signal.clamp(SIGNAL_MIN, SIGNAL_MAX), look: self.look.clamped(), ..self.clone() };
        store(&mut s, clean.to_nbt());
        s
    }
}

/// DISC-NAME: the item name a stack's art gives it: a Custom Disc with a title is named after the track. `None` for anything else (the item's own name).
pub fn item_name(stack: &ItemStack) -> Option<String> {
    let t = DiscTag::from_stack(stack)?;
    (!t.title.is_empty()).then_some(t.title)
}

/// The extra tooltip lines of an art stack, after its name: a painting shows its title, author and size, a disc its author and length (its title is its name).
pub fn tooltip_lines(stack: &ItemStack) -> Vec<String> {
    fn add(out: &mut Vec<String>, title: &str, author: &str) {
        if !title.is_empty() {
            out.push(title.to_string());
        }
        if !author.is_empty() {
            out.push(format!("by {author}"));
        }
    }
    let mut out = Vec::new();
    match stack.id {
        super::CUSTOM_PAINTING => {
            if let Some(t) = PaintingTag::from_stack(stack) {
                add(&mut out, &t.title, &t.author);
                out.push(format!("{} x {}", t.w, t.h));
            }
        }
        super::CUSTOM_DISC => {
            if let Some(t) = DiscTag::from_stack(stack) {
                // (the title is the item's name, see `item_name`; an untitled disc keeps "Custom Disc")
                add(&mut out, "", &t.author);
                out.push(format!("{}:{:02}", t.seconds / 60, t.seconds % 60));
            }
        }
        _ => {}
    }
    out
}

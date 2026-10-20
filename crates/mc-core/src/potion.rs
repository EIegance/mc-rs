//! `PotionHelper` and the effect tables of `PotionItem` (the 1.6.4 damage-value bit system), bug-for-bug: the recipe
//! strings of `DURATION_RECIPES` / `AMPLIFIER_RECIPES` and their evaluator (`parseRecipe`), `getStatusEffects`,
//! `applyIngredient` and the potion ingredients of `Item`.

/// A `StatusEffectInstance` as `getStatusEffects` builds it (`splash` is `StatusEffectInstance.splash`; `ambient` is
/// never set there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PotionEffect {
    pub id: i32,
    pub duration: i32,
    pub amplifier: i32,
    pub splash: bool,
}

pub const SUGAR: &str = "-0+1-2-3&4-4+13";
pub const GHAST_TEAR: &str = "+0-1-2-3&4-4+13";
pub const SPIDER_EYE: &str = "-0-1+2-3&4-4+13";
pub const FERMENTED_SPIDER_EYE: &str = "-0+3-4+13";
pub const GLISTERING_MELON: &str = "+0-1+2-3&4-4+13";
pub const BLAZE_POWDER: &str = "+0-1-2+3&4-4+13";
pub const MAGMA_CREAM: &str = "+0+1-2-3&4-4+13";
pub const REDSTONE: &str = "-5+6-7";
pub const GLOWSTONE: &str = "+5-6-7";
pub const GUNPOWDER: &str = "+14&13-13";
pub const GOLDEN_CARROT: &str = "-0+1+2-3+13&4-4";

/// `Item.asPotionIngredient()` of an item id (`setPotionIngredient`): None for the items that are no ingredient.
pub fn ingredient_of(item: i32) -> Option<&'static str> {
    Some(match item {
        289 => GUNPOWDER,
        331 => REDSTONE,
        348 => GLOWSTONE,
        353 => SUGAR,
        370 => GHAST_TEAR,
        372 => "+4",
        375 => SPIDER_EYE,
        376 => FERMENTED_SPIDER_EYE,
        377 => BLAZE_POWDER,
        378 => MAGMA_CREAM,
        382 => GLISTERING_MELON,
        396 => GOLDEN_CARROT,
        _ => return None,
    })
}

/// `Item.isPotionIngredient()`.
pub fn is_potion_ingredient(item: i32) -> bool {
    ingredient_of(item).is_some()
}

/// `PotionItem.isSplashPotion(metadata)`.
pub fn is_splash(meta: i32) -> bool {
    meta & 16384 != 0
}

/// `StatusEffect.BY_ID[id].isInstant()` (instant health, instant damage, saturation).
pub fn is_instant(id: i32) -> bool {
    matches!(id, 6 | 7 | 23)
}

/// `StatusEffect.getDurationMultiplier()` of the effects with a duration recipe (harmful effects 0.5, then the
/// overrides).
fn duration_multiplier(id: i32) -> f64 {
    match id {
        // haste 1.5 (no recipe), nausea / blindness / regeneration / poison / wither 0.25
        10 | 19 => 0.25,
        // slowness, weakness, mining fatigue, ... harmful 0.5
        2 | 18 => 0.5,
        _ => 1.0,
    }
}

/// `StatusEffect.BY_ID` in id order that have a `DURATION_RECIPES` entry, with the recipe and the amplifier recipe.
const RECIPES: [(i32, &str, Option<&str>); 11] = [
    (1, "!0 & 1 & !2 & !3 & 1+6", Some("5")),
    (2, "!0 & 1 & !2 & 3 & 3+6", None),
    (5, "0 & !1 & !2 & 3 & 3+6", Some("5")),
    (6, "0 & !1 & 2 & !3", Some("5")),
    (7, "!0 & !1 & 2 & 3", Some("5")),
    (10, "0 & !1 & !2 & !3 & 0+6", Some("5")),
    (12, "0 & 1 & !2 & !3 & 0+6", None),
    (14, "!0 & 1 & 2 & 3 & 2+6", None),
    (16, "!0 & 1 & 2 & !3 & 2+6", None),
    (18, "!0 & !1 & !2 & 3 & 3+6", None),
    (19, "!0 & !1 & 2 & !3 & 2+6", Some("5")),
];

/// `Math.round(double)` cast to int (`floor(a + 0.5)`, 0.49999999999999994 rounds to 0).
fn round_int(a: f64) -> i32 {
    if a == 0.49999999999999994 { 0 } else { (a + 0.5).floor() as i64 as i32 }
}

fn is_flag_enabled(metadata: i32, flag: i32) -> bool {
    metadata & (1i32.wrapping_shl(flag as u32)) != 0
}

fn get_flag(metadata: i32, flag: i32) -> i32 {
    is_flag_enabled(metadata, flag) as i32
}

fn get_flag_inverse(metadata: i32, flag: i32) -> i32 {
    !is_flag_enabled(metadata, flag) as i32
}

fn count_set_flags(mut metadata: i32) -> i32 {
    let mut n = 0;
    while metadata > 0 {
        metadata &= metadata - 1;
        n += 1;
    }
    n
}

/// One term of a recipe being read (`parseRecipe`'s locals `var6` .. `var13`).
struct Term {
    invert: bool,
    negate: bool,
    /// A `*` was seen: the next digit is the multiplier.
    star: bool,
    multiply: bool,
    has_operand: bool,
    operator: i32,
    operand: i32,
    multiplier: i32,
}

impl Term {
    fn new() -> Self {
        Self { invert: false, negate: false, star: false, multiply: false, has_operand: false, operator: -1, operand: 0, multiplier: 0 }
    }

    /// `evaluateMetadata(invert, multiply, negate, operator, operand, multiplier, metadata)`.
    fn eval(&self, metadata: i32) -> i32 {
        let mut v;
        if self.invert {
            v = get_flag_inverse(metadata, self.operand);
        } else if self.operator != -1 {
            let set = count_set_flags(metadata);
            // (= 0, > 1, < 2)
            v = match self.operator {
                0 => set == self.operand,
                1 => set > self.operand,
                2 => set < self.operand,
                _ => false,
            } as i32;
        } else {
            v = get_flag(metadata, self.operand);
        }
        if self.multiply {
            v = v.wrapping_mul(self.multiplier);
        }
        if self.negate {
            v = v.wrapping_mul(-1);
        }
        v
    }
}

/// `String.indexOf(ch, from)` (-1 when absent).
fn index_of(s: &[u8], ch: u8, from: i32) -> i32 {
    let from = from.max(0) as usize;
    if from >= s.len() {
        return -1;
    }
    s[from..].iter().position(|&c| c == ch).map_or(-1, |p| (p + from) as i32)
}

/// `PotionHelper.parseRecipe(recipe, from, to, metadata)`.
fn parse_recipe(recipe: &[u8], from: i32, to: i32, metadata: i32) -> i32 {
    if from < recipe.len() as i32 && to >= 0 && from < to {
        let var4 = index_of(recipe, b'|', from);
        if var4 >= 0 && var4 < to {
            let a = parse_recipe(recipe, from, var4 - 1, metadata);
            if a > 0 {
                return a;
            }
            let b = parse_recipe(recipe, var4 + 1, to, metadata);
            if b > 0 { b } else { 0 }
        } else {
            let var5 = index_of(recipe, b'&', from);
            if var5 >= 0 && var5 < to {
                let a = parse_recipe(recipe, from, var5 - 1, metadata);
                if a <= 0 {
                    0
                } else {
                    let b = parse_recipe(recipe, var5 + 1, to, metadata);
                    if b <= 0 {
                        0
                    } else if a > b {
                        a
                    } else {
                        b
                    }
                }
            } else {
                let mut term = Term::new();
                let mut total = 0i32; // var14
                for i in from..to {
                    let c = recipe[i as usize];
                    if c.is_ascii_digit() {
                        if term.star {
                            term.multiplier = (c - b'0') as i32;
                            term.multiply = true;
                        } else {
                            term.operand = term.operand.wrapping_mul(10).wrapping_add((c - b'0') as i32);
                            term.has_operand = true;
                        }
                    } else if c == b'*' {
                        term.star = true;
                    } else if c == b'!' {
                        if term.has_operand {
                            total = total.wrapping_add(term.eval(metadata));
                            term = Term::new();
                        }
                        term.invert = true;
                    } else if c == b'-' {
                        if term.has_operand {
                            total = total.wrapping_add(term.eval(metadata));
                            term = Term::new();
                        }
                        term.negate = true;
                    } else if c != b'=' && c != b'<' && c != b'>' {
                        if c == b'+' && term.has_operand {
                            total = total.wrapping_add(term.eval(metadata));
                            term = Term::new();
                        }
                    } else {
                        if term.has_operand {
                            total = total.wrapping_add(term.eval(metadata));
                            term = Term::new();
                        }
                        if c == b'=' {
                            term.operator = 0;
                        } else if c == b'<' {
                            term.operator = 2;
                        } else if c == b'>' {
                            term.operator = 1;
                        }
                    }
                }
                if term.has_operand {
                    total = total.wrapping_add(term.eval(metadata));
                }
                total
            }
        }
    } else {
        0
    }
}

/// `PotionHelper.getStatusEffects(metadata, false)`: the effects of a potion's damage value in `StatusEffect.BY_ID`
/// order; None when there are none (`PotionItem` caches the list per metadata, so two lists of one metadata are the same
/// object: the callers compare metadata where Java compares references).
pub fn status_effects(metadata: i32) -> Option<Vec<PotionEffect>> {
    let mut out: Option<Vec<PotionEffect>> = None;
    for (id, dur, amp) in RECIPES {
        let r = dur.as_bytes();
        let mut d = parse_recipe(r, 0, r.len() as i32, metadata);
        if d > 0 {
            let mut a = 0;
            if let Some(ar) = amp {
                let ab = ar.as_bytes();
                a = parse_recipe(ab, 0, ab.len() as i32, metadata);
                if a < 0 {
                    a = 0;
                }
            }
            if is_instant(id) {
                d = 1;
            } else {
                d = 1200i32.wrapping_mul(d.wrapping_mul(3).wrapping_add((d - 1).wrapping_mul(2)));
                d = d.wrapping_shr(a as u32);
                d = round_int(d as f64 * duration_multiplier(id));
                if metadata & 16384 != 0 {
                    d = round_int(d as f64 * 0.75 + 0.5);
                }
            }
            out.get_or_insert_with(Vec::new).push(PotionEffect { id, duration: d, amplifier: a, splash: metadata & 16384 != 0 });
        }
    }
    out
}

/// `PotionHelper.modifyMetadata`.
fn modify_metadata(mut metadata: i32, flag: i32, disable: bool, toggle: bool, require: bool) -> i32 {
    let bit = 1i32.wrapping_shl(flag as u32);
    if require {
        if !is_flag_enabled(metadata, flag) {
            return 0;
        }
    } else if disable {
        metadata &= !bit;
    } else if toggle {
        if metadata & bit == 0 {
            metadata |= bit;
        } else {
            metadata &= !bit;
        }
    } else {
        metadata |= bit;
    }
    metadata
}

/// `PotionHelper.applyIngredient(metadata, ingredient)`.
pub fn apply_ingredient(mut metadata: i32, ingredient: &str) -> i32 {
    #[derive(Default)]
    struct Op {
        toggle: bool,
        disable: bool,
        require: bool,
        has_operand: bool,
        operand: i32,
    }
    let mut op = Op::default();
    for &c in ingredient.as_bytes() {
        if c.is_ascii_digit() {
            op.operand = op.operand.wrapping_mul(10).wrapping_add((c - b'0') as i32);
            op.has_operand = true;
        } else if matches!(c, b'!' | b'-' | b'+' | b'&') {
            if op.has_operand {
                metadata = modify_metadata(metadata, op.operand, op.disable, op.toggle, op.require);
                op = Op::default();
            }
            match c {
                b'!' => op.toggle = true,
                b'-' => op.disable = true,
                b'&' => op.require = true,
                _ => {}
            }
        }
    }
    if op.has_operand {
        metadata = modify_metadata(metadata, op.operand, op.disable, op.toggle, op.require);
    }
    metadata & 32767
}

/// `PotionHelper.getColor(metadata, false)`: the mixed colour of the potion's effects (a float sum over the effects, an
/// effect counted once per amplifier level), 3694022 when it has none.
pub fn color(metadata: i32) -> i32 {
    let Some(effects) = status_effects(metadata).filter(|e| !e.is_empty()) else { return 3694022 };
    let (mut r, mut g, mut b, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for e in &effects {
        let c = potion_color_of(e.id);
        for _ in 0..=e.amplifier {
            r += ((c >> 16) & 0xFF) as f32 / 255.0f32;
            g += ((c >> 8) & 0xFF) as f32 / 255.0f32;
            b += (c & 0xFF) as f32 / 255.0f32;
            n += 1.0f32;
        }
    }
    r = r / n * 255.0f32;
    g = g / n * 255.0f32;
    b = b / n * 255.0f32;
    (r as i32) << 16 | (g as i32) << 8 | (b as i32)
}

/// `PotionHelper.getColor(effects)`'s per-effect colour: `StatusEffect.getPotionColor()` of every registered effect (a missing
/// `StatusEffect.BY_ID` entry is a `NullPointerException` in Java).
pub fn potion_color_of(id: i32) -> i32 {
    match id {
        1 => 8171462,
        2 => 5926017,
        3 => 14270531,
        4 => 4866583,
        5 => 9643043,
        6 => 16262179,
        7 => 4393481,
        8 => 7889559,
        9 => 5578058,
        10 => 13458603,
        11 => 10044730,
        12 => 14981690,
        13 => 3035801,
        14 => 8356754,
        15 => 2039587,
        16 => 2039713,
        17 => 5797459,
        18 => 4738376,
        19 => 5149489,
        20 => 3484199,
        21 => 16284963,
        22 => 2445989,
        23 => 16262179,
        _ => panic!("NullPointerException: StatusEffect.BY_ID[{id}] (the status effect does not exist)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_known_potions() {
        // water + nether wart = awkward (16)
        assert_eq!(apply_ingredient(0, "+4"), 16);
        // awkward + sugar = swiftness (bit 1 set, bit 4 cleared; the bottle's flag 13 stays: 8192 | 2)
        assert_eq!(apply_ingredient(16, SUGAR), 8194 & !8192 | 8192);
        let e = status_effects(8194).expect("swiftness");
        assert_eq!(e, vec![PotionEffect { id: 1, duration: 3600, amplifier: 0, splash: false }]);
        // regeneration 45 s
        let e = status_effects(8193).expect("regeneration");
        assert_eq!(e[0].id, 10);
        assert_eq!(e[0].duration, 900);
        // healing: instant
        let e = status_effects(8197).expect("healing");
        assert_eq!(e[0].duration, 1);
        // splash swiftness
        let e = status_effects(16386).expect("splash swiftness");
        assert_eq!(e[0].duration, 2701);
        assert!(e[0].splash);
        // water has no effects
        assert!(status_effects(0).is_none());
    }
}

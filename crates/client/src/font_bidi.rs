//! `TextRenderer.bidirectionalShaping(text)` (GUI-AUDIT): the reordering vanilla applies to the text of a right-to-left language (and to
//! the names in the Language screen) before it is drawn: `java.text.Bidi` with `DIRECTION_DEFAULT_LEFT_TO_RIGHT` splits the text into
//! runs of one embedding level, `Bidi.reorderVisually` puts the runs in visual order, and a run of an odd level is reversed
//! character by character with `(` and `)` swapped.
//!
//! The levels come from a compact Unicode Bidirectional Algorithm (the rules of JDK 8's `Bidi`, UBA 6.2: no isolates, no brackets pairs):
//! the paragraph level is that of the first strong character, weak types W1-W7, neutrals N1-N2, implicit levels I1-I2, line end L1. Explicit
//! embeddings and overrides (LRE, RLE, ...) are not ported: they count as boundary neutrals. The class of a character comes from the blocks
//! of the right-to-left scripts and the ASCII / Latin-1 tables, anything else that is a letter is left-to-right: enough for every string of
//! the game's language files.

/// The directional classes the algorithm needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    L,
    R,
    AL,
    EN,
    ES,
    ET,
    AN,
    CS,
    Nsm,
    BN,
    B,
    S,
    WS,
    ON,
}

fn class_of(c: char) -> Class {
    let u = c as u32;
    match u {
        0x09 | 0x0B | 0x1F => Class::S,
        0x0A | 0x0D | 0x1C..=0x1E | 0x85 | 0x2029 => Class::B,
        0x0C | 0x20 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x202F | 0x205F | 0x3000 => Class::WS,
        0x00..=0x08 | 0x0E..=0x1B | 0x7F..=0x84 | 0x86..=0x9F | 0xAD | 0x200B..=0x200D | 0x2060..=0x2064 | 0xFEFF => Class::BN,
        0x30..=0x39 | 0xB2 | 0xB3 | 0xB9 | 0x6F0..=0x6F9 | 0x2070 | 0x2074..=0x2079 | 0x2080..=0x2089 => Class::EN,
        0x2B | 0x2D | 0x207A | 0x207B | 0x208A | 0x208B | 0x2212 => Class::ES,
        0x23..=0x25 | 0xA2..=0xA5 | 0xB0 | 0xB1 | 0x20A0..=0x20CF | 0x2030..=0x2034 | 0x66A => Class::ET,
        0x2C | 0x2E | 0x2F | 0x3A | 0xA0 | 0x60C => Class::CS,
        0x660..=0x669 | 0x66B | 0x66C | 0x600..=0x605 | 0x6DD => Class::AN,
        0x200E => Class::L,
        0x200F => Class::R,
        0x61C => Class::AL,
        // combining marks
        0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x5BF | 0x5C1 | 0x5C2 | 0x5C4 | 0x5C5 | 0x5C7 | 0x610..=0x61A | 0x64B..=0x65F | 0x670
        | 0x6D6..=0x6DC | 0x6DF..=0x6E4 | 0x6E7 | 0x6E8 | 0x6EA..=0x6ED | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE2F => Class::Nsm,
        // right-to-left scripts: Hebrew, NKo and Samaritan / Mandaic, the presentation forms of Hebrew
        0x5BE | 0x5C0 | 0x5C3 | 0x5C6 | 0x5D0..=0x5FF | 0x7C0..=0x85F | 0xFB1D..=0xFB4F | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF => Class::R,
        // Arabic and its supplements, the presentation forms
        0x606..=0x6FF | 0x700..=0x7BF | 0x860..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Class::AL,
        _ => {
            if c.is_alphabetic() {
                Class::L
            } else {
                Class::ON
            }
        }
    }
}

/// `Bidi.requiresBidi(text, 0, length)`: a right-to-left character (or an Arabic number or a right-to-left embedding) is in the text.
pub fn requires_bidi(text: &[char]) -> bool {
    text.iter().any(|&c| {
        matches!(class_of(c), Class::R | Class::AL | Class::AN) || matches!(c as u32, 0x202B | 0x202E)
    })
}

/// The embedding level of every character (UBA 6.2 without explicit embeddings), for the default paragraph direction left-to-right.
fn levels(text: &[char]) -> Vec<u8> {
    let n = text.len();
    let t: Vec<Class> = text.iter().map(|&c| class_of(c)).collect();
    // P2 / P3: the paragraph level is the first strong character's (left-to-right when there is none)
    let para: u8 = t
        .iter()
        .find_map(|c| match c {
            Class::L => Some(0),
            Class::R | Class::AL => Some(1),
            _ => None,
        })
        .unwrap_or(0);
    let sor = if para == 0 { Class::L } else { Class::R };
    // X9: boundary neutrals take no part: they are dropped from the rules and get their neighbour's level at the end
    let kept: Vec<usize> = (0..n).filter(|&i| t[i] != Class::BN).collect();
    let mut ty: Vec<Class> = kept.iter().map(|&i| t[i]).collect();
    let m = ty.len();
    // W1
    let mut prev = sor;
    for c in ty.iter_mut() {
        if *c == Class::Nsm {
            *c = prev;
        }
        prev = *c;
    }
    // W2: EN after an AL is an Arabic number
    let mut strong = sor;
    for c in ty.iter_mut() {
        match *c {
            Class::L | Class::R | Class::AL => strong = *c,
            Class::EN if strong == Class::AL => *c = Class::AN,
            _ => {}
        }
    }
    // W3
    for c in ty.iter_mut() {
        if *c == Class::AL {
            *c = Class::R;
        }
    }
    // W4: a single separator between two numbers of one kind
    for i in 1..m.saturating_sub(1) {
        match (ty[i - 1], ty[i], ty[i + 1]) {
            (Class::EN, Class::ES | Class::CS, Class::EN) => ty[i] = Class::EN,
            (Class::AN, Class::CS, Class::AN) => ty[i] = Class::AN,
            _ => {}
        }
    }
    // W5: terminators next to a European number
    let mut i = 0;
    while i < m {
        if ty[i] == Class::ET {
            let start = i;
            while i < m && ty[i] == Class::ET {
                i += 1;
            }
            let before = start > 0 && ty[start - 1] == Class::EN;
            let after = i < m && ty[i] == Class::EN;
            if before || after {
                for c in ty.iter_mut().take(i).skip(start) {
                    *c = Class::EN;
                }
            }
        } else {
            i += 1;
        }
    }
    // W6
    for c in ty.iter_mut() {
        if matches!(*c, Class::ES | Class::ET | Class::CS) {
            *c = Class::ON;
        }
    }
    // W7: EN after a left-to-right strong character is left-to-right
    let mut strong = sor;
    for c in ty.iter_mut() {
        match *c {
            Class::L | Class::R => strong = *c,
            Class::EN if strong == Class::L => *c = Class::L,
            _ => {}
        }
    }
    // N1 / N2: neutrals take the direction of the strong characters around them when both agree (numbers count as right-to-left), else
    // the embedding direction
    let is_ni = |c: Class| matches!(c, Class::B | Class::S | Class::WS | Class::ON);
    let dir = |c: Class| match c {
        Class::L => Some(Class::L),
        Class::R | Class::EN | Class::AN => Some(Class::R),
        _ => None,
    };
    let embedding = sor;
    let mut i = 0;
    while i < m {
        if is_ni(ty[i]) {
            let start = i;
            while i < m && is_ni(ty[i]) {
                i += 1;
            }
            let before = if start == 0 { Some(sor) } else { dir(ty[start - 1]) };
            let after = if i == m { Some(sor) } else { dir(ty[i]) };
            let resolved = match (before, after) {
                (Some(a), Some(b)) if a == b => a,
                _ => embedding,
            };
            for c in ty.iter_mut().take(i).skip(start) {
                *c = resolved;
            }
        } else {
            i += 1;
        }
    }
    // I1 / I2
    let mut lv: Vec<u8> = ty
        .iter()
        .map(|&c| match (para.is_multiple_of(2), c) {
            (true, Class::R) => para + 1,
            (true, Class::AN | Class::EN) => para + 2,
            (false, Class::L | Class::EN | Class::AN) => para + 1,
            _ => para,
        })
        .collect();
    // L1: separators, and the whitespace before them or at the end of the line, return to the paragraph level
    let original: Vec<Class> = kept.iter().map(|&i| t[i]).collect();
    let mut i = m;
    let mut trailing = true;
    while i > 0 {
        i -= 1;
        match original[i] {
            Class::S | Class::B => {
                lv[i] = para;
                trailing = true;
            }
            Class::WS if trailing => lv[i] = para,
            _ => trailing = false,
        }
    }
    // X9 again: the dropped characters take the level of the one before them (the first, of the one after)
    let mut out = vec![para; n];
    let mut last = para;
    let mut k = 0;
    for (i, slot) in out.iter_mut().enumerate() {
        if k < kept.len() && kept[k] == i {
            last = lv[k];
            k += 1;
        }
        *slot = last;
    }
    if let Some(&first) = kept.first() {
        let lead = lv[0];
        for slot in out.iter_mut().take(first) {
            *slot = lead;
        }
    }
    out
}

/// The runs of `Bidi`: (start, limit, level), maximal stretches of one level.
fn runs(levels: &[u8]) -> Vec<(usize, usize, u8)> {
    let mut out: Vec<(usize, usize, u8)> = Vec::new();
    for (i, &l) in levels.iter().enumerate() {
        match out.last_mut() {
            Some(r) if r.2 == l => r.1 = i + 1,
            _ => out.push((i, i + 1, l)),
        }
    }
    out
}

/// `Bidi.reorderVisually(levels, 0, objects, 0, count)` (UAX #9 L2): the objects' visual order as indices of the logical ones.
fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..levels.len()).collect();
    let Some(&max) = levels.iter().max() else { return idx };
    let Some(min_odd) = levels.iter().copied().filter(|l| l % 2 == 1).min() else { return idx };
    for level in (min_odd..=max).rev() {
        let mut i = 0;
        while i < idx.len() {
            if levels[idx[i]] >= level {
                let start = i;
                while i < idx.len() && levels[idx[i]] >= level {
                    i += 1;
                }
                idx[start..i].reverse();
            } else {
                i += 1;
            }
        }
    }
    idx
}

/// `TextRenderer.bidirectionalShaping(text)`.
pub fn shape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if !requires_bidi(&chars) {
        return text.to_string();
    }
    let lv = levels(&chars);
    let rs = runs(&lv);
    let run_levels: Vec<u8> = rs.iter().map(|r| r.2).collect();
    let run_texts: Vec<String> = rs.iter().map(|&(s, e, _)| chars[s..e].iter().collect()).collect();
    let order = visual_order(&run_levels);
    let mut out = String::with_capacity(text.len());
    for &j in &order {
        let s = &run_texts[j];
        // (`var14 = var3[var13]`, then the level of the FIRST run with the same text: a repeated text takes that run's level)
        let level = run_texts.iter().position(|r| r == s).map_or(run_levels[j], |p| run_levels[p]);
        if level & 1 == 0 {
            out.push_str(s);
        } else {
            for c in s.chars().rev() {
                out.push(match c {
                    '(' => ')',
                    ')' => '(',
                    c => c,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_to_right_text_is_untouched() {
        assert_eq!(shape("English (US)"), "English (US)");
        assert!(!requires_bidi(&"abc 123".chars().collect::<Vec<_>>()));
    }

    /// An Arabic title with a region in parentheses: the paragraph is right-to-left, one run of level 1, drawn reversed with the
    /// parentheses mirrored.
    #[test]
    fn an_arabic_entry_is_reversed_with_the_parentheses_swapped() {
        let s = "\u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629} (\u{627}\u{644}\u{645}\u{645}\u{644}\u{643}\u{629})";
        let shaped = shape(s);
        let want: String = s.chars().rev().map(|c| match c { '(' => ')', ')' => '(', c => c }).collect();
        assert_eq!(shaped, want);
    }

    /// Latin text followed by Hebrew: the paragraph is left-to-right (the first strong is Latin), only the Hebrew run is reversed.
    #[test]
    fn a_hebrew_run_inside_latin_text_is_reversed_alone() {
        assert_eq!(shape("ab \u{5d0}\u{5d1}\u{5d2} cd"), "ab \u{5d2}\u{5d1}\u{5d0} cd");
    }

    /// Hebrew first: a right-to-left paragraph, the Latin word stays readable, the runs are in visual order (right to left).
    #[test]
    fn a_latin_word_in_hebrew_keeps_its_letters_and_changes_places() {
        // logical: HEB SP abc SP HEB2 -> visual: HEB2(reversed) SP abc SP HEB(reversed)
        let shaped = shape("\u{5d0}\u{5d1} abc \u{5d2}\u{5d3}");
        assert_eq!(shaped, "\u{5d3}\u{5d2} abc \u{5d1}\u{5d0}");
    }

    #[test]
    fn numbers_in_right_to_left_text_keep_their_order() {
        // 12 stays "12" (level 2), the Arabic words around it swap sides
        let shaped = shape("\u{627}\u{628} 12 \u{62c}\u{62f}");
        assert_eq!(shaped, "\u{62f}\u{62c} 12 \u{628}\u{627}");
    }

    #[test]
    fn visual_order_reverses_from_the_highest_level_down() {
        assert_eq!(visual_order(&[0, 1, 1, 0]), vec![0, 2, 1, 3]);
        assert_eq!(visual_order(&[1, 2, 2, 1]), vec![3, 1, 2, 0]);
        assert_eq!(visual_order(&[0, 0]), vec![0, 1]);
    }
}

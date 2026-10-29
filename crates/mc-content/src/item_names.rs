//! The names loot tables use for 1.6.4 items and blocks: snake_case, optionally with the `minecraft:` prefix (`iron_ingot`, `minecraft:cocoa_beans`).
//! A name stands for an id and a metadata (`cocoa_beans` is dye 351 with metadata 3). Anything without a name can be written `item_<id>` or
//! `item_<id>_<metadata>`, so every id round-trips.

pub use crate::item_names_table::ITEM_NAMES;

/// The highest id of 1.6.4 (the last music disc).
pub const MAX_ID: i32 = 2267;

/// A name's `(id, metadata)`: the prefix is optional; `item_<id>` / `item_<id>_<metadata>` always work for ids 1 to [`MAX_ID`].
pub fn by_name(name: &str) -> Option<(i32, i32)> {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Ok(k) = ITEM_NAMES.binary_search_by(|e| e.0.cmp(n)) {
        return Some((ITEM_NAMES[k].1, ITEM_NAMES[k].2));
    }
    let rest = n.strip_prefix("item_")?;
    let (id, meta) = match rest.split_once('_') {
        Some((a, b)) => (a.parse::<i32>().ok()?, b.parse::<i32>().ok()?),
        None => (rest.parse::<i32>().ok()?, 0),
    };
    ((1..=MAX_ID).contains(&id) && (0..=32767).contains(&meta)).then_some((id, meta))
}

/// The name of `(id, metadata)` when it has one of its own.
pub fn name_of(id: i32, meta: i32) -> Option<&'static str> {
    ITEM_NAMES.iter().find(|e| e.1 == id && e.2 == meta).map(|e| e.0)
}

/// The canonical text for `(id, metadata)`: its name, else the name of metadata 0 (the caller then keeps the metadata apart), else `item_<id>`.
pub fn name_or_fallback(id: i32, meta: i32) -> String {
    match name_of(id, meta) {
        Some(n) => n.to_string(),
        None if meta == 0 => format!("item_{id}"),
        None => format!("item_{id}_{meta}"),
    }
}

/// A readable label: `iron_ingot` -> `Iron Ingot`.
pub fn label(name: &str) -> String {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    let mut out = String::new();
    let mut up = true;
    for c in n.chars() {
        if c == '_' {
            out.push(' ');
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resolve_both_ways() {
        assert_eq!(by_name("iron_ingot"), Some((265, 0)));
        assert_eq!(by_name("minecraft:iron_ingot"), Some((265, 0)));
        assert_eq!(by_name("cocoa_beans"), Some((351, 3)));
        assert_eq!(name_of(351, 3), Some("cocoa_beans"));
        assert_eq!(by_name("item_373_16"), Some((373, 16)));
        assert_eq!(by_name("item_9999"), None);
        assert_eq!(by_name("no_such_thing"), None);
        assert_eq!(name_or_fallback(373, 16), "item_373_16");
        assert_eq!(label("minecraft:iron_ingot"), "Iron Ingot");
    }

    #[test]
    fn the_table_is_sorted_and_unique() {
        for w in ITEM_NAMES.windows(2) {
            assert!(w[0].0 < w[1].0, "{} before {}", w[0].0, w[1].0);
        }
    }
}

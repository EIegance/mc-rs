//! Inventory and chest sorting, the client side (EXT-SORT-3; **not vanilla**, an extension; design `docs/extensions/inventory-sorting-design.md`).
//!
//! A sort is a list of ordinary window clicks planned by `mc_core::inv_sort::plan` and sent one packet 102 each, the way a hand click
//! goes out (`SandboxPlayer::click_open_menu` / `click_player_menu`: the local prediction, the window's counter, the packet). The
//! [`Sorter`] (in `executor.rs`) runs the list: it bounds how many clicks are in flight, follows the server's confirmations (106), and
//! plans again when the server refuses a click or changes the window itself (103 / 104). [`trigger`] decides what a key press sorts and
//! into which layout. It works on any server: only the clicks of a vanilla client are sent.
//!
//! **Off by default** (user, 2026-10-25): the master toggle `inv_sort` ("Inventory Sorting", Quality of Life) must be on. While it is off
//! the sort key does nothing, its row is not in Controls, the executor never runs and every packet, pixel and file is vanilla's.
//!
//! Options (the registry rows): `inv_sort=on|off` (default off), `inv_sort_chest=rows|columns|groups|group_columns` (default groups: how a
//! chest is laid out), `inv_sort_speed=fast|normal|slow` (default fast: clicks per tick). The sort key is the last row of Controls
//! (`key.sort`, R by default; no 1.6.4 binding), shown only while the extension is on.

pub mod buttons;
pub mod edit;
pub mod executor;
pub mod remember;
pub mod store;
pub mod trigger;

#[cfg(test)]
mod fake_server;
#[cfg(test)]
pub(crate) mod live_tests;
#[cfg(test)]
mod tests;

pub use executor::{Obs, Sorter, Speed};

use mc_core::inv_sort::Order;

/// The index of the key in `GameOptions::keys` (the twenty-first binding, after the voice chat keys), its name in options.txt (vanilla's
/// loader ignores a key it does not know) and the LWJGL code of R.
pub const KEY_INDEX: usize = 20;
pub const KEY_NAME: &str = "key.sort";
pub const DEFAULT_KEY: i32 = 19;

/// The Deposit key (EXT-SORT-9): the twentieth binding, `key.sortdeposit`, G by default (a free key: no vanilla binding, not W A S D, not the
/// Rust client's own R, C, F4, F9 and V). It was V until the voice chat took V for push-to-talk (user 2026-11-03). Listed in Controls and acting only while Inventory Sorting is on, with a container open. Ctrl + the key
/// deposits everything that is not kept.
pub const DEPOSIT_KEY_INDEX: usize = 21;
pub const DEPOSIT_KEY_NAME: &str = "key.sortdeposit";
pub const DEPOSIT_DEFAULT_KEY: i32 = 34;

/// The registry keys of the extension: they have no typed view, the store holds their words (like `option_hints`).
pub const KEYS: &[&str] = &["inv_sort", "inv_sort_chest", "inv_sort_inventory", "inv_sort_speed", "inv_sort_buttons", "inv_sort_middle"];

/// `(key, word)` of every key as the settings screens show it: the store's word, else the default.
pub fn words() -> Vec<(String, String)> {
    KEYS.iter()
        .map(|&k| {
            let row = mc_settings::setting(k).expect("a registry row");
            let word = crate::settings_store::with(|s| s.effective(k, &|name| std::env::var(name).ok()));
            let word = word.filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(false, false).unwrap_or("off").to_string());
            (k.to_string(), word)
        })
        .collect()
}

/// The master toggle: the whole extension is off until it is on (`inv_sort`).
pub fn enabled() -> bool {
    crate::settings_store::with(|s| s.effective("inv_sort", &|name| std::env::var(name).ok())).is_some_and(|v| matches!(v.as_str(), "on" | "true" | "1"))
}

/// The layout of a sorted chest (`inv_sort_chest`; default Groups).
pub fn chest_order() -> Order {
    let v = crate::settings_store::with(|s| s.effective("inv_sort_chest", &|name| std::env::var(name).ok()));
    parse_order(v.as_deref().unwrap_or("groups"))
}

/// The layout of the sorted main inventory (`inv_sort_inventory`; default Groups).
pub fn inventory_order() -> Order {
    let v = crate::settings_store::with(|s| s.effective("inv_sort_inventory", &|name| std::env::var(name).ok()));
    parse_order(v.as_deref().unwrap_or("groups"))
}

/// A toggle of the extension that is off unless set (`inv_sort_buttons`, `inv_sort_middle`).
fn toggle(key: &str) -> bool {
    crate::settings_store::with(|s| s.effective(key, &|name| std::env::var(name).ok())).is_some_and(|v| matches!(v.as_str(), "on" | "true" | "1"))
}

/// The sort buttons on the container screens (EXT-SORT-7): the extension and the option must both be on.
pub fn buttons_on() -> bool {
    enabled() && toggle("inv_sort_buttons")
}

/// Middle-click sorting (EXT-SORT-7): the extension and the option must both be on.
pub fn middle_on() -> bool {
    enabled() && toggle("inv_sort_middle")
}

/// The words of `inv_sort_chest` (anything else is the default).
pub fn parse_order(v: &str) -> Order {
    match v {
        "rows" => Order::Rows,
        "columns" => Order::Columns,
        "group_columns" => Order::GroupColumns,
        _ => Order::Groups,
    }
}

/// The click speed (`inv_sort_speed`; default Fast).
pub fn speed() -> Speed {
    let v = crate::settings_store::with(|s| s.effective("inv_sort_speed", &|name| std::env::var(name).ok()));
    v.as_deref().and_then(Speed::parse).unwrap_or_default()
}

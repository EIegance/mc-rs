//! The extension parameter files the Server Manager knows by name (SET-6b): which `server.properties` key turns each on, the page title, and
//! the schema when the file has one ([`crate::ext_ench`]). A file with no schema here (Dynamic Mob Difficulty until its schema moves over)
//! gets its page from its own comments ([`crate::ext::parse_commented`]); so does any other commented `*.properties` file in the server
//! folder, under its file name.

use crate::ext::ExtKey;

/// The cross-field rules of a file: over the values (`get` gives the file's value or the default), `(key, message)` per broken rule.
pub type CrossCheck = fn(&dyn Fn(&str) -> String) -> Vec<(String, String)>;

/// One known parameter file.
#[derive(Clone, Copy, Debug)]
pub struct ExtSpec {
    pub id: &'static str,
    /// The page's title (the game's label of the extension).
    pub title: &'static str,
    pub file: &'static str,
    /// The `server.properties` key that turns the extension on (the file is read only while it is `true`).
    pub enable_key: &'static str,
    pub blurb: &'static str,
    /// The schema, when the file has one; `None`: read it from the file's comments.
    pub schema: Option<fn() -> Vec<ExtKey>>,
    /// The comment block of a file the manager creates (a schema file).
    pub header: &'static str,
    /// The cross-field rules over the values (`get` gives the file's value or the default): `(key, message)` per broken rule.
    pub cross: Option<CrossCheck>,
}

/// The known files, in the order the Server Manager lists them.
pub const SPECS: &[ExtSpec] = &[
    ExtSpec {
        id: "enchanting-rework",
        title: "Enchanting Rework",
        file: crate::ext_ench::FILE_NAME,
        enable_key: "enchanting-rework",
        blurb: "Reworks the enchanting table (cost, lapis, better offers, levels above vanilla), the anvil and repair costs.",
        schema: Some(crate::ext_ench::keys),
        header: crate::ext_ench::HEADER,
        cross: Some(crate::ext_ench::cross_check),
    },
    ExtSpec {
        id: "mob-difficulty",
        title: "Dynamic Mob Difficulty",
        file: "mob-difficulty.properties",
        enable_key: "mob-difficulty",
        blurb: "Hostile mobs grow faster, stronger and smarter with the experience level of the player they chase.",
        schema: None,
        header: "",
        cross: None,
    },
    ExtSpec {
        id: "villager-overhaul",
        title: "Villager Overhaul",
        file: crate::ext_vox::FILE_NAME,
        enable_key: "villager-overhaul",
        blurb: "Villagers get professions with workstations, needs, five levels, a village economy and guards.",
        schema: Some(crate::ext_vox::keys),
        header: crate::ext_vox::HEADER,
        cross: Some(crate::ext_vox::cross_check),
    },
];

/// The known file with this name.
pub fn spec_for_file(file: &str) -> Option<&'static ExtSpec> {
    SPECS.iter().find(|s| s.file.eq_ignore_ascii_case(file))
}

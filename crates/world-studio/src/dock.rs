//! ST-SHELL: the docked layout of the production-app window: which panels are open and how wide, the bottom panel's tab, the named
//! workspaces (Essentials, Terrain, Caves, Content, plus the ones the user saves) and their text form for the session storage.
//!
//! The panels themselves are egui side panels (drag the edges to size them); [`Dock`] only remembers the sizes and the choices.
//! (egui_dock was not used: the fixed set of panels needs no free-form tab dragging, and the studio adds no new dependency.)

/// The tabs of the bottom panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Problems,
    History,
    /// The live server panel (only while connected).
    Server,
}

impl BottomTab {
    pub fn key(self) -> &'static str {
        match self {
            BottomTab::Problems => "problems",
            BottomTab::History => "history",
            BottomTab::Server => "server",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        [BottomTab::Problems, BottomTab::History, BottomTab::Server].into_iter().find(|t| t.key() == k)
    }
}

/// Which generation passes the preview runs (View > Preview detail). Kept with the workspace. The preview generator
/// (`gen3d::apply_detail`, `preview_base_chunk`) reads it; exported packs and real worlds always generate everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detail(pub u8);

impl Detail {
    pub const TERRAIN: u8 = 1;
    pub const SURFACE: u8 = 2;
    pub const CAVES: u8 = 4;
    pub const ORES: u8 = 8;
    pub const TREES: u8 = 16;
    pub const STRUCTURES: u8 = 32;
    pub const POPULATION: u8 = 64;
    const ALL_BITS: u8 = 127;
    pub const FULL: Detail = Detail(Self::ALL_BITS);
    pub const TERRAIN_ONLY: Detail = Detail(Self::TERRAIN | Self::SURFACE);
    pub const TERRAIN_CAVES: Detail = Detail(Self::TERRAIN | Self::SURFACE | Self::CAVES);

    /// (bit, label, what skipping it does)
    pub const PASSES: [(u8, &'static str, &'static str); 7] = [
        (Self::TERRAIN, "Terrain shape", "The noise that shapes the land and the sea."),
        (Self::SURFACE, "Surface", "Grass, sand, gravel and the other top layers, bedrock."),
        (Self::CAVES, "Caves", "Caves and ravines (and the deep carvers)."),
        (Self::ORES, "Ores", "Ore veins and the dirt / gravel patches."),
        (Self::TREES, "Trees & foliage", "Trees, flowers, grass, cacti and the other plants."),
        (Self::STRUCTURES, "Structures", "Villages, temples, strongholds and mineshafts."),
        (Self::POPULATION, "Population", "Lakes, dungeons, springs and the rest of the population pass."),
    ];

    pub fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    pub fn set(&mut self, bit: u8, on: bool) {
        if on {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
        self.0 &= Self::ALL_BITS;
    }

    pub fn is_full(self) -> bool {
        self == Self::FULL
    }

    /// The name shown in the status bar and the menu for the quick presets, else "Custom".
    pub fn name(self) -> &'static str {
        if self == Self::FULL {
            "Full"
        } else if self == Self::TERRAIN_ONLY {
            "Terrain only"
        } else if self == Self::TERRAIN_CAVES {
            "Terrain + caves"
        } else {
            "Custom"
        }
    }
}

/// One arrangement of the panels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub tools: bool,
    pub left: bool,
    pub right: bool,
    pub bottom: bool,
    pub left_w: f32,
    pub right_w: f32,
    pub bottom_h: f32,
    pub bottom_tab: BottomTab,
    pub detail: Detail,
}

impl Default for Layout {
    fn default() -> Self {
        Self { tools: true, left: true, right: true, bottom: false, left_w: 230.0, right_w: 470.0, bottom_h: 170.0, bottom_tab: BottomTab::Problems, detail: Detail::FULL }
    }
}

impl Layout {
    /// `tools=1,left=1,right=1,bottom=0,lw=230,rw=470,bh=170,bt=problems`
    pub fn to_text(self) -> String {
        let b = |v: bool| u8::from(v);
        format!("tools={},left={},right={},bottom={},lw={:.0},rw={:.0},bh={:.0},bt={},det={}", b(self.tools), b(self.left), b(self.right), b(self.bottom), self.left_w, self.right_w, self.bottom_h, self.bottom_tab.key(), self.detail.0)
    }

    /// Reads [`Self::to_text`] back; unknown or broken parts keep the default, sizes are kept in a sane range.
    pub fn from_text(text: &str) -> Self {
        let mut l = Self::default();
        for part in text.split(',') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let on = v == "1";
            let num = || v.parse::<f32>().ok().filter(|n| n.is_finite());
            match k {
                "tools" => l.tools = on,
                "left" => l.left = on,
                "right" => l.right = on,
                "bottom" => l.bottom = on,
                "lw" => l.left_w = num().unwrap_or(l.left_w).clamp(140.0, 600.0),
                "rw" => l.right_w = num().unwrap_or(l.right_w).clamp(220.0, 1400.0),
                "bh" => l.bottom_h = num().unwrap_or(l.bottom_h).clamp(70.0, 600.0),
                "det" => l.detail = v.parse::<u8>().map_or(Detail::FULL, |b| Detail(b & Detail::ALL_BITS)),
                "bt" => l.bottom_tab = BottomTab::from_key(v).unwrap_or(l.bottom_tab),
                _ => {}
            }
        }
        l
    }
}

/// The built-in workspaces: name, what the viewport and the document tree start on, the arrangement.
pub struct Builtin {
    pub name: &'static str,
    /// The viewport tab: `map`, `3d`, `side`, `builder`.
    pub view: &'static str,
    /// The title of the page the inspector opens (a `Page::title`), when the workspace has one.
    pub page: Option<&'static str>,
    pub layout: fn() -> Layout,
}

pub const BUILTIN: [Builtin; 4] = [
    Builtin { name: "Essentials", view: "map", page: None, layout: Layout::default },
    Builtin { name: "Terrain", view: "3d", page: Some("Terrain"), layout: || Layout { right_w: 430.0, ..Layout::default() } },
    Builtin { name: "Caves", view: "3d", page: Some("Caves and ravines"), layout: || Layout { bottom: true, right_w: 430.0, ..Layout::default() } },
    Builtin { name: "Content", view: "map", page: Some("Biomes"), layout: || Layout { right_w: 620.0, left_w: 200.0, ..Layout::default() } },
];

/// The window's arrangement, the active workspace and the user's saved ones.
pub struct Dock {
    pub layout: Layout,
    /// The name of the workspace the layout started from.
    pub active: String,
    pub saved: Vec<(String, Layout)>,
    /// Counted up whenever a workspace is applied: panel ids include it so the stored sizes win over what egui remembered.
    pub epoch: u32,
    /// Tab: every panel hidden, only the viewport.
    pub hidden: bool,
}

impl Default for Dock {
    fn default() -> Self {
        Self { layout: Layout::default(), active: BUILTIN[0].name.to_string(), saved: Vec::new(), epoch: 0, hidden: false }
    }
}

/// Keeps a workspace name to text that survives the storage format.
pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !matches!(c, ';' | '|' | '=' | ',' | '\n' | '\r')).collect();
    n.trim().chars().take(32).collect()
}

impl Dock {
    pub fn names(&self) -> Vec<String> {
        BUILTIN.iter().map(|b| b.name.to_string()).chain(self.saved.iter().map(|(n, _)| n.clone())).collect()
    }

    /// Switches to a workspace by name; returns the built-in entry when it is one (the app moves the viewport and the page then).
    pub fn apply(&mut self, name: &str) -> Option<&'static Builtin> {
        let builtin = BUILTIN.iter().find(|b| b.name == name);
        let layout = match (self.saved.iter().find(|(n, _)| n == name), builtin) {
            (Some((_, l)), _) => *l,
            (None, Some(b)) => (b.layout)(),
            (None, None) => return None,
        };
        self.layout = layout;
        self.active = name.to_string();
        self.epoch += 1;
        self.hidden = false;
        builtin.filter(|_| !self.saved.iter().any(|(n, _)| n == name))
    }

    /// Window > Reset workspace: the active one as it was first made (a saved workspace is reset to the Essentials arrangement).
    pub fn reset(&mut self) -> Option<&'static Builtin> {
        let name = if BUILTIN.iter().any(|b| b.name == self.active) { self.active.clone() } else { BUILTIN[0].name.to_string() };
        self.saved.retain(|(n, _)| *n != name);
        self.apply(&name)
    }

    /// Stores the current arrangement under a name (replacing a saved one of that name); returns the name used.
    pub fn save_as(&mut self, name: &str) -> Option<String> {
        let name = clean_name(name);
        if name.is_empty() {
            return None;
        }
        match self.saved.iter_mut().find(|(n, _)| *n == name) {
            Some((_, l)) => *l = self.layout,
            None => self.saved.push((name.clone(), self.layout)),
        }
        self.active = name.clone();
        Some(name)
    }

    pub fn delete(&mut self, name: &str) {
        self.saved.retain(|(n, _)| n != name);
        if self.active == name {
            self.active = BUILTIN[0].name.to_string();
        }
    }

    /// The text form for the session storage: the active name and layout on the first lines, then `name|layout` per saved workspace.
    pub fn to_text(&self) -> String {
        let mut out = format!("{}|{}\n", clean_name(&self.active), self.layout.to_text());
        for (n, l) in &self.saved {
            out.push_str(&format!("{n}|{}\n", l.to_text()));
        }
        out
    }

    /// Reads [`Self::to_text`] back.
    pub fn from_text(text: &str) -> Self {
        let mut d = Self::default();
        let mut lines = text.lines();
        if let Some((name, l)) = lines.next().and_then(|first| first.split_once('|')) {
            d.layout = Layout::from_text(l);
            if !name.is_empty() {
                d.active = name.to_string();
            }
        }
        for line in lines {
            if let Some((n, l)) = line.split_once('|') {
                let n = clean_name(n);
                if !n.is_empty() && !BUILTIN.iter().any(|b| b.name == n) && !d.saved.iter().any(|(s, _)| *s == n) {
                    d.saved.push((n, Layout::from_text(l)));
                }
            }
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_survives_the_text_form() {
        let l = Layout { tools: false, left: true, right: false, bottom: true, left_w: 180.0, right_w: 512.0, bottom_h: 99.0, bottom_tab: BottomTab::History, detail: Detail::TERRAIN_CAVES };
        assert_eq!(Layout::from_text(&l.to_text()), l);
        // broken parts keep the default, sizes are clamped
        let d = Layout::from_text("lw=abc,rw=999999,bt=nope,wat,left=0");
        assert_eq!(d.left_w, Layout::default().left_w);
        assert_eq!(d.right_w, 1400.0);
        assert_eq!(d.bottom_tab, BottomTab::Problems);
        assert!(!d.left);
    }

    #[test]
    fn the_preview_detail_is_kept_with_the_workspace() {
        let mut d = Detail::FULL;
        assert!(d.is_full() && d.name() == "Full");
        d.set(Detail::TREES, false);
        d.set(Detail::POPULATION, false);
        assert!(!d.has(Detail::TREES) && d.has(Detail::CAVES) && d.name() == "Custom");
        assert_eq!(Detail::TERRAIN_ONLY.name(), "Terrain only");
        assert_eq!(Detail::TERRAIN_CAVES.name(), "Terrain + caves");
        assert_eq!(Detail::PASSES.iter().fold(0, |a, p| a | p.0), Detail::FULL.0);
        let mut dock = Dock::default();
        dock.layout.detail = Detail::TERRAIN_ONLY;
        dock.save_as("Sculpt");
        dock.apply("Essentials");
        assert!(dock.layout.detail.is_full(), "a built-in workspace starts with the full detail");
        let back = Dock::from_text(&dock.to_text());
        assert_eq!(back.saved[0].1.detail, Detail::TERRAIN_ONLY);
        // broken detail text falls back to the full generation
        assert_eq!(Layout::from_text("det=zzz").detail, Detail::FULL);
    }

    #[test]
    fn workspaces_save_load_and_reset() {
        let mut dock = Dock::default();
        assert_eq!(dock.names().len(), 4);
        let terrain = dock.apply("Terrain").expect("a built-in one");
        assert_eq!(terrain.view, "3d");
        assert_eq!(dock.layout, (terrain.layout)());
        dock.layout.right_w = 333.0;
        dock.layout.bottom = true;
        assert_eq!(dock.save_as(" My;work|space= "), Some("Myworkspace".to_string()));
        assert_eq!(dock.save_as(" ;| "), None);
        dock.apply("Essentials");
        assert_ne!(dock.layout.right_w, 333.0);

        let back = Dock::from_text(&dock.to_text());
        assert_eq!(back.active, "Essentials");
        assert_eq!(back.saved, dock.saved);
        let mut back = back;
        assert!(back.apply("Myworkspace").is_none(), "a saved workspace has no built-in start page");
        assert_eq!(back.layout.right_w, 333.0);
        assert!(back.layout.bottom);

        // resetting a saved workspace falls back to Essentials, and the epoch moves so the panels take the sizes again
        let epoch = back.epoch;
        back.reset();
        assert_eq!(back.active, "Essentials");
        assert!(back.epoch > epoch);
        assert_eq!(back.saved.len(), 1, "reset keeps the other saved workspaces");
        assert!(back.apply("nope").is_none());
    }

    #[test]
    fn garbage_storage_gives_the_default_dock() {
        let d = Dock::from_text("\n\n|||\nx");
        assert_eq!(d.layout, Layout::default());
        assert!(d.saved.is_empty());
    }
}

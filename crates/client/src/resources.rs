//! Resources from the user's own client.jar (never shipped with the remake): `assets/minecraft/...` and the jar
//! root (`font.txt`), like the default resource pack plus `Class.getResourceAsStream`.

use std::io::Read;

pub struct Resources {
    jar: zip::ZipArchive<std::fs::File>,
}

impl Resources {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let jar = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { jar })
    }

    /// A file at the jar root (`/font.txt`).
    pub fn root(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let mut f = self.jar.by_name(name).map_err(|e| format!("{name}: {e}"))?;
        let mut out = Vec::new();
        f.read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// The sprite names (without directory and `.png`) under `assets/minecraft/<dir>/`.
    pub fn sprite_names(&self, dir: &str) -> Vec<String> {
        let prefix = format!("assets/minecraft/{dir}/");
        let mut v: Vec<String> = self
            .jar
            .file_names()
            .filter_map(|n| n.ok())
            .filter_map(|n| n.strip_prefix(prefix.as_str()).and_then(|r| r.strip_suffix(".png")).map(|r| r.to_string()))
            .filter(|n| !n.contains('/'))
            .collect();
        v.sort();
        v
    }

    /// An `Identifier("path")` of the default (minecraft) domain.
    pub fn get(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.root(&format!("assets/minecraft/{path}"))
    }
}

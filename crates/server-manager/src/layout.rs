//! Where the manager's files are. Portable: everything lives next to the program.
//!
//! ```text
//! <app dir>/mc-server-manager.exe
//! <app dir>/mc_serve.exe                    (next to it; else target/release of a source checkout)
//! <app dir>/mc-world-studio.exe             (optional, same places: the World Gen page's "World Studio" button)
//! <app dir>/servers/<profile>/              one full 1.6.4-style server folder per profile
//! <app dir>/backups/<profile>/<world>-<time>.zip
//! <app dir>/vendor-private/1.6.4/client.jar (optional: the console's English text, passed to mc_serve as --jar)
//! ```

use std::path::{Path, PathBuf};

pub struct Layout {
    pub app_dir: PathBuf,
    pub servers_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub mc_serve: Option<PathBuf>,
    pub world_studio: Option<PathBuf>,
    pub jar: Option<PathBuf>,
}

const SERVE_EXE: &str = if cfg!(windows) { "mc_serve.exe" } else { "mc_serve" };
const STUDIO_EXE: &str = if cfg!(windows) { "mc-world-studio.exe" } else { "mc-world-studio" };

impl Layout {
    /// `MC_MANAGER_DIR` (a test or a second copy), else the folder of the program.
    pub fn discover() -> Self {
        let app_dir = std::env::var_os("MC_MANAGER_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::at(app_dir)
    }

    pub fn at(app_dir: PathBuf) -> Self {
        let mut starts = vec![app_dir.clone()];
        if let Ok(cwd) = std::env::current_dir() {
            starts.push(cwd);
        }
        let mut mc_serve = None;
        let mut world_studio = None;
        let mut jar = None;
        for start in &starts {
            for dir in start.ancestors() {
                if mc_serve.is_none() {
                    mc_serve = [dir.join(SERVE_EXE), dir.join("target").join("release").join(SERVE_EXE)].into_iter().find(|p| p.is_file());
                }
                if world_studio.is_none() {
                    world_studio = [dir.join(STUDIO_EXE), dir.join("target").join("release").join(STUDIO_EXE)].into_iter().find(|p| p.is_file());
                }
                if jar.is_none() {
                    let g = dir.join("vendor-private").join("1.6.4");
                    jar = ["client.jar", "server.jar"].iter().map(|n| g.join(n)).find(|p| p.is_file());
                }
            }
        }
        // a folder the setup made (INST-4) keeps the servers and backups in its data folder, which updates and the uninstaller's default leave alone
        let data = mc_update::suite::installed_data_dir(&app_dir).unwrap_or_else(|| app_dir.clone());
        Self { servers_dir: data.join("servers"), backups_dir: data.join("backups"), app_dir, mc_serve, world_studio, jar }
    }

    pub fn profile_dir(&self, name: &str) -> PathBuf {
        self.servers_dir.join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_and_backups_live_in_data_for_a_folder_the_setup_made() {
        let t = tempfile::tempdir().unwrap();
        let l = Layout::at(t.path().to_path_buf());
        assert_eq!(l.servers_dir, t.path().join("servers"));
        std::fs::write(t.path().join("install-info.json"), b"{}").unwrap();
        let l = Layout::at(t.path().to_path_buf());
        assert_eq!((l.servers_dir, l.backups_dir), (t.path().join("data").join("servers"), t.path().join("data").join("backups")));
    }
}

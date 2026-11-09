//! `art ...` (ART-MANAGE M1, the Custom Art store's operator commands; not vanilla): level 3 like `/whitelist`, so the console and operators. The work is
//! [`crate::art_admin`]; this prints its lines and `[art] saved` after a change (the Server Manager re-reads the store files on that line). `art reload` re-reads the `ca-*`
//! keys of `server.properties` (without adding any key to it) and `players.json` while the server runs.

use super::{Source, Tx, R};
use crate::Net;
use mc_core::world::World;

impl Net {
    pub(super) fn cmd_art(&mut self, _world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && args[0] == "reload" {
            let line = match self.art_reload() {
                Ok(()) => Tx::lit("[art] reloaded"),
                Err(e) => Tx::lit(e).red(),
            };
            self.source_message(src, &line);
            return Ok(());
        }
        // (the state is taken out for the call: the operator check reads the rest of `self`)
        let mut art = std::mem::take(&mut self.art);
        let result = art.command(args, &|name| self.is_op(name));
        self.art = art;
        match result {
            Ok(out) => {
                for l in out.lines {
                    self.source_message(src, &Tx::lit(l));
                }
                if out.changed {
                    self.source_message(src, &Tx::lit("[art] saved"));
                }
            }
            Err(e) => self.source_message(src, &Tx::lit(e).red()),
        }
        Ok(())
    }

    /// `art reload`: the settings of `server.properties` and the player table of the world.
    fn art_reload(&mut self) -> Result<(), String> {
        if !self.art.enabled() {
            return Err("Custom Art is off: turn on ca-enabled to use art.".to_string());
        }
        let path = self.properties.as_ref().and_then(|p| p.path().map(|p| p.to_path_buf())).ok_or("This server has no server.properties to reload")?;
        let text = std::fs::read(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let mut props = crate::properties::ServerProperties::from_text(&text)?;
        let cfg = crate::settings::art_config(&mut props);
        self.art.reload(cfg).map_err(|e| e.to_string())
    }
}

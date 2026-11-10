//! `art ...` (ART-MANAGE M1, the Custom Art store's operator commands; not vanilla): level 3 like `/whitelist`, so the console and operators. The work is
//! [`crate::art_admin`]; this prints its lines and `[art] saved` after a change (the Server Manager re-reads the store files on that line). `art reload` re-reads the `ca-*`
//! keys of `server.properties` (without adding any key to it) and `players.json` while the server runs.

use super::{Source, Tx, R};
use crate::Net;
use mc_core::world::World;

impl Net {
    pub(super) fn cmd_art(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && args[0].eq_ignore_ascii_case("scan") {
            self.art_scan_start(world, src);
            return Ok(());
        }
        if args.len() == 1 && args[0] == "reload" {
            let line = match self.art_reload() {
                Ok(()) => Tx::lit("[art] reloaded"),
                Err(e) => Tx::lit(e).red(),
            };
            self.source_message(src, &line);
            return Ok(());
        }
        if args.len() == 1 && args[0].eq_ignore_ascii_case("mine") {
            self.art_mine(src);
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

    /// `art mine` (any player): the client opens its "My Art" screen; the chat gets the usage line, and the files too when the client cannot show the screen (it did not
    /// register the channel). The console and the remote console have no art of their own.
    pub(crate) fn art_mine(&mut self, src: &Source) {
        if !self.art.enabled() {
            self.source_message(src, &Tx::lit("Custom Art is off: turn on ca-enabled to use art.").red());
            return;
        }
        let Some(idx) = self.source_index(src) else {
            self.source_message(src, &Tx::lit("art mine lists a player's own art: use art list <player> here.").red());
            return;
        };
        let name = self.players[idx].name.clone();
        let (conn, op) = (self.players[idx].conn, self.is_op(&name));
        let screen = self.art.is_registered(conn);
        let lines = self.art.mine_lines(&crate::art_net::Who { conn, name: &name, op }, !screen);
        for l in lines {
            self.source_message(src, &Tx::lit(l));
        }
        if screen {
            self.art_send_open(idx);
        }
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

/// The uses scan (ART-MANAGE M5): started by `art scan`, read in the ticks. What it says goes to the log (the Server Manager reads the `[art] scan ...` lines there) and to
/// the chat of a player who asked.
impl Net {
    fn art_scan_say(&mut self, src: &Source, line: &str) {
        self.console_log(&Tx::lit(line));
        if matches!(src, Source::Player(_)) {
            self.source_message(src, &Tx::lit(line));
        }
    }

    /// `art scan`: starts the scan of the world's uses (see [`crate::art_scan`]): the online players and the loaded chunks are read from memory now and in the next ticks,
    /// everything else from the files on a worker thread.
    pub(crate) fn art_scan_start(&mut self, world: &mut World, src: &Source) {
        use crate::art_scan::{self as scan, Plan, Uses};
        if !self.art.enabled() {
            self.source_message(src, &Tx::lit("Custom Art is off: turn on ca-enabled to use art.").red());
            return;
        }
        if let Some((job, _)) = &self.art_scan {
            let line = format!("A scan is already running. {}", job.progress_line());
            self.source_message(src, &Tx::lit(line).red());
            return;
        }
        let Some(world_dir) = self.player_dir.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf()) else {
            self.source_message(src, &Tx::lit("This server has no world folder to scan.").red());
            return;
        };
        let now = self.art.now();
        let mut plan = Plan { world: world_dir.clone(), ..Plan::default() };
        // the online players, from memory (their files lag)
        let mut memory = Uses::default();
        let online: Vec<(u64, i32, String)> = self.players.iter().filter(|p| !p.disconnected).map(|p| (p.eid, p.dim, p.name.clone())).collect();
        for (eid, dim, name) in online {
            if !self.has_dimension(world, dim) {
                continue;
            }
            let nbt = self.with_dimension(world, dim, |w| match w.entity_map.get(&eid) {
                Some(mc_core::entity::Entity::Player(p)) => Some(mc_core::entity_nbt::write_player(p)),
                _ => None,
            });
            if let Some(nbt) = nbt {
                scan::scan_player(&nbt, &name, &mut memory);
                memory.players += 1;
                plan.skip_players.insert(name.to_ascii_lowercase());
            }
        }
        // the loaded chunks of every dimension that exists, read from memory by the next ticks
        let mut todo = Vec::new();
        for dim in [0, -1, 1] {
            if self.has_dimension(world, dim) {
                todo.extend(self.with_dimension(world, dim, |w| w.loaded_chunk_keys()).into_iter().map(|(cx, cz)| (dim, cx, cz)));
            }
        }
        plan.skip_chunks = todo.iter().copied().collect();
        let (regions, players) = (scan::count_regions(&world_dir), memory.players);
        let job = scan::LiveScan::start(plan, memory, todo, now);
        let line = job.start_line(regions, players);
        self.art_scan = Some((job, *src));
        self.art_scan_say(src, &line);
    }

    /// Once a tick (the overworld in the slot): the loaded chunks of the running scan, within its time budget, the worker's news, and the end of the scan.
    pub(crate) fn art_scan_tick(&mut self, world: &mut World) {
        let Some((mut job, src)) = self.art_scan.take() else { return };
        let started = std::time::Instant::now();
        let mut taken = 0;
        while let Some((dim, cx, cz)) = job.next_chunk(taken, started.elapsed()) {
            taken += 1;
            let root = if self.has_dimension(world, dim) { self.with_dimension(world, dim, |w| w.has_chunk(cx, cz).then(|| w.saved_chunk_root(cx, cz))) } else { None };
            match root {
                Some(root) => job.read_from_memory(dim, cx, cz, &root),
                None => job.read_from_file_later(dim, cx, cz),
            }
        }
        job.hand_over_if_done();
        let (line, done) = job.poll();
        if let Some(l) = line {
            self.art_scan_say(&src, &l);
        }
        let Some(result) = done else {
            self.art_scan = Some((job, src));
            return;
        };
        match result {
            Ok(mut uses) => {
                uses.scanned_at = job.started_at;
                uses.duration_ms = job.started.elapsed().as_millis() as u64;
                let line = crate::art_scan::done_line(&uses);
                match self.art.set_uses(uses) {
                    Ok(()) => {
                        self.art_scan_say(&src, &line);
                        self.art_scan_say(&src, "[art] saved");
                    }
                    Err(e) => self.art_scan_say(&src, &format!("[art] scan failed could not write uses.json: {e}")),
                }
            }
            Err(e) => self.art_scan_say(&src, &format!("[art] scan failed {e}")),
        }
    }
}

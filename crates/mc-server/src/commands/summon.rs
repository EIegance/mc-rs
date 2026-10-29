//! `/summon <pack:name> [x y z]` (ST-5, content packs; not vanilla): operators only (level 2). Makes a mob of an entity variant of the world's
//! packs where the operator stands or at the given position, in the dimension of the source. Without variants it says so.

use super::{Source, Tx, R};
use crate::Net;
use mc_core::world::World;

const USAGE: &str = "Usage: /summon <pack:name> [x y z]";

impl Net {
    /// `/summon ...` (see the module comment).
    pub(super) fn cmd_summon(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() != 1 && args.len() != 4 {
            self.source_message(src, &Tx::lit(USAGE).red());
            return Ok(());
        }
        let key = args[0].clone();
        let (x, y, z) = if args.len() == 4 {
            (Self::parse_double(&args[1])?, Self::parse_double(&args[2])?, Self::parse_double(&args[3])?)
        } else {
            let (bx, by, bz) = self.source_block_pos(world, src);
            (bx as f64 + 0.5, by as f64, bz as f64 + 0.5)
        };
        let dim = self.source_dimension(src);
        let result = self.in_dim(world, dim, |_, w| w.summon_variant(&key, x, y, z));
        match result {
            Ok(_) => self.source_message(src, &Tx::lit(format!("Summoned {key} at {x:.1} {y:.1} {z:.1}"))),
            Err(e) => self.source_message(src, &Tx::lit(e).red()),
        }
        Ok(())
    }
}

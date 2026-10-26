//! GUI-AUDIT: `hudstate=<k>:<v>;...` of a world scene, the Rust side of SceneShot's `HudState.java`: what the survival player has that `GameGui`
//! shows (status bars, experience, the held item's name, the overlay message). Keys: `health:f`, `lasthealth:f`, `invuln:n`, `maxhealth:f`,
//! `absorb:f`, `food:n`, `lastfood:n`, `sat:f`, `armor:h/c/l/b` (item ids, 0 none), `air:n`, `xp:progress/level`, `effect:id` (10 regeneration,
//! 17 hunger, 19 poison, 20 wither), `hotbar:slot/id/count/damage`, `sel:slot`, `name:ticks`, `overlay:text/tinted/cooldown`, and (Rust only, HUD-FADE) `idle:ticks`: the
//! hotbar, the bars and the crosshair have been unchanged for that many ticks (the idle fade's state in a still frame).

use crate::survival::{blinks, Bars};
use mc_core::item::ItemStack;

/// The parsed scene state.
#[derive(Clone, Debug)]
pub struct SceneHud {
    pub bars: Bars,
    /// `GameGui.itemSelectedTimer` (0: no name).
    pub tool: i32,
    /// `overlayMessage`, tinted, `overlayMessageCooldown`.
    pub overlay: Option<(String, bool, i32)>,
    pub armor: Option<[i32; 4]>,
    pub hotbar: Vec<(usize, i32, i32, i32)>,
    pub selected: Option<usize>,
    /// `idle:<ticks>` (HUD-FADE, Rust only).
    pub idle: Option<i32>,
}

pub fn parse(spec: &str) -> Result<SceneHud, String> {
    let mut h = SceneHud { bars: Bars::FULL, tool: 0, overlay: None, armor: None, hotbar: Vec::new(), selected: None, idle: None };
    let mut invuln = 0;
    for kv in spec.split(';') {
        let kv = kv.trim();
        if kv.is_empty() {
            continue;
        }
        let (k, rest) = kv.split_once(':').unwrap_or((kv, ""));
        let v: Vec<&str> = rest.split('/').collect();
        let f = |i: usize| -> Result<f32, String> { v.get(i).ok_or_else(|| format!("{kv}: missing value"))?.trim().parse::<f32>().map_err(|e| format!("{kv}: {e}")) };
        let n = |i: usize| -> Result<i32, String> { v.get(i).ok_or_else(|| format!("{kv}: missing value"))?.trim().parse::<i32>().map_err(|e| format!("{kv}: {e}")) };
        match k {
            "health" => h.bars.health = mc_core::math_helper::ceil_f(f(0)?),
            "lasthealth" => h.bars.prev_health = mc_core::math_helper::ceil_f(f(0)?),
            "invuln" => invuln = n(0)?,
            "maxhealth" => h.bars.max_health = f(0)?,
            "absorb" => h.bars.absorption = f(0)?,
            "food" => h.bars.food = n(0)?,
            "lastfood" => {}
            "sat" => h.bars.saturation = f(0)?,
            "armor" => h.armor = Some([n(0)?, n(1)?, n(2)?, n(3)?]),
            "air" => h.bars.breath = n(0)?,
            "xp" => {
                h.bars.xp_progress = f(0)?;
                h.bars.xp_level = n(1)?;
            }
            "effect" => match n(0)? {
                10 => h.bars.regeneration = true,
                17 => h.bars.hunger = true,
                19 => h.bars.poison = true,
                20 => h.bars.wither = true,
                other => return Err(format!("hudstate effect {other} is not one the bars show")),
            },
            "hotbar" => h.hotbar.push((n(0)? as usize, n(1)?, n(2)?, n(3)?)),
            "sel" => h.selected = Some(n(0)? as usize),
            "idle" => h.idle = Some(n(0)?),
            "name" => h.tool = n(0)?,
            "overlay" => h.overlay = Some((v[0].to_string(), v.get(1) == Some(&"1"), n(2)?)),
            other => return Err(format!("hudstate: unknown key {other}")),
        }
    }
    h.bars.blink = blinks(invuln);
    Ok(h)
}

impl SceneHud {
    /// The stacks of the scene go into the player's inventory (the armour, the hotbar slots, the selection).
    pub fn apply_items(&self, p: &mut crate::player::SandboxPlayer) {
        p.creative = false;
        // (the scene's player has nothing but what the scene gives it)
        p.inv = Default::default();
        if let Some(a) = self.armor {
            for (i, id) in a.iter().enumerate() {
                p.inv.armor[3 - i] = (*id != 0).then(|| ItemStack::new(*id, 1, 0));
            }
        }
        for &(slot, id, count, damage) in &self.hotbar {
            p.inv.items[slot] = Some(ItemStack::new(id, count, damage));
        }
        if let Some(s) = self.selected {
            p.selected = s;
        }
    }
}

/// `scoreboard=<objective>/<display name>/<slot>/<owner>:<score>/...;...` of a scene (SceneShot's `SceneScoreboard`): objectives with scores, shown in
/// the slots (0 list, 1 sidebar, 2 below the name), and `team=<name>/<prefix>/<suffix>/<member>/...` teams.
pub fn build_scoreboard(spec: &str) -> Result<mc_core::scoreboard::Scoreboard, String> {
    use mc_core::scoreboard::{Criterion, Scoreboard};
    use mc_jvm::JString;
    let mut sb = Scoreboard::new();
    for item in spec.split(';') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if let Some(rest) = item.strip_prefix("team=") {
            let f: Vec<&str> = rest.split('/').collect();
            if f.len() < 3 {
                return Err(format!("{item}: team=<name>/<prefix>/<suffix>/<member>..."));
            }
            let t = sb.add_team(&JString::from(f[0]));
            sb.set_team_display_name(t, &JString::from(f[0]));
            sb.set_team_prefix(t, &JString::from(f[1]));
            sb.set_team_suffix(t, &JString::from(f[2]));
            for m in &f[3..] {
                sb.add_member_to_team(&JString::from(*m), t);
            }
            continue;
        }
        let f: Vec<&str> = item.split('/').collect();
        if f.len() < 3 {
            return Err(format!("{item}: <objective>/<display name>/<slot>/<owner>:<score>..."));
        }
        let id = sb.create_objective(&JString::from(f[0]), Criterion::Dummy);
        sb.set_objective_display_name(id, &JString::from(f[1]));
        sb.set_display_objective(f[2].parse::<usize>().map_err(|e| format!("{item}: {e}"))?, Some(id));
        for s in &f[3..] {
            let (owner, value) = s.split_once(':').ok_or_else(|| format!("{item}: {s}"))?;
            sb.set_score(&JString::from(owner), id, value.parse::<i32>().map_err(|e| format!("{item}: {e}"))?);
        }
    }
    sb.out.clear();
    Ok(sb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_is_read_like_the_oracle_reads_it() {
        let h = parse("health:7.5;lasthealth:12;invuln:10;food:6;armor:306/307/0/309;xp:0.5/7;effect:19;overlay:Hi/1/40;name:30").unwrap();
        assert_eq!((h.bars.health, h.bars.prev_health), (8, 12));
        assert!(h.bars.blink && h.bars.poison && !h.bars.wither);
        assert_eq!((h.bars.food, h.bars.xp_level), (6, 7));
        assert_eq!(h.armor, Some([306, 307, 0, 309]));
        assert_eq!(h.overlay, Some(("Hi".into(), true, 40)));
        assert_eq!(h.tool, 30);
        assert!(parse("bogus:1").is_err());
    }
}

//! `ClientNetworkHandler.handleScoreboardObjective / handleScoreboardScore / handleScoreboardDisplay / handleTeam` (GUI-AUDIT): the client's
//! scoreboard, which the HUD's sidebar and player list and the players' name tags read. It is the same `Scoreboard` class the server has;
//! the packets its mutators queue for players (`out`) are of no use here and are dropped after every handler.
//!
//! Where vanilla throws on a packet that names an objective or a team the client has not got (a `NullPointerException` on the network
//! thread), this client notes it and goes on.

use mc_core::scoreboard::{Criterion, Scoreboard};
use mc_net::packets::{ScoreboardScore, Team};
use mc_net::packets_gen::{ScoreboardDisplay, ScoreboardObjective};

/// `handleScoreboardObjective`: 0 creates a dummy objective with the display name, 1 removes it, 2 renames it.
pub fn objective(sb: &mut Scoreboard, p: &ScoreboardObjective) -> Result<(), String> {
    if p.action == 0 {
        let id = sb.create_objective(&p.name, Criterion::Dummy);
        sb.set_objective_display_name(id, &p.displayName);
    } else {
        let Some(id) = sb.get_objective(&p.name) else {
            return Err(format!("scoreboard objective packet {} for the unknown objective {}", p.action, p.name.to_string_lossy()));
        };
        if p.action == 1 {
            sb.remove_objective(id);
        } else if p.action == 2 {
            sb.set_objective_display_name(id, &p.displayName);
        }
    }
    sb.out.clear();
    Ok(())
}

/// `handleScoreboardScore`: mode 0 sets the owner's score of the objective, mode 1 removes the owner's scores.
pub fn score(sb: &mut Scoreboard, p: &ScoreboardScore) -> Result<(), String> {
    let Some(id) = sb.get_objective(&p.objective) else {
        return Err(format!("scoreboard score packet for the unknown objective {}", p.objective.to_string_lossy()));
    };
    if p.updateMode == 0 {
        sb.set_score(&p.owner, id, p.score);
    } else if p.updateMode == 1 {
        sb.remove_scores(&p.owner);
    }
    sb.out.clear();
    Ok(())
}

/// `handleScoreboardDisplay`: the objective shown in a slot (0 list, 1 sidebar, 2 below the name), none for an empty name.
pub fn display(sb: &mut Scoreboard, p: &ScoreboardDisplay) -> Result<(), String> {
    if !(0..3).contains(&p.slot) {
        return Err(format!("scoreboard display packet for the slot {}", p.slot));
    }
    let objective = if p.objective.is_empty() { None } else { sb.get_objective(&p.objective) };
    sb.set_display_objective(p.slot as usize, objective);
    sb.out.clear();
    Ok(())
}

/// `handleTeam`: 0 makes the team (and sets it), 2 sets it, 3 adds members, 4 removes them, 1 removes the team.
pub fn team(sb: &mut Scoreboard, p: &Team) -> Result<(), String> {
    let id = if p.action == 0 {
        sb.add_team(&p.name)
    } else {
        match sb.get_team(&p.name) {
            Some(id) => id,
            None => return Err(format!("team packet {} for the unknown team {}", p.action, p.name.to_string_lossy())),
        }
    };
    if p.action == 0 || p.action == 2 {
        sb.set_team_display_name(id, &p.displayName);
        sb.set_team_prefix(id, &p.prefix);
        sb.set_team_suffix(id, &p.suffix);
        // `unpackFriendlyFlags`
        sb.set_allow_friendly_fire(id, p.flags & 1 > 0);
        sb.set_show_friendly_invisibles(id, p.flags & 2 > 0);
    }
    if p.action == 0 || p.action == 3 {
        for m in &p.members {
            sb.add_member_to_team(m, id);
        }
    }
    if p.action == 4 {
        for m in &p.members {
            if sb.team_of_member(m) == Some(id) {
                sb.remove_member_from_team(m, id);
            }
        }
    }
    if p.action == 1 {
        sb.remove_team(id);
    }
    sb.out.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::JString;

    fn obj(name: &str, display: &str, action: i32) -> ScoreboardObjective {
        ScoreboardObjective { name: JString::from(name), displayName: JString::from(display), action }
    }

    #[test]
    fn the_packets_build_the_sidebar_the_hud_reads() {
        let mut sb = Scoreboard::new();
        objective(&mut sb, &obj("kills", "Kills", 0)).unwrap();
        let id = sb.get_objective(&JString::from("kills")).unwrap();
        for (who, v) in [("alice", 3), ("bob", 1)] {
            score(&mut sb, &ScoreboardScore { owner: JString::from(who), objective: JString::from("kills"), score: v, updateMode: 0 }).unwrap();
        }
        display(&mut sb, &ScoreboardDisplay { slot: 1, objective: JString::from("kills") }).unwrap();
        assert_eq!(sb.get_display_objective(1), Some(id));
        let rows: Vec<(String, i32)> = sb.scores_of_objective(id).into_iter().map(|(o, v)| (o.to_string_lossy(), v)).collect();
        assert_eq!(rows, vec![("bob".to_string(), 1), ("alice".to_string(), 3)]);
        assert!(sb.out.is_empty(), "the queued server packets are dropped");
        // a score of an objective the client does not have is only noted
        assert!(score(&mut sb, &ScoreboardScore { owner: JString::from("x"), objective: JString::from("nope"), score: 1, updateMode: 0 }).is_err());
        // the display slot is emptied by an empty name
        display(&mut sb, &ScoreboardDisplay { slot: 1, objective: JString::new() }).unwrap();
        assert_eq!(sb.get_display_objective(1), None);
    }

    #[test]
    fn a_team_gives_its_members_a_display_name() {
        let mut sb = Scoreboard::new();
        let t = Team {
            name: JString::from("red"),
            displayName: JString::from("Red"),
            prefix: JString::from("\u{a7}c"),
            suffix: JString::from("\u{a7}r"),
            members: vec![JString::from("alice")],
            action: 0,
            flags: 3,
        };
        team(&mut sb, &t).unwrap();
        let id = sb.team_of_member(&JString::from("alice")).expect("alice is on the team");
        assert_eq!(sb.team(id).member_display_name("alice"), "\u{a7}calice\u{a7}r");
        assert!(sb.team(id).allow_friendly_fire && sb.team(id).show_friendly_invisibles);
        team(&mut sb, &Team { name: JString::from("red"), action: 4, members: vec![JString::from("alice")], ..Default::default() }).unwrap();
        assert!(sb.team_of_member(&JString::from("alice")).is_none());
    }
}

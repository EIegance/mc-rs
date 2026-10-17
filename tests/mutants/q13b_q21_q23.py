# Hand-written mutants for Q13b (creeper fuse on the entity), Q21 (Ctrl sprint) and Q23 (message line / diagnostics).
# Run: remote.py mutate tests/mutants/q13b_q21_q23.py --testpar "-p client -p launcher -k creepers_fuse -k ctrl_sprint -k message_line -k a_port_diagnostic" --vm oracle -n 2
# `old` must occur exactly once in its file (else SKIP).
MUTS = [
    # Q13b: the client's tick must copy lastFuse before the fuse moves
    ("crates/client/src/net_client/entities.rs",
     "                m.living.creeper_last_fuse = fuse;\n", ""),
    # Q13b: a data packet's rebuild must keep the fuse and its last value
    ("crates/client/src/net_client/entities.rs",
     "(new.living.creeper_fuse, new.living.creeper_last_fuse) = (old.living.creeper_fuse, old.living.creeper_last_fuse);",
     "(new.living.creeper_fuse, new.living.creeper_last_fuse) = (None, old.living.creeper_last_fuse);"),
    ("crates/client/src/net_client/entities.rs",
     "(new.living.creeper_fuse, new.living.creeper_last_fuse) = (old.living.creeper_fuse, old.living.creeper_last_fuse);",
     "(new.living.creeper_fuse, new.living.creeper_last_fuse) = (old.living.creeper_fuse, 0);"),
    # Q13b: the drawn fuse interpolates from lastFuse, over fuseTime - 2
    ("crates/client/src/entity_render.rs",
     "let last = m.living.creeper_last_fuse as f32;",
     "let last = m.living.creeper_fuse.unwrap_or(0) as f32;"),
    ("crates/client/src/entity_render.rs",
     "(last + (now - last) * partial) / (m.creeper_fuse_time - 2) as f32",
     "(last + (now - last) * partial) / (m.creeper_fuse_time - 1) as f32"),
    ("crates/client/src/entity_render.rs",
     "(last + (now - last) * partial) / (m.creeper_fuse_time - 2) as f32",
     "(now + (now - last) * partial) / (m.creeper_fuse_time - 2) as f32"),
    # Q21: the switch and the key
    ("crates/client/src/ctrl_sprint.rs",
     "    on && ctrl_held\n", "    on || ctrl_held\n"),
    ("crates/client/src/ctrl_sprint.rs",
     "pub const LCONTROL: i32 = 29;", "pub const LCONTROL: i32 = 42;"),
    ("crates/client/src/ctrl_sprint.rs",
     "    flag || env.is_some_and(|v| v.trim() == \"1\")\n", "    flag && env.is_some_and(|v| v.trim() == \"1\")\n"),
    # Q21: the start conditions of the body (walk.rs)
    ("crates/mc-core/src/world/walk.rs",
     "            && !p.base.colliding_horizontally\n", ""),
    ("crates/mc-core/src/world/walk.rs",
     "            && can_sprint\n", ""),
    # Q21: the launcher's flag and variable
    ("crates/launcher/src/game.rs",
     "cmd.arg(\"--ctrl-sprint\");", "cmd.arg(\"--ctrl-sprint-off\");"),
    ("crates/launcher/src/game.rs",
     "cmd.env(\"MC_CTRL_SPRINT\", if settings.ctrl_sprint { \"1\" } else { \"0\" });",
     "cmd.env(\"MC_CTRL_SPRINT\", if settings.ctrl_sprint { \"0\" } else { \"1\" });"),
    # Q23: the message line
    ("crates/client/src/game/message_line.rs",
     "pub const SHOW_TICKS: i32 = 160;", "pub const SHOW_TICKS: i32 = 159;"),
    ("crates/client/src/game/message_line.rs",
     "if self.line.as_ref().is_some_and(|m| m.1 <= 0)", "if self.line.as_ref().is_some_and(|m| m.1 < 0)"),
    ("crates/client/src/game/message_line.rs",
     "format!(\"[client] {text}\")", "format!(\"{text}\")"),
]

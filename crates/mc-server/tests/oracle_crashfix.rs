//! Differential test: three paths that used to panic the Rust server (`crashfix`: ScenarioCrashfix). A right-click of the top
//! face of a block at y = 255 ("build.tooHigh" in red and the two block updates), the anvil's "MC|ItemName" payload with raw bytes
//! (`new String(data)` in the JVM's default charset, `stripInvalidChars`, the 30-character limit, the empty payload; the renamed
//! sword is taken out), and a stack dragged over the enchanting table's slot and inventory slots (left and right drags). A second
//! player (joined at 40) watches. Both connections, every entity's state, the first player's state and save data match the
//! original's (oracle/golden/worldcrashfix.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn crashfix_match_oracle() {
    let hooks = d164::Hooks {
        // the rename payload's bytes mean what the JVM's default charset makes of them: the golden was made on a JVM with
        // the charset this platform assumes (mc_jvm::jstring::DEFAULT_CHARSET)
        before: Box::new(|run, t| {
            if t == 1 {
                let r = run.records.iter().find(|r| r.op == "charset").expect("the probe recorded the JVM's default charset");
                assert_eq!(String::from_utf8_lossy(r.bytes(1)), mc_jvm::jstring::DEFAULT_CHARSET, "the golden was captured on a JVM with another default charset");
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldcrashfix.golden", 100, "crashfix", hooks);
}

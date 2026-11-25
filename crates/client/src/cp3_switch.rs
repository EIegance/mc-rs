//! CLIENT-PLAN-3 A/B switches (diagnostics, not settings): `MC_CP3_OFF=notify,integ` puts the named streaming optimisations back to the old code path
//! (same picture and behaviour either way, so there is no player-facing option; the switch lets one binary be measured against itself and gives a way
//! back should one of them ever misbehave). Read once.
//!
//! `notify` NOTIFY-DEDUP (`Game::collect_dirty`), `integ` INTEG-SCAN (`Game::integrate`).
//! `lightplane` LOD V2-5 (`lod_render::mesh_job`: no light plane for the near LOD sections, the faces keep the quad's baked light).
//! `planemerge` LOD V2-5b (`lod_render::mesh_job`: the near LOD faces merge by their baked light again, as before the light plane's merge key).
//! `twinskip` GPU-TWIN-SKIP (`Game::water_depth_need`: the sorted water's depth-only twin drawn whole every frame, as before).

use std::sync::OnceLock;

/// RD80-CPU-3's switches (`tsortquiet`, `wsortreuse`, `animseen`) put back at run time (`MC_GFX_DIFF=rd80_cpu3`, the A/B of `rd80_cpu3_ab.py`).
static SLICE3_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How often one of them skipped work (the frame's scan of the translucent sections, a sort of the colour pass, the sprites' scan).
pub static SLICE3_HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// RD80-MOVE's switches (`twinlist`, `animfast`, `tsortdue`) put back at run time (`MC_GFX_DIFF=rd80_move`, the A/B of `rd80mv_ab.py`).
static MOVE_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// GPU-TWIN-SKIP's switch (`twinskip`) put back at run time (`MC_GFX_DIFF=twinskip`, the picture gate of `front_to_back_diff.py --key twinskip`).
static TWINSKIP_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_twinskip_off(off: bool) {
    TWINSKIP_OFF.store(off, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_move_off(off: bool) {
    MOVE_OFF.store(off, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_slice3_off(off: bool) {
    SLICE3_OFF.store(off, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the optimisation `name` is switched off.
pub fn off(name: &str) -> bool {
    static LIST: OnceLock<String> = OnceLock::new();
    if matches!(name, "tsortquiet" | "wsortreuse" | "animseen") && SLICE3_OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    if matches!(name, "twinlist" | "animfast" | "tsortdue" | "tlistbits" | "spawnclean" | "regsettle" | "regextra") && MOVE_OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    if name == "twinskip" && TWINSKIP_OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    let list = LIST.get_or_init(|| std::env::var("MC_CP3_OFF").unwrap_or_default());
    !list.is_empty() && list.split(',').any(|t| t.trim() == name)
}

/// Counts a skip of RD80-CPU-3.
pub fn hit() {
    SLICE3_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    #[test]
    fn nothing_is_off_by_default() {
        // (the variable is not set in the test environment; `off` reads it once)
        if std::env::var_os("MC_CP3_OFF").is_none() {
            assert!(!super::off("notify") && !super::off("integ"));
        }
    }
}

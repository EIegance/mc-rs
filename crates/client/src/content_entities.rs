//! Entity variants of content packs on the client (ST-5): which variant a mob is (the server's synced data 30 holds its key `pack_id:name`), its
//! scale and its texture. The packs come from the join sync (`NetClient::content_packs`); this registry is what the entity code asks. Both
//! renderers (OpenGL and Vulkan) draw entities through the same model code, so the texture and the scale applied there are in both.
//!
//! Nothing here runs for a world without variants: the registry is empty, a mob has no variant key, and the draw takes the vanilla path.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use mc_content::entities::{self as ce};
use mc_core::entity::Entity;
use mc_core::variants::VariantTag;

/// The synced data slot that carries the variant key (the server's `tracker::VARIANT_DATA`).
pub const VARIANT_DATA: i32 = 30;

/// What the client knows of one variant.
#[derive(Clone, Debug)]
pub struct ClientVariant {
    pub name: String,
    pub scale: f32,
    /// The texture key the draw binds (`content:pack:name:<hash>`), when the variant has a texture.
    pub texture_key: Option<String>,
}

#[derive(Default)]
struct Registry {
    variants: HashMap<String, Arc<ClientVariant>>,
    /// Texture key -> PNG bytes.
    textures: HashMap<String, Arc<Vec<u8>>>,
}

fn registry() -> &'static RwLock<Registry> {
    static R: std::sync::OnceLock<RwLock<Registry>> = std::sync::OnceLock::new();
    R.get_or_init(|| RwLock::new(Registry::default()))
}

static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts the pack sets (`set_packs`): the client frees the GPU textures of the previous set when it changes.
pub fn epoch() -> u64 {
    EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// A short hash of some bytes (FNV-1a, 64 bit): a changed texture gets a new key, so a texture the GPU already holds is never stale.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Tests that set the (process-wide) registry hold this for their whole run.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The registry from the packs of a world (in order: a later pack's variant of the same key wins). An empty list empties it.
pub fn set_packs(packs: &[(String, mc_content::ContentPack)]) {
    EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut reg = Registry::default();
    for (_, pack) in packs {
        let (list, _problems) = ce::read_pack(pack);
        for e in list {
            let key = format!("{}:{}", pack.manifest.id, e.name);
            let texture_key = e.texture.as_ref().map(|png| {
                let tk = format!("content:{key}:{:016x}", fnv(png));
                reg.textures.insert(tk.clone(), Arc::new(png.clone()));
                tk
            });
            reg.variants.insert(key, Arc::new(ClientVariant { name: e.def.name.clone(), scale: e.def.scale, texture_key }));
        }
    }
    *registry().write().expect("the content registry") = reg;
}

/// The variant `key` names, if the client has its pack.
pub fn lookup(key: &str) -> Option<Arc<ClientVariant>> {
    registry().read().ok()?.variants.get(key).cloned()
}

/// The texture to bind for the variant `key`, if it has one.
pub fn texture_key(key: &str) -> Option<String> {
    lookup(key)?.texture_key.clone()
}

/// The PNG bytes behind a texture key made by this module.
pub fn texture_png(texture_key: &str) -> Option<Arc<Vec<u8>>> {
    registry().read().ok()?.textures.get(texture_key).cloned()
}

/// The scale to draw a variant mob at (1 for a mob without a variant or one this client does not know).
pub fn render_scale(tag: Option<&Arc<VariantTag>>) -> f32 {
    match tag {
        Some(t) => lookup(&t.key).map_or(t.scale, |v| v.scale),
        None => 1.0,
    }
}

/// A freshly built mob entity whose server data names the variant `key`: the variant's tag on it and its size (hitbox) scaled. A key this client
/// does not know (its pack did not arrive) leaves the mob as the plain base mob.
pub fn apply(e: &mut Entity, key: &str) {
    let Some(v) = lookup(key) else { return };
    let tag = Arc::new(VariantTag { name: mc_core::variants::intern(&v.name), scale: v.scale, active: true, ..VariantTag::inert(key) });
    let (base, living) = match e {
        Entity::PathMob(m) => (&mut m.base, &mut m.living),
        Entity::Bat(b) => (&mut b.base, &mut b.living),
        _ => return,
    };
    living.variant = Some(tag);
    if v.scale != 1.0 {
        let (x, y, z) = (base.x, base.y, base.z);
        base.set_size(base.width * v.scale, base.height * v.scale);
        base.set_position(x, y, z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_content::pack::Meta;

    fn png() -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&64u32.to_be_bytes());
        v.extend_from_slice(&64u32.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        v
    }

    fn pack(scale: f32) -> mc_content::ContentPack {
        let def = ce::EntityDef { name: "Cave Zombie".into(), base: "zombie".into(), texture: "cz".into(), scale, ..ce::EntityDef::default() };
        let extra = ce::pack_entries("cave_zombie", &def, Some(&png())).unwrap();
        mc_content::ContentPack::build(&Meta { name: "Deep".into(), ..Meta::default() }, "test", None, extra).unwrap()
    }

    /// The registry is process-wide: one test walks all of it.
    #[test]
    fn the_registry_follows_the_packs_and_a_mob_gets_the_variant() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_packs(&[]);
        assert!(lookup("deep:cave_zombie").is_none() && texture_key("deep:cave_zombie").is_none());
        set_packs(&[("deep.mcsp".to_string(), pack(1.5))]);
        let v = lookup("deep:cave_zombie").unwrap();
        assert_eq!((v.name.as_str(), v.scale), ("Cave Zombie", 1.5));
        let tk = texture_key("deep:cave_zombie").unwrap();
        assert!(tk.starts_with("content:deep:cave_zombie:"));
        assert_eq!(texture_png(&tk).unwrap().len(), png().len());
        // a changed texture is a new key
        let mut def = ce::EntityDef { name: "Cave Zombie".into(), base: "zombie".into(), texture: "cz".into(), ..ce::EntityDef::default() };
        def.scale = 1.0;
        let mut other = png();
        *other.last_mut().unwrap() ^= 1;
        let extra = ce::pack_entries("cave_zombie", &def, Some(&other)).unwrap();
        let p2 = mc_content::ContentPack::build(&Meta { name: "Deep".into(), ..Meta::default() }, "test", None, extra).unwrap();
        set_packs(&[("deep.mcsp".to_string(), p2)]);
        assert_ne!(texture_key("deep:cave_zombie").unwrap(), tk);
        // a mob built from the server's data
        set_packs(&[("deep.mcsp".to_string(), pack(1.5))]);
        let mut w = mc_core::world::World::new(false);
        let mut e = Entity::PathMob(Box::new(w.new_animal(mc_core::entity::MobKind::Zombie, 0.0, 70.0, 0.0)));
        apply(&mut e, "deep:cave_zombie");
        let Entity::PathMob(m) = &e else { panic!() };
        assert_eq!(render_scale(m.living.variant.as_ref()), 1.5);
        assert!((m.base.height - 1.8 * 1.5).abs() < 1e-5);
        // an unknown key leaves the mob alone
        let mut e = Entity::PathMob(Box::new(w.new_animal(mc_core::entity::MobKind::Zombie, 0.0, 70.0, 0.0)));
        apply(&mut e, "nobody:home");
        let Entity::PathMob(m) = &e else { panic!() };
        assert!(m.living.variant.is_none());
        assert_eq!(render_scale(None), 1.0);
        set_packs(&[]);
    }
}

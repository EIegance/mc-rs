use mc_core::entity::*;
#[test]
fn print_sizes() {
    use std::mem::size_of;
    let s = format!("SIZES Entity {} PathMob {} LivingBase {} EntityBase {} MobBase {} PlayerEntity {}\nSIZES nav {} goals {} targets {} mv {} look {} squid {} slime {} ender {} pigman {} ghast {} blaze {} tame {} vil {} witch {}\nSIZES loot {} horse {} effects {} dmd {}",
        size_of::<Entity>(), size_of::<PathMob>(), size_of::<LivingBase>(), size_of::<EntityBase>(), size_of::<MobBase>(), size_of::<PlayerEntity>(),
        size_of::<mc_core::world::ai::Navigation>(), size_of::<GoalSelector>(), size_of::<TargetSelector>(), size_of::<mc_core::world::ai::MoveControl>(), size_of::<mc_core::world::ai::LookControl>(),
        size_of::<SquidState>(), size_of::<SlimeState>(), size_of::<EnderState>(), size_of::<PigmanState>(), size_of::<GhastState>(), size_of::<BlazeState>(), size_of::<TameState>(), size_of::<mc_core::village::VillagerState>(), size_of::<WitchState>(),
        size_of::<Loot>(), size_of::<HorseState>(), size_of::<mc_jvm::hash_map::JavaHashMap<EffectInstance, i32>>(), size_of::<Option<mc_core::dmd_ext::DmdMobState>>());
    panic!("{s}");
}

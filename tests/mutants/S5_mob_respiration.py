"""S5: a mob's Respiration (the cows of oracle_respiration)."""
M_ = 'crates/mc-core/src/world/mobs.rs'
MUTS = [
    (M_, 'super::protection::update_breath_underwater(&l.equipment, l.breath, &l.random);', 'super::protection::update_breath_underwater(&[], l.breath, &l.random);'),
    (M_, 'super::protection::update_breath_underwater(&l.equipment, l.breath, &l.random);', 'super::protection::update_breath_underwater(&l.equipment[1..], l.breath, &l.random);'),
    (M_, 'super::protection::update_breath_underwater(&l.equipment, l.breath, &l.random);', 'super::protection::update_breath_underwater(&l.equipment[..4], l.breath, &l.random);'),
]

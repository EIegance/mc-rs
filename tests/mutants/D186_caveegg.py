"""D186: the spawn egg of damage 59 (cave spider) survivor of D172_rest.py, against oracle_caveegg (ScenarioCaveegg).

Run: python -I tools/scripts/mutate.py tests/mutants/D186_caveegg.py --test mc-server/oracle_caveegg -n 3
"""
MUTS = [
    # crates/mc-core/src/world/spawn_eggs.rs:68
    ('crates/mc-core/src/world/spawn_eggs.rs', '            59 => MobKind::CaveSpider,', '            60 => MobKind::CaveSpider,'),
]

"""twin_gate.py - front_to_back_diff.py with the translucent sort ON (screens.py forces it off for vanilla scenes, so the twin is never asked there).

    python -I tools/scripts/twin_gate.py --exe EXE --key twinskip --n 600 --gpu-culling off SCENE...
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import front_to_back_diff  # noqa: E402
import screens  # noqa: E402

screens.VANILLA_LOOK_ENV["MC_GFX_TRANSLUCENT_SORT"] = "on"
sys.exit(front_to_back_diff.main())

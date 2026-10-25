# Dynamic Mob Difficulty Rework

(to fix before starting. the current extension for mobs spawning only at level 0 doesn’t seem to take inconsideration the sky at night. at night time mobs on the surface don’t spawn so that needs fixed, also the server needs options to configure the mob cap (to eventually allow more mobs spawning), with also adding a new minecraft feature of separate mob caps for sky exposed mobs spawning and blocks overhead mob spawning,(this is to make mining and dungeons feel more dangerous than the surface, while still keeping above ground mob farms working fast))

Hostile mobs dynamically scale their difficulty based on the **current XP level of the player they are targeting**. Recalculate difficulty immediately whenever the target changes. Higher-level players cause mobs to gain modest attribute increases and unlock additional behaviors at configurable level thresholds.

- **Attribute scaling:** Gradually increase configurable attributes such as movement speed and attack damage. Use diminishing returns with a practical soft cap, so scaling becomes increasingly subtle around level 60 and beyond, without a hard cutoff.
- **Health:** Do not scale mob health. Preserve familiar vanilla hit counts and combat expectations.
- **Detection range:** Begin increasing the distance at which mobs detect and pursue players around level 20, scaling gradually with level.
- **Through-wall tracking:** Around level 25, allow mobs to track and path toward their target when the target is obstructed or out of line of sight. Avoid granting permanent knowledge of the player's exact location.
- **Parkour pathfinding:** Around level 30, enable mobs to attempt jumping over blocks and navigating obstacles to reach their targets. Use [https://github.com/barribob/mobs-attempt-parkour](https://github.com/barribob/mobs-attempt-parkour) as a reference where useful.
- **Creeper lunge:** Around level 35, allow creepers to perform a configurable forward lunge toward their target during their fuse, subject to a cooldown.
- **Skeleton burst fire:** Around level 45, allow skeletons to fire configurable three-shot bursts, with tunable timing and accuracy as appropriate.

These thresholds are initial defaults, not hardcoded values. Implement abilities only for applicable mob types, and preserve normal behavior when the relevant features are disabled.

## Server configuration

Put **all settings in a server-side configuration file**, including feature toggles, unlock thresholds, attribute scaling parameters and caps, detection and tracking settings, parkour behavior, creeper lunge parameters, skeleton burst parameters, and player exemptions.

Add clear comments directly above **every configurable variable** explaining what it controls, its units where applicable, and how changing it affects gameplay. Include sensible defaults and examples where useful. New settings should be configurable without requiring code changes.

## Player exemptions and commands

Add commands to exempt specific players from this difficulty system, remove exemptions, and list exempt players. Persist exemptions across server restarts, using **usernames only** to match the existing server's player identity model. Exempt players should experience vanilla mob behavior from this system, regardless of their XP level.

## Implementation requirements

First inspect the existing server architecture and integrate the system into the appropriate mob targeting, attribute, and AI logic. Avoid unnecessary changes to unrelated vanilla behavior. Ensure difficulty is always derived from the current target's current XP level, including when targets change during combat. Keep the implementation modular, performant, configurable, and testable. Add tests for scaling curves, threshold unlocks, target switching, exemptions, and disabled features where the existing test infrastructure supports them.
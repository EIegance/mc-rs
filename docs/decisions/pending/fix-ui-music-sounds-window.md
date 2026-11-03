# Music & Sounds is its own window (fix, 2026-11-03)

User (screenshot of the sound sliders inside the big Interface page): "the sound settings should just be their own window you open like modern Minecraft".

Decisions made here:

1. The nine `Sounds`-page rows move from `UiPage::Interface` / category "Sound" to a new `UiPage::Sounds` ("Music & Sounds"). It is not a tab of `UI_PAGES`, so the game's big screen has six tabs as before, and the Interface page loses its Sound category.
2. Options > "Music & Sounds..." opens `sound_screen.rs` (`SoundScreen`), a small screen of its own: the master slider full width under the title, the eight category sliders in two columns (registry order), Done returns to Options (Escape closes, as the other screens). No Defaults button and no tabs or search.
3. A slider's description (the registry hint) shows as a tooltip while the pointer rests on it; the other screens' description-beside-the-control layout does not fit this window.
4. The sound rows are no longer found by the Extensions search (its results cover the six tabs). Opening Music & Sounds from the search is not offered. Revisit if the user wants them searchable.
5. The launcher is unchanged: it still groups by `PageId::Sounds` (`place_of` now reports `UiPage::Sounds`). `--open ext:sounds` / `music` open the new window.
6. Live apply as before: `settings_screens::apply` and the same epoch refresh; the file is written on each move, and the options save on release.

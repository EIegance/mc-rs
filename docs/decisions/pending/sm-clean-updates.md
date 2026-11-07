# SM-CLEAN-UPDATES: "Clear old updates" on the Server Manager's Builds page

Decisions made by the builder (the brief settled the rest):

1. **Two places, one button.** "Updates directory" = (a) the Builds store `published/` (its `versions/<name>` suite folders and
   the `blobs/<sha256>` content files) and (b) the install's `updates/` folder (the signed `.mcu` bundles the server offers
   from). Per-server `updates/` folders (each profile's own) are NOT touched; the note in the dialog says so.
2. **Newest = highest version number** (`version_key`: digit groups, so 0.7.10 > 0.7.2), ties by build time, then name.
   The store's list order (by build time) is unchanged; only the clear uses the number.
3. **Kept version becomes current** (`current.txt`), so the host's manifest lists only it. Written first, then old
   folders and unlisted blobs are removed; `setup.exe` is left as it is.
4. **Only signed bundles are candidates.** A `.mcu` that does not verify with this program's key is never deleted.
   Unlisted `.part` files in `blobs/` count as garbage (only when named `<sha256>.part`).
5. **Plan, confirm, apply.** The button only computes the plan; the window lists it; "Delete" re-plans and refuses
   when the folders changed since the list was made. Button disabled while a publish runs.
6. **One version / one bundle = nothing planned**, not even stray blobs.

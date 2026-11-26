# HDR: HDR10 output + tonemap (QUEUE row HDR)

User 2026-11-25: "id prefer native hdr mapping to light shafts" (the light shafts rebuild is stopped). Scope chosen: **"HDR10 output +
tonemap"**: on an HDR monitor (Windows HDR on) the game outputs real HDR: the sun, lava, glowstone, fire, torch flames, lightning and the
end portal are really bright; everything else looks like today. A Max Brightness (nits) slider. SDR monitors: unchanged. Vulkan only.

## Settings (registry rows, Graphics > Shine, file `rust-graphics.txt`)

| key | control | default | apply |
|---|---|---|---|
| `hdr` | toggle "HDR" | off (graphics look features off by default) | restart (the frame's colour format is chosen when the renderer starts) |
| `hdr_paper_white` | slider "Paper White" 80-400 nits, step 10 | 200 | live |
| `hdr_max_nits` | slider "Max Brightness" 400-4000 nits, step 100, low notch "Auto" (0) | Auto = the display's peak when known, else 1000 | live |

| `hdr_gamma` | choice "SDR Gamma" 2.2 / sRGB (PT22-HDR) | 2.2 | live |
| `hdr_calibrate` | editor row "Calibrate HDR..." (PT22-HDR) | - | opens the calibration screen |

Env: `MC_GFX_HDR`, `MC_GFX_HDR_PAPER_WHITE`, `MC_GFX_HDR_MAX_NITS`, `MC_GFX_HDR_GAMMA`.

## PT22-HDR checklist (0.7.22 note: washed out, no contrast; wanted a calibration screen)

- [x] Base mapping reviewed: PQ, BT.709 -> 2020, scRGB scale, paper white in linear: correct. Cause of the flat look: the SDR range was decoded with the
  piecewise sRGB curve (shadows 1.4-5x lighter than on a gamma 2.2 monitor); now `hdr_gamma` 2.2 by default, sRGB selectable. SDR range never rolled off.
- [x] Unit tests: 2.2 / sRGB decode points, every 8-bit code at 80 / 200 / 400 nits equals paper white x (v/255)^2.2 through PQ and scRGB, primaries, push block.
- [x] Calibration screen (`client/src/hdr_screen.rs`): 1 Max Brightness (disc vanishes at the clip point, drawn by the pass in absolute nits), 2 Paper White
  (white panel + sample colours + ramp), 3 Shadows (near-black squares); SDR Gamma button on pages 2 and 3. See `docs/decisions/pending/pt22-hdr.md`.
- [ ] On an HDR screen (user): calibration steps below.

Calibration steps: Options > Graphics > Shine > HDR on, restart, then Calibrate HDR...: (1) raise Max Brightness until the disc disappears, back off until it
just shows; (2) set Paper White so the white panel looks like paper in the room, compare the colours with the SDR game, try SDR Gamma 2.2 / sRGB;
(3) with the right gamma the first dark squares are invisible and most others show; Done.

## Pipeline

1. `hdr` off (the default), or the GL renderer: nothing changes. The frame is drawn straight into the B8G8R8A8_UNORM swapchain as before
   (the screenshot gate pins it).
2. `hdr` on at start-up and the window surface lists an HDR colour space: the client draws the frame (world + GUI, every pass as today) into a
   per-slot **RGBA16F intermediate** instead of the swapchain image. Every pipeline is keyed on the frame's colour format already, so they are
   made for RGBA16F. The SDR picture keeps its values: 0..1 is what the 8-bit image held (the emulator's fragment output is clamped to 0..1
   in HDR mode, as a UNORM target clamps it).
3. **Highlights** (values above 1 = above paper white) come only from marked sources:
   - terrain: SHINE's per-texel emissive mask of the blocks atlas (lava, glowstone, fire, torch and redstone-torch flames, lit lamps, portal,
     lit furnace fire, jack o'lantern faces, end-frame eyes, powered redstone): `rgb += rgb * gain * mask * smoothstep(0.55, 1, max(rgb))`
     before the fog (dark texels and far, fogged lava stay as they are);
   - the emulator's draws flagged HDR-emissive by the client (`crate::hdr::emissive`, flag bit 31): the sun and lightning (colour clamped to
     0..1, x2, before the additive blend);
   - additive blending that adds up above 1 in RGBA16F (no UNORM clamp any more): the end portal's 16 layers, the sun over the sky.
4. **Final pass** (one full-screen triangle into the swapchain image, `render-vk/shaders/hdr.wgsl`, mirrored by `render-vk/src/hdr.rs`):
   - HDR10 (`A2B10G10R10` / `HDR10_ST2084`, preferred) or scRGB (`R16G16B16A16_SFLOAT` / `EXTENDED_SRGB_LINEAR`):
     SDR part: sRGB EOTF x paper white. Highlight: m = max(r,g,b) > 1 -> hue `c / m`, brightness from paper white to max (m = 2 reaches max);
     smooth roll-off of the max channel from 75 % of max to max; BT.709 -> BT.2020 and PQ (ST 2084) for HDR10, nits / 80 for scRGB.
   - HDR swapchain lost at run time (Windows HDR switched off, window moved to an SDR screen): the swapchain is SDR again and the pass writes
     the clamped 0..1 picture (it looks like SDR).
   - HDR metadata (`VK_EXT_hdr_metadata`, when the driver has it): BT.2020 / D65, max luminance = Max Brightness, MaxFALL = paper white.
5. Screenshots (F2, gate) in HDR mode read the intermediate clamped to 8 bits (the SDR look).

GPU cost: one full-screen pass (a texel load and ~40 ALU) per frame, only with HDR on.

## Checks done (2026-11-25, alpha)

- Unit tests: `render-vk/src/hdr.rs` (PQ points, sRGB EOTF, highlight curve and roll-off, hue, encodings, surface format choice, push block,
  half floats / readback, metadata), `client/src/hdr.rs` (option parsing, file entries).
- PC (RTX 4060 Ti, `tools/scripts/hdr_shots.py`, scene `shine_dark`): HDR off, offscreen vs window: 0 % of the pixels differ. HDR on: the log says
  `[render-vk] HDR output: HDR10 (PQ) (A2B10G10R10_UNORM_PACK32), the frame is RGBA16F`; its screenshot (the 8-bit clamp of the frame) looks the
  same, 7.5 % of the pixels differ by rounding (RGBA16F blending) and the lifted texels. Not seen on an HDR screen yet: the user's checklist below.

## Alpha limits (known)

- Auto Max Brightness = 1000 nits (no DXGI peak query yet; set the slider to your display's peak).
- The HDR row is shown on every display; without an HDR surface the log says why and the game draws SDR.
- Not lifted yet: the moon, held / dropped glowing items, fire on burning mobs, flame and lava particles, the lean (low tier) terrain shader,
  the GL-path terrain. Enchant glint and other additive effects may go slightly above paper white (they add up unclamped in RGBA16F).

## User test checklist (HDR monitor, Windows HDR on)

1. Options > Graphics > Shine > HDR: On. Restart the game. The console / log shows `[render-vk] HDR output: HDR10 (PQ)` (or `scRGB`).
2. Daytime, look at the sun: the disc is much brighter than white clouds and the GUI; the sky around it looks as before.
3. Night: lava pool, glowstone, torches, a lit furnace, a jack o'lantern: the bright parts glow brighter than paper; dark parts of the
   textures look as before. Fogged lava far away does not glow through the fog.
4. GUI, chat, inventory, menus, white wool, snow: same brightness as SDR at the matching Windows SDR brightness (no washed-out or dark look).
5. Paper White slider: 80 -> 400 changes the whole picture's brightness live. Max Brightness: 400 -> 4000 changes only the highlights, live.
6. Thunderstorm lightning and an end portal are bright highlights.
7. Turn Windows HDR off while in game (Win+Alt+B): the game keeps running and looks like SDR; on again: HDR comes back.
8. HDR off + restart: the picture is today's SDR picture.
9. F2 screenshot with HDR on: a normal SDR image.
10. Report: the monitor, the GPU, the log line of step 1, anything too bright / too dim (which block), banding in the sky.

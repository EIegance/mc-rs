# LATHE-VIDEO (QUEUE row 92): video files and long sounds in the Disc Lathe

Branch: worktree-agent-ae770e4d44c054e60. No new setting (the lathe is Custom Art's; limits come from the server's `Hello`). No COMPAT bump (no packet,
item or world change; the uploaded disc is the same canonical Ogg Vorbis).

What was already there (LATHE-UI): the waveform strip with two handles, the longest-disc cap, Preview from the window, Write.
What this adds: video containers, Opus, the window slide, fit-to-size, progress / cancel.

Decisions (the spec did not settle these):
1. **Containers**: MP4 / M4V / MOV (isomp4, was there) and MKV / WebM (symphonia `mkv` feature, new crate `symphonia-format-mkv`, MPL-2.0, in Cargo.lock).
   The first audio track that can be decoded is used; the picture is never decoded.
2. **Opus** (the usual WebM / MKV sound; symphonia 0.5 has no decoder): decoded with `unsafe-libopus`, already in the tree for voice chat. Mono and stereo only
   (surround Opus: "cannot read this sound format"). Other undecodable codecs (AC-3, ALAC, MP2 ...) give the same message with the codec's name.
3. **No audio track**: "the video has no sound track the Disc Lathe can read" (an MP4 whose sound is in a codec symphonia does not parse looks the same).
4. **Too big after encoding**: the Vorbis quality goes 0.4, 0.3, 0.2, 0.1, 0.0, -0.1 and then the same in mono; a binary search over that ladder keeps the best
   step that fits (at most ~6 encodes). **No resampling step**: the server accepts only 44.1 / 48 kHz Ogg, so the rate stays 44.1 kHz (the brief said "if
   needed resample"). The lathe says "Compressed to fit" (and "(mono)") in place of the range text while that disc is the selected one, and again after "Written!".
   Over the limit even at the smallest step: "choose a shorter part".
5. **Too long**: the window of the allowed length is the lit range on the existing strip; it now also slides when dragged by its middle (the edges still take the
   handles). A file longer than a disc says "Drag to choose a part" until the window is moved. The strip analyses up to 3 hours (was 30 minutes) so a film's
   whole sound can be chosen from; a video file may be up to 16 GiB (sound files stay at 200 MB: the demuxer skips the picture).
6. **Progress / cancel**: reading shows a percentage (when the container gives its length) or the seconds read; the Choose button reads "Cancel" while the lathe
   works and stops the worker (checked per packet and between encodes). A decoder panic on a damaged file is an error line, not a stuck lathe.
7. **Decoding a late part**: the part before the window (minus one second of lead-in) is dropped while decoding, so a window at 2:50:00 of a film does not hold
   the whole sound in memory. It is still decoded from the start (no seek), which takes a while for a film (see the progress line).

Open: no AAC video fixture in the tests (no encoder; the AAC decoder is symphonia's and was there); PCM in MP4 / MKV and Opus in WebM stand for the demuxers.

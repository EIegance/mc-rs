# SERVER-PAUSE: the user's answers (2026-11-27)

Context: the user will self-host the dedicated server on a headless Ryzen 5950X Linux PC (16-32 GB) and wants near-zero power when nobody plays.

- What stops: ticking only. The process stays loaded (RAM is fine); no machine sleep.
- When: after 5 minutes with no players (default `pause-when-empty-seconds=300`; 0 = off).
- Before pausing the world is saved (like `save-all`).
- While paused the network keeps answering the server list and logins; the first login (or a console command that needs the world) resumes ticking at once.
- Time does not pass while paused (like modern vanilla's pause-when-empty).
- The default is on (300): the user's choice.
- Console line on pause and on resume; the Server Manager shows "Paused (no players)".
- Idle cost target while paused: under about 1 s of CPU over 5 minutes, under about 10 wakeups a second (server process); mc-agent: fix obvious busy loops only.

# vm-akamai: decisions (2026-11-23)

- **akamai floor 10 GB** (brief said ~30): 151 GB free - 52 GB goldens = 87 GB; a new test target dir books 75 GB, so a 30 GB floor
  made the VM unable to start any job. With 10 GB exactly one agent target fits. Risk: sccache (cap 40 GB from env.sh) + goldens +
  a 70 GB target can exceed the disk; `remote.py gc --vm akamai` / clean-agent after jobs.
- **akamai goldens came from oracle, not civo** (civo under load 60+ gave 3.5 MB/s with ionice; oracle 77 MB/s). Names md5-identical to
  civo's 1165 (oracle has 1166: one extra file). Temporary key pair removed from akamai, civo and oracle.
- **Job limits lowered** (coordinator): civo 14 -> 8, oracle 1 slot x 10 (was 2 x 10), akamai 1 x 3, ovh 1 x 8 (`OVH_SLOTS`).
- **Selection** (remote.py `allowed_vms` / `overflow_pool` / `choose_vm`): AUTO_TIER civo, ovh, oracle, akamai; small VMs (`"small"`)
  take LIGHT jobs first (`job_size`: `-p` of 1-2 crates without client / render-vk / render-gl; `-k` tests only on a warm target);
  a HEAVY job goes to a small VM only when every big VM is full AND the target dir is warm there. When all are full, queues rank
  weighted (akamai weight 4). Affinity: stay on the VM with the warm target unless its slot is busy while another is free (this
  replaces QUEUE_SLACK); `last_vm` per agent in the probe cache breaks ties.
- **OVH is blocked**: ubuntu@135.148.170.55 was reachable, sdb was formatted (label mcrsdata, mounted /data, /home and /tmp bind-mounted,
  ufw on), then during the apt install the host key CHANGED and the ovh_build key is now rejected (publickey). Probably the user's resize /
  reinstall; not verified, strict host checking left on, known_hosts untouched. The row, AUTO_VMS / GOLDENS_VMS entries and tests are in;
  an unreachable VM simply "does not answer" in auto. To finish: confirm the VM, re-add the key, `ssh-keygen -R`, then the setup steps of
  docs/CLOUD.md (user ubuntu; apt list; `git init ~/mc-rs`; `remote.py sync HEAD --vm ovh`; `cloud_setup.sh -j 8`; goldens rsync from oracle).
- Not done: sccache cap for akamai; llvm-mingw pre-install (cross_build installs it on first use).

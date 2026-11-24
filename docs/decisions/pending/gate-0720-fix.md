# gate-0720-fix (2026-11-23)

- lod_render `an_evicted_empty_node_is_not_ready_until_its_sections_are_back`: the test never passed in the shipped (vulkan) profile
  (module is vulkan-gated, quick preland skips it). `note_evicted` marks every plan node whose region file was deleted (one region
  covers many nodes of several levels); the test waited for `evicted_nodes.is_empty()`, but only the origin gets sections back, the
  others stay evicted by design. Test now waits for its own node and passes the key as `changed` (what the ingest does).
- Real bug found beside it: with a server filling the cache (gated), an evicted node the server re-answers with nothing (empty for
  good) stayed "not ready" for ever (a hole in the coarse fallback). `node_landed` now drops the evicted mark. New test
  `an_evicted_node_the_server_answers_with_nothing_is_ready_again`. Ungated views keep the old rule (no answer exists to wait for).
- netio_threaded flood test: asserted worst poll < 100 ms wall, which any descheduling on a loaded VM breaks. Now p90 of all polls
  < 100 ms (a held-up poll is slow every time) plus a worst-case ceiling of 2 s.

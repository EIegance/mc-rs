# Oracle suites, one file each

`tools/scripts/oracle.py` merges every `*.json` here into its suite table (`WORLDS`). A new PlayerProbe scenario
adds `oracle/suites/world<name>.json`:

```json
{"world<name>": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 200 <name>", "boot": true,
                 "spawn-animals": "true", "spawn-monsters": "false"}}
```

and its probe code as `oracle/java/server-src/oracle/Scenario<Name>.java` (see `Scenario.java`). Parallel slices then
touch no shared file.

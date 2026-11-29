# The app and the web
What the app fetches from sites: missing maps, SourceJump runs and start zones, Momentum leaderboards and runs. Only public data is read; requests carry a generic User-Agent and nothing about the user. Data lands in `data/` and the games' `maps` folders and is never uploaded.

**Key files:** `app/src/maps/` (`mod.rs` the queue's map rows and the one-at-a-time downloader, `fastdl.rs` CS:S, `tf2_archive.rs` TF2, `momentum.rs` Momentum, `plain.rs` a checked plain download), `sourcejump.rs` (the run box), `momentum/` (`api.rs` Momentum's API, `mod.rs` the leaderboard, `folders.rs` the game's replay folders and a run's info file), `app/ui/momentum_board.slint`.

## Missing maps
- The row says where the map is and its size; looked up by itself (`map_site` in the runner's game profile), downloaded **only on the user's click**, one at a time, only into our game folder (`css/cstrike/maps`, `tf2/tf/maps`, `momentum/momentum/maps`; never the real install). A failure leaves nothing half-written.
- CS:S: fastdl.me's list (cached a day in `data/fastdl/`), `.bsp.bz2` unpacked as it arrives, SHA-1 and size from the list.
- TF2: the TF2 map archive (maps.mevl2.duckdns.org), one size request per map; no checksum there, so the size and the file's `VBSP` start are checked.
- Momentum: `GET api.momentum-mod.org/v1/maps/<name>?expand=currentVersion` gives the current version's `downloadURL` (cdn.momentum-mod.org) and `bspHash`, the file's SHA-1 (checked against the install's bhop_space); size by a HEAD request.
- DoD:S and HL2DM have no map site yet: the row says where to put the map.

## The run box (RUN FROM THE WEB)
- Digits or a `*.sourcejump.net/runs/<id>` link: a SourceJump run, `GET /v1/runs/<id>` and `/v1/replays/<id>` into `data/beta/run<id>.replay` with `run<id>.json`.
- A race's map: its start zone, `GET /v1/maps/<map>/zones` (`race_start.rs`, `race.md`): only the map's name goes out.
- Anything else that is a map name or a `*.momentum-mod.org/maps/<name>` link: a Momentum map. Its leaderboard opens over the queue: the main track's ranked and unranked boards (hidden ones left out), `‹ ›` steps through game mode and style (names as Momentum's site gives them), 20 runs a page (More runs). A click on a run downloads `cdn.momentum-mod.org/runs/<replayHash>` (the `.mtv` itself; the hash is its SHA-1, checked, and it must start `MMTV`) into `data/momentum/<map>-<player>-<hash start>.mtv`, with a `.json` beside it (rank, mode, style, time) for the queue row, then queues it like a dropped file. The board closes so the row (and a missing map's Download) shows; the map name stays in the box to pick another.
- Momentum's API (read 2026-11-20): no sign-in; 20 requests a second and 200 a minute (`x-ratelimit-*`); the app makes one per click. Leaderboard: `/v1/maps/<id>/leaderboard?gamemode=&style=&trackType=0&trackNum=1&take=&skip=`, `totalCount` and runs with `rank`, `user.alias`, `time`, `replayHash`.
- When Momentum is installed (found as the runner finds it), "Momentum's replays: yours · watched" open the install's `momentum/momtv/local` (your runs) and `momtv/online` (runs watched in the game, a folder per map ID) in the file manager, read only; drop or add files from there.

## Checking it
- Test steps (`test_script.rs`): `run <id, link or map>`, `until board`, `mom [n]`, `mom-board <-1|1>`, `mom-add <n>`, `mom-more`, `mom-close`, `mom-folder <0|1>`, `map <n>`, `until <n> download|ready`, `rows`. The API tests: `cargo test -p srl-render-app -- --ignored` (talks to the sites).

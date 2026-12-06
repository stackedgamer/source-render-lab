# Momentum replays: the .mtv format and reading its frames
Each tick's position, buttons and velocity from a `.mtv` give Momentum renders their overlays and the app's timeline: `runner/src/momentum/` (`stream.rs` the layout, `props.rs` the property sizes, `decode.rs` one frame, `frames.rs` every tick), `Track::from_mtv` (`overlay/data.rs`).

## The format (`engine.so`'s `CMomentumTV`; sizes from the Playtest `server.so` and the replays)
- Format 1 (older runs) reads the same; one byte fewer before the stats.
- File header: as `file.rs` (0x79 the mode, by `client.so`'s table: 1 surf, 2 bhop, 3 bhop HL1, 4-6 climb, 7 RJ, 8 SJ, 9 ahop, 10 conc, 11-13 defrag CPM/VQ3/VTG), then at 0xb5 the counts: u32 seek points, u32 templates, u8 classes, u8 temp entity classes, u8 sounds. Then the run's stats (JSON), then `00 'LZMA'`: u32 unpacked size, u32 packed size, 5 property bytes, raw LZMA1 data.
- Unpacked, in order:
  1. u16 n, u32 tickrate, the run's events (timer start, each stage, the finish; ticks as u32); the class table starts at byte 7n - 4.
  2. Classes: u8 id, name\0, u8 count, that many property names\0 (only the properties the replay records, in index order). Then temp entity classes (u8 id, name\0) and sound names (name\0).
  3. Templates: u32 total bytes, then each: u32, varint number, UBitVar class, u16 data length in bits, the entity data (as in a frame), byte-aligned.
  4. Seek points: u32 tick, u32 keyframe offset, u32 frame offset each. The first is tick 0 and its frame is tick 0's; later ones point at the frame after their tick.
  5. u32 keyframes length, the keyframes (creating every entity alive then); u32 frames length, then one frame per tick to the end of the stream.
- A frame, byte-aligned, bits low first (`ubv`: Valve's UBitVar, 6 bits whose top two add 0/4/8/28; `varint`: protobuf's, read bitwise):
  1. 1 bit, ignored.
  2. 1 bit: entities created; then ubv n and n x (varint template, varint entity, varint serial).
  3. ubv n, n x ubv entity: the entities with data this tick. For each: ubv count, count x (6-bit property index, and for a property written by element, its element number), then the values in that order. Indices come in any order; full data has up to 114.
  4. 1 bit: entities removed; then ubv n and n x ubv entity.
  5. 4 x (1 bit; if set, a message): temp entities, sounds (1 message: varint type, varint length, bytes), then two lists (ubv n messages each).
- Property sizes (`props.rs`): the SendProps' (ints their bits, floats 32 unless quantized, vectors 3x, handles 23, the player's origin two floats and one, other entities' cell coordinates 5 + 5 bits a component, except a spinning brush's (`CFuncRotating`, bhop_together): Source's bit coordinates with a 16-bit whole part (Source's: 14), its three angles 13 bits each, projectiles' (`DT_MomExplosive`) rotation 6 bits a component, strings a 9-bit length and bytes), except, measured: 33 for tick properties and some game times (the knife's smack, the conc's timers, a dissolve's start; not the weapons' attack and idle times); model indexes 32 (hashes, the same across replays of a map); the timer's state 8 and run time 72; the view model's sequence 16. By element: UtlVectors (a zone's track ids, render modes, `m_bCanSwitchPrimaryTimer`, render points) have element 0 their length (3 bits; 7 for the 64 render points) and items after it; `m_hMyWeapons` is a fixed array of 64 23-bit handles, `m_iReserveAmmo` one of 32-bit counts (newer replays); element numbers are UBitVars, except `m_hViewModel`'s (2 handles), which are 2 bits.
- Buttons: Source's IN_* bits. The timer entity's state: 1 in the start zone, 2 running, 3 finished; the start is its last change to 2.

## Reading past a frame it can't read
No local replay has one. The reader looks forward, byte by byte, for an offset whose frames, each read in full, chain exactly onto the next seek point's frame (or the stream's end), which gives its tick; it keeps the one losing the fewest ticks, holds position, buttons and velocity until then and lists those ticks in `Ticks::unread`. The check (`render.rs`, a note in the log and results) and the app's clip card (a short line, its ? the full story: `info_text.slint`) name the stretches inside the clip. Entities: those known, updated from that seek point's keyframe. A value the lost frame changed stays stale until set again. Offsets inside the lost frame can chain too: extra ticks lost, never shifted (in 2 of 676 spoilt frames one stood in for the next tick).

## Checked
- 27 replays, every mode with runs (climb has none): surf x2, bhop x11, bhop HL1 x2, RJ x2, SJ x2, ahop (df_kool_airflow), conc x2, CPM (df_maroonbox), VQ3 x2, VTG x2; four are format 1. Tests (`frames.rs`, `decode.rs`): every tick read, none unread, the frames ending with the stream and on each seek point; the timer starts on the header's start event and runs its time to within a tick; the recorded velocity's top equals the stats' top speed to 0.1 u/s.
- Position steps agree except where the map moves the player: teleports and conc_cascade's pushes (2494 u/s while the velocity is 0, then 463).
- Every template fills its stored bit length exactly; each new property occurs in them or in frames.
- Spoilt frames across the bhop_space record, df_kool_airflow (rockets) and sj_sacrifice (stickybombs): each costs exactly its own tick.
- The overlay against the picture frame by frame (bhop_fly_ninja rank 1, the game's HUD on, Linux and a 3.5 fps Windows render): the speed changes on the same frame as Momentum's speedometer, or a frame before it (the HUD shows a tick late). Leaving the start zone the HUD shows 0 for three ticks (the recorded velocity) while the player already moves (bhop_together's boost: ours 157, 788, 1010). The speed overlay uses position steps; `Ticks::velocity` is what the stats measure.
- The record: 51/50 strafe presses (stats: 100 strafes). A 720p render of bhop_space rank 2: the timer at 0 in the start zone, counting from the start tick; speed and keys follow the run.

## Not known yet
- Climb (modes 4-6): no runs to test (every kz leaderboard was empty).
- Never seen, from the SendProps: the shotgun's `m_fInSpecialReload`, the dissolve's `m_flFadeInStart`, the DF weapons and projectiles beyond the rocket. Which dissolve time has the 33rd bit (templates fix the total; `m_flStartTime` guessed).
- The player's full-data-only sizes (`m_vecMinsPreScaled`/`m_vecMaxsPreScaled` 96, `m_nBody`, `m_clrModel*` 32) fit as a whole only. The view model's 8 extra bits: its sequence or its parities.

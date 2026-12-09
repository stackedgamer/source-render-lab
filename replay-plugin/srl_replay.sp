// Source Render Lab: plays a shavit replay (format 12, as SourceJump serves it) on a
// bot, and puts every human in first person on that bot, for video rendering.
//
// Server commands (sent over rcon by the render script):
//   srl_replay_load <file> [file ...]  read the replays (paths relative to the game folder):
//                              the first is followed, the others play beside it on more bots
//   srl_replay_line_up <tick> [tick ...]  where each runner is when the race starts (srl_replay_ghosts.sp)
//   srl_replay_ghost_look <runner> <r> <g> <b> <alpha>  how another runner is drawn
//   srl_replay_prepare [frame] put the bot (and the spectating camera) on a frame and hold it there
//   srl_replay_start [frame]   start playback, from the prepared frame or the given one (default 0)
//   srl_replay_stop
//
// Playback follows shavit's own replay bots: the bot is in noclip, and each
// tick its velocity is set so it reaches that tick's recorded position. Moving
// it by velocity rather than teleporting keeps the client's interpolation, so
// the motion is smooth between ticks.
//
// When the server runs at the replay's tickrate (the srl_tickrate Metamod plugin
// makes the listen server honour -tickrate), each server tick plays exactly one
// recorded tick. Otherwise playback follows game time: each server tick moves a
// playhead by tick interval x replay tickrate, and the bot goes to the position
// between the two nearest recorded ticks.
//
// Noclip makes no footsteps, so the plugin plays them the way the game's
// movement code does: one when the player jumps (leaves the ground), at full
// volume, and one when they land from a fall of 350 units/s or more (0.85, or
// 1.0 above 580), alternating left and right foot. The sound is the step sound
// of the surface under the player: the texture the ground trace hits, its
// material's $surfaceprop, and that surface's stepleft/stepright game sounds
// from scripts/surfaceproperties*.txt; the game sound picks one of its samples
// at random. All of it is worked out when the replay is loaded. (shavit hooks
// the engine's footstep code instead, which needs DHooks.)
//
// The bot gets the recorded buttons except attack and reload, so it never swings
// or shoots and makes no weapon sounds (some replays hold attack all the way).
// Replays don't record the weapon, so srl_replay_weapon <name> (e.g. usp) gives
// the bot that weapon to hold; srl_replay_weapon_fire 1 also passes attack and
// reload through and keeps its clip full: for maps where the player shoots
// buttons or boosters (bhop_badges).
//
// Map teleporters (trigger_teleport) ignore the bot, as with shavit's replay
// bots: the noclip bot can brush a fall-reset trigger the player only passed
// over, and the map then moves it for a tick (a one-frame flash elsewhere in
// the map on waterfall_ez at 56.85 s). The bot follows the recorded positions,
// so where the player was teleported the replay moves it anyway.
//
// More replays of the same map play on more bots beside the followed one,
// lined up on the moment their timers started, drawn see-through in a colour
// each (srl_replay_ghosts.sp).
//
// Noclip plays no jump animation either: at each recorded jump the plugin sends
// the game's jump animation event, and keeps the bot's ground flag as recorded
// so the jump pose ends on landing (srl_replay_body.sp).

#include <sourcemod>
#include <sdktools>
#include <sdkhooks>

#pragma semicolon 1
#pragma newdecls required
#pragma dynamic 262144 // file buffers for the material and surface scripts

public Plugin myinfo = {
	name = "srl_replay (Source Render Lab)",
	author = "Source Render Lab",
	description = "Plays a shavit replay on a bot for rendering",
	version = "0.1",
	url = ""
};

#define FRAME_CELLS 10        // position x3, angles x2, buttons, flags, move type, mouse, keys
#define TELEPORT_DISTANCE 64.0 // farther than this from the recorded position: teleport instead
#define MAX_RUNNERS 63         // replays played together: the followed one and the others (srl_replay_ghosts.sp); 64 player slots, one the player's
char g_LoadPaths[MAX_RUNNERS][PLATFORM_MAX_PATH];  // the files srl_replay_load reads, the followed one first

ArrayList g_Frames;
char g_Map[PLATFORM_MAX_PATH];
float g_Tickrate;
int g_PreFrames;
int g_RunFrames;
int g_PostFrames;
float g_TimerStart; // where the run's timer started, in recorded ticks (ReadReplay)
int g_Frame = -1; // recorded tick the playhead is on; -1 when not playing or finished
bool g_Playing;   // from Begin to srl_replay_stop: the other runners play on after the followed one finishes
float g_Playhead; // position in recorded ticks; whole numbers when g_Exact
bool g_Exact;     // server and replay tickrates match: one recorded tick per server tick
bool g_Hold;      // prepared: stay on g_Frame until srl_replay_start
int g_StepSide;   // 0: the next step is the left foot
int g_StartFrame;     // for srl_replay_status: where playback started,
int g_LastFrame;      // the last recorded tick played (g_Frame is -1 once finished),
int g_StartTick;      // the server tick then,
float g_StartTime;    // and the game time then
int g_RunCmds;        // how many of the bot's commands we've handled since
// The armed command (the movie) can run this many ticks after playback starts,
// which shifts the picture earlier against the replay. With
// sv_clockcorrection_msecs 0 the picture is already 0-8 ms behind, so 0.
ConVar g_MovieDelay;
ConVar g_Weapon;
ConVar g_WeaponFire;
int g_WeaponClip = -1;  // the clip the given weapon came with, kept full
bool g_WeaponGiven;     // a weapon was given: with srl_replay_weapon "" again, back to the knife
// Footsteps written to a file when playback is armed, for render-replay.sh to
// mix into the recorded audio at their exact times (runner/src/replay/steps/). Steps
// played in the game land anywhere from 10 ms early to about 50 ms late.
ConVar g_StepsFile;
ConVar g_StepsInGame;
ConVar g_FallDamage;
bool g_StepsWritten;  // the file has this playback's steps: don't play them in the game
// The host_framerate to raise to before the clock starts (srl_replay_arm): the
// wait for the start tick runs at one game frame per tick, cheap, and only the
// last RAMP_TICKS + PLACE_TICKS run at the render's rate.
ConVar g_Framerate;
int g_Blocked;  // map teleporters kept off the bot

// Footsteps, per recorded frame: STEP_SURFACE, the index of the surface in
// g_StepSurfaces (-1: no step on this frame), STEP_VOLUME, and
// STEP_FALL_DAMAGE (1: a landing that hurts, which plays the fall-damage sound).
ArrayList g_Steps;
#define STEP_SURFACE 0
#define STEP_VOLUME 1
#define STEP_FALL_DAMAGE 2
ArrayList g_StepSurfaces;  // surface names, as in surfaceproperties
StringMap g_SurfLeft;      // surface -> its stepleft game sound
StringMap g_SurfRight;     // surface -> its stepright game sound
StringMap g_SurfBase;      // surface -> the surface it inherits from
StringMap g_MaterialSurf;  // material -> its $surfaceprop ("" if none)

// Thresholds from the game's movement code (CheckFalling).
#define FALL_PUNCH_THRESHOLD 350.0
#define MAX_SAFE_FALL_SPEED 580.0
// Above MAX_SAFE_FALL_SPEED the game hurts the player and plays
// FALL_DAMAGE_SOUND only if they lose at least 1 HP: from above 584 u/s,
// measured in the game (docs/replays.md).
#define FALL_DAMAGE_SPEED 584.0
#define FALL_DAMAGE_SOUND "Player.FallDamage"

int g_Bot;

// ---- The other runners (srl_replay_ghosts.sp) ----
#include "srl_replay_ghosts.sp"

// Round starts since the plugin loaded: the runner waits for the round that
// its mp_restartgame starts (the bot respawns in it) instead of a fixed pause.
int g_Rounds;

public void OnRoundStart(Event event, const char[] name, bool dontBroadcast)
{
	g_Rounds++;
}

Action Cmd_Rounds(int args)
{
	PrintToServer("[srl_replay] rounds started: %d", g_Rounds);
	return Plugin_Handled;
}

public void OnPluginStart()
{
	HookEvent("round_start", OnRoundStart, EventHookMode_PostNoCopy);
	RegServerCmd("srl_replay_rounds", Cmd_Rounds, "srl_replay_rounds: how many rounds have started since the plugin loaded");
	RegServerCmd("srl_replay_load", Cmd_Load, "srl_replay_load <file> [file ...]: read shavit replays (format 12), the first followed");
	RegServerCmd("srl_replay_load_race", Cmd_LoadRace, "srl_replay_load_race <n>: srl_replay_load of the n files the runner copied (data/render.replay, render2.replay, ...), for races too long for one command line");
	RegServerCmd("srl_replay_prepare", Cmd_Prepare, "srl_replay_prepare [frame]: hold the bot on a frame, ready to start");
	RegServerCmd("srl_replay_start", Cmd_Start, "srl_replay_start [frame]: play the loaded replay on the bot");
	RegServerCmd("srl_replay_arm", Cmd_Arm, "srl_replay_arm <tick> [command]: on that server tick, start the held replay and run the command (e.g. startmovie) in the same frame");
	RegServerCmd("srl_replay_stop", Cmd_Stop, "srl_replay_stop: stop playback");
	RegServerCmd("srl_replay_status", Cmd_Status, "srl_replay_status: playback progress against game time");
	RegServerCmd("srl_replay_bot_team", Cmd_BotTeam, "srl_replay_bot_team: make the bots join a team this map has spawn points for (run before they're added)");
	RegServerCmd("srl_replay_line_up", Cmd_LineUp, "srl_replay_line_up <tick> [tick ...]: each runner's recorded tick at the race's start (after srl_replay_load)");
	RegServerCmd("srl_replay_line_up_at", Cmd_LineUpAt, "srl_replay_line_up_at <runner> <tick> [tick ...]: srl_replay_line_up from that runner on (1: the followed one), for races too long for one command line");
	RegServerCmd("srl_replay_ghost_look", Cmd_GhostLook, "srl_replay_ghost_look <runner 1-63> <r> <g> <b> <alpha>: how a runner is drawn see-through (1: the followed one)");
	RegServerCmd("srl_replay_observe", Cmd_Observe, "srl_replay_observe [<tick> <runner> ...]: from these recorded ticks of the followed run, the player watches that runner");
	g_MovieDelay = CreateConVar("srl_replay_movie_delay", "0", "Server ticks after an armed playback starts that its command (the movie) runs", _, true, 0.0);
	g_Weapon = CreateConVar("srl_replay_weapon", "", "Empty: the bot never attacks or reloads (no weapon sounds). A weapon (usp, deagle, knife, ...): the bot holds it");
	g_WeaponFire = CreateConVar("srl_replay_weapon_fire", "0", "1: with srl_replay_weapon, the bot gets the recorded attack and reload buttons and its clip is kept full (booster maps)", _, true, 0.0, true, 1.0);
	g_StepsFile = CreateConVar("srl_replay_steps_file", "", "A file (relative to the game folder) that srl_replay_arm writes the footsteps from the held frame on to; empty: none");
	g_StepsInGame = CreateConVar("srl_replay_steps_in_game", "0", "1: also play the footsteps in the game when they're written to the file (to compare)");
	g_FallDamage = CreateConVar("srl_replay_fall_damage", "0", "1: a landing that would hurt plays the fall-damage sound instead of its footstep (servers without godmode)", _, true, 0.0, true, 1.0);
	g_Framerate = CreateConVar("srl_replay_framerate", "0", "The host_framerate srl_replay_arm raises to before the clock starts; 0: leave it");
	g_GhostSound = CreateConVar("srl_replay_ghost_sound", "0", "The other runners' footsteps, as a share of the followed one's volume; 0: silent (set before srl_replay_load)", _, true, 0.0, true, 1.0);
	g_GhostVanish = CreateConVar("srl_replay_ghost_vanish", "0", "1: another runner vanishes past their last frame; 0: they stand on it", _, true, 0.0, true, 1.0);
	int entity = -1;
	while ((entity = FindEntityByClassname(entity, "trigger_teleport")) != -1)
	{
		HookTeleporter(entity);
	}
}

public void OnMapStart()
{
	delete g_MaterialSurf;
	g_MaterialSurf = new StringMap();
	SpawnPointsForRunners();
}

public void OnEntityCreated(int entity, const char[] classname)
{
	if (StrEqual(classname, "trigger_teleport"))
	{
		HookTeleporter(entity);
	}
}

void HookTeleporter(int entity)
{
	SDKHook(entity, SDKHook_StartTouch, TeleporterStartTouch);
	SDKHook(entity, SDKHook_Touch, TeleporterTouch);
	SDKHook(entity, SDKHook_EndTouch, TeleporterTouch);
}

bool IsBot(int client)
{
	return client >= 1 && client <= MaxClients && IsClientInGame(client) && IsFakeClient(client);
}

Action TeleporterStartTouch(int trigger, int other)
{
	if (!IsBot(other))
	{
		return Plugin_Continue;
	}
	g_Blocked++;
	PrintToServer("[srl_replay] kept map teleporter %d off the bot (frame %d, tick %d)", trigger, g_Frame, GetGameTickCount());
	return Plugin_Handled;
}

Action TeleporterTouch(int trigger, int other)
{
	return IsBot(other) ? Plugin_Handled : Plugin_Continue;
}

Action Cmd_Load(int args)
{
	if (args < 1 || args > MAX_RUNNERS)
	{
		PrintToServer("[srl_replay] usage: srl_replay_load <file> [file ...] (up to %d; the first is followed)", MAX_RUNNERS);
		return Plugin_Handled;
	}
	for (int i = 0; i < args; i++)
	{
		GetCmdArg(i + 1, g_LoadPaths[i], sizeof(g_LoadPaths[]));
	}
	LoadRunners(args);
	return Plugin_Handled;
}

Action Cmd_LoadRace(int args)
{
	int n = args == 1 ? GetCmdArgInt(1) : 0;
	if (n < 1 || n > MAX_RUNNERS)
	{
		PrintToServer("[srl_replay] usage: srl_replay_load_race <n> (1-%d)", MAX_RUNNERS);
		return Plugin_Handled;
	}
	for (int i = 0; i < n; i++)
	{
		if (i == 0)
		{
			strcopy(g_LoadPaths[i], sizeof(g_LoadPaths[]), "data/render.replay");
		}
		else
		{
			FormatEx(g_LoadPaths[i], sizeof(g_LoadPaths[]), "data/render%d.replay", i + 1);
		}
	}
	LoadRunners(n);
	return Plugin_Handled;
}

// The n files in g_LoadPaths: the first followed, the others the race's ghosts.
void LoadRunners(int n)
{
	float time;
	ArrayList frames = ReadReplay(g_LoadPaths[0], g_Map, sizeof(g_Map), g_PreFrames, g_RunFrames, g_PostFrames, g_Tickrate, g_TimerStart, time);
	if (frames == null)
	{
		return;
	}
	delete g_Frames;
	g_Frames = frames;
	PrintToServer("[srl_replay] loaded %s: %d frames (%d before the start, %d run, %d after), %.3f s at %.0f tick",
		g_Map, g_Frames.Length, g_PreFrames, g_RunFrames, g_PostFrames, time, g_Tickrate);
	ResetSteps();
	delete g_Steps;
	g_Steps = BuildSteps(g_Frames, g_Tickrate);
	LoadGhosts(n);
}

// Reads a shavit replay (format 12): its frames (null if it can't be read),
// and from the header the map, the frame counts, the tickrate, the run's time
// and where its timer started, in recorded ticks: shavit's time is (run frames
// - 1 + the two zone offsets) ticks (checked on 17 SourceJump replays), so the
// start offset is the part of the tick before the first run frame that the
// timer already ran.
ArrayList ReadReplay(const char[] path, char[] map, int mapSize, int &pre, int &run, int &post, float &tickrate, float &timerStart, float &time)
{
	File f = OpenFile(path, "rb");
	if (f == null)
	{
		PrintToServer("[srl_replay] can't open %s", path);
		return null;
	}

	char line[64];
	f.ReadLine(line, sizeof(line));
	if (StrContains(line, "12:{SHAVITREPLAYFORMAT}{FINAL}") != 0)
	{
		PrintToServer("[srl_replay] %s isn't a shavit replay in format 12", path);
		delete f;
		return null;
	}
	f.ReadString(map, mapSize, -1);
	int style, track, timeBits, account, tickBits, startOffsetBits, unused;
	f.ReadUint8(style);
	f.ReadUint8(track);
	f.ReadInt32(pre);
	f.ReadInt32(run);
	f.ReadInt32(timeBits);
	f.ReadInt32(account);
	f.ReadInt32(post);
	f.ReadInt32(tickBits);
	f.ReadInt32(startOffsetBits);
	f.ReadInt32(unused); // the end zone offset
	f.ReadInt32(unused); // the time the file was written
	tickrate = view_as<float>(tickBits);
	time = view_as<float>(timeBits);
	timerStart = float(pre) - view_as<float>(startOffsetBits);

	ArrayList frames = new ArrayList(FRAME_CELLS);
	int frame[FRAME_CELLS];
	int total = pre + run + post;
	for (int i = 0; i < total; i++)
	{
		if (f.Read(frame, FRAME_CELLS, 4) != FRAME_CELLS)
		{
			break;
		}
		frames.PushArray(frame);
	}
	delete f;
	if (frames.Length != total)
	{
		PrintToServer("[srl_replay] warning: %s announced %d frames, holds %d", path, total, frames.Length);
	}
	return frames;
}

// The n-th living bot (from 0), in client order: the followed runner's is
// the first, entity 2 (the runner's camera follows it).
int FindBot(int n)
{
	for (int i = 1; i <= MaxClients; i++)
	{
		if (IsClientInGame(i) && IsFakeClient(i) && !IsClientSourceTV(i) && IsPlayerAlive(i) && n-- == 0)
		{
			return i;
		}
	}
	return 0;
}

void FramePosition(const int frame[FRAME_CELLS], float pos[3], float ang[3])
{
	pos[0] = view_as<float>(frame[0]);
	pos[1] = view_as<float>(frame[1]);
	pos[2] = view_as<float>(frame[2]);
	ang[0] = view_as<float>(frame[3]);
	ang[1] = view_as<float>(frame[4]);
	ang[2] = 0.0;
}

Action Cmd_Prepare(int args)
{
	if (Begin(args >= 1 ? GetCmdArgInt(1) : 0))
	{
		g_Hold = true;
		PrintToServer("[srl_replay] holding on frame %d on client %d", g_Frame, g_Bot);
	}
	return Plugin_Handled;
}

// srl_replay_arm: an rcon command lands on whatever frame it happens to, so
// playback started by one begins at an arbitrary point between two server
// ticks, at an arbitrary game time. Armed, the plugin starts from inside the
// given server tick and runs the given command (the movie) in that same frame,
// so every render starts at the same game time. (The engine keeps time in
// 32-bit floats: the same run started at another time rounds differently.)
char g_ArmCommand[256];
bool g_Armed;
int g_ArmTick;
int g_ArmFrame;      // the replay frame the bot is held on
bool g_Placed;       // the bot has been placed for this start
bool g_Started;      // playback has started; the command waits for its tick
bool g_Raised;       // host_framerate has been raised for this start
// PLACE_TICKS before the start the plugin puts the bot back on the held frame,
// seeds the random numbers (weapon animations and ambient sounds pick at random)
// and restarts the map's soundscape, which plays ambient sounds at random times.
// It seeds again on the start tick. RAMP_TICKS before that it raises
// host_framerate to srl_replay_framerate, so the game runs a few ticks at the
// render's rate before the clock starts. Both happen on fixed ticks, so every
// render starts from the same state. (PLACE_TICKS was 200 while the whole wait
// ran at the render's rate.)
#define PLACE_TICKS 50
#define RAMP_TICKS 10
#define RANDOM_SEED 1927

Action Cmd_Arm(int args)
{
	if (!g_Hold)
	{
		PrintToServer("[srl_replay] nothing held; run srl_replay_prepare first");
		return Plugin_Handled;
	}
	if (args < 1)
	{
		PrintToServer("[srl_replay] usage: srl_replay_arm <tick> [command]");
		return Plugin_Handled;
	}
	g_ArmTick = GetCmdArgInt(1);
	if (g_ArmTick - PLACE_TICKS - RAMP_TICKS <= GetGameTickCount())
	{
		PrintToServer("[srl_replay] tick %d has passed or is too close (now %d, need %d ticks)", g_ArmTick, GetGameTickCount(), PLACE_TICKS + RAMP_TICKS);
		return Plugin_Handled;
	}
	g_ArmFrame = g_Frame;
	g_Placed = false;
	g_Started = false;
	g_Raised = false;
	WriteSteps();
	char all[320], first[32];
	GetCmdArgString(all, sizeof(all));
	int rest = BreakString(all, first, sizeof(first));
	g_ArmCommand[0] = '\0';
	if (rest != -1)
	{
		strcopy(g_ArmCommand, sizeof(g_ArmCommand), all[rest]);
		StripQuotes(g_ArmCommand);
	}
	g_Armed = true;
	PrintToServer("[srl_replay] armed: starting at tick %d (now %d)", g_ArmTick, GetGameTickCount());
	return Plugin_Handled;
}

public void OnGameFrame()
{
	if (!g_Armed)
	{
		return;
	}
	int tick = GetGameTickCount();
	if (!g_Raised && tick >= g_ArmTick - PLACE_TICKS - RAMP_TICKS)
	{
		g_Raised = true;
		float rate = g_Framerate.FloatValue;
		if (rate > 0.0)
		{
			FindConVar("host_framerate").FloatValue = rate;
			PrintToServer("[srl_replay] host_framerate %.0f from tick %d", rate, tick);
		}
	}
	if (!g_Placed && tick >= g_ArmTick - PLACE_TICKS)
	{
		g_Placed = true;
		if (!Begin(g_ArmFrame))
		{
			g_Armed = false;
			return;
		}
		g_Hold = true;
		SetRandomSeed(RANDOM_SEED);
		ServerCommand("soundscape_flush");
		ServerExecute();
		// The capture layer starts the game-time clock when this file appears
		// (render-replay.sh sets SRL_CLOCK_START_FILE to it), so the engine's
		// timing has settled into the same rhythm by the time playback starts.
		File clock = OpenFile("srlclock.start", "w");
		if (clock != null)
		{
			clock.WriteLine("%d", tick);
			delete clock;
		}
		PrintToServer("[srl_replay] bot placed and random numbers seeded at tick %d", tick);
	}
	if (tick < g_ArmTick)
	{
		return;
	}
	if (!g_Started)
	{
		g_Started = true;
		SetRandomSeed(RANDOM_SEED + 1);
		g_Hold = false;
		MarkStart();
		HideMenus();
		PrintToServer("[srl_replay] playing from frame %d at server tick %d", g_Frame, tick);
	}
	if (tick < g_ArmTick + g_MovieDelay.IntValue)
	{
		return;
	}
	g_Armed = false;
	if (g_ArmCommand[0] != '\0')
	{
		ServerCommand("%s", g_ArmCommand);
		ServerExecute();
		PrintToServer("[srl_replay] ran \"%s\" at server tick %d", g_ArmCommand, tick);
	}
}

Action Cmd_Start(int args)
{
	if (g_Hold && args == 0)
	{
		g_Hold = false;
		MarkStart();
		HideMenus();
		PrintToServer("[srl_replay] playing from frame %d", g_Frame);
		return Plugin_Handled;
	}
	if (Begin(args >= 1 ? GetCmdArgInt(1) : 0))
	{
		g_Hold = false;
		MarkStart();
		PrintToServer("[srl_replay] playing from frame %d on client %d", g_Frame, g_Bot);
	}
	return Plugin_Handled;
}

// Finds the bot and puts it on `first`. False if playback can't start.
bool Begin(int first)
{
	if (g_Frames == null || g_Frames.Length == 0)
	{
		PrintToServer("[srl_replay] nothing loaded");
		return false;
	}
	g_Bot = FindBot(0);
	if (g_Bot == 0)
	{
		PrintToServer("[srl_replay] no living bot to play on");
		return false;
	}
	g_Frame = first;
	g_Playhead = float(first);
	g_Playing = true;
	// Whole ticks up to 2^24 are exact in a float, so adding 1.0 never drifts.
	g_Exact = FloatAbs(GetTickInterval() * g_Tickrate - 1.0) < 0.001;

	int frame[FRAME_CELLS];
	float pos[3], ang[3];
	g_Frames.GetArray(g_Frame, frame);
	FramePosition(frame, pos, ang);
	SetEntityMoveType(g_Bot, MOVETYPE_NOCLIP);
	TeleportEntity(g_Bot, pos, ang, view_as<float>({0.0, 0.0, 0.0}));
	EquipWeapon();
	if (g_FirstPainted)
	{
		PaintWith(g_Bot, g_FirstColour);
	}
	SpectateBot();
	HideMenus();
	PlaceGhosts(first);
	if (g_Observes > 0)
	{
		SpectateBot();  // a ghost's bot, now placed
	}
	return true;
}

// Many bhop maps have spawn points for one team only (lego2 and edibles only T,
// waterfall_ez only CT); a bot on the other team never spawns.
Action Cmd_BotTeam(int args)
{
	int t = CountEntities("info_player_terrorist");
	int ct = CountEntities("info_player_counterterrorist");
	char team[8];
	strcopy(team, sizeof(team), BotsJoinT(t, ct) ? "t" : "ct");
	ServerCommand("bot_join_team %s", team);
	ServerExecute();
	PrintToServer("[srl_replay] spawn points: %d T, %d CT; the bots join %s", t, ct, team);
	return Plugin_Handled;
}

bool BotsJoinT(int t, int ct)
{
	return t > 0 && ct == 0 ? true : (ct > 0 && t == 0 ? false : t >= ct);
}

// A team takes as many players as it has spawn points, counted once when the
// level starts (CCSGameRules::CheckLevelInitialized, on its first think), so
// for a race on a map with fewer than its runners the plugin adds them here,
// on the bots' team, at its first spawn point: the bots are put on their runs
// at once, so where they spawn doesn't matter. The runners are the replays
// the runner copied before launching (data/render.replay, render2.replay, ...).
// Maps made for other games (Momentum's bhop_pyle) have no team spawn points
// at all, only info_player_start: the bots' spawn points go there.
void SpawnPointsForRunners()
{
	int runners = 1;
	char path[PLATFORM_MAX_PATH];
	for (int n = 2; n <= MAX_RUNNERS; n++)
	{
		FormatEx(path, sizeof(path), "data/render%d.replay", n);
		if (!FileExists(path))
		{
			break;
		}
		runners = n;
	}
	int t = CountEntities("info_player_terrorist");
	int ct = CountEntities("info_player_counterterrorist");
	bool joinT = BotsJoinT(t, ct);
	int have = joinT ? t : ct;
	if (runners > have)
	{
		char team[32];
		strcopy(team, sizeof(team), joinT ? "info_player_terrorist" : "info_player_counterterrorist");
		int added = AddSpawnPoints(team, have > 0 ? team : "info_player_start", runners - have);
		PrintToServer("[srl_replay] %d runners: added %d spawn points to the %d on %s", runners, added, have, joinT ? "T" : "CT");
	}
}

int AddSpawnPoints(const char[] classname, const char[] at, int n)
{
	int first = FindEntityByClassname(-1, at);
	if (first == -1)
	{
		return 0;
	}
	float pos[3], ang[3];
	GetEntPropVector(first, Prop_Data, "m_vecOrigin", pos);
	GetEntPropVector(first, Prop_Data, "m_angRotation", ang);
	int added = 0;
	for (int i = 0; i < n; i++)
	{
		int spawn = CreateEntityByName(classname);
		if (spawn == -1 || !DispatchSpawn(spawn))
		{
			break;
		}
		TeleportEntity(spawn, pos, ang, NULL_VECTOR);
		added++;
	}
	return added;
}

int CountEntities(const char[] classname)
{
	int n = 0, entity = -1;
	while ((entity = FindEntityByClassname(entity, classname)) != -1)
	{
		n++;
	}
	return n;
}

Action Cmd_Status(int args)
{
	PrintToServer("[srl_replay] frame %d: %d frames played in %d server ticks, %.3f s of game time, %d bot commands; server tickrate %.1f, replay %.1f, %s",
		g_Frame, g_LastFrame - g_StartFrame, GetGameTickCount() - g_StartTick, GetGameTime() - g_StartTime, g_RunCmds, 1.0 / GetTickInterval(), g_Tickrate,
		g_Exact ? "one recorded tick per server tick" : "following game time");
	for (int g = 0; g < g_Ghosts; g++)
	{
		float pos[3];
		if (g_GhostBot[g] > 0 && IsClientInGame(g_GhostBot[g]))
		{
			GetClientAbsOrigin(g_GhostBot[g], pos);
		}
		PrintToServer("[srl_replay] runner %d on client %d: recorded tick %.3f at %.1f %.1f %.1f", g + 2, g_GhostBot[g], g_GhostPlayhead[g], pos[0], pos[1], pos[2]);
	}
	return Plugin_Handled;
}

void MarkStart()
{
	g_StartFrame = g_Frame;
	g_LastFrame = g_Frame;
	g_StartTick = GetGameTickCount();
	g_StartTime = GetGameTime();
	g_RunCmds = 0;
	g_StepSide = 0;  // the first step is the same foot in every render
}

Action Cmd_Stop(int args)
{
	g_Frame = -1;
	g_Playing = false;
	return Plugin_Handled;
}

// Closes the menus and spectator bars the game shows a joining player.
void HideMenus()
{
	static const char panels[][] = {"info", "team", "class_ter", "class_ct", "specgui", "specmenu", "overview", "scores"};
	for (int i = 1; i <= MaxClients; i++)
	{
		if (IsClientInGame(i) && !IsFakeClient(i))
		{
			for (int p = 0; p < sizeof(panels); p++)
			{
				ShowVGUIPanel(i, panels[p], null, false);
			}
		}
	}
}

// Every human watches a bot in first person: the followed one, or another (srl_replay_observe).
void SpectateBot()
{
	int bot = ObservedBot();
	for (int i = 1; i <= MaxClients; i++)
	{
		if (!IsClientInGame(i) || IsFakeClient(i))
		{
			continue;
		}
		if (GetClientTeam(i) != 1)
		{
			ChangeClientTeam(i, 1);
		}
		if (GetEntPropEnt(i, Prop_Send, "m_hObserverTarget") != bot || GetEntProp(i, Prop_Send, "m_iObserverMode") != 4)
		{
			SetEntProp(i, Prop_Send, "m_iObserverMode", 4); // in-eye
			SetEntPropEnt(i, Prop_Send, "m_hObserverTarget", bot);
		}
	}
}

public Action OnPlayerRunCmd(int client, int &buttons, int &impulse, float vel[3], float angles[3], int &weapon)
{
	if (g_Playing && client != g_Bot && client > 0)
	{
		return GhostRunCmd(client, buttons, vel, angles);
	}
	if (g_Playing && g_Frame < 0 && client == g_Bot && g_Ghosts > 0)
	{
		return StandAtEnd(client, buttons, vel);
	}
	if (g_Frame < 0 || client != g_Bot)
	{
		return Plugin_Continue;
	}
	if (g_Frame >= g_Frames.Length)
	{
		g_Frame = -1;
		PrintToServer("[srl_replay] finished");
		return Plugin_Continue;
	}

	g_RunCmds++;
	if (!g_Hold)
	{
		g_Playhead += PlayheadStep();
	}
	int i = RoundToFloor(g_Playhead);
	if (i >= g_Frames.Length - 1)
	{
		g_Frame = -1;
		PrintToServer("[srl_replay] finished");
		return Plugin_Continue;
	}
	int a[FRAME_CELLS];
	float pos[3], ang[3];
	g_Frames.GetArray(i, a);
	PoseAt(g_Frames, g_Playhead, pos, ang);
	MoveTo(client, pos, ang);

	// The footsteps and jumps of every recorded tick the playhead passed since the last
	// server tick.
	for (int f = g_Frame + 1; f <= i && !g_Hold; f++)
	{
		PlayStep(client, g_Steps, f, g_StepSide);
		PlayJump(client, g_Frames, f);
	}
	g_Frame = i;
	g_LastFrame = i;

	buttons = a[5];
	if (!WeaponWanted() || !g_WeaponFire.BoolValue)
	{
		buttons &= ~(IN_ATTACK | IN_ATTACK2 | IN_RELOAD);
	}
	else if (g_WeaponClip > 0)
	{
		int active = GetEntPropEnt(client, Prop_Send, "m_hActiveWeapon");
		if (active > MaxClients && IsValidEntity(active))
		{
			SetEntProp(active, Prop_Send, "m_iClip1", g_WeaponClip);
		}
	}
	vel[0] = 0.0;
	vel[1] = 0.0;
	vel[2] = 0.0;
	angles[0] = ang[0];
	angles[1] = ang[1];
	SpectateBot();
	return Plugin_Changed;
}

// How far the playhead moves each server tick: one recorded tick when the
// tickrates match, else game time.
float PlayheadStep()
{
	return g_Exact ? 1.0 : GetTickInterval() * g_Tickrate;
}

// The position and angles between the two recorded ticks round the playhead
// (held on the first and last tick outside them).
void PoseAt(ArrayList frames, float playhead, float pos[3], float ang[3])
{
	int last = frames.Length - 1;
	float p = playhead < 0.0 ? 0.0 : (playhead > float(last) ? float(last) : playhead);
	int i = RoundToFloor(p);
	if (i >= last)
	{
		i = last - 1;
	}
	float t = p - float(i);
	int a[FRAME_CELLS], b[FRAME_CELLS];
	float posA[3], angA[3], posB[3], angB[3];
	frames.GetArray(i, a);
	frames.GetArray(i + 1, b);
	FramePosition(a, posA, angA);
	FramePosition(b, posB, angB);
	for (int k = 0; k < 3; k++)
	{
		pos[k] = posA[k] + (posB[k] - posA[k]) * t;
	}
	ang[0] = angA[0] + (angB[0] - angA[0]) * t;
	float yawDiff = angB[1] - angA[1];
	if (yawDiff > 180.0) yawDiff -= 360.0;
	if (yawDiff < -180.0) yawDiff += 360.0;
	ang[1] = angA[1] + yawDiff * t;
	ang[2] = 0.0;
}

// Sends the bot to a position by its velocity this tick, so the client
// interpolates it, or teleports it there if it's far.
void MoveTo(int client, const float pos[3], const float ang[3])
{
	float cur[3], velocity[3];
	GetClientAbsOrigin(client, cur);
	if (GetVectorDistance(cur, pos) > TELEPORT_DISTANCE)
	{
		TeleportEntity(client, pos, ang, view_as<float>({0.0, 0.0, 0.0}));
	}
	else
	{
		SubtractVectors(pos, cur, velocity);
		ScaleVector(velocity, 1.0 / GetTickInterval());
		TeleportEntity(client, NULL_VECTOR, ang, velocity);
	}
}

// ---- Footsteps (srl_replay_steps.sp, srl_replay_surfaces.sp) ----
#include "srl_replay_steps.sp"
#include "srl_replay_surfaces.sp"

// ---- The jump animation and the ground flag (srl_replay_body.sp) ----
#include "srl_replay_body.sp"

// ---- The weapon (srl_replay_weapon) ----

bool WeaponWanted()
{
	char name[32];
	g_Weapon.GetString(name, sizeof(name));
	return name[0] != '\0' && !StrEqual(name, "0");
}

// The watching player's view of the bot's view model doesn't play the draw
// animation: it holds the draw's first frame, the gun below the screen, until
// the weapon plays its idle. The USP's idle never plays one, so its view model
// is put in its idle pose (sequences of v_pist_usp.mdl: 0 idle with the
// silencer, 8 without).
void ShowViewModelIdle(int weapon, const char[] classname)
{
	int vm = GetEntPropEnt(g_Bot, Prop_Send, "m_hViewModel", 0);
	if (vm > MaxClients && StrEqual(classname, "weapon_usp") && GetEntPropEnt(vm, Prop_Send, "m_hWeapon") == weapon)
	{
		SetEntProp(vm, Prop_Send, "m_nSequence", GetEntProp(weapon, Prop_Send, "m_bSilencerOn") ? 0 : 8);
	}
}

// Gives the bot the chosen weapon (if it doesn't hold it already) and switches
// to it.
void EquipWeapon()
{
	if (!WeaponWanted())
	{
		// Only after one was given (the live viewfinder's Weapon set back), so
		// renders keep what the bot spawned holding.
		int knife = g_WeaponGiven ? GetPlayerWeaponSlot(g_Bot, 2) : -1;
		if (knife != -1)
		{
			SetEntPropEnt(g_Bot, Prop_Send, "m_hActiveWeapon", knife);
			g_WeaponGiven = false;
			PrintToServer("[srl_replay] the bot holds its knife again");
		}
		return;
	}
	char name[32], classname[48], held[48];
	g_Weapon.GetString(name, sizeof(name));
	FormatEx(classname, sizeof(classname), StrContains(name, "weapon_") == 0 ? "%s" : "weapon_%s", name);
	int active = GetEntPropEnt(g_Bot, Prop_Send, "m_hActiveWeapon");
	if (active > MaxClients && IsValidEntity(active))
	{
		GetEntityClassname(active, held, sizeof(held));
		if (StrEqual(held, classname))
		{
			return;
		}
	}
	int weapon = GivePlayerItem(g_Bot, classname);
	if (weapon == -1)
	{
		PrintToServer("[srl_replay] can't give the bot %s", classname);
		return;
	}
	EquipPlayerWeapon(g_Bot, weapon);
	g_WeaponGiven = true;
	// A real switch (holster, deploy) moves the view model onto the weapon;
	// setting the active weapon alone leaves it on the knife, hidden.
	FakeClientCommand(g_Bot, "use %s", classname);
	if (GetEntPropEnt(g_Bot, Prop_Send, "m_hActiveWeapon") != weapon)
	{
		SetEntPropEnt(g_Bot, Prop_Send, "m_hActiveWeapon", weapon);
	}
	ShowViewModelIdle(weapon, classname);
	g_WeaponClip = HasEntProp(weapon, Prop_Send, "m_iClip1") ? GetEntProp(weapon, Prop_Send, "m_iClip1") : -1;
	PrintToServer("[srl_replay] the bot holds %s%s", classname, g_WeaponFire.BoolValue ? " and fires as recorded (clip kept full)" : "");
}


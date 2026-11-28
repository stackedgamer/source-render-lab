// srl_replay's other runners: more replays of the map on more bots beside the followed one, lined up, see-through in a colour each.

// Runner 0 is the followed replay (g_Frames on g_Bot). The others, the
// ghosts, run on game time from the race's start: each has a line-up tick,
// the recorded tick (with its fraction) they're on when the followed run is
// on its own (g_TimerStart), and moves from there by its own tickrate, so a
// 66-tick run plays beside a 100-tick one. The runner works the line-up ticks
// out (srl_replay_line_up: where each timer started, or for a run made from
// a demo the tick it passes that place); without them, the timer starts in
// the headers. Before their first frame a ghost stands on it. Past the frame
// their timer stopped (the last run frame; in shavit's frames after it the
// player runs on, turns back or restarts) they stand there, or vanish
// (srl_replay_ghost_vanish); a run made from a demo has no frames after, so
// that is its last. They play on when the followed run has finished, which
// then stands on its last frame.
int g_Ghosts;
ArrayList g_GhostFrames[MAX_RUNNERS - 1];
ArrayList g_GhostSteps[MAX_RUNNERS - 1];  // their footsteps (BuildSteps), only with srl_replay_ghost_sound
float g_GhostStart[MAX_RUNNERS - 1];    // the line-up tick, in its recorded ticks
float g_GhostRate[MAX_RUNNERS - 1];     // its tickrate
float g_GhostPlayhead[MAX_RUNNERS - 1];
int g_GhostEnd[MAX_RUNNERS - 1];        // the frame its timer stopped on (the last run frame)
int g_GhostFrame[MAX_RUNNERS - 1];      // the last recorded tick its jumps and steps were played for
int g_GhostSide[MAX_RUNNERS - 1];       // its next foot
int g_GhostBot[MAX_RUNNERS - 1];        // its bot (client), 0 until placed
int g_GhostColour[MAX_RUNNERS - 1][4];  // r, g, b, alpha (srl_replay_ghost_look)
ConVar g_GhostSound;
ConVar g_GhostVanish;

#define EF_NODRAW 32
#define GHOST_SEED 100003  // sets each runner's random footstep picks apart

// srl_replay_load's other files (arguments 2 on), after the followed one.
void LoadGhosts(int args)
{
	for (int g = 0; g < g_Ghosts; g++)
	{
		delete g_GhostFrames[g];
		delete g_GhostSteps[g];
		g_GhostBot[g] = 0;
	}
	g_Ghosts = 0;
	for (int arg = 2; arg <= args; arg++)
	{
		char path[PLATFORM_MAX_PATH], map[PLATFORM_MAX_PATH];
		GetCmdArg(arg, path, sizeof(path));
		int pre, run, post;
		float tickrate, start, time;
		ArrayList frames = ReadReplay(path, map, sizeof(map), pre, run, post, tickrate, start, time);
		if (frames == null)
		{
			continue;
		}
		if (!StrEqual(map, g_Map, false) || frames.Length < 2 || tickrate < 1.0)
		{
			PrintToServer("[srl_replay] left out %s: %s, %d frames (needs %s)", path, map, frames.Length, g_Map);
			delete frames;
			continue;
		}
		int g = g_Ghosts;
		g_GhostFrames[g] = frames;
		g_GhostStart[g] = start;
		g_GhostRate[g] = tickrate;
		g_GhostEnd[g] = pre + run - 1 < frames.Length - 1 ? pre + run - 1 : frames.Length - 1;
		for (int k = 0; k < 4; k++)
		{
			g_GhostColour[g][k] = k < 3 ? 255 : 100;  // until srl_replay_ghost_look
		}
		if (g_GhostSound.FloatValue > 0.0)
		{
			g_GhostSteps[g] = BuildSteps(frames, tickrate);
		}
		g_Ghosts++;
		PrintToServer("[srl_replay] runner %d: %s, %.3f s at %.0f tick, timer start at recorded tick %.3f (the followed run's at %.3f)",
			g_Ghosts + 1, path, time, tickrate, start, g_TimerStart);
	}
	if (g_Ghosts > 0)
	{
		PrintToServer("[srl_replay] %d runners: the server needs bot_quota %d", g_Ghosts + 1, g_Ghosts + 1);
	}
}

Action Cmd_LineUp(int args)
{
	if (args != g_Ghosts + 1)
	{
		PrintToServer("[srl_replay] srl_replay_line_up needs %d ticks, one per runner loaded (got %d)", g_Ghosts + 1, args);
		return Plugin_Handled;
	}
	g_TimerStart = GetCmdArgFloat(1);
	for (int g = 0; g < g_Ghosts; g++)
	{
		g_GhostStart[g] = GetCmdArgFloat(g + 2);
	}
	PrintToServer("[srl_replay] lined up: the followed run on recorded tick %.3f at the start", g_TimerStart);
	return Plugin_Handled;
}

Action Cmd_GhostLook(int args)
{
	int g = args == 5 ? GetCmdArgInt(1) - 2 : -1;
	if (g < 0 || g >= g_Ghosts)
	{
		PrintToServer("[srl_replay] usage: srl_replay_ghost_look <runner 2-%d> <r> <g> <b> <alpha>", g_Ghosts + 1);
		return Plugin_Handled;
	}
	for (int k = 0; k < 4; k++)
	{
		int v = GetCmdArgInt(k + 2);
		g_GhostColour[g][k] = v < 0 ? 0 : (v > 255 ? 255 : v);
	}
	if (g_GhostBot[g] > 0 && IsClientInGame(g_GhostBot[g]))
	{
		Paint(g_GhostBot[g], g);
	}
	return Plugin_Handled;
}

// The followed run's playhead is `first`: each ghost on the same moment of
// its run, on the next living bots in client order, looking like the
// followed runner (model, weapon) in its own colour.
void PlaceGhosts(int first)
{
	for (int g = 0; g < g_Ghosts; g++)
	{
		g_GhostBot[g] = FindBot(g + 1);
		g_GhostPlayhead[g] = g_GhostStart[g] + (float(first) - g_TimerStart) * g_GhostRate[g] / g_Tickrate;
		g_GhostFrame[g] = RoundToFloor(g_GhostPlayhead[g]);
		g_GhostSide[g] = 0;
		int bot = g_GhostBot[g];
		if (bot == 0)
		{
			PrintToServer("[srl_replay] no bot for runner %d (bot_quota too low, or too few spawn points)", g + 2);
			continue;
		}
		char model[PLATFORM_MAX_PATH];
		GetClientModel(g_Bot, model, sizeof(model));
		SetEntityModel(bot, model);
		GhostWeapon(bot);
		Paint(bot, g);
		float pos[3], ang[3];
		PoseAt(g_GhostFrames[g], GhostPose(g), pos, ang);
		SetEntityMoveType(bot, MOVETYPE_NOCLIP);
		TeleportEntity(bot, pos, ang, view_as<float>({0.0, 0.0, 0.0}));
	}
}

// The followed runner's weapon (srl_replay_weapon), else the knife it spawned with.
void GhostWeapon(int bot)
{
	if (!WeaponWanted())
	{
		return;
	}
	char name[32], classname[48], held[48];
	g_Weapon.GetString(name, sizeof(name));
	FormatEx(classname, sizeof(classname), StrContains(name, "weapon_") == 0 ? "%s" : "weapon_%s", name);
	int active = GetEntPropEnt(bot, Prop_Send, "m_hActiveWeapon");
	if (active > MaxClients && IsValidEntity(active))
	{
		GetEntityClassname(active, held, sizeof(held));
		if (StrEqual(held, classname))
		{
			return;
		}
	}
	int weapon = GivePlayerItem(bot, classname);
	if (weapon != -1)
	{
		EquipPlayerWeapon(bot, weapon);
		SetEntPropEnt(bot, Prop_Send, "m_hActiveWeapon", weapon);
	}
}

// See-through in its colour (render mode 1, kRenderTransColor), body and weapon.
void Paint(int bot, int g)
{
	int active = GetEntPropEnt(bot, Prop_Send, "m_hActiveWeapon");
	for (int k = 0; k < 2; k++)
	{
		int entity = k == 0 ? bot : active;
		if (entity <= 0 || !IsValidEntity(entity))
		{
			continue;
		}
		SetEntityRenderMode(entity, RENDER_TRANSCOLOR);
		SetEntityRenderColor(entity, g_GhostColour[g][0], g_GhostColour[g][1], g_GhostColour[g][2], g_GhostColour[g][3]);
	}
}

// Drawn or not (EF_NODRAW), body and weapon.
void ShowGhost(int bot, bool shown)
{
	int active = GetEntPropEnt(bot, Prop_Send, "m_hActiveWeapon");
	for (int k = 0; k < 2; k++)
	{
		int entity = k == 0 ? bot : active;
		if (entity <= 0 || !IsValidEntity(entity))
		{
			continue;
		}
		int effects = GetEntProp(entity, Prop_Send, "m_fEffects");
		int wanted = shown ? effects & ~EF_NODRAW : effects | EF_NODRAW;
		if (wanted != effects)
		{
			SetEntProp(entity, Prop_Send, "m_fEffects", wanted);
		}
	}
}

int GhostOf(int client)
{
	for (int g = 0; g < g_Ghosts; g++)
	{
		if (g_GhostBot[g] == client)
		{
			return g;
		}
	}
	return -1;
}

// How far a ghost's playhead moves each server tick: one recorded tick at the
// server's tickrate (exact, as the followed one), else game time.
float GhostStep(int g)
{
	float step = GetTickInterval() * g_GhostRate[g];
	return FloatAbs(step - 1.0) < 0.001 ? 1.0 : step;
}

// A ghost's command, while playing or held: its pose by velocity, the jumps
// (and with srl_replay_ghost_sound the footsteps) of the ticks it passed, its
// recorded buttons without attack.
Action GhostRunCmd(int client, int &buttons, float vel[3], float angles[3])
{
	int g = GhostOf(client);
	if (g < 0)
	{
		return Plugin_Continue;
	}
	if (!g_Hold)
	{
		g_GhostPlayhead[g] += GhostStep(g);
	}
	ArrayList frames = g_GhostFrames[g];
	float pos[3], ang[3];
	PoseAt(frames, GhostPose(g), pos, ang);
	MoveTo(client, pos, ang);
	int last = g_GhostEnd[g];
	int i = RoundToFloor(GhostPose(g));
	i = i < 0 ? 0 : (i > last ? last : i);
	for (int f = g_GhostFrame[g] + 1; f <= i && !g_Hold; f++)
	{
		PlayJump(client, frames, f);
		if (g_GhostSteps[g] != null)
		{
			PlayStep(client, g_GhostSteps[g], f, g_GhostSide[g], g_GhostSound.FloatValue, (g + 1) * GHOST_SEED);
		}
	}
	g_GhostFrame[g] = i > g_GhostFrame[g] || g_Hold ? i : g_GhostFrame[g];
	ShowGhost(client, !(g_GhostVanish.BoolValue && g_GhostPlayhead[g] > float(last)));
	buttons = frames.Get(i, 5) & ~(IN_ATTACK | IN_ATTACK2 | IN_RELOAD);
	vel[0] = 0.0;
	vel[1] = 0.0;
	vel[2] = 0.0;
	angles[0] = ang[0];
	angles[1] = ang[1];
	return Plugin_Changed;
}

// Where a ghost is drawn: its playhead, held on the frame its timer stopped.
float GhostPose(int g)
{
	return g_GhostPlayhead[g] < float(g_GhostEnd[g]) ? g_GhostPlayhead[g] : float(g_GhostEnd[g]);
}

// After its movement: the ground flag of the tick it's on.
void GhostGround(int client)
{
	int g = GhostOf(client);
	if (g >= 0)
	{
		ShowGround(client, g_GhostFrames[g], g_GhostFrame[g]);
	}
}

// The followed runner, finished while others play on: stands on its last frame.
Action StandAtEnd(int client, int &buttons, float vel[3])
{
	float pos[3], ang[3];
	PoseAt(g_Frames, float(g_Frames.Length - 1), pos, ang);
	MoveTo(client, pos, ang);
	buttons = 0;
	vel[0] = 0.0;
	vel[1] = 0.0;
	vel[2] = 0.0;
	return Plugin_Changed;
}

// srl_replay_arm: the ghosts' footsteps into the steps file after the
// followed one's, on the followed run's ticks (with a fraction), quieter.
int WriteGhostSteps(File out, int armFrame)
{
	int n = 0;
	char sample[PLATFORM_MAX_PATH];
	float volume;
	int level, pitch;
	for (int g = 0; g < g_Ghosts; g++)
	{
		ArrayList steps = g_GhostSteps[g];
		if (steps == null)
		{
			continue;
		}
		int side = 0;
		int client = g_GhostBot[g] > 0 ? g_GhostBot[g] : g_Bot;
		for (int f = 1; f <= g_GhostEnd[g]; f++)
		{
			float at = g_TimerStart + (float(f) - g_GhostStart[g]) * g_Tickrate / g_GhostRate[g];
			if (at <= float(armFrame))
			{
				continue;
			}
			if (StepSample(client, steps, f, side, sample, PLATFORM_MAX_PATH, volume, level, pitch, (g + 1) * GHOST_SEED))
			{
				out.WriteLine("%.3f\t%s\t%.3f\t%d\t%d", at, sample, volume * g_GhostSound.FloatValue, pitch, level);
				n++;
			}
		}
	}
	return n;
}

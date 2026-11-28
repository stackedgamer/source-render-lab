// srl_replay's other runners: more replays of the map played on more bots beside the followed one, lined up on their timer start.

// Runner 0 is the followed replay (g_Frames on g_Bot: footsteps, weapon,
// jump animation). The others, the ghosts, follow its playhead: each is on
// the same moment of its own run, counted from where its timer started, so
// a ghost's playhead is the followed one's - g_TimerStart + its own timer
// start (a fraction of a tick apart: played between its recorded ticks).
// Before its first frame a ghost stands on it, after its last on that.
int g_Ghosts;
ArrayList g_GhostFrames[MAX_RUNNERS - 1];
float g_GhostStart[MAX_RUNNERS - 1];    // the timer start, in its recorded ticks
float g_GhostPlayhead[MAX_RUNNERS - 1];
int g_GhostBot[MAX_RUNNERS - 1];        // its bot (client), 0 until placed

// srl_replay_load's other files (arguments 2 on), after the followed one.
void LoadGhosts(int args)
{
	for (int g = 0; g < g_Ghosts; g++)
	{
		delete g_GhostFrames[g];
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
		if (!StrEqual(map, g_Map, false) || FloatAbs(tickrate - g_Tickrate) > 0.001 || frames.Length < 2)
		{
			PrintToServer("[srl_replay] left out %s: %s at %.0f tick, %d frames (needs %s at %.0f tick)", path, map, tickrate, frames.Length, g_Map, g_Tickrate);
			delete frames;
			continue;
		}
		g_GhostFrames[g_Ghosts] = frames;
		g_GhostStart[g_Ghosts] = start;
		g_Ghosts++;
		PrintToServer("[srl_replay] runner %d: %s, %.3f s, timer start at recorded tick %.3f (the followed run's at %.3f)",
			g_Ghosts + 1, path, time, start, g_TimerStart);
	}
	if (g_Ghosts > 0)
	{
		PrintToServer("[srl_replay] %d runners: the server needs bot_quota %d", g_Ghosts + 1, g_Ghosts + 1);
	}
}

// With the followed bot on `first`: each ghost on the same moment of its run,
// on the next living bots in client order.
void PlaceGhosts(int first)
{
	for (int g = 0; g < g_Ghosts; g++)
	{
		g_GhostBot[g] = FindBot(g + 1);
		g_GhostPlayhead[g] = float(first) - g_TimerStart + g_GhostStart[g];
		if (g_GhostBot[g] == 0)
		{
			PrintToServer("[srl_replay] no bot for runner %d (bot_quota too low, or too few spawn points)", g + 2);
			continue;
		}
		float pos[3], ang[3];
		PoseAt(g_GhostFrames[g], g_GhostPlayhead[g], pos, ang);
		SetEntityMoveType(g_GhostBot[g], MOVETYPE_NOCLIP);
		TeleportEntity(g_GhostBot[g], pos, ang, view_as<float>({0.0, 0.0, 0.0}));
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

// A ghost's command, while the followed runner plays or is held: the same
// steps as it (one per server tick), its recorded buttons without attack.
Action GhostRunCmd(int client, int &buttons, float vel[3], float angles[3])
{
	int g = GhostOf(client);
	if (g < 0)
	{
		return Plugin_Continue;
	}
	if (!g_Hold)
	{
		g_GhostPlayhead[g] += PlayheadStep();
	}
	ArrayList frames = g_GhostFrames[g];
	float pos[3], ang[3];
	PoseAt(frames, g_GhostPlayhead[g], pos, ang);
	MoveTo(client, pos, ang);
	int last = frames.Length - 1;
	int i = RoundToFloor(g_GhostPlayhead[g]);
	buttons = frames.Get(i < 0 ? 0 : (i > last ? last : i), 5) & ~(IN_ATTACK | IN_ATTACK2 | IN_RELOAD);
	vel[0] = 0.0;
	vel[1] = 0.0;
	vel[2] = 0.0;
	angles[0] = ang[0];
	angles[1] = ang[1];
	return Plugin_Changed;
}

// srl_replay's footsteps and fall-damage sounds: when and where steps fall, the sample each plays, and the file the runner mixes in.

void PlayStep(int client, ArrayList steps, int f, int &side, float scale = 1.0, int seed = 0)
{
	char sample[PLATFORM_MAX_PATH];
	float volume;
	int level, pitch;
	if (!StepSample(client, steps, f, side, sample, sizeof(sample), volume, level, pitch, seed))
	{
		return;
	}
	if (g_StepsWritten && !g_StepsInGame.BoolValue)
	{
		return;  // render-replay.sh mixes it in from the file
	}
	// As CBasePlayer::PlayStepSound: the game sound's sample, level and pitch,
	// the movement code's volume, on the body channel.
	EmitSoundToAll(sample, client, SNDCHAN_BODY, level, SND_NOFLAGS, volume * scale, pitch);
}

// The footstep on frame f of a runner's steps (BuildSteps), if there is one:
// its sample, volume, level and pitch. `side` is the foot, flipped for every
// step; `seed` sets the runners' random picks apart. On a landing that hurts,
// the fall-damage sound instead: the game plays both on the player's body
// channel, the footstep from the player's own game first, so the player hears
// the fall-damage sound only. Not with srl_replay_fall_damage 0: bhop servers
// block fall damage (shavit's godmode), so it never played on them.
bool StepSample(int client, ArrayList steps, int f, int &side, char[] sample, int maxlen, float &volume, int &level, int &pitch, int seed = 0)
{
	if (steps == null || f < 0 || f >= steps.Length)
	{
		return false;
	}
	int surface = steps.Get(f, STEP_SURFACE);
	if (surface < 0)
	{
		return false;
	}
	char name[64], gameSound[128];
	g_StepSurfaces.GetString(surface, name, sizeof(name));
	StringMap sounds = side == 0 ? g_SurfLeft : g_SurfRight;
	side ^= 1;
	// Game sounds pick one of their samples at random; seeded from the frame,
	// so the pick varies from sound to sound but is the same in every render.
	int pick = RANDOM_SEED + 2 + f + seed;
	volume = steps.Get(f, STEP_VOLUME);
	if (steps.Get(f, STEP_FALL_DAMAGE) && g_FallDamage.BoolValue)
	{
		strcopy(gameSound, sizeof(gameSound), FALL_DAMAGE_SOUND);
		pick = RANDOM_SEED - 2 - f - seed;
		volume = 1.0;
	}
	else if (!StepSound(sounds, name, gameSound, sizeof(gameSound)))
	{
		return false;
	}
	int channel;
	float soundVolume;
	SetRandomSeed(pick);
	return GetGameSoundParams(gameSound, channel, level, soundVolume, pitch, sample, maxlen, client);
}

// srl_replay_arm: writes every footstep from the held frame to the end to
// srl_replay_steps_file, one line each: frame, sample, volume, pitch, level,
// runner (0 the followed one; a runner's next step cuts its last, as the body
// channel does in the game).
// The step on frame f sounds (f - start frame) / tickrate after the start.
void WriteSteps()
{
	g_StepsWritten = false;
	char path[PLATFORM_MAX_PATH];
	g_StepsFile.GetString(path, sizeof(path));
	if (path[0] == '\0' || g_Steps == null)
	{
		return;
	}
	File out = OpenFile(path, "w");
	if (out == null)
	{
		PrintToServer("[srl_replay] can't write %s; the footsteps play in the game", path);
		return;
	}
	out.WriteLine("# srl_replay footsteps: tickrate %.3f start_frame %d", g_Tickrate, g_ArmFrame);
	char sample[PLATFORM_MAX_PATH];
	float volume;
	int level, pitch, side = 0, n = 0;  // the first step is the left foot, as MarkStart()
	for (int f = g_ArmFrame + 1; f < g_Steps.Length; f++)
	{
		if (StepSample(g_Bot, g_Steps, f, side, sample, sizeof(sample), volume, level, pitch))
		{
			out.WriteLine("%d\t%s\t%.3f\t%d\t%d\t0", f, sample, volume, pitch, level);
			n++;
		}
	}
	n += WriteGhostSteps(out, g_ArmFrame);
	delete out;
	g_StepsWritten = true;
	PrintToServer("[srl_replay] wrote %d footsteps to %s", n, path);
}

// Works out every footstep of the loaded replay and precaches its sounds.
// The speed the player hits the ground at on frame f: each of the last five
// ticks in the air gives one (its height lost, carried on to the landing by
// gravity), and the median stands. Crouching or standing up in the air moves
// the feet 18 units in a tick, which read alone was a fall of 1,000 u/s or
// more: a fall-damage sound on an ordinary landing.
float LandingSpeed(ArrayList frames, float tickrate, int f, float gravityHalfTick)
{
	float speeds[5];
	int n;
	for (int k = f - 1; k >= 1 && n < sizeof(speeds); k--)
	{
		if (frames.Get(k - 1, 6) & FL_ONGROUND)
		{
			break;
		}
		float lost = view_as<float>(frames.Get(k - 1, 2)) - view_as<float>(frames.Get(k, 2));
		speeds[n++] = lost * tickrate + gravityHalfTick * float(2 * (f - 1 - k) + 1);
	}
	if (n == 0)
	{
		return 0.0;
	}
	SortFloats(speeds, n, Sort_Ascending);
	return n % 2 ? speeds[n / 2] : (speeds[n / 2 - 1] + speeds[n / 2]) * 0.5;
}

// The surfaces' step sounds, read again for a new load (the runners' steps
// share the list of surfaces they stand on).
void ResetSteps()
{
	LoadSurfaces();
	delete g_StepSurfaces;
	g_StepSurfaces = new ArrayList(ByteCountToCells(64));
}

// One runner's footsteps, per recorded frame (STEP_SURFACE ...).
ArrayList BuildSteps(ArrayList frames, float tickrate)
{
	int total = frames.Length;
	ArrayList steps = new ArrayList(3, total);
	for (int f = 0; f < total; f++)
	{
		steps.Set(f, -1, STEP_SURFACE);
		steps.Set(f, 0.0, STEP_VOLUME);
		steps.Set(f, 0, STEP_FALL_DAMAGE);
	}
	// The recorded positions give the speed over a tick in the air; the game's
	// fall speed is the speed at its end, half a tick of gravity more.
	float gravityHalfTick = FindConVar("sv_gravity").FloatValue / (2.0 * tickrate);
	int jumps, landings, hurts, counts[64];
	for (int f = 1; f < total; f++)
	{
		int prev = frames.Get(f - 1, 6), flags = frames.Get(f, 6);
		if (!((prev ^ flags) & FL_ONGROUND))
		{
			continue;
		}
		bool landing = (flags & FL_ONGROUND) != 0;
		float volume = 1.0;
		bool hurt = false;
		if (landing)
		{
			float fall = LandingSpeed(frames, tickrate, f, gravityHalfTick);
			if (fall < FALL_PUNCH_THRESHOLD)
			{
				continue;
			}
			volume = fall > MAX_SAFE_FALL_SPEED ? 1.0 : 0.85;
			hurt = fall > FALL_DAMAGE_SPEED;
		}
		// A frame with the player on the ground: the landing frame, or the last
		// one before the jump.
		int ground = landing ? f : f - 1;
		float pos[3];
		pos[0] = view_as<float>(frames.Get(ground, 0));
		pos[1] = view_as<float>(frames.Get(ground, 1));
		pos[2] = view_as<float>(frames.Get(ground, 2));
		char surface[64];
		GroundSurface(pos, surface, sizeof(surface));
		int index = g_StepSurfaces.FindString(surface);
		if (index < 0)
		{
			index = g_StepSurfaces.PushString(surface);
			char gameSound[128];
			if (StepSound(g_SurfLeft, surface, gameSound, sizeof(gameSound)))
			{
				PrecacheScriptSound(gameSound);
			}
			if (StepSound(g_SurfRight, surface, gameSound, sizeof(gameSound)))
			{
				PrecacheScriptSound(gameSound);
			}
		}
		steps.Set(f, index, STEP_SURFACE);
		steps.Set(f, volume, STEP_VOLUME);
		steps.Set(f, hurt ? 1 : 0, STEP_FALL_DAMAGE);
		if (hurt)
		{
			hurts++;
		}
		if (landing)
		{
			landings++;
		}
		else
		{
			jumps++;
		}
		if (index < sizeof(counts))
		{
			counts[index]++;
		}
	}
	char list[512], name[64], left[128];
	for (int k = 0; k < g_StepSurfaces.Length; k++)
	{
		g_StepSurfaces.GetString(k, name, sizeof(name));
		StepSound(g_SurfLeft, name, left, sizeof(left));
		Format(list, sizeof(list), "%s%s%s %d (%s)", list, k > 0 ? ", " : "", name, counts[k], left);
	}
	if (hurts > 0)
	{
		PrecacheScriptSound(FALL_DAMAGE_SOUND);
	}
	PrintToServer("[srl_replay] footsteps: %d jumps, %d landings (%d with the fall-damage sound); surfaces: %s", jumps, landings, hurts, list);
	return steps;
}

// The step sound (stepleft or stepright, by `side`) of a surface, following
// its base surfaces; "default" when it has none.
bool StepSound(StringMap side, const char[] surface, char[] sound, int maxlen)
{
	char name[64];
	strcopy(name, sizeof(name), surface);
	for (int depth = 0; depth < 16; depth++)
	{
		if (side.GetString(name, sound, maxlen))
		{
			return true;
		}
		if (!g_SurfBase.GetString(name, name, sizeof(name)))
		{
			if (StrEqual(name, "default"))
			{
				return false;
			}
			strcopy(name, sizeof(name), "default");
		}
	}
	return false;
}

// The surface (as named in surfaceproperties) under a player standing at pos:
// a short trace down from the middle of their feet, then from the corners of
// their box, the first that hits.
void GroundSurface(const float pos[3], char[] surface, int maxlen)
{
	static const float corners[][2] = {{0.0, 0.0}, {15.0, 15.0}, {-15.0, 15.0}, {15.0, -15.0}, {-15.0, -15.0}};
	strcopy(surface, maxlen, "default");
	for (int c = 0; c < sizeof(corners); c++)
	{
		float start[3], end[3];
		start[0] = pos[0] + corners[c][0];
		start[1] = pos[1] + corners[c][1];
		start[2] = pos[2] + 2.0;
		end[0] = start[0];
		end[1] = start[1];
		end[2] = pos[2] - 16.0;
		Handle trace = TR_TraceRayFilterEx(start, end, MASK_PLAYERSOLID, RayType_EndPoint, NotPlayers);
		bool hit = TR_DidHit(trace);
		char material[PLATFORM_MAX_PATH];
		if (hit)
		{
			TR_GetSurfaceName(trace, material, sizeof(material));
		}
		delete trace;
		if (!hit)
		{
			continue;
		}
		// Models ("**studio**") and the like have no material to read.
		if (material[0] != '\0' && material[0] != '*')
		{
			MaterialSurface(material, surface, maxlen);
		}
		return;
	}
}

bool NotPlayers(int entity, int mask)
{
	return entity > MaxClients;
}

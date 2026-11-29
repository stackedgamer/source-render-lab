// srl_replay's bot bodies as a chase or orbit camera sees them: the jump animation and standing on the ground, for every runner.

// Noclip never runs the game's jump code, so the model would never jump: at
// each recorded jump (the first tick off the ground, with the jump button
// held, as CCSGameMovement::CheckJumpButton) the plugin sends the temp entity
// the game sends then. CS:S's PLAYERANIMEVENT_JUMP is 3 (cs_playeranimstate.h:
// fire primary, fire secondary, throw grenade, jump, ...). The client's
// animation holds the jump until it sees the player on the ground again
// (CCSPlayerAnimState::HandleJumping), so ShowGround() sets FL_ONGROUND as
// recorded; noclip clears it every tick. Crouching needs nothing: the game's
// duck code runs in noclip on the recorded duck button and sets FL_DUCKING.
#define PLAYERANIMEVENT_JUMP 3

bool IsJump(ArrayList frames, int f)
{
	return f >= 1 && f < frames.Length
		&& (frames.Get(f - 1, 6) & FL_ONGROUND) && !(frames.Get(f, 6) & FL_ONGROUND)
		&& (frames.Get(f, 5) & IN_JUMP);
}

void PlayJump(int client, ArrayList frames, int f)
{
	if (!IsJump(frames, f))
	{
		return;
	}
	TE_Start("PlayerAnimEvent");
	TE_WriteNum("m_hPlayer", EntityHandle(client));
	TE_WriteNum("m_iEvent", PLAYERANIMEVENT_JUMP);
	TE_WriteNum("m_nData", 0);
	TE_SendToAll();
}

// The entity's network handle (index and serial number), as an EHANDLE
// property holds it: the client ignores an event whose serial doesn't match.
int EntityHandle(int entity)
{
	return EntIndexToEntRef(entity) & ~(1 << 31);
}

// After the bots' movement, so the snapshot carries the recorded ground flag.
public void OnPlayerRunCmdPost(int client, int buttons, int impulse, const float vel[3], const float angles[3], int weapon, int subtype, int cmdnum, int tickcount, int seed, const int mouse[2])
{
	if (g_Playing && client != g_Bot)
	{
		GhostGround(client);
		return;
	}
	if (g_Frame < 0 || client != g_Bot || g_Frame >= g_Frames.Length)
	{
		return;
	}
	ShowGround(client, g_Frames, g_Frame);
}

void ShowGround(int client, ArrayList frames, int f)
{
	int flags = GetEntityFlags(client);
	int recorded = frames.Get(f, 6) & FL_ONGROUND;
	if ((flags & FL_ONGROUND) != recorded)
	{
		SetEntityFlags(client, (flags & ~FL_ONGROUND) | recorded);
	}
}

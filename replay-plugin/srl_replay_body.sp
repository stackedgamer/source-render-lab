// srl_replay's bot body as a chase or orbit camera sees it: the jump animation and standing on the ground.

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

bool IsJump(int f)
{
	return f >= 1 && f < g_Frames.Length
		&& (g_Frames.Get(f - 1, 6) & FL_ONGROUND) && !(g_Frames.Get(f, 6) & FL_ONGROUND)
		&& (g_Frames.Get(f, 5) & IN_JUMP);
}

void PlayJump(int client, int f)
{
	if (!IsJump(f))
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

// After the bot's movement, so the snapshot carries the recorded ground flag.
public void OnPlayerRunCmdPost(int client, int buttons, int impulse, const float vel[3], const float angles[3], int weapon, int subtype, int cmdnum, int tickcount, int seed, const int mouse[2])
{
	if (g_Frame < 0 || client != g_Bot || g_Frame >= g_Frames.Length)
	{
		return;
	}
	ShowGround(client, g_Frame);
}

void ShowGround(int client, int f)
{
	int flags = GetEntityFlags(client);
	int recorded = g_Frames.Get(f, 6) & FL_ONGROUND;
	if ((flags & FL_ONGROUND) != recorded)
	{
		SetEntityFlags(client, (flags & ~FL_ONGROUND) | recorded);
	}
}

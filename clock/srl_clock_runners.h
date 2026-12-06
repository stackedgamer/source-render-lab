// A race whose camera follows several runners (docs/race-follow.md): the anchor mixed between them, and each drawn as solid as it is followed; included by srl_clock_camera.h.

// A race: where runner r is drawn this frame (kept from before while it is missing).
static const float *cam_runner_at(int r)
{
	typedef void *(*GetEntFn)(void *, int);
	void *ent = (*(GetEntFn **)g_cam_entities)[SLOT_ENTITIES_GET](g_cam_entities, g_cam_runner_ent[r]);
	void *rend = ent ? (*(void *(***)(void *))ent)[SLOT_UNKNOWN_RENDERABLE](ent) : NULL;
	const float *o = rend ? (*(const float *(***)(void *))rend)[SLOT_RENDERABLE_ORIGIN](rend) : NULL;
	if (o)
		memcpy(g_cam_runner_at[r], o, sizeof g_cam_runner_at[r]);
	return g_cam_runner_at[r];
}

// Where the players the camera shows are drawn this frame (feet), for the
// capture layer to keep settled snow off them (srl_present_players): a race's
// runners, else the followed player, each only while its body is drawn (at
// the eye it isn't: first person stays as it was). Returns how many.
static int cam_players(float (*out)[3], int most)
{
	if (!g_cam_entities)
		return 0;
	int n = 0;
	for (int r = 0; r < g_cam_runners && n < most; r++)
		if (g_cam_body || g_cam_runner_ent[r] != g_cam_entity)
			memcpy(out[n++], cam_runner_at(r), sizeof out[0]);
	if (!g_cam_runners && g_cam_entity && g_cam_body && most > 0)
		memcpy(out[n++], g_cam_last_anchor, sizeof out[0]);
	return n;
}

// A race: the anchor this frame, mixed between the runners as the lines around it say,
// each runner's weight, and the one weighing most followed. Returns that runner.
static int cam_runners_anchor(void)
{
	const float *lines[2] = {g_cam[g_cam_lo], g_cam[g_cam_hi]};
	float share[2] = {1.0f - g_cam_u, g_cam_u};
	memset(g_cam_weight, 0, sizeof g_cam_weight);
	float at[3] = {0.0f, 0.0f, 0.0f};
	for (int l = 0; l < 2; l++)
	{
		int a = (int)lines[l][13], b = (int)lines[l][14];
		float m = lines[l][15];
		const float *pa = cam_runner_at(a), *pb = cam_runner_at(b);
		for (int i = 0; i < 3; i++)
			at[i] += share[l] * (pa[i] + (pb[i] - pa[i]) * m);
		g_cam_weight[a] += share[l] * (1.0f - m);
		g_cam_weight[b] += share[l] * m;
	}
	memcpy(g_cam_last_anchor, at, sizeof at);
	int main = 0;
	for (int r = 1; r < g_cam_runners; r++)
		if (g_cam_weight[r] > g_cam_weight[main])
			main = r;
	g_cam_entity = g_cam_runner_ent[main];
	return main;
}

// A race whose camera follows several runners (srl_clock_camera.h): each
// runner's body and held weapon drawn as solid as the camera follows them
// (weight 1: as the game draws a player, render mode normal and white),
// toward the look the server last sent (the plugin's see-through colour) as
// the weight falls; the followed one (`main`) faded near its eye as above.
// The server's look is what the entity holds whenever it differs from what
// was written here the frame before (a network update wrote it back).
#define LOOK_ENTITIES 4096
static unsigned char g_look_server[LOOK_ENTITIES][5];   // render mode, r, g, b, alpha
static unsigned char g_look_written[LOOK_ENTITIES][5];
static unsigned char g_look_known[LOOK_ENTITIES];

static void look_apply(void *ent, int index, float w, int fade)
{
	if (!ent || index <= 0 || index >= LOOK_ENTITIES)
		return;
	unsigned char *c = (unsigned char *)ent + g_body_off_color;
	unsigned char *mode = (unsigned char *)ent + g_body_off_mode;
	unsigned char now[5] = {*mode, c[0], c[1], c[2], c[3]};
	if (!g_look_known[index] || memcmp(now, g_look_written[index], 5) != 0)
	{
		memcpy(g_look_server[index], now, 5);
		g_look_known[index] = 1;
	}
	const unsigned char *s = g_look_server[index];
	unsigned char out[5];
	memcpy(out, s, 5);
	if (s[0] != 0)
	{
		w = fminf(fmaxf(w, 0.0f), 1.0f);
		for (int i = 1; i < 5; i++)
			out[i] = (unsigned char)lroundf((float)s[i] + (255.0f - (float)s[i]) * w);
		out[0] = out[1] == 255 && out[2] == 255 && out[3] == 255 && out[4] == 255 ? 0 : s[0];
	}
	if (fade < 255)
	{
		out[0] = 1;
		out[4] = out[4] < fade ? out[4] : (unsigned char)fade;
	}
	*mode = out[0];
	memcpy(c, out + 1, 4);
	memcpy(g_look_written[index], out, 5);
}

static void runners_frame(int main)
{
	if (g_body_off_color < 0 || g_body_off_mode < 0 || !g_body_entities)
		return;
	typedef void *(*GetEntFn)(void *, int);
	GetEntFn get = (*(GetEntFn **)g_body_entities)[SLOT_ENTITIES_GET];
	for (int r = 0; r < g_cam_runners; r++)
	{
		int index = g_cam_runner_ent[r];
		void *ent = get(g_body_entities, index);
		if (!ent)
			continue;
		int fade = r == main ? g_body_fade : 255;
		look_apply(ent, index, g_cam_weight[r], fade);
		unsigned int handle = g_weapon_off_active >= 0 ? *(const unsigned int *)((const char *)ent + g_weapon_off_active) : 0xFFFFFFFFu;
		if (handle != 0xFFFFFFFFu)
			look_apply(get(g_body_entities, (int)(handle & 0xFFF)), (int)(handle & 0xFFF), g_cam_weight[r], fade);
	}
}


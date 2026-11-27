// A player demo's first-person camera moved every game frame (SRL_CLOCK_SMOOTH_VIEW=<seconds per demo tick>, docs/demos.md), included by srl_clock_camera.h, whose SetupEngineView hook calls it.
//
// Demo playback moves the recorder's view once per demo tick, and not even
// that when the recorder missed updates (gaps of 5-7 ticks are common): every
// game frame in between shows the same view, then it jumps, so the blur's
// samples are one or two copies of the picture instead of a streak. This
// keeps the view's real updates (where it changed) with the time of the tick
// each came in, and shows the view one tick late, interpolated between the
// updates around that time; past the newest it carries on at the last speed
// for up to 8 ticks (then holds the newest: the player stopped), so a missed
// update lands where the camera already is.
// Ticks are timed from where the view changes between two frames less than
// half a tick apart. More than 400 units or 45 degrees per tick is a cut
// (a teleport, a respawn): shown at once, the updates before it dropped.
// Newer demos play the view interpolated already (hyperion moves every frame):
// a view that changes twice inside one tick is left alone from then on.

#define SMOOTH_RING 32
#define SMOOTH_REACH 8  // ticks the view carries on past its newest update
static double g_smooth_tick;          // seconds per demo tick; 0: off
static double g_smooth_phase = -1.0;  // game time of a tick's start; below 0: not learned yet
static double g_smooth_at[SMOOTH_RING];   // each update's tick start
static float g_smooth_v[SMOOTH_RING][6];  // its origin, pitch, yaw, roll
static int g_smooth_n;                    // updates held, the newest at (g_smooth_n - 1) % SMOOTH_RING
static double g_smooth_last_t = -1.0;
static float g_smooth_last_v[6];
static double g_smooth_change_t = -1.0;  // game time of the last change seen between close frames
static int g_smooth_moving;               // changes less than a tick apart, in a row

static void smooth_init(void)
{
	const char *s = getenv("SRL_CLOCK_SMOOTH_VIEW");
	g_smooth_tick = s && atof(s) > 0.0 ? atof(s) : 0.0;
	if (g_smooth_tick > 0.0)
		fprintf(stderr, "[srl_clock] smooth view: the demo's camera carried between its ticks (%.6f s each), one tick late\n",
			g_smooth_tick);
}

// Update i back from the newest (0 = newest).
static int smooth_slot(int back)
{
	return (g_smooth_n - 1 - back) % SMOOTH_RING;
}

static void smooth_mix(const float *a, const float *b, float u, float *out)
{
	for (int i = 0; i < 3; i++)
		out[i] = a[i] + (b[i] - a[i]) * u;
	for (int i = 3; i < 6; i++)
		out[i] = cam_lerp_angle(a[i], b[i], u);
}

// Whether going from a to b over `ticks` ticks is a cut.
static int smooth_cut(const float *a, const float *b, double ticks)
{
	float d[3] = {b[0] - a[0], b[1] - a[1], b[2] - a[2]};
	float turn = 0.0f;
	for (int i = 3; i < 6; i++)
		turn = fmaxf(turn, fabsf(cam_lerp_angle(a[i], b[i], 1.0f) - a[i]));
	double per = ticks < 1.0 ? 1.0 : ticks;
	return sqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) / per > 400.0 || turn / per > 45.0;
}

// The game's view of the frame drawn at game time t, changed in place.
static void smooth_view(double t, float *origin, float *angles)
{
	double tick = g_smooth_tick;
	float v[6] = {origin[0], origin[1], origin[2], angles[0], angles[1], angles[2]};
	int changed = g_smooth_last_t < 0.0 || memcmp(v, g_smooth_last_v, sizeof v) != 0;
	if (changed && g_smooth_last_t >= 0.0 && t - g_smooth_last_t < 0.5 * tick)
	{
		g_smooth_phase = 0.5 * (t + g_smooth_last_t);  // a tick started between the two frames
		g_smooth_moving = g_smooth_change_t >= 0.0 && t - g_smooth_change_t < 0.9 * tick ? g_smooth_moving + 1 : 0;
		g_smooth_change_t = t;
		if (g_smooth_moving >= 4)
		{
			fprintf(stderr, "[srl_clock] smooth view: the demo's view already moves every frame: left alone\n");
			g_smooth_tick = 0.0;
			return;
		}
	}
	g_smooth_last_t = t;
	memcpy(g_smooth_last_v, v, sizeof v);
	if (g_smooth_phase < 0.0)
		return;
	if (changed)
	{
		double at = g_smooth_phase + floor((t - g_smooth_phase) / tick) * tick;
		if (g_smooth_n)
		{
			int s = smooth_slot(0);
			if (smooth_cut(g_smooth_v[s], v, (at - g_smooth_at[s]) / tick))
				g_smooth_n = 0;
		}
		// A second change in the newest update's tick replaces it.
		if (g_smooth_n && g_smooth_at[smooth_slot(0)] >= at)
			g_smooth_n--;
		int s = g_smooth_n % SMOOTH_RING;
		g_smooth_at[s] = at;
		memcpy(g_smooth_v[s], v, sizeof v);
		g_smooth_n++;
	}
	if (g_smooth_n < 2)
		return;
	int held = g_smooth_n < SMOOTH_RING ? g_smooth_n : SMOOTH_RING;
	double when = t - tick;  // one tick late
	int n0 = smooth_slot(0), n1 = smooth_slot(1);
	float out[6];
	if (when >= g_smooth_at[n0])
	{
		// Past the newest update: on at the last speed, for a while.
		double span = g_smooth_at[n0] - g_smooth_at[n1];
		double past = when - g_smooth_at[n0];
		if (span <= 0.0 || span > SMOOTH_REACH * tick || past > SMOOTH_REACH * tick)
			memcpy(out, g_smooth_v[n0], sizeof out);
		else
			smooth_mix(g_smooth_v[n1], g_smooth_v[n0], (float)(1.0 + past / span), out);
	}
	else
	{
		int back = 1;
		while (back < held - 1 && g_smooth_at[smooth_slot(back)] > when)
			back++;
		int a = smooth_slot(back), b = smooth_slot(back - 1);
		if (when <= g_smooth_at[a])
			memcpy(out, g_smooth_v[a], sizeof out);
		else
			smooth_mix(g_smooth_v[a], g_smooth_v[b], (float)((when - g_smooth_at[a]) / (g_smooth_at[b] - g_smooth_at[a])), out);
	}
	memcpy(origin, out, 3 * sizeof(float));
	memcpy(angles, out + 3, 3 * sizeof(float));
}

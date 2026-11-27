// Slow motion from a prepared speed path (SRL_CLOCK_SPEED, docs/game-hooks.md), included by srl_clock.c.
//
// The file: lines `t speed`, t in video seconds from the recording's first
// frame (rising), speed in game seconds per video second (0.05 to 4, or 0.0001
// in a freeze: never 0, frame times divide by it); linear
// between lines, held outside them. Each game frame's host_framerate and the
// clock's own step are scaled by the speed at the frame's start, so the whole
// game, its clock included, runs slower or faster, while the video's frames,
// the blur's samples and the camera path (srl_clock_camera.h) stay on video
// time. Needs host_framerate (srl_tickrate's hook): with the game's own frame
// time (Momentum) it stays off. Before the recording and after it: speed 1.

#define SPEED_MAX 200000
#define SPEED_FX 1048576.0  // game time is kept in clock steps x 2^20
static int g_speed_n;
static float (*g_speed)[2];
static atomic_ullong g_game_fx;   // game time since the clock started (only with a speed path)
static uint64_t g_speed_rec;      // clock steps done at the recording's first frame
static double g_cur_speed = 1.0;  // the speed of the frame in progress

static void speed_load(const char *path)
{
	FILE *f = path && *path ? fopen(path, "r") : NULL;
	if (path && *path && !f)
		fprintf(stderr, "[srl_clock] speed path %s can't be read: normal speed\n", path);
	if (!f)
		return;
	g_speed = calloc(SPEED_MAX, sizeof *g_speed);
	char line[256];
	int bad = 0;
	while (g_speed && fgets(line, sizeof line, f) && g_speed_n < SPEED_MAX)
	{
		if (line[0] == '#' || line[0] == '\n')
			continue;
		float *k = g_speed[g_speed_n];
		if (sscanf(line, "%f %f", &k[0], &k[1]) == 2 && (g_speed_n == 0 || k[0] > g_speed[g_speed_n - 1][0]) &&
			k[1] >= 0.0001f && k[1] <= 4.0f)
			g_speed_n++;
		else
			bad = 1;
	}
	fclose(f);
	if (bad || g_speed_n == 0)
	{
		fprintf(stderr, "[srl_clock] speed path %s: needs rising `t speed` lines, speed 0.0001-4: normal speed\n", path);
		g_speed_n = 0;
		return;
	}
	fprintf(stderr, "[srl_clock] speed path: %d keys, %.3f to %.3f s of video\n", g_speed_n, g_speed[0][0],
		g_speed[g_speed_n - 1][0]);
}

// The speed at video time v.
static double speed_at(double v)
{
	if (!g_speed_n)
		return 1.0;
	int lo = 0, hi = g_speed_n - 1;
	if (v <= g_speed[0][0])
		return g_speed[0][1];
	if (v >= g_speed[hi][0])
		return g_speed[hi][1];
	while (hi - lo > 1)
	{
		int mid = (lo + hi) / 2;
		if (g_speed[mid][0] <= v)
			lo = mid;
		else
			hi = mid;
	}
	double u = (v - g_speed[lo][0]) / (g_speed[hi][0] - g_speed[lo][0]);
	return g_speed[lo][1] + (g_speed[hi][1] - g_speed[lo][1]) * u;
}

// The game time a frame of `steps` clock steps at the current speed covered.
static void speed_add(uint64_t steps)
{
	if (g_speed_n)
		atomic_fetch_add(&g_game_fx, (unsigned long long)llround((double)steps * g_cur_speed * SPEED_FX));
}

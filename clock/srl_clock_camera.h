// The camera placed from a prepared path every game frame (SRL_CLOCK_CAMERA, docs/game-hooks.md), or a demo's own view smoothed (srl_clock_smooth.h), included by srl_clock.c (Linux).
//
// The game builds each frame's view in CViewRender::SetUpViews: the player's
// or SourceTV's own camera, then the engine's IClientEngineTools::
// SetupEngineView ("VCLIENTENGINETOOLS001", SLOT_TOOLS_SETUP_VIEW in srl_clock_slots.h, there for Valve's
// movie tools), and only then the culling, the sound's listener and the
// drawing. Wrapping it moves all of them with the camera, in every game frame,
// so the blur's samples each get their own camera. (IClientMode::OverrideView,
// just before it, is skipped in SourceTV playback.)
//
// The path is a text file: an anchor line, `eye` (offsets from the view the
// game worked out, the followed player's eye in first person), `entity N`
// (offsets from where entity N is drawn this frame, a player's feet: through
// "VClientEntityList003", IClientUnknown and IClientRenderable,
// GetRenderOrigin: srl_clock_slots.h; `entity N focus H` also tells the layer's depth of
// field the distance, along the view, to the point H units above it) or
// `world`, then
// lines `t x y z pitch yaw roll fov` (seconds from the recording's first frame,
// rising; fov in the game's 4:3 degrees, as default_fov), and optionally `own`:
// the share (0-1) of the game's own view shown instead, eased over to the
// player's eye (a `first_person` key), then optionally `world aim lpitch lyaw`
// (keys placed in the map): x y z are that share in the map rather than from the
// anchor (origin = xyz + anchor x (1 - world)), and the angles that share aim at
// the point `focus` above the anchor, turned by lpitch/lyaw. Between lines it's linear, angles the
// short way round; before the first and after the last line, held. Writing
// dense lines (every tick) is the path maker's job.
//
// A race whose camera follows several runners (docs/race.md) names their
// entities on the anchor line (`entity N focus H runners E0 E1 ...`) and ends
// every line (all 13 numbers) with `a b m`: the anchor is where runner a is
// drawn mixed toward runner b by m, each line's mixed between lines, so a
// change of runner glides (or, with lines either side of the change, cuts).
// The runner weighing most is the followed one (its body faded at the eye,
// its weapon shown); each runner is drawn as solid as its weight, toward its
// server look (the plugin paints them all see-through in a colour each).

#define CAM_MAX 200000
#define CAM_RING 4096
static int g_cam_state;   // 0 not looked at, 1 on, -1 off
static int g_cam_eye;     // anchor: the game's own view
static int g_cam_entity;  // anchor: this entity, or 0
static void *g_cam_entities;  // the client's entity list
static float g_cam_last_anchor[3];
static float g_cam_focus_height = -1.0f;  // `focus H`; below 0: none
static float g_cam_focus[FOV_RING];       // per frame, as the view's ring
static int g_cam_n;
static float (*g_cam)[16]; // t x y z pitch yaw roll fov own world aim lpitch lyaw a b m
#define CAM_RUNNERS 64  // a race's runners: at most the game's player slots
static int g_cam_runners;                 // a race's runners (`runners`), or 0
static int g_cam_runner_ent[CAM_RUNNERS];  // their entities
static float g_cam_runner_at[CAM_RUNNERS][3];  // where each was last drawn
static float g_cam_weight[CAM_RUNNERS];    // how much the camera follows each this frame
static int g_cam_lo, g_cam_hi;             // the lines around this frame's time, and how far between
static float g_cam_u;
static void runners_frame(int main);  // srl_clock_runners.h
static int cam_runners_anchor(void);
static int g_cam_own;      // some line shows the game's own view
static void cam_world_model(int on);
typedef unsigned char (*SetupViewFn)(void *, float *, float *, float *);
static SetupViewFn real_setup_view;
static uint64_t g_cam_steps[CAM_RING];  // the clock's steps as each frame was drawn
static long long g_cam_t0 = -1;         // steps at the recording's first frame
static FILE *g_cam_log;
static uint64_t g_cam_next_try;

static void camera_load(const char *path)
{
	FILE *f = fopen(path, "r");
	if (!f)
	{
		fprintf(stderr, "[srl_clock] camera path %s can't be read: camera left alone\n", path);
		g_cam_state = -1;
		return;
	}
	g_cam = calloc(CAM_MAX, sizeof *g_cam);
	char line[512];
	int anchor = 0;
	g_cam_runners = 0;
	while (g_cam && fgets(line, sizeof line, f) && g_cam_n < CAM_MAX)
	{
		if (line[0] == '#' || line[0] == '\n')
			continue;
		if (!anchor)
		{
			anchor = strncmp(line, "eye", 3) == 0 ? 1 : strncmp(line, "world", 5) == 0 ? 2 : -1;
			if (sscanf(line, "entity %d", &g_cam_entity) == 1 && g_cam_entity > 0)
				anchor = 3;
			if (anchor == 3 && sscanf(line, "entity %*d focus %f", &g_cam_focus_height) != 1)
				g_cam_focus_height = -1.0f;
			const char *r = anchor == 3 ? strstr(line, " runners") : NULL;
			for (r = r ? r + 8 : NULL; r && g_cam_runners < CAM_RUNNERS;)
			{
				char *end;
				long e = strtol(r, &end, 10);
				if (end == r || e <= 0)
					break;
				g_cam_runner_ent[g_cam_runners++] = (int)e;
				r = end;
			}
			continue;
		}
		float *k = g_cam[g_cam_n];
		int got = sscanf(line, "%f %f %f %f %f %f %f %f %f %f %f %f %f %f %f %f", &k[0], &k[1], &k[2], &k[3], &k[4], &k[5], &k[6], &k[7],
			&k[8], &k[9], &k[10], &k[11], &k[12], &k[13], &k[14], &k[15]);
		if (got == 8)
			k[8] = 0.0f;
		if (got < 13)
			k[9] = k[10] = k[11] = k[12] = 0.0f;
		if (got < 16)
			k[13] = k[14] = k[15] = 0.0f;
		int runners_ok = got == 16 ? g_cam_runners > 0 && k[13] >= 0.0f && k[13] < (float)g_cam_runners && k[14] >= 0.0f &&
			k[14] < (float)g_cam_runners && k[15] >= 0.0f && k[15] <= 1.0f : g_cam_runners == 0;
		if ((got == 8 || got == 9 || got == 13 || got == 16) && runners_ok && (g_cam_n == 0 || k[0] > g_cam[g_cam_n - 1][0]) && k[7] > 1.0f && k[7] < 179.0f && k[8] >= 0.0f && k[8] <= 1.0f &&
			k[9] >= 0.0f && k[9] <= 1.0f && k[10] >= 0.0f && k[10] <= 1.0f)
		{
			g_cam_own |= k[8] > 0.0f;
			g_cam_n++;
		}
		else
			anchor = -1;
	}
	fclose(f);
	if (anchor <= 0 || g_cam_n == 0)
	{
		fprintf(stderr, "[srl_clock] camera path %s: needs `eye`, `entity N` or `world`, then rising `t x y z pitch yaw roll fov` lines: camera left alone\n", path);
		g_cam_runners = 0;
		g_cam_state = -1;
		return;
	}
	g_cam_eye = anchor == 1;
	if (g_cam_focus_height >= 0.0f)
		fprintf(stderr, "[srl_clock] camera path: the depth of field focuses %g units above the entity\n", g_cam_focus_height);
	fprintf(stderr, "[srl_clock] camera path: %d keys, %.3f to %.3f s, anchored to %s %d\n", g_cam_n, g_cam[0][0],
		g_cam[g_cam_n - 1][0], anchor == 1 ? "the game's view" : anchor == 3 ? "entity" : "the world", g_cam_entity);
	if (g_cam_runners)
		fprintf(stderr, "[srl_clock] camera path: follows %d runners, entities %d to %d\n", g_cam_runners, g_cam_runner_ent[0],
			g_cam_runner_ent[g_cam_runners - 1]);
	const char *log = getenv("SRL_CLOCK_CAMERA_LOG");
	g_cam_log = log && *log ? fopen(log, "w") : NULL;
}

static float cam_lerp_angle(float a, float b, float u)
{
	float d = fmodf(b - a + 540.0f, 360.0f) - 180.0f;
	return a + d * u;
}

#include "srl_clock_smooth.h"

// The player's view calmed for easing into or out of it: their angles followed
// over CAM_CALM seconds of game time (slow motion stretches a strafe over more
// video), so the camera turns toward where they look rather than with every
// strafe; their own angles come in only near the ease's end.
#define CAM_CALM 0.6
#define BODY_SOLID 64.0f
#define BODY_GONE 16.0f
static float g_cam_calm[3];
static double g_cam_calm_t = -1.0;

static void cam_calm_follow(double t, const float *angles)
{
	double dt = t - g_cam_calm_t;
	if (dt < 0.0 || dt > 0.5)
		memcpy(g_cam_calm, angles, sizeof g_cam_calm);
	else
		for (int i = 0; i < 3; i++)
			g_cam_calm[i] = cam_lerp_angle(g_cam_calm[i], angles[i], 1.0f - expf((float)(-dt * speed_at(t) / CAM_CALM)));
	g_cam_calm_t = t;
}

// The path at time t: position, angles, fov, own view's share, world share, aim share, look pitch, look yaw.
static void camera_at(double t, float out[12])
{
	int lo = 0, hi = g_cam_n - 1;
	if (t <= g_cam[0][0])
		hi = 0;
	else if (t >= g_cam[hi][0])
		lo = hi;
	else
		while (hi - lo > 1)
		{
			int mid = (lo + hi) / 2;
			if (g_cam[mid][0] <= t)
				lo = mid;
			else
				hi = mid;
		}
	const float *a = g_cam[lo], *b = g_cam[hi];
	float u = hi == lo ? 0.0f : (float)((t - a[0]) / (b[0] - a[0]));
	g_cam_lo = lo;
	g_cam_hi = hi;
	g_cam_u = u;
	for (int i = 0; i < 3; i++)
		out[i] = a[1 + i] + (b[1 + i] - a[1 + i]) * u;
	for (int i = 3; i < 6; i++)
		out[i] = cam_lerp_angle(a[1 + i], b[1 + i], u);
	for (int i = 6; i < 11; i++)
		out[i] = a[1 + i] + (b[1 + i] - a[1 + i]) * u;
	out[11] = cam_lerp_angle(a[12], b[12], u);
}

// In the game's SetUpViews, on the main thread, once per frame: the view's
// origin, angles (pitch, yaw, roll) and 4:3 field of view, to change in place.
static void body_frame(void *ent);  // srl_clock_body.h
static void weapon_frame(int body_drawn);
static int g_cam_body = 1;          // the followed player's body is drawn (cl_first_person_uses_world_model)
static int g_body_fade = 255;       // how solid it draws the followed player (255 solid)
static int g_live_on;                // srl_clock_live.h: the live viewfinder's link is open
static double live_frame(uint64_t f, float *origin, float *angles, float *fov);
static void live_report(uint64_t f, const float *origin, const float *angles, float fov);

// The followed player's client entity, or NULL.
static void *cam_followed(void)
{
	if (!g_cam_entity || !g_cam_entities)
		return NULL;
	typedef void *(*GetEntFn)(void *, int);
	return (*(GetEntFn **)g_cam_entities)[SLOT_ENTITIES_GET](g_cam_entities, g_cam_entity);
}

static unsigned char hook_setup_view(void *self, float *origin, float *angles, float *fov)
{
	unsigned char r = real_setup_view(self, origin, angles, fov);
	uint64_t f = g_frames;  // the frame being drawn
	weapon_frame(g_cam_body);
	// The world is drawn at the frame's end: with host_framerate the game moves
	// on by this frame's steps before drawing (seen in the camera log: the long
	// frame showed the eye 48 steps on), the clock only after it.
	uint64_t steps = atomic_load(&g_virtual) ? atomic_load(&g_steps_done) + (g_own_frametime && !g_rate_hook ? 0 : g_cur_steps) : 0;
	g_cam_steps[f % CAM_RING] = steps;
	long long from = atomic_load(&g_record_from);
	if (g_cam_t0 < 0 && from >= 0 && f - (uint64_t)from < CAM_RING)
		g_cam_t0 = (long long)g_cam_steps[from % CAM_RING];
	// Until the recording's first frame is known, the path's start: that frame
	// itself is drawn before the clock learns it is the first.
	double t = g_cam_t0 < 0 ? -1.0 : (double)((long long)steps - g_cam_t0) * g_step;
	if (g_live_on)
	{
		// The live viewfinder: the app's pose, or a path on real time.
		t = live_frame(f, origin, angles, fov);
		if (t < 0.0)
		{
			// Flying: the body seen whole, whatever the last path left it at.
			if (g_cam_body)
			{
				g_body_fade = 255;
				if (g_cam_runners && g_cam_entities)
					runners_frame(-1);
				else
					body_frame(cam_followed());
			}
			live_report(f, origin, angles, *fov);
			return r;
		}
	}
	// A demo's own view carried between its ticks (without a path, or for a
	// path's player's view). Game time as drawn, slow motion's scaling included;
	// only on the clock's time: before it runs, game time stands still.
	float game[3] = {origin[0], origin[1], origin[2]};
	if ((!g_cam_n || g_cam_own) && g_smooth_tick > 0.0 && !g_live_on && atomic_load(&g_virtual))
	{
		double drawn = steps ? (double)(g_own_frametime && !g_rate_hook ? 0 : g_cur_steps) * g_step * (g_speed_n ? g_cur_speed : 1.0) : 0.0;
		smooth_view(now() + drawn, origin, angles);
	}
	if (!g_cam_n)
	{
		if (g_cam_log && t >= 0.0)
			fprintf(g_cam_log, "%llu %.6f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f\n", (unsigned long long)f, t, game[0],
				game[1], game[2], origin[0], origin[1], origin[2], angles[0], angles[1], angles[2], *fov);
		return r;
	}
	float c[12], eye[3] = {game[0], game[1], game[2]};
	float own[7] = {origin[0], origin[1], origin[2], angles[0], angles[1], angles[2], *fov};
	if (g_cam_own)
		cam_calm_follow(t, own + 3);
	camera_at(t, c);
	float *anchor = g_cam_eye ? eye : g_cam_last_anchor;
	// Without a player's-view line nothing fades or hides the body: drawn
	// solid (the live viewfinder's player's view had left it hidden or
	// see-through; a render's runner sets it drawn from the start).
	if (!g_cam_own && t >= 0.0)
	{
		g_body_fade = 255;
		cam_world_model(1);
	}
	int main = -1;
	if (g_cam_runners && g_cam_entities)
		main = cam_runners_anchor();
	else if (g_cam_entity && g_cam_entities)
	{
		// Where the entity is drawn this frame (interpolated already); kept
		// from the frame before while it is missing (outside what was sent).
		void *ent = cam_followed();
		void *rend = ent ? (*(void *(***)(void *))ent)[SLOT_UNKNOWN_RENDERABLE](ent) : NULL;
		const float *o = rend ? (*(const float *(***)(void *))rend)[SLOT_RENDERABLE_ORIGIN](rend) : NULL;
		if (o)
			memcpy(g_cam_last_anchor, o, sizeof g_cam_last_anchor);
		body_frame(ent);
	}
	for (int i = 0; i < 3; i++)
		origin[i] = c[i] + anchor[i] * (1.0f - c[8]);
	memcpy(angles, c + 3, 3 * sizeof(float));
	if (c[9] > 0.0f)
	{
		// Aiming at the player from where the camera is, turned by the look.
		float h = g_cam_focus_height >= 0.0f ? g_cam_focus_height : 40.0f;
		float d[3] = {anchor[0] - origin[0], anchor[1] - origin[1], anchor[2] + h - origin[2]};
		float ap = atan2f(-d[2], hypotf(d[0], d[1])) * 180.0f / (float)M_PI + c[10];
		float ay = atan2f(d[1], d[0]) * 180.0f / (float)M_PI + c[11];
		angles[0] += (ap - angles[0]) * c[9];
		angles[1] = cam_lerp_angle(angles[1], ay, c[9]);
	}
	*fov = c[6];
	float look[2] = {angles[0], angles[1]};  // before the player's own view mixes in
	if (c[7] > 0.0f)
	{
		// Eased over to the player's own view (smoothed, for a demo).
		for (int i = 0; i < 3; i++)
			origin[i] += (own[i] - origin[i]) * c[7];
		// Toward the calmed view, the player's own angles only as the share nears 1
		// (a tenth of them at 0.75, half at 0.92).
		float sq = c[7] * c[7], strafes = sq * sq * sq * sq;
		for (int i = 0; i < 3; i++)
			angles[i] = cam_lerp_angle(angles[i], cam_lerp_angle(g_cam_calm[i], own[3 + i], strafes), c[7]);
		*fov += (own[6] - *fov) * c[7];
	}
	// The body fades as the camera nears the player's eye (solid until
	// BODY_SOLID units, gone at BODY_GONE, then not drawn at all: at the eye it
	// would fill the screen from inside). From the recording's start: before it
	// the runner's own commands set it. Only while easing into the player's
	// view: a key placed near them by hand keeps them solid (faded there, the
	// held weapon, never faded, floated beside a ghost).
	if (g_cam_own && t >= 0.0)
	{
		float d = c[7] > 0.0f ? sqrtf((origin[0] - own[0]) * (origin[0] - own[0]) + (origin[1] - own[1]) * (origin[1] - own[1]) +
			(origin[2] - own[2]) * (origin[2] - own[2])) : BODY_SOLID;
		float u = fminf(fmaxf((d - BODY_GONE) / (BODY_SOLID - BODY_GONE), 0.0f), 1.0f);
		g_body_fade = (int)lroundf(255.0f * u * u * (3.0f - 2.0f * u));
		cam_world_model(d > BODY_GONE);
	}
	if (main >= 0)
		runners_frame(main);
	// Mostly the player's view: the depth of field's own focus (the screen's centre).
	if (c[7] >= 0.5f)
		g_cam_focus[f % FOV_RING] = -1.0f;
	else if (g_cam_focus_height >= 0.0f)
	{
		float p = look[0] * (float)M_PI / 180.0f, y = look[1] * (float)M_PI / 180.0f;
		float to[3] = {anchor[0] - origin[0], anchor[1] - origin[1], anchor[2] + g_cam_focus_height - origin[2]};
		g_cam_focus[f % FOV_RING] = to[0] * cosf(p) * cosf(y) + to[1] * cosf(p) * sinf(y) - to[2] * sinf(p);
	}
	if (g_cam_log && t >= 0.0)
		fprintf(g_cam_log, "%llu %.6f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f\n", (unsigned long long)f, t, anchor[0],
			anchor[1], anchor[2], origin[0], origin[1], origin[2], angles[0], angles[1], angles[2], *fov);
	if (g_live_on)
		live_report(f, origin, angles, *fov);
	return r;
}

// An engine interface, found through the engine library's CreateInterface.
#ifdef _WIN32
static void *cam_engine_interface(const char *name)
{
	HMODULE m = GetModuleHandleA("engine.dll");
	CreateInterfaceFn factory = m ? (CreateInterfaceFn)(void *)GetProcAddress(m, "CreateInterface") : NULL;
	return factory ? factory(name, NULL) : NULL;
}
#else
static int cam_find_engine(struct dl_phdr_info *info, size_t size, void *out)
{
	(void)size;
	size_t n = strlen(info->dlpi_name);
	if (n >= 10 && strcmp(info->dlpi_name + n - 10, "/engine.so") == 0)
	{
		*(const char **)out = info->dlpi_name;
		return 1;
	}
	return 0;
}

static void *cam_engine_interface(const char *name)
{
	const char *path = NULL;
	dl_iterate_phdr(cam_find_engine, &path);
	void *lib = path ? dlopen(path, RTLD_NOW | RTLD_NOLOAD) : NULL;
	if (!lib)
		return NULL;
	CreateInterfaceFn factory = (CreateInterfaceFn)dlsym(lib, "CreateInterface");
	dlclose(lib);  // as client_factory(): the game must be able to unload it
	return factory ? factory(name, NULL) : NULL;
}
#endif

// The followed player's body is drawn for a camera away from the eye
// (cl_first_person_uses_world_model 1, set by the runner); at the eye, in the
// player's view, it would fill the screen from inside, so it is switched off
// there: IVEngineClient014's ClientCmd_Unrestricted (SLOT_ENGINE_CMD in the CS:S and
// TF2 SDKs), only when it changes.
static void *g_cam_engine;
static void cam_world_model(int on)
{
	static int state = -1;
	if (state == on || !g_cam_engine)
		return;
	state = on;
	g_cam_body = on;
	fprintf(stderr, "[srl_clock] camera: the followed player's body %s\n", on ? "drawn" : "hidden (the player's view)");
	typedef void (*CmdFn)(void *, const char *);
	((CmdFn)(*(void ***)g_cam_engine)[SLOT_ENGINE_CMD])(g_cam_engine, on ? "cl_first_person_uses_world_model 1" : "cl_first_person_uses_world_model 0");
}

#include "srl_clock_body.h"
#include "srl_clock_runners.h"
#include "srl_clock_live.h"

// The main thread, at the end of frame `f`: installs the hook once the client is loaded.
static void camera_frame(uint64_t f)
{
	if (g_cam_state == 0)
	{
		const char *live = getenv("SRL_CLOCK_LIVE");
		if (live && *live)
		{
			// The live viewfinder: paths come later, over the socket.
			g_cam_state = live_init(live) ? 1 : -1;
			return;
		}
		const char *path = getenv("SRL_CLOCK_CAMERA");
		if (!path || !*path)
		{
			// Without a path, the demo's own view smoothed, if asked for.
			smooth_init();
			g_cam_state = g_smooth_tick > 0.0 ? 1 : -1;
			const char *log = getenv("SRL_CLOCK_CAMERA_LOG");
			g_cam_log = g_cam_state == 1 && log && *log ? fopen(log, "w") : NULL;
			return;
		}
		camera_load(path);
		if (g_cam_state < 0)
			return;
		g_cam_state = 1;
	}
	if (g_cam_state != 1 || real_setup_view || f < g_cam_next_try)
		return;
	g_cam_next_try = f + 30;
	void *tools = cam_engine_interface("VCLIENTENGINETOOLS001");
	if (g_cam_own || g_live_on)
		g_cam_engine = cam_engine_interface("VEngineClient014");
	if (!tools)
		return;
	if (g_cam_entity || g_live_on)
	{
		CreateInterfaceFn client = client_factory();
		g_cam_entities = client ? client("VClientEntityList003", NULL) : NULL;
		if (!g_cam_entities)
			return;  // the client isn't loaded yet: try again
	}
	real_setup_view = (SetupViewFn)patch(tools, SLOT_TOOLS_SETUP_VIEW, (void *)hook_setup_view);
	if (real_setup_view && g_cam_entities && ((g_cam_entity && g_cam_n) || g_live_on))
		body_init(g_cam_entities);
	if (real_setup_view && g_cam_entities)
		weapon_init(g_cam_entities);
	fprintf(stderr, "[srl_clock] camera: the engine's SetupEngineView %s\n",
		!real_setup_view ? "could not be wrapped" : g_cam_n ? "wrapped: the path places the camera" : "wrapped: the view is smoothed");
	if (!real_setup_view)
		g_cam_state = -1;
}

// For the capture layer, after srl_present_view: the distance along the view
// from the camera to the followed player (`focus H`) in that present's frame,
// for the depth of field; -1 when there is none (auto focus then).
EXPORT float srl_present_focus(void)
{
	long long f = atomic_load(&g_fov_frame);
	float d = g_cam_focus_height < 0.0f || f < 0 ? -1.0f : g_cam_focus[f % FOV_RING];
	return d > 1.0f ? d : -1.0f;
}

// The camera's field of view, pitch, yaw, roll and position per frame, for the capture layer's depth effects (docs/game-hooks.md), included by srl_clock.c.
//
// With SRL_CLOCK_FOV=1, at the end of every frame on the main thread the clock
// asks the game's client for its current view (IBaseClientDLL::GetPlayerView,
// "VClient017" vtable slot 59: CS:S, TF2, DoD:S, HL2DM). That is the field of
// view the frame just finished was drawn with: scope zooms and the player's
// own setting included, horizontal, already widened for the window's shape.
// The layer asks for it per present (srl_present_view, with the pitch), lined
// up the same way as the frame's role. Where the client can't be asked
// (another engine, or a view that doesn't look right) the answer is -1 and
// the layer assumes the default. It stops asking once the recording is over
// or the client library is gone (the game quitting).

#define FOV_RING 256
static float g_fov[FOV_RING], g_pitch[FOV_RING], g_yaw[FOV_RING], g_roll[FOV_RING], g_far[FOV_RING];
static float g_pitch_latest, g_yaw_latest, g_roll_latest, g_far_latest = -1.0f;
static float g_origin[FOV_RING][3], g_origin_latest[3];
static double g_time[FOV_RING];   // game seconds as drawn, -1 before the clock runs
#define PLAYERS_MOST 64   // the players a frame shows that the layer is told of: a race's runners at most
static float g_players[FOV_RING][PLAYERS_MOST][3];
static int g_players_n[FOV_RING];
static int cam_players(float (*out)[3], int most);  // srl_clock_runners.h
static atomic_llong g_fov_frame = -1;   // frame of the last present the layer asked about
static atomic_uint g_fov_latest_bits = 0xbf800000u;  // -1.0f

static float fov_latest(void)
{
	unsigned bits = atomic_load(&g_fov_latest_bits);
	float f;
	memcpy(&f, &bits, sizeof f);
	return f;
}

typedef void *(*CreateInterfaceFn)(const char *, int *);
typedef unsigned char (*GetPlayerViewFn)(void *, void *);

static int g_fov_state;   // 0 not asked yet, 1 on, -1 off or given up
static void *g_client;
static GetPlayerViewFn g_get_view;   // its GetPlayerView, taken once it is found
static uint64_t g_fov_next_try;

#ifdef _WIN32
static HMODULE g_client_module;

static CreateInterfaceFn client_factory(void)
{
	g_client_module = GetModuleHandleA("client.dll");
	return g_client_module ? (CreateInterfaceFn)(void *)GetProcAddress(g_client_module, "CreateInterface") : NULL;
}

// The client library is still loaded (it goes away as the game quits).
static int client_loaded(void *fn)
{
	(void)fn;
	return GetModuleHandleA("client.dll") == g_client_module;
}
#else
#include <link.h>
static int find_client(struct dl_phdr_info *info, size_t size, void *out)
{
	(void)size;
	size_t n = strlen(info->dlpi_name);
	if (n >= 10 && strcmp(info->dlpi_name + n - 10, "/client.so") == 0)
	{
		*(const char **)out = info->dlpi_name;
		return 1;
	}
	return 0;
}

static CreateInterfaceFn client_factory(void)
{
	const char *path = NULL;
	dl_iterate_phdr(find_client, &path);
	void *lib = path ? dlopen(path, RTLD_NOW | RTLD_NOLOAD) : NULL;
	if (!lib)
		return NULL;
	CreateInterfaceFn f = (CreateInterfaceFn)dlsym(lib, "CreateInterface");
	// dlopen counted a reference: without giving it back the game can't
	// unload the library when it quits, and the quit then crashes.
	dlclose(lib);
	return f;
}

// The client library is still loaded (it goes away as the game quits).
static int client_loaded(void *fn)
{
	Dl_info info;
	return dladdr(fn, &info) != 0 && info.dli_fname && strstr(info.dli_fname, "client.so") != NULL;
}
#endif

// The recording is over: the frames after it, up to the quit, aren't asked about.
static int recording_over(uint64_t f)
{
	long long from = atomic_load(&g_record_from);
	uint64_t cycle = atomic_load(&g_skip) ? g_blur_k + 1 : g_blur_n;
	return from >= 0 && g_frames_wanted && f >= (uint64_t)from + g_frames_wanted * cycle + 8;
}

// CViewSetup's fields used here (public/view_shared.h): width, height, fov, origin, pitch, yaw, roll, zNear, zFar.
#define VIEW_WIDTH 16
#define VIEW_HEIGHT 24
#define VIEW_FOV 56
#define VIEW_ORIGIN 64
#define VIEW_PITCH 76
#define VIEW_YAW 80
#define VIEW_ROLL 84
#define VIEW_ZNEAR 88
#define VIEW_ZFAR 92

static float view_float(const unsigned char *v, int at)
{
	float f;
	memcpy(&f, v + at, sizeof f);
	return f;
}

static int view_int(const unsigned char *v, int at)
{
	int i;
	memcpy(&i, v + at, sizeof i);
	return i;
}

// The main thread, at the end of frame `f`.
static void fov_frame(uint64_t f)
{
	if (g_fov_state == 0)
	{
		const char *on = getenv("SRL_CLOCK_FOV");
		g_fov_state = on && strcmp(on, "1") == 0 ? 1 : -1;
	}
	float fov = -1.0f, pitch = 0.0f, yaw = 0.0f, roll = 0.0f, far_plane = -1.0f, origin[3] = {0.0f, 0.0f, 0.0f};
	int players = 0;
	if (g_fov_state == 1 && !g_client && f >= g_fov_next_try)
	{
		// The client library loads once the game is up; look again now and then.
		g_fov_next_try = f + 30;
		CreateInterfaceFn factory = client_factory();
		if (factory)
		{
			g_client = factory("VClient017", NULL);
			fprintf(stderr, "[srl_clock] the game's client: %s\n", g_client ? "found" : "no VClient017, field of view not known");
			if (g_client)
				g_get_view = (*(GetPlayerViewFn **)g_client)[SLOT_CLIENT_PLAYER_VIEW];
			else
				g_fov_state = -1;
		}
	}
	if (g_fov_state == 1 && g_client && recording_over(f))
	{
		fprintf(stderr, "[srl_clock] frame %llu: the recording is over, field of view no longer asked\n", (unsigned long long)f);
		g_fov_state = -1;
	}
	if (g_fov_state == 1 && g_client && !client_loaded((void *)g_get_view))
	{
		fprintf(stderr, "[srl_clock] the game's client is gone: field of view no longer asked\n");
		g_fov_state = -1;
	}
	if (g_fov_state == 1 && g_client)
	{
		// CViewSetup is copied in whole: room to spare.
		_Alignas(16) unsigned char view[2048];
		memset(view, 0, sizeof view);
		g_get_view(g_client, view);
		fov = view_float(view, VIEW_FOV);
		pitch = view_float(view, VIEW_PITCH);
		yaw = view_float(view, VIEW_YAW);
		roll = view_float(view, VIEW_ROLL);
		for (int i = 0; i < 3; i++)
			origin[i] = view_float(view, VIEW_ORIGIN + 4 * i);
		float znear = view_float(view, VIEW_ZNEAR);
		float zfar = view_float(view, VIEW_ZFAR);
		players = cam_players(g_players[f % FOV_RING], PLAYERS_MOST);
		// The far plane the depth was drawn with (the map's extents or its fog's).
		far_plane = zfar > znear * 2.0f && zfar < 1e6f ? zfar : -1.0f;
		int w = view_int(view, VIEW_WIDTH), h = view_int(view, VIEW_HEIGHT);
		static int logged;
		if (!(fov > 1.0f && fov < 179.0f) || !(znear > 0.5f && znear < 100.0f))
		{
			// Not a view as this build lays it out: stop asking.
			fprintf(stderr, "[srl_clock] the client's view doesn't look right (fov %g, near %g, %dx%d): field of view not known\n",
				fov, znear, w, h);
			g_fov_state = -1;
			fov = -1.0f;
			far_plane = -1.0f;
		}
		else
		{
			// Logged when it has moved a few degrees (a zoom eases over frames).
			static float last_logged = -100.0f;
			if (fabsf(fov - last_logged) >= 3.0f && logged < 500)
			{
				fprintf(stderr, "[srl_clock] frame %llu: field of view %.2f (near %g, far %g, %dx%d)\n", (unsigned long long)f,
					fov, znear, zfar, w, h);
				last_logged = fov;
				logged++;
			}
		}
	}
	g_fov[f % FOV_RING] = fov;
	g_pitch[f % FOV_RING] = pitch;
	g_pitch_latest = pitch;
	g_yaw[f % FOV_RING] = yaw;
	g_yaw_latest = yaw;
	g_roll[f % FOV_RING] = roll;
	g_roll_latest = roll;
	g_far[f % FOV_RING] = far_plane;
	g_far_latest = far_plane;
	memcpy(g_origin[f % FOV_RING], origin, sizeof origin);
	g_players_n[f % FOV_RING] = players;
	// Game time as the frame was drawn (as the camera's: host_framerate moves the
	// game on by the frame's steps before drawing), slow motion's scaling included.
	double t = -1.0;
	if (atomic_load(&g_virtual))
		t = now() + (g_own_frametime && !g_rate_hook ? 0.0 : (double)g_cur_steps * g_step * (g_speed_n ? g_cur_speed : 1.0));
	g_time[f % FOV_RING] = t;
	memcpy(g_origin_latest, origin, sizeof origin);
	unsigned bits;
	memcpy(&bits, &fov, sizeof bits);
	atomic_store(&g_fov_latest_bits, bits);
}

// For the capture layer, right after srl_present_role() on the same thread: the
// horizontal field of view in degrees that present's frame was drawn with
// (-1 if not known) and the camera's pitch (degrees, down is positive).
EXPORT float srl_present_view(float *pitch)
{
	long long f = atomic_load(&g_fov_frame);
	if (f < 0)
	{
		*pitch = g_pitch_latest;
		return fov_latest();
	}
	*pitch = g_pitch[f % FOV_RING];
	return g_fov[f % FOV_RING];
}

// The same present's yaw in degrees (Source's: 0 along +x, turning left
// positive), asked after srl_present_view; 0 if the view isn't known.
EXPORT float srl_present_yaw(void)
{
	long long f = atomic_load(&g_fov_frame);
	return f < 0 ? g_yaw_latest : g_yaw[f % FOV_RING];
}

// The same present's roll in degrees (Source's: the picture turned
// clockwise for positive), asked after srl_present_view; 0 if not known.
EXPORT float srl_present_roll(void)
{
	long long f = atomic_load(&g_fov_frame);
	return f < 0 ? g_roll_latest : g_roll[f % FOV_RING];
}

// The same present's camera position in game units (motion blur's gap fill
// works out how far each point moved since the frame before), asked after
// srl_present_view; zeros if the view isn't known.
EXPORT void srl_present_origin(float *out)
{
	long long f = atomic_load(&g_fov_frame);
	memcpy(out, f < 0 ? g_origin_latest : g_origin[f % FOV_RING], 3 * sizeof(float));
}

// The same present's far plane in game units (its depth runs out to it),
// asked after srl_present_view; -1 if not known.
EXPORT float srl_present_far(void)
{
	long long f = atomic_load(&g_fov_frame);
	return f < 0 ? g_far_latest : g_far[f % FOV_RING];
}

// The same present's players as drawn (feet, game units), asked after
// srl_present_view: up to `most` written to `out` (x y z each), how many
// returned; 0 if not known. The settled snow stays off them.
EXPORT int srl_present_players(float *out, int most)
{
	long long f = atomic_load(&g_fov_frame);
	if (f < 0)
		return 0;
	int n = g_players_n[f % FOV_RING];
	n = n < most ? n : most;
	memcpy(out, g_players[f % FOV_RING], (size_t)n * 3 * sizeof(float));
	return n;
}

// The same present's game time in seconds (falling snow and rain move by it),
// asked after srl_present_view; -1 before the clock runs (the live game).
EXPORT double srl_present_time(void)
{
	long long f = atomic_load(&g_fov_frame);
	return f < 0 ? -1.0 : g_time[f % FOV_RING];
}

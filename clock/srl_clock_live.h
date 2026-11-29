// The live viewfinder (SRL_CLOCK_LIVE=<the app's UDP port on 127.0.0.1>): the camera taken from the app each frame, or flown from the game window; included by srl_clock_camera.h.
//
// The clock binds a UDP port on 127.0.0.1 (only in a process started with
// -insecure), says `hello` to the app's port, and reads its own, without
// waiting, in SetupEngineView,
// so a pose sent between two frames is on the next one drawn. Messages, one
// per datagram, text:
//   `hello`                        answered with `hello` (the app finds the clock)
//   `entity N`                     the followed player: anchor and report
//   `cmd TEXT`                     a console command (demos have no rcon)
//   `own SEQ`                      the game's own view
//   `pose SEQ x y z pitch yaw roll fov`   the camera in world space
//   `at SEQ camera-file T`         a render's camera file (srl_clock_camera.h)
//      held at its video time T (the shots at a paused moment)
//   `play SEQ camera-file [speed-file [T]]`   a render's own camera and speed
//      files (srl_clock_speed.h), played on real time from this frame (from
//      their video time T, default 0): video
//      time is real time, and the speed is the game's host_timescale, so the
//      game slows as the render would
//   `input TYPE A B`               test input for flying (srl_clock_fly.h)
//   `note N TEXT`                  line N (0-7) of the note drawn in the
//      game's top left corner (the engine's Con_NXPrintf); empty clears it
//   `moment M`                     the paused moment: game seconds since the
//      clip's start, for the layer's trails and name tags (srl_present_moment)
//   `trails N`                     the trails file (SRL_CAPTURE_TRAILS) was
//      written again: N its number, 0 none to draw
// Every frame drawn, a reply: `f FRAME SEQ MONO ENT x y z VIEW x y z pitch yaw
// roll fov TICK PAUSED CAM x y z pitch yaw roll fov FLYING` (MONO:
// CLOCK_MONOTONIC seconds as the frame's camera was set; ENT: where the
// followed player is drawn; VIEW: the game's own view, before the camera;
// TICK: a demo's tick, else -1; PAUSED: 1 when paused; CAM: the camera drawn;
// FLYING: 1 while flown from the game window, 2 in the one frame where R or F gave it a camera of its own). A path played to its end
// replies `done SEQ` once; K in the game window replies `key`, the viewfinder's
// other keys `press NAME SHIFT` (srl_clock_fly.h).

#ifdef _WIN32
typedef SOCKET LiveSock;
#define LIVE_NO_SOCK INVALID_SOCKET
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
typedef int LiveSock;
#define LIVE_NO_SOCK (-1)
#endif

static LiveSock g_live_sock = LIVE_NO_SOCK;
static int g_live_note_hidden;  // H in the game window
static void live_say(const char *text);
static int live_console_open(void);
static int live_quit(void);
#include "srl_clock_fly.h"

static struct sockaddr_in g_live_peer;  // the app's end: 127.0.0.1 and its port
static int g_live_mode;  // 0 the game's own view, 1 a pose, 2 a path played, 3 a path held
static double g_live_at;      // mode 3: the path's video time
static float g_live_view[7];  // this frame's own view, before the camera
static float g_live_drawn[7]; // the camera last drawn
static double g_live_last;    // when the last frame was set
static unsigned g_live_seq;
static float g_live_pose[7];
static double g_live_t0, g_live_end;
static float g_live_scale = 1.0f;  // host_timescale as last set
static int g_live_done_said;
static int g_live_taken;      // R or F gave the game a camera of its own (not flying), reported in the next frame only
#define LIVE_NOTES 8
static double g_live_moment = -1.0;   // `moment`: the paused moment; below 0 not told yet
static atomic_uint g_live_trails;     // `trails`
static atomic_int g_live_kind;        // this frame's moment for the layer: 0 none, 1 game seconds, 2 a path's video time
static atomic_ullong g_live_value;    // its seconds, a double's bits
static char g_live_notes[LIVE_NOTES][160];

static void live_moment(int kind, double v)
{
	unsigned long long bits;
	memcpy(&bits, &v, sizeof bits);
	atomic_store(&g_live_value, bits);
	atomic_store(&g_live_kind, kind);
}

// For the capture layer's trails and name tags (capture/src/trails/live.rs): the moment of the frame set up last,
// 1 with game seconds since the clip's start (paused), 2 with a path's video time (a preview playing), 0 not known;
// and the trails file's number (`trails`).
EXPORT int srl_present_moment(double *at, unsigned *trails)
{
	*trails = atomic_load(&g_live_trails);
	if (!g_live_on)
		return 0;
	int kind = atomic_load(&g_live_kind);
	unsigned long long bits = atomic_load(&g_live_value);
	memcpy(at, &bits, sizeof *at);
	return kind;
}

static double live_mono(void)
{
#ifdef _WIN32
	// QueryPerformanceCounter: the runner's mono_now() reads the same on Windows.
	static LARGE_INTEGER freq;
	LARGE_INTEGER now;
	if (!freq.QuadPart)
		QueryPerformanceFrequency(&freq);
	QueryPerformanceCounter(&now);
	return (double)now.QuadPart / (double)freq.QuadPart;
#else
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (double)ts.tv_sec + ts.tv_nsec * 1e-9;
#endif
}

// The same rule as the layer's: never in a game started without -insecure.
static int live_insecure(void)
{
#ifdef _WIN32
	// srl_clock_install refuses such a process already; checked again here as on Linux.
	const char *cl = GetCommandLineA();
	for (const char *p = strstr(cl, "-insecure"); p; p = strstr(p + 1, "-insecure"))
		if ((p == cl || p[-1] == ' ' || p[-1] == '"') && (p[9] == ' ' || p[9] == '\0' || p[9] == '"'))
			return 1;
	return 0;
#else
	FILE *f = fopen("/proc/self/cmdline", "rb");
	if (!f)
		return 0;
	char buf[8192];
	size_t n = fread(buf, 1, sizeof buf - 1, f);
	fclose(f);
	buf[n] = 0;
	for (size_t i = 0; i < n; i += strlen(buf + i) + 1)
		if (strcasecmp(buf + i, "-insecure") == 0)
			return 1;
	return 0;
#endif
}

static void live_close_sock(void)
{
#ifdef _WIN32
	closesocket(g_live_sock);
#else
	close(g_live_sock);
#endif
	g_live_sock = LIVE_NO_SOCK;
}

// SRL_CLOCK_LIVE is the app's UDP port on 127.0.0.1. The clock binds a port of
// its own there and says `hello` first, so the app learns it; only datagrams
// from the app's port are read.
static int live_init(const char *app_port)
{
	if (!live_insecure())
	{
		fprintf(stderr, "[srl_clock] live camera refused: the process wasn't started with -insecure\n");
		return 0;
	}
	long port = strtol(app_port, NULL, 10);
	if (port <= 0 || port > 65535)
	{
		fprintf(stderr, "[srl_clock] live camera: SRL_CLOCK_LIVE isn't a port: %s\n", app_port);
		return 0;
	}
#ifdef _WIN32
	WSADATA wsa;
	if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
		return 0;
	g_live_sock = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
	u_long nonblocking = 1;
	if (g_live_sock != LIVE_NO_SOCK)
		ioctlsocket(g_live_sock, FIONBIO, &nonblocking);
#else
	g_live_sock = socket(AF_INET, SOCK_DGRAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
#endif
	struct sockaddr_in mine = {0};
	mine.sin_family = AF_INET;
	mine.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	if (g_live_sock == LIVE_NO_SOCK || bind(g_live_sock, (struct sockaddr *)&mine, sizeof mine) != 0)
	{
		fprintf(stderr, "[srl_clock] live camera: can't bind a port on 127.0.0.1\n");
		if (g_live_sock != LIVE_NO_SOCK)
			live_close_sock();
		return 0;
	}
	g_live_peer = mine;
	g_live_peer.sin_port = htons((unsigned short)port);
	g_live_on = 1;
	live_say("hello");
	fprintf(stderr, "[srl_clock] live camera: talking to 127.0.0.1:%ld\n", port);
	return 1;
}

static void live_say(const char *text)
{
	if (g_live_on)
		sendto(g_live_sock, text, (int)strlen(text), 0, (const struct sockaddr *)&g_live_peer, sizeof g_live_peer);
}

// The game window closed: the map ended before the quit, as the runner closes it
// (a quit with the map up once crashed on the way out). 0 when it can't: the game quits itself.
static int live_quit(void)
{
	if (!g_cam_engine)
		return 0;
	typedef void (*CmdFn)(void *, const char *);
	((CmdFn)(*(void ***)g_cam_engine)[SLOT_ENGINE_CMD])(g_cam_engine, "disconnect; quit");
	return 1;
}

// IVEngineClient014 slot 11: Con_IsVisible.
static int live_console_open(void)
{
	return g_cam_engine && ((unsigned char (*)(void *))(*(void ***)g_cam_engine)[SLOT_ENGINE_CON_VISIBLE])(g_cam_engine) != 0;
}

// The note, every frame, as the engine's debug overlay screen text
// (IVDebugOverlay "VDebugOverlay003": 14 ClearAllOverlays, 6 AddScreenTextOverlay
// at x y as shares of the screen). Cleared and drawn again each frame, so a
// paused game, whose clock stands still, never piles them up. Its font is the
// client's DebugOverlay, made larger by runner/src/game/note_font.rs.
// (The engine's Con_NPrintf lines aren't drawn in this build.)
static void *g_live_overlay;
#define NOTE_X 0.015f
#define NOTE_Y 0.02f
#define NOTE_PITCH 0.056f
static void live_draw_note(void)
{
	if (!g_live_overlay)
	{
		static int looked;
		if (looked++)
			return;
		g_live_overlay = cam_engine_interface("VDebugOverlay003");
		if (!g_live_overlay)
			return;
	}
	void **vt = *(void ***)g_live_overlay;
	((void (*)(void *))vt[SLOT_OVERLAY_CLEAR_ALL])(g_live_overlay);
	if (g_live_note_hidden)
		return;
	typedef void (*TextFn)(void *, float, float, float, int, int, int, int, const char *);
	TextFn text = (TextFn)vt[SLOT_OVERLAY_SCREEN_TEXT];
	for (int i = 0; i < LIVE_NOTES; i++)
		if (g_live_notes[i][0])
			text(g_live_overlay, NOTE_X, NOTE_Y + NOTE_PITCH * (float)i, 1.0f, 255, i == 0 ? 210 : 255, i == 0 ? 120 : 255, 255,
				g_live_notes[i]);
}

// Where the note is, for the capture layer to leave it out of its look effects (depth of field blurred it,
// 2026-11-26 Windows test): out[0..3] its left, first line's top and line pitch as shares of the screen,
// out[3..5] a character's width and a line's height in pixels (the fixed-width DebugOverlay font at 28,
// note_font.rs), out[5..13] each line's length in characters (0: none). 0 when no note is drawn.
EXPORT int srl_present_note(float *out)
{
	if (!g_live_overlay || g_live_note_hidden)
		return 0;
	out[0] = NOTE_X;
	out[1] = NOTE_Y;
	out[2] = NOTE_PITCH;
	out[3] = 14.0f;
	out[4] = 28.0f;
	int any = 0;
	for (int i = 0; i < LIVE_NOTES; i++)
	{
		// UTF-8: one character per byte that doesn't continue one ("·" is two bytes).
		int n = 0;
		for (int j = 0; j < (int)sizeof g_live_notes[i] && g_live_notes[i][j]; j++)
			n += ((unsigned char)g_live_notes[i][j] & 0xC0) != 0x80;
		out[5 + i] = (float)n;
		any |= n > 0;
	}
	return any;
}

static void live_timescale(float s)
{
	if (fabsf(s - g_live_scale) < 0.0005f || !g_cam_engine)
		return;
	g_live_scale = s;
	char cmd[64];
	snprintf(cmd, sizeof cmd, "host_timescale %.4f", s);
	typedef void (*CmdFn)(void *, const char *);
	((CmdFn)(*(void ***)g_cam_engine)[SLOT_ENGINE_CMD])(g_cam_engine, cmd);
}

static void live_play(const char *cam, const char *speed)
{
	free(g_cam);
	g_cam = NULL;
	g_cam_n = 0;
	g_cam_own = 0;
	g_cam_entity = 0;
	camera_load(cam);
	free(g_speed);
	g_speed = NULL;
	g_speed_n = 0;
	speed_load(speed);
	g_cam_state = 1;
	if (!g_cam_n)
	{
		g_live_mode = 0;
		return;
	}
	g_live_mode = 2;
	g_live_t0 = live_mono();
	g_live_end = g_cam[g_cam_n - 1][0];
	if (g_speed_n && g_speed[g_speed_n - 1][0] > g_live_end)
		g_live_end = g_speed[g_speed_n - 1][0];
	g_live_done_said = 0;
}

// A path as the runner sends it (wire_path): %20 and %25 back to a space and %.
static void live_unescape(char *s)
{
	char *out = s;
	for (; *s; s++)
		if (s[0] == '%' && s[1] == '2' && (s[2] == '0' || s[2] == '5'))
		{
			*out++ = s[2] == '0' ? ' ' : '%';
			s += 2;
		}
		else
			*out++ = *s;
	*out = 0;
}

// Every message waiting; the newest pose wins.
static void live_poll(void)
{
	char m[1024];
	struct sockaddr_in from;
	for (;;)
	{
#ifdef _WIN32
		int len = sizeof from;
#else
		socklen_t len = sizeof from;
#endif
		int n = (int)recvfrom(g_live_sock, m, sizeof m - 1, 0, (struct sockaddr *)&from, &len);
		if (n <= 0)
			return;
		// Only the app's own port (a datagram from anyone else is dropped).
		if (from.sin_family != AF_INET || from.sin_port != g_live_peer.sin_port || from.sin_addr.s_addr != g_live_peer.sin_addr.s_addr)
			continue;
		m[n] = 0;
		unsigned seq;
		float p[7];
		char cam[512], spd[512];
		int ent, got_b;
		double at;
		if (strncmp(m, "hello", 5) == 0)
			live_say("hello");
		else if (strncmp(m, "cmd ", 4) == 0 && g_cam_engine)
		{
			typedef void (*CmdFn)(void *, const char *);
			((CmdFn)(*(void ***)g_cam_engine)[SLOT_ENGINE_CMD])(g_cam_engine, m + 4);
		}
		else if (strncmp(m, "model", 5) == 0 && (m[5] == ' ' || m[5] == 0))
			body_choose(m[5] ? m + 6 : "");
		else if (sscanf(m, "entity %d", &ent) == 1 && ent > 0)
			g_cam_entity = ent;
		else if (sscanf(m, "own %u", &seq) == 1)
		{
			g_live_mode = 0;
			g_live_seq = seq;
			g_live_taken = 0;
		}
		else if (sscanf(m, "pose %u %f %f %f %f %f %f %f", &seq, &p[0], &p[1], &p[2], &p[3], &p[4], &p[5], &p[6]) == 8 &&
				 p[6] > 1.0f && p[6] < 179.0f)
		{
			memcpy(g_live_pose, p, sizeof p);
			g_live_mode = 1;
			g_live_seq = seq;
			g_live_taken = 0;
		}
		else if (strncmp(m, "note ", 5) == 0)
		{
			char *rest;
			long i = strtol(m + 5, &rest, 10);
			if (i >= 0 && i < LIVE_NOTES)
				snprintf(g_live_notes[i], sizeof g_live_notes[i], "%s", *rest == ' ' ? rest + 1 : "");
		}
		else if (sscanf(m, "moment %lf", &at) == 1)
			g_live_moment = at;
		else if (sscanf(m, "trails %u", &seq) == 1)
			atomic_store(&g_live_trails, seq);
		else if (sscanf(m, "input %u %d %d", &seq, &ent, &got_b) == 3)
			fly_inject(seq, ent, got_b);
		else if (sscanf(m, "at %u %511s %lf", &seq, cam, &at) == 3)
		{
			live_unescape(cam);
			int keep = g_cam_entity;
			live_play(cam, NULL);
			if (!g_cam_entity)
				g_cam_entity = keep;
			if (g_live_mode == 2)
				g_live_mode = 3;
			g_live_at = at;
			g_live_seq = seq;
			g_live_taken = 0;
		}
		else
		{
			at = 0.0;
			int got = sscanf(m, "play %u %511s %511s %lf", &seq, cam, spd, &at);
			if (got >= 2)
			{
				live_unescape(cam);
				if (got >= 3)
					live_unescape(spd);
				int keep = g_cam_entity;
				live_play(cam, got >= 3 ? spd : NULL);
				if (!g_cam_entity)
					g_cam_entity = keep;
				g_live_t0 -= at;  // from video time `at` on
				g_live_seq = seq;
				g_live_taken = 0;
			}
		}
	}
}

// What this frame showed, to the app (and kept for flying to start from).
static void live_report(uint64_t f, const float *origin, const float *angles, float fov)
{
	float d[7] = {origin[0], origin[1], origin[2], angles[0], angles[1], angles[2], fov};
	memcpy(g_live_drawn, d, sizeof d);
	// A demo's tick and whether the game is paused (IVEngineClient014 slots
	// 80 GetDemoPlaybackTick, 84 IsPaused, as 106 ClientCmd_Unrestricted).
	int tick = -1, paused = 0;
	if (g_cam_engine)
	{
		void **vt = *(void ***)g_cam_engine;
		tick = ((int (*)(void *))vt[SLOT_ENGINE_DEMO_TICK])(g_cam_engine);
		paused = ((unsigned char (*)(void *))vt[SLOT_ENGINE_PAUSED])(g_cam_engine) != 0;
	}
	const float *e = g_cam_last_anchor, *v = g_live_view;
	char r[512];
	snprintf(r, sizeof r,
		"f %llu %u %.6f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %d %d %.3f %.3f %.3f %.3f %.3f %.3f %.3f %d",
		(unsigned long long)f, g_live_seq, g_live_last, e[0], e[1], e[2], v[0], v[1], v[2], v[3], v[4], v[5], v[6], tick,
		paused, d[0], d[1], d[2], d[3], d[4], d[5], d[6], g_fly_on ? 1 : g_live_taken ? 2 : 0);
	live_say(r);
	// Said once: frames already on their way would otherwise undo the app's switch to another view.
	g_live_taken = 0;
}

// In SetupEngineView after the game's own view. Returns the path's video time
// for the path code to place the camera, or below 0 when this has set the
// view (or left it) already.
static double live_frame(uint64_t f, float *origin, float *angles, float *fov)
{
	(void)f;
	live_poll();
	fly_attach();
	live_draw_note();
	float view[7] = {origin[0], origin[1], origin[2], angles[0], angles[1], angles[2], *fov};
	memcpy(g_live_view, view, sizeof view);
	if (g_cam_entity && g_cam_entities)
	{
		typedef void *(*GetEntFn)(void *, int);
		void *e = (*(GetEntFn **)g_cam_entities)[SLOT_ENTITIES_GET](g_cam_entities, g_cam_entity);
		void *rend = e ? (*(void *(***)(void *))e)[SLOT_UNKNOWN_RENDERABLE](e) : NULL;
		const float *o = rend ? (*(const float *(***)(void *))rend)[SLOT_RENDERABLE_ORIGIN](rend) : NULL;
		if (o)
			memcpy(g_cam_last_anchor, o, sizeof g_cam_last_anchor);
	}
	double mono = live_mono();
	float dt = g_live_last > 0.0 ? (float)(mono - g_live_last) : 0.0f;
	g_live_last = mono;
	if (g_fly_key)
	{
		live_say("key");
		g_fly_key = 0;
	}
	// Flying: from what was last drawn, the pose follows the mouse and keys.
	if ((g_fly_on || g_fly_aim || g_fly_level) && g_live_mode != 1)
	{
		memcpy(g_live_pose, g_live_drawn, sizeof g_live_pose);
		g_live_mode = 1;
		g_live_taken = !g_fly_on;
	}
	float h = g_cam_focus_height >= 0.0f ? g_cam_focus_height : 40.0f;
	float aim[3] = {g_cam_last_anchor[0], g_cam_last_anchor[1], g_cam_last_anchor[2] + h};
	if (g_live_mode == 1)
		fly_frame(g_live_pose, aim, dt);
	if (g_live_mode != 2)
	{
		live_timescale(1.0f);
		live_moment(g_live_moment >= 0.0 ? 1 : 0, g_live_moment);
	}
	if (g_live_mode == 1)
	{
		cam_world_model(1);
		memcpy(origin, g_live_pose, 3 * sizeof(float));
		memcpy(angles, g_live_pose + 3, 3 * sizeof(float));
		*fov = g_live_pose[6];
		return -1.0;
	}
	if (g_live_mode == 0)
	{
		cam_world_model(0);
		return -1.0;
	}
	if (g_live_mode == 3)
		return g_live_at;
	double t = mono - g_live_t0;
	live_timescale((float)speed_at(t));
	live_moment(2, t);
	if (t > g_live_end && !g_live_done_said)
	{
		char r[64];
		snprintf(r, sizeof r, "done %u", g_live_seq);
		live_say(r);
		g_live_done_said = 1;
	}
	return t;
}

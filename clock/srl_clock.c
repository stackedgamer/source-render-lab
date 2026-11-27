// Source Render Lab: a game-time clock and frame bookkeeping for CS:S renders
// (LD_PRELOAD, set up by run-css.sh when SRL_CLOCK_RATE is set).
//
// The clock. The engine and game read time only through libtier0's
// Plat_FloatTime, Plat_MSTime and Plat_USTime. Some of what they time that way
// changes the picture and sound: the server sends the client a snapshot at most
// once per 1/updaterate of this clock. Running on real time, a render's output
// depended on how fast the machine happened to run it. This library stands in
// for those three functions: real time until the clock starts, then a clock
// that moves exactly one frame step per game frame. When it starts it jumps to
// 4096 s (the next multiple of 4096 s past real time plus 1 s), so every timer
// waiting on real time fires at once, and the value is the same in every render
// (started from real time, timing comparisons rounded differently each run).
//
// Frames. DXVK presents frames from its own thread (dxvk-submit), at moments
// that drift against the game's frame loop, so the capture layer's present hook
// can't time anything. This library wraps Direct3DCreate9/Ex and hooks the D3D9
// device's Present/PresentEx, which the game calls on its main thread at the
// end of every frame (Strata Source games such as Momentum Mod draw with D3D11:
// there it wraps CreateDXGIFactory1 and hooks the swap chain's Present). There,
// after the real Present:
//   - the clock starts on the frame SRL_CLOCK_START_FILE appears (the replay
//     plugin makes it 200 ticks before playback), or else with the recording;
//   - recording starts on the frame SRL_CAPTURE_START_FILE appears (the wav
//     startmovie writes, in the same frame playback starts);
//   - the clock moves on by the frame's steps, and with motion blur's frame
//     skipping, host_framerate is set for the next frame (through a hook the
//     srl_tickrate Metamod plugin registers);
//   - the frame is marked decided.
// When the clock starts, the main thread waits until DXVK has presented every
// frame so far, which lines up DXVK's presents with the game's frames. Then the
// layer calls srl_present_role() for each present, which says whether that frame
// is part of the recording (waiting for the main thread's decision if needed).
//
// Windows (srl_clock.dll, built by clock/build-windows.sh): there's no
// LD_PRELOAD, so the capture layer loads this library (SRL_CLOCK_LIB) when the
// game creates its Vulkan instance, in a process started with -insecure only,
// and calls srl_clock_install(). That points other modules' calls to tier0.dll's
// three time functions at the ones here (their import tables, and tier0's export
// table for modules loaded later), which is what LD_PRELOAD does on Linux. The
// layer is loaded from inside DXVK's Direct3DCreate9, too late to wrap it, so
// the end of each frame is taken from the game's own IShaderDevice::Present
// (shaderapivk.dll, vtable slot 9), which calls the D3D9 device's Present.
// The Windows-only code is in srl_clock_win.h.
//
// Frame skipping: with SRL_CAPTURE_BLUR_MULT = N and K = round(N x exposure)
// frames blended per video frame, the N - K frames outside the shutter are
// covered by one frame of N - K steps (host_framerate = rate / (N - K)), so a
// video frame is K + 1 game frames instead of N.

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define _USE_MATH_DEFINES
#include <winsock2.h>
#include <windows.h>
#include <math.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define EXPORT __declspec(dllexport)
#else
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdarg.h>
#include <math.h>
#include <pthread.h>
#include <sched.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
#define EXPORT __attribute__((visibility("default")))
#endif

// ---- the clock ----

static double (*real_float)(void);
static unsigned long (*real_ms)(void);
static uint64_t (*real_us)(void);

static atomic_int g_virtual;
static double g_base, g_step, g_rate;
static atomic_ullong g_steps_done;   // base steps since the clock started
static void (*g_rate_hook)(double, int);  // host_framerate, steps of the frame

#ifdef _WIN32
// srl_clock_install() sets the real_* pointers to tier0.dll's own functions.
static void *real(const char *name)
{
	fprintf(stderr, "[srl_clock] %s called before srl_clock_install\n", name);
	return NULL;
}
#else
static void *real(const char *name)
{
	void *f = dlsym(RTLD_NEXT, name);
	if (!f)
	{
		void *lib = dlopen("libtier0.so", RTLD_NOW | RTLD_NOLOAD);
		if (lib)
			f = dlsym(lib, name);
	}
	if (!f)
		fprintf(stderr, "[srl_clock] can't find the real %s\n", name);
	return f;
}
#endif

#include "srl_clock_speed.h"

static double now(void)
{
	if (g_speed_n)
		return g_base + (double)atomic_load(&g_game_fx) * g_step / SPEED_FX;
	return g_base + (double)atomic_load(&g_steps_done) * g_step;
}

double Plat_FloatTime(void)
{
	if (atomic_load(&g_virtual))
		return now();
	if (!real_float)
		real_float = real("Plat_FloatTime");
	return real_float();
}

unsigned long Plat_MSTime(void)
{
	if (atomic_load(&g_virtual))
		return (unsigned long)(now() * 1000.0);
	if (!real_ms)
		real_ms = real("Plat_MSTime");
	return real_ms();
}

uint64_t Plat_USTime(void)
{
	if (atomic_load(&g_virtual))
		return (uint64_t)(now() * 1000000.0);
	if (!real_us)
		real_us = real("Plat_USTime");
	return real_us();
}

EXPORT void srl_clock_set_rate_hook(void (*hook)(double, int))
{
	g_rate_hook = hook;
}

// ---- settings ----

static int g_inited;
static const char *g_clock_file, *g_record_file;
static uint64_t g_blur_n = 1, g_blur_k = 1;
static uint64_t g_frames_wanted;  // video frames the layer records (0: not known)
static int g_skip_wanted;
// The game's frame time is the clock's own step (no host_framerate in force,
// as in Momentum Mod), so a long frame needs only more clock steps, no hook.
static int g_own_frametime;
// The frames, counted from the one the clock starts on, whose start sees a
// key press (srl_clock_cue.h; SRL_CLOCK_KEY_FRAMES, rising, comma-separated).
// Until the last each frame covers a whole video frame (a fast lead-in,
// nothing recorded); from it on one step, until the recording starts.
#define MAX_KEYS 4
static uint64_t g_key_frames[MAX_KEYS];
static int g_key_count;
// A file the game opens on the frame the recording starts (srl_clock_cue.h).
static const char *g_record_mark;
// Video frames per second (SRL_CAPTURE_FPS), for the sound's length.
static double g_fps;
// The wav the game's sound goes to, and game time per clock time (srl_clock_audio.h).
static const char *g_audio_out;
static double g_audio_scale = 1.0;
// Tests: the key is pressed on the first frame of every this many video frames
// of the recording (SRL_CLOCK_BEEP_EVERY; the test binds it to a beep or getpos).
static uint64_t g_beep_every;
static double g_audio_skip;  // engine seconds left out of the wav's start

static void init_settings(void)
{
	if (g_inited)
		return;
	g_inited = 1;
	const char *r = getenv("SRL_CLOCK_RATE");
	g_rate = r ? atof(r) : 0.0;
	g_clock_file = getenv("SRL_CLOCK_START_FILE");
	g_record_file = getenv("SRL_CAPTURE_START_FILE");
	if (g_clock_file && !*g_clock_file)
		g_clock_file = NULL;
	if (g_record_file && !*g_record_file)
		g_record_file = NULL;
	const char *n = getenv("SRL_CAPTURE_BLUR_MULT");
	const char *e = getenv("SRL_CAPTURE_BLUR_EXPOSURE");
	const char *s = getenv("SRL_CAPTURE_BLUR_SKIP");
	long nv = n ? atol(n) : 1;
	if (nv < 1)
		nv = 1;
	if (nv > 1000)
		nv = 1000;
	double ev = e && *e ? atof(e) : 0.5;
	long kv = lround((double)nv * ev);  // as the layer: rounds half away from zero
	if (kv < 1)
		kv = 1;
	if (kv > nv)
		kv = nv;
	g_blur_n = (uint64_t)nv;
	g_blur_k = (uint64_t)kv;
	g_skip_wanted = !(s && strcmp(s, "0") == 0);
	const char *o = getenv("SRL_CLOCK_OWN_FRAMETIME");
	g_own_frametime = o && strcmp(o, "1") == 0;
	const char *fr = getenv("SRL_CAPTURE_FRAMES");
	long long fv = fr ? atoll(fr) : 0;
	g_frames_wanted = fv > 0 ? (uint64_t)fv : 0;
#ifndef _WIN32
	const char *kf = getenv("SRL_CLOCK_KEY_FRAMES");
	for (char *end; kf && *kf && g_own_frametime && g_key_count < MAX_KEYS; kf = *end ? end + 1 : end)
	{
		long long v = strtoll(kf, &end, 10);
		if (end == kf || v <= 0 || (g_key_count && (uint64_t)v <= g_key_frames[g_key_count - 1]))
			break;
		g_key_frames[g_key_count++] = (uint64_t)v;
	}
	g_record_mark = getenv("SRL_CLOCK_RECORD_MARK");
	if (g_record_mark && !*g_record_mark)
		g_record_mark = NULL;
	g_audio_out = getenv("SRL_CLOCK_AUDIO_OUT");
	if (g_audio_out && !*g_audio_out)
		g_audio_out = NULL;
	const char *as = getenv("SRL_CLOCK_AUDIO_SCALE");
	if (as && atof(as) > 0)
		g_audio_scale = atof(as);
	const char *ask = getenv("SRL_CLOCK_AUDIO_SKIP");
	g_audio_skip = ask && atof(ask) > 0 ? atof(ask) : 0;
	const char *be = getenv("SRL_CLOCK_BEEP_EVERY");
	g_beep_every = be && atoll(be) > 0 ? (uint64_t)atoll(be) : 0;
	const char *fps = getenv("SRL_CAPTURE_FPS");
	g_fps = fps ? atof(fps) : 0;
#endif
	if (!g_own_frametime)
		speed_load(getenv("SRL_CLOCK_SPEED"));
}

// A file that exists, also with an upper-case extension (the engine writes
// srlmovie.WAV in the game folder).
#ifdef _WIN32
// Windows file names ignore case.
static int file_exists(const char *path)
{
	return GetFileAttributesA(path) != INVALID_FILE_ATTRIBUTES;
}
#else
static int file_exists(const char *path)
{
	struct stat st;
	if (stat(path, &st) == 0)
		return 1;
	char up[4096];
	size_t len = strlen(path);
	if (len >= sizeof(up))
		return 0;
	memcpy(up, path, len + 1);
	char *dot = strrchr(up, '.');
	if (!dot)
		return 0;
	for (char *p = dot; *p; p++)
		if (*p >= 'a' && *p <= 'z')
			*p -= 32;
	return stat(up, &st) == 0;
}
#endif

// ---- frames ----

static atomic_ullong g_presents;      // presents DXVK has made (layer's count)
static uint64_t g_frames;             // frames the main thread has finished
static atomic_int g_synced;           // presents are lined up with frames
static int64_t g_present_offset;      // frame index = present index + offset
static atomic_llong g_decided = -1;   // the last frame whose role is known
static atomic_llong g_record_from = -1;  // first recorded frame, or -1
static atomic_int g_skip;             // frame skipping is on
static uint64_t g_cur_steps = 1;      // base steps the frame in progress covers
static uint64_t g_clock_frame;        // the frame the clock started on
static atomic_int g_key_due;          // key press: 1 due, 2 release due, 0 idle
static atomic_int g_keys_pressed;     // key presses handed over
static atomic_int g_mark_seen;        // the game has opened the record mark

#include "srl_clock_slots.h"
#include "srl_clock_view.h"
#ifndef _WIN32
#include "srl_clock_cue.h"
#include "srl_clock_audio.h"
#include "srl_clock_screen.h"
#endif

#ifdef _WIN32
static void sleep_ms(int ms)
{
	Sleep((DWORD)ms);
}
#define sched_yield() SwitchToThread()
#else
static void sleep_ms(int ms)
{
	struct timespec ts = {ms / 1000, (long)(ms % 1000) * 1000000L};
	nanosleep(&ts, NULL);
}
#endif

// Threaded drawing (mat_queue_mode 2): the game's Present runs on the material
// system's thread, a frame behind the main thread, so frames end on the main
// thread in srl_clock_main_frame() instead (srl_tickrate calls it after the
// material system's SwapBuffers). The clock, host_framerate and the roles are
// then still decided on the main thread, once per frame, as without it.
static atomic_int g_queued;
static atomic_uintptr_t g_main_thread;

static uintptr_t this_thread(void)
{
#ifdef _WIN32
	return (uintptr_t)GetCurrentThreadId();
#else
	return (uintptr_t)pthread_self();
#endif
}

static void start_clock(void)
{
	double real_now = Plat_FloatTime() + 1.0;
	g_base = 4096.0;
	while (g_base < real_now)
		g_base += 4096.0;
	g_step = 1.0 / g_rate;
	atomic_store(&g_steps_done, 0);
	atomic_store(&g_game_fx, 0);
	atomic_store(&g_virtual, 1);

	// Line up DXVK's presents with the game's frames: the main thread is held
	// here, so once DXVK has made no present for a while, it has presented
	// every frame so far, the one just finished included.
	unsigned long long last = atomic_load(&g_presents);
	for (int quiet = 0; quiet < 200;)
	{
		sleep_ms(5);
		unsigned long long p = atomic_load(&g_presents);
		quiet = p == last ? quiet + 5 : 0;
		last = p;
	}
	// Threaded drawing: the frame that just ended on the main thread hasn't
	// been handed to the drawing thread yet, so the next present is its own.
	g_present_offset = (int64_t)g_frames - (int64_t)last - (atomic_load(&g_queued) ? 1 : 0);
	atomic_store(&g_synced, 1);
	fprintf(stderr, "[srl_clock] game-time clock on at frame %llu: %.6f s per frame; presents lined up (offset %lld)\n",
		(unsigned long long)g_frames, g_step, (long long)g_present_offset);
}

// Frame skipping applies: wanted, motion blur with frames outside the shutter,
// and a way to make the long frame.
static int skip_possible(void)
{
	return g_skip_wanted && g_blur_n > 1 && g_blur_k < g_blur_n && (g_rate_hook || g_own_frametime);
}

// The main thread, after the real Present of every frame.
static void camera_frame(uint64_t f);

static void frame_end(void)
{
	init_settings();
	uint64_t f = g_frames;  // index of the frame just finished
	fov_frame(f);
	camera_frame(f);
	g_frames++;
	if (g_rate <= 0.0)
		return;

	int started = 0;
	if (!atomic_load(&g_virtual))
	{
		int due = g_clock_file ? file_exists(g_clock_file) : (g_record_file && file_exists(g_record_file));
		if (!due)
			return;
		start_clock();
		g_clock_frame = f;
		started = 1;
	}
	// The steps the frame just finished covered. The game reads the clock as
	// a frame starts: with host_framerate (srl_tickrate) the clock moves by the
	// frame that ended; where the clock's step is the frame time itself, by the
	// coming frame's, added below once known (else each frame got the one
	// before's length, and the first recorded frame a whole video frame).
	uint64_t steps_ended = started ? 0 : g_cur_steps;
	int step_ahead = g_own_frametime && !g_rate_hook;
	if (!started && !step_ahead)
	{
		atomic_fetch_add(&g_steps_done, g_cur_steps);
		speed_add(g_cur_steps);
	}

	long long from = atomic_load(&g_record_from);
	if (from < 0 && ((g_record_file && file_exists(g_record_file)) || atomic_load(&g_mark_seen)))
	{
		from = (long long)f;
		int skip = skip_possible();
		atomic_store(&g_skip, skip);
		atomic_store(&g_record_from, from);
		g_speed_rec = atomic_load(&g_steps_done);
		fprintf(stderr, "[srl_clock] recording from frame %lld, %llu steps after the clock started%s\n", from,
			(unsigned long long)atomic_load(&g_steps_done), skip ? "; frame skipping on" : "");
	}

#ifndef _WIN32
	audio_frame(steps_ended, from >= 0);
#endif

	// Steps for the next frame: with frame skipping, the frame after the last
	// blended one covers the rest of the video frame's time.
	uint64_t next = 1;
	if (from >= 0 && atomic_load(&g_skip))
	{
		uint64_t cycle = g_blur_k + 1;
		uint64_t i = f + 1 - (uint64_t)from;
		if (i % cycle == g_blur_k)
			next = g_blur_n - g_blur_k;
	}
	// The lead-in to the key press: one video frame's time per game frame.
	if (from < 0 && g_key_count)
	{
		uint64_t i = f + 1 - g_clock_frame;  // the next frame, counted from the clock's start
		if (i < g_key_frames[g_key_count - 1])
			next = g_blur_n;
		for (int k = 0; k < g_key_count; k++)
			if (i == g_key_frames[k])
				atomic_store(&g_key_due, 1);
	}
	// Tests: a key press on the next frame when it starts a video frame due
	// one (the mark's own frame is video frame 0): a beep, or a demo render's
	// camera logged (docs/demos.md), also under startmovie.
	if (from >= 0 && g_beep_every)
	{
		uint64_t cycle = atomic_load(&g_skip) ? g_blur_k + 1 : g_blur_n;
		uint64_t i = f + 1 - (uint64_t)from;
		if (i % cycle == 0 && (i / cycle) % g_beep_every == 0 && (!g_frames_wanted || i / cycle < g_frames_wanted))
			atomic_store(&g_key_due, 1);
	}
	// After the recording, one video frame's time per game frame: the demo
	// script's quit comes 5 s of demo time later, and at the render's rate (the
	// rate set here overrides the script's host_framerate) that took 35-60 s.
	int after = 0;
	if (from >= 0 && g_frames_wanted && (g_rate_hook || g_own_frametime))
	{
		uint64_t cycle = atomic_load(&g_skip) ? g_blur_k + 1 : g_blur_n;
		after = f + 1 - (uint64_t)from >= g_frames_wanted * cycle;
		if (after)
			next = g_blur_n;
	}
	// Slow motion: the next frame's game time scaled by the speed at its start.
	double speed = 1.0;
	if (from >= 0 && !after && g_rate_hook)
		speed = speed_at((double)(atomic_load(&g_steps_done) - g_speed_rec) * g_step);
	if ((next != g_cur_steps || speed != g_cur_speed) && g_rate_hook)
		g_rate_hook(g_rate / ((double)next * speed), (int)next);
	g_cur_speed = speed;
	if (step_ahead)
		atomic_fetch_add(&g_steps_done, next);
	g_cur_steps = next;

	atomic_store(&g_decided, (long long)f);
}

// For the capture layer, once per present (on DXVK's thread): 1 if the frame
// is part of the recording, 0 if not, -1 if this library can't tell (the clock
// isn't running yet; the layer then decides itself).
EXPORT int srl_present_role(void)
{
	unsigned long long p = atomic_fetch_add(&g_presents, 1);
	if (!atomic_load(&g_synced))
		return -1;
	long long f = (long long)p + g_present_offset;
	atomic_store(&g_fov_frame, f);
	while (atomic_load(&g_decided) < f)
		sched_yield();
	long long from = atomic_load(&g_record_from);
	return from >= 0 && f >= from;
}

// Whether the frames being recorded use frame skipping.
EXPORT int srl_clock_skipping(void)
{
	// The layer asks when it sees the start file, which can be a frame before
	// frame_end sees it (Momentum Mod): answer from the settings until then.
	if (atomic_load(&g_record_from) < 0)
	{
		init_settings();
		return skip_possible();
	}
	return atomic_load(&g_skip);
}

// ---- D3D9 hooks ----

typedef long (*PresentFn)(void *, const void *, const void *, void *, const void *);
typedef long (*PresentExFn)(void *, const void *, const void *, void *, const void *, unsigned long);
typedef long (*CreateDeviceFn)(void *, unsigned, int, void *, unsigned long, void *, void **);
typedef long (*CreateDeviceExFn)(void *, unsigned, int, void *, unsigned long, void *, void *, void **);

static PresentFn real_present;
static PresentExFn real_present_ex;
static CreateDeviceFn real_create_device;
static CreateDeviceExFn real_create_device_ex;
static atomic_ullong g_present_calls, g_present_ex_calls;

// Timing (SRL_CLOCK_TIMING=1): for each place in the blur cycle, how long the
// game took to produce the frame (from the end of the last Present to the start
// of this one) and how long Present itself took, from the 61st video frame on.
// Printed when the game exits.
#define TIMING_SLOTS 64
static int g_timing = -1;
static double g_work_ms[TIMING_SLOTS], g_present_ms[TIMING_SLOTS];
static uint64_t g_timing_n[TIMING_SLOTS];
static double g_last_end;

#ifdef _WIN32
static double mono_ms(void)
{
	LARGE_INTEGER c, f;
	QueryPerformanceCounter(&c);
	QueryPerformanceFrequency(&f);
	return (double)c.QuadPart * 1000.0 / (double)f.QuadPart;
}
#else
static double mono_ms(void)
{
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec / 1e6;
}
#endif

static void timing_frame(double start, double end)
{
	long long from = atomic_load(&g_record_from);
	if (from >= 0 && g_last_end > 0.0)
	{
		uint64_t cycle = atomic_load(&g_skip) ? g_blur_k + 1 : g_blur_n;
		uint64_t i = (g_frames - (uint64_t)from) % cycle;
		// Leave out the first 60 video frames: the encoder starting up holds
		// the first frames back.
		if (i < TIMING_SLOTS && g_frames - (uint64_t)from >= 60 * cycle)
		{
			g_work_ms[i] += start - g_last_end;
			g_present_ms[i] += end - start;
			g_timing_n[i]++;
		}
	}
	g_last_end = end;
}

#ifndef _WIN32
__attribute__((destructor))
#endif
static void timing_report(void)
{
	if (g_timing != 1)
		return;
	double total = 0.0;
	for (int i = 0; i < TIMING_SLOTS; i++)
		if (g_timing_n[i])
			total += (g_work_ms[i] + g_present_ms[i]) / (double)g_timing_n[i];
	fprintf(stderr, "[srl_clock] timing per place in the blur cycle (ms): %.3f for a whole video frame\n", total);
	for (int i = 0; i < TIMING_SLOTS; i++)
		if (g_timing_n[i])
			fprintf(stderr, "[srl_clock]   frame %2d: game %.3f, Present %.3f (%llu frames)\n", i,
				g_work_ms[i] / (double)g_timing_n[i], g_present_ms[i] / (double)g_timing_n[i],
				(unsigned long long)g_timing_n[i]);
}

// The main thread, once per frame, after the material system's SwapBuffers
// (srl_tickrate). Only does anything with threaded drawing.
EXPORT void srl_clock_main_frame(void)
{
	atomic_store(&g_main_thread, this_thread());
	if (!atomic_load(&g_queued))
		return;
	if (g_timing > 0)
	{
		// The whole main-thread frame counts as the game's time.
		double t = mono_ms();
		timing_frame(t, t);
	}
	frame_end();
}

#ifdef _WIN32
#include "srl_clock_win.h"
#else
// After the game's real end-of-frame Present (D3D9 or DXGI): timing, the
// threaded-drawing check, and the frame's end on the main thread.
static void present_done(double t0, const char *how)
{
	if (g_timing && !atomic_load(&g_queued))
		timing_frame(t0, mono_ms());
	if (atomic_fetch_add(&g_present_calls, 1) == 0)
	{
		fprintf(stderr, "[srl_clock] the game presents with %s\n", how);
		// Without srl_tickrate nothing reports the main thread; a Present on
		// another thread then ends frames there, out of step with the game.
		if (!atomic_load(&g_main_thread) && (pid_t)syscall(SYS_gettid) != getpid())
			fprintf(stderr, "[srl_clock] warning: Present runs off the game's main thread\n");
	}
	uintptr_t main_thread = atomic_load(&g_main_thread);
	if (main_thread && main_thread != this_thread() && !atomic_exchange(&g_queued, 1))
		fprintf(stderr, "[srl_clock] Present runs off the main thread (threaded drawing): frames end on the main thread%s\n",
			atomic_load(&g_virtual) ? "; TOO LATE, the clock is already running: this render is wrong" : "");
	if (!atomic_load(&g_queued))
		frame_end();
}

static double present_start(void)
{
	if (g_timing < 0)
		g_timing = getenv("SRL_CLOCK_TIMING") != NULL;
	return g_timing ? mono_ms() : 0.0;
}

static long hook_present(void *dev, const void *a, const void *b, void *c, const void *d)
{
	double t0 = present_start();
	long r = real_present(dev, a, b, c, d);
	present_done(t0, "Present");
	return r;
}

static long hook_present_ex(void *dev, const void *a, const void *b, void *c, const void *d, unsigned long flags)
{
	long r = real_present_ex(dev, a, b, c, d, flags);
	if (atomic_fetch_add(&g_present_ex_calls, 1) == 0)
		fprintf(stderr, "[srl_clock] the game presents with PresentEx\n");
	frame_end();
	return r;
}

static void *patch(void *obj, int slot, void *fn)
{
	void **vt = *(void ***)obj;
	void *old = vt[slot];
	if (old == fn)
		return NULL;
	long page = sysconf(_SC_PAGESIZE);
	void *start = (void *)((uintptr_t)&vt[slot] & ~(uintptr_t)(page - 1));
	if (mprotect(start, page, PROT_READ | PROT_WRITE) != 0)
	{
		fprintf(stderr, "[srl_clock] can't patch a vtable\n");
		return NULL;
	}
	vt[slot] = fn;
	mprotect(start, page, PROT_READ);
	return old;
}

// IDirect3DDevice9: Present is slot 17; IDirect3DDevice9Ex: PresentEx is 121.
static void hook_device(void *dev, int ex)
{
	void *old = patch(dev, 17, (void *)hook_present);
	if (old)
		real_present = (PresentFn)old;
	if (ex)
	{
		old = patch(dev, 121, (void *)hook_present_ex);
		if (old)
			real_present_ex = (PresentExFn)old;
	}
	fprintf(stderr, "[srl_clock] hooked the D3D9%s device's Present\n", ex ? "Ex" : "");
}

static long hook_create_device(void *d3d, unsigned a, int b, void *c, unsigned long d, void *e, void **dev)
{
	long r = real_create_device(d3d, a, b, c, d, e, dev);
	if (r >= 0 && dev && *dev)
		hook_device(*dev, 0);
	return r;
}

static long hook_create_device_ex(void *d3d, unsigned a, int b, void *c, unsigned long d, void *e, void *f, void **dev)
{
	long r = real_create_device_ex(d3d, a, b, c, d, e, f, dev);
	if (r >= 0 && dev && *dev)
		hook_device(*dev, 1);
	return r;
}

// IDirect3D9: CreateDevice is slot 16; IDirect3D9Ex: CreateDeviceEx is 20.
static void hook_d3d(void *d3d, int ex)
{
	init_settings();
	if (g_rate <= 0.0 || !d3d)
		return;
	void *old = patch(d3d, 16, (void *)hook_create_device);
	if (old)
		real_create_device = (CreateDeviceFn)old;
	if (ex)
	{
		old = patch(d3d, 20, (void *)hook_create_device_ex);
		if (old)
			real_create_device_ex = (CreateDeviceExFn)old;
	}
}

// The real Direct3DCreate9/Ex or CreateDXGIFactory1 in DXVK's library, which
// the renderer (shaderapivk.so, Strata's shaderapidx11.so) has loaded as its
// own dependency, out of the global scope.
static void *real_in(const char *lib_name, const char *name)
{
	void *f = dlsym(RTLD_NEXT, name);
	if (!f)
	{
		void *lib = dlopen(lib_name, RTLD_NOW | RTLD_NOLOAD);
		if (lib)
			f = dlsym(lib, name);
	}
	if (!f)
		fprintf(stderr, "[srl_clock] can't find the real %s\n", name);
	return f;
}

__attribute__((visibility("default"))) void *Direct3DCreate9(unsigned version)
{
	void *(*real_fn)(unsigned) = (void *(*)(unsigned))real_in("libdxvk_d3d9.so", "Direct3DCreate9");
	void *d3d = real_fn ? real_fn(version) : NULL;
	hook_d3d(d3d, 0);
	return d3d;
}

__attribute__((visibility("default"))) long Direct3DCreate9Ex(unsigned version, void **out)
{
	long (*real_fn)(unsigned, void **) = (long (*)(unsigned, void **))real_in("libdxvk_d3d9.so", "Direct3DCreate9Ex");
	long r = real_fn ? real_fn(version, out) : -1;
	if (r >= 0 && out)
		hook_d3d(*out, 1);
	return r;
}
// ---- DXGI hooks (Strata Source: Momentum Mod) ----

// SRL_CLOCK_NO_DUMP=1 (Momentum): the process isn't dumpable, so a crash writes
// no core dump. Momentum's are over 15 GB, written by systemd-coredump to the
// system disk whatever ulimit -c says.
__attribute__((constructor)) static void no_core_dump(void)
{
	const char *v = getenv("SRL_CLOCK_NO_DUMP");
	if (v && strcmp(v, "1") == 0)
		prctl(PR_SET_DUMPABLE, 0);
}
// Strata's renderer draws with D3D11 through DXVK and presents through a DXGI
// swap chain made by the factory from CreateDXGIFactory1. DXVK's factory and
// swap chain each have one vtable for all their interface versions.

typedef struct { uint32_t a; uint16_t b, c; uint8_t d[8]; } Guid;
static const Guid IID_SWAP_CHAIN1 = {0x790a45f7, 0x0d42, 0x4876, {0x98, 0x3a, 0x0a, 0x55, 0xcf, 0xe6, 0xf4, 0xaa}};
static const Guid IID_FACTORY2 = {0x50c83a1c, 0xe072, 0x4c48, {0x87, 0xb0, 0x36, 0x30, 0xfa, 0x36, 0xa6, 0xd0}};
#define DXGI_PRESENT_TEST 1u  // checks the window; presents nothing

typedef long (*QueryInterfaceFn)(void *, const Guid *, void **);
typedef unsigned long (*ReleaseFn)(void *);
typedef long (*SwapPresentFn)(void *, unsigned, unsigned);
typedef long (*SwapPresent1Fn)(void *, unsigned, unsigned, const void *);
typedef long (*CreateSwapChainFn)(void *, void *, void *, void **);
typedef long (*CreateSwapChainForHwndFn)(void *, void *, void *, const void *, const void *, void *, void **);

static SwapPresentFn real_swap_present;
static SwapPresent1Fn real_swap_present1;
static CreateSwapChainFn real_create_swap_chain;
static CreateSwapChainForHwndFn real_create_swap_chain_hwnd;

// The object as another of its interfaces (QueryInterface is slot 0, Release 2).
static void *query(void *obj, const Guid *iid)
{
	void *out = NULL;
	if (((QueryInterfaceFn)(*(void ***)obj)[0])(obj, iid, &out) < 0)
		return NULL;
	((ReleaseFn)(*(void ***)out)[2])(out);  // the caller keeps its own reference
	return out;
}

static long hook_swap_present(void *sc, unsigned sync, unsigned flags)
{
	double t0 = present_start();
	long r = real_swap_present(sc, sync, flags);
	if (!(flags & DXGI_PRESENT_TEST))
		present_done(t0, "IDXGISwapChain::Present");
	return r;
}

static long hook_swap_present1(void *sc, unsigned sync, unsigned flags, const void *params)
{
	double t0 = present_start();
	long r = real_swap_present1(sc, sync, flags, params);
	if (!(flags & DXGI_PRESENT_TEST))
		present_done(t0, "IDXGISwapChain1::Present1");
	return r;
}

// IDXGISwapChain: Present is slot 8; IDXGISwapChain1: Present1 is 22.
static void hook_swap_chain(void *sc)
{
	void *old = patch(sc, 8, (void *)hook_swap_present);
	if (old)
		real_swap_present = (SwapPresentFn)old;
	void *sc1 = query(sc, &IID_SWAP_CHAIN1);
	if (sc1 && (old = patch(sc1, 22, (void *)hook_swap_present1)))
		real_swap_present1 = (SwapPresent1Fn)old;
	fprintf(stderr, "[srl_clock] hooked the DXGI swap chain's Present\n");
}

static long hook_create_swap_chain(void *f, void *dev, void *desc, void **sc)
{
	long r = real_create_swap_chain(f, dev, desc, sc);
	if (r >= 0 && sc && *sc)
		hook_swap_chain(*sc);
	return r;
}

static long hook_create_swap_chain_hwnd(void *f, void *dev, void *wnd, const void *desc, const void *fs, void *out, void **sc)
{
	long r = real_create_swap_chain_hwnd(f, dev, wnd, desc, fs, out, sc);
	if (r >= 0 && sc && *sc)
		hook_swap_chain(*sc);
	return r;
}

// IDXGIFactory: CreateSwapChain is slot 10; IDXGIFactory2: CreateSwapChainForHwnd is 15.
static void hook_factory(void *f)
{
	init_settings();
	if (g_rate <= 0.0 || !f)
		return;
	void *old = patch(f, 10, (void *)hook_create_swap_chain);
	if (old)
		real_create_swap_chain = (CreateSwapChainFn)old;
	void *f2 = query(f, &IID_FACTORY2);
	if (f2 && (old = patch(f2, 15, (void *)hook_create_swap_chain_hwnd)))
		real_create_swap_chain_hwnd = (CreateSwapChainForHwndFn)old;
}

__attribute__((visibility("default"))) long CreateDXGIFactory1(const void *iid, void **out)
{
	long (*real_fn)(const void *, void **) = (long (*)(const void *, void **))real_in("libdxvk_dxgi.so.0", "CreateDXGIFactory1");
	long r = real_fn ? real_fn(iid, out) : -1;
	if (r >= 0 && out)
		hook_factory(*out);
	return r;
}
#endif  // !_WIN32

// The camera: paths, the demo's view smoothed, the live viewfinder (both systems).
#include "srl_clock_camera.h"

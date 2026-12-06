// Source Render Lab: makes the CS:S listen server honour -tickrate.
//
// This CS:S build ignores -tickrate: the game always answers
// IServerGameDLL::GetTickInterval() with 0.015 (66.6 tick). The engine asks
// once, right after the game DLL's DLLInit, so this Metamod:Source plugin has
// to be loaded by then: Metamod must run as the game DLL (the gamebin line in
// css/cstrike/gameinfo.txt), not as a late-loaded VSP.
//
// The client's own tick interval comes from the server at connect time, so a
// listen server needs nothing on the client side.
//
// With SRL_SKIP_READBACK=1 in the environment it also stops `startmovie` from
// reading back every frame. Recording a movie, the engine copies each frame
// from the GPU and converts it on the CPU even when it only writes the wav,
// which cost 85% of the game's time at 1080p (100 fps against 680). The capture
// layer takes the picture instead, so the readback is turned into a no-op.
//
// With clock/srl_clock.so preloaded, it also gives the clock a way to set
// host_framerate for single frames: motion blur's frame skipping covers the
// time the shutter is closed with one long frame (see srl_clock.c).
//
// With SRL_PLAIN_FRAME=1 that long frame, which the video never blends in, is
// drawn plain: each surface's own colour, unlit, for the capture layer to
// light snow and relight the scene by (docs/weather.md; srl_tickrate_plain.h,
// else mat_fullbright 1).

#include <ISmmPlugin.h>
#include <icvar.h>
#include <convar.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#ifdef _WIN32
// Windows (MSVC, 64-bit): see tickrate/build-windows.sh. The Linux code paths
// below are unchanged; each Linux-only call has its Windows twin next to it.
#include <windows.h>
#include <psapi.h>
#define SRL_EXPORT extern "C" __declspec(dllexport)
#else
#include <dlfcn.h>
#include <sys/mman.h>
#include <unistd.h>
#define SRL_EXPORT extern "C" __attribute__((visibility("default")))
#endif

class SrlTickrate : public ISmmPlugin
{
public:
	bool Load(PluginId id, ISmmAPI *ismm, char *error, size_t maxlen, bool late) override;
	bool Unload(char *error, size_t maxlen) override;
	const char *GetAuthor() override { return "Source Render Lab"; }
	const char *GetName() override { return "srl_tickrate"; }
	const char *GetDescription() override { return "Honours -tickrate and can skip the movie readback on the local render server"; }
	const char *GetURL() override { return ""; }
	const char *GetLicense() override { return ""; }
	const char *GetVersion() override { return "0.1"; }
	const char *GetDate() override { return __DATE__; }
	const char *GetLogTag() override { return "SRLTICK"; }
};

static SrlTickrate g_Plugin;
static IServerGameDLL *g_GameDll = nullptr;
static float g_Interval = 0.0f;

PLUGIN_EXPOSE(SrlTickrate, g_Plugin);
SH_DECL_HOOK0(IServerGameDLL, GetTickInterval, const, 0, float);

// The value after -tickrate on the process's command line, or 0.
#ifdef _WIN32
static float CommandLineTickrate()
{
	// The process's own command line, split on spaces (our arguments have no quotes).
	const char *cl = GetCommandLineA();
	const char *p = strstr(cl, " -tickrate ");
	float rate = 0.0f;
	while (p)
	{
		rate = strtof(p + strlen(" -tickrate "), nullptr);
		p = strstr(p + 1, " -tickrate ");
	}
	return rate;
}

// The first export called `name` in any loaded module, like dlsym(RTLD_DEFAULT).
static void *FindExport(const char *name)
{
	HMODULE mods[1024];
	DWORD needed = 0;
	if (!EnumProcessModules(GetCurrentProcess(), mods, sizeof(mods), &needed))
		return nullptr;
	for (DWORD i = 0; i < needed / sizeof(HMODULE) && i < 1024; i++)
	{
		if (void *p = (void *)GetProcAddress(mods[i], name))
			return p;
	}
	return nullptr;
}
#else
static float CommandLineTickrate()
{
	FILE *f = fopen("/proc/self/cmdline", "rb");
	if (!f)
		return 0.0f;
	char buf[8192];
	size_t n = fread(buf, 1, sizeof(buf) - 1, f);
	fclose(f);
	buf[n] = '\0';
	float rate = 0.0f;
	for (size_t i = 0; i < n; i += strlen(buf + i) + 1)
	{
		size_t next = i + strlen(buf + i) + 1;
		if (strcmp(buf + i, "-tickrate") == 0 && next < n)
			rate = strtof(buf + next, nullptr);
	}
	return rate;
}
#endif

// The engine's movie code (engine.so, 2025 64-bit build) does
//   materials->GetRenderContext()->ReadPixelsAndStretch(&rect, &rect, buf, fmt, stride)
// through vtable slots 98 (IMaterialSystem, offset 0x310) and 101 (the render
// context, offset 0x328), read from the engine's own code.
#ifdef _WIN32
// engine.dll (x64, MSVC) lays the vtables out differently; read from its own
// code, see docs/windows.md. -1: not found yet, readback left on.
static const int kGetRenderContextSlot = SRL_WIN_GETRENDERCONTEXT_SLOT;
static const int kReadPixelsAndStretchSlot = SRL_WIN_READPIXELS_SLOT;
// IMaterialSystem has no overloads or destructor before it, so MSVC's slot is GCC's (as 98 and 101 above).
static const int kSwapBuffersSlot = 40;
#else
static const int kGetRenderContextSlot = 98;
static const int kReadPixelsAndStretchSlot = 101;
// IMaterialSystem::SwapBuffers, from materialsystem.so's vtable.
static const int kSwapBuffersSlot = 40;
#endif
static long g_SkippedReadbacks = 0;

static void Skip_ReadPixelsAndStretch(void *, void *, void *, unsigned char *, int, int)
{
	if (g_SkippedReadbacks++ == 0)
		META_CONPRINTF("[srl_tickrate] skipped the first movie frame readback\n");
}

// Writes one vtable slot; false if the page can't be made writable.
static bool WriteSlot(void **slot, void *fn)
{
#ifdef _WIN32
	DWORD old;
	if (!VirtualProtect(slot, sizeof(void *), PAGE_READWRITE, &old))
		return false;
	*slot = fn;
	VirtualProtect(slot, sizeof(void *), old, &old);
#else
	long page = sysconf(_SC_PAGESIZE);
	void *start = (void *)((uintptr_t)slot & ~(uintptr_t)(page - 1));
	if (mprotect(start, page, PROT_READ | PROT_WRITE) != 0)
		return false;
	*slot = fn;
	mprotect(start, page, PROT_READ);
#endif
	return true;
}

static void *g_Materials = nullptr;
static bool g_SkipReadback = false;

static void *FindMaterials()
{
#ifdef _WIN32
	HMODULE lib = GetModuleHandleA("materialsystem.dll");
	auto create = lib ? (void *(*)(const char *, int *))GetProcAddress(lib, "CreateInterface") : nullptr;
#else
	void *lib = dlopen("materialsystem.so", RTLD_NOW | RTLD_NOLOAD);
	auto create = lib ? (void *(*)(const char *, int *))dlsym(lib, "CreateInterface") : nullptr;
#endif
	return create ? create("VMaterialSystem082", nullptr) : nullptr;
}

// Turns the readback of the render context in use into a no-op. With threaded
// drawing (mat_queue_mode 2) the game uses another context class, with its own
// vtable, so this runs again whenever the context in use isn't patched yet.
static void SkipReadbackOnCurrentContext()
{
	typedef void *(*GetRenderContextFn)(void *);
	void *ctx = (*(GetRenderContextFn **)g_Materials)[kGetRenderContextSlot](g_Materials);
	if (!ctx)
	{
		META_CONPRINTF("[srl_tickrate] SRL_SKIP_READBACK: no render context yet, readback left on\n");
		return;
	}
	void **slot = *(void ***)ctx + kReadPixelsAndStretchSlot;
	if (*slot != (void *)&Skip_ReadPixelsAndStretch)
	{
		if (WriteSlot(slot, (void *)&Skip_ReadPixelsAndStretch))
			META_CONPRINTF("[srl_tickrate] movie frame readback off (render context slot %d)\n", kReadPixelsAndStretchSlot);
		else
			META_CONPRINTF("[srl_tickrate] SRL_SKIP_READBACK: can't write the vtable, readback left on\n");
	}
	// GetRenderContext() took a reference (IRefCounted: AddRef 0, Release 1).
	typedef int (*ReleaseFn)(void *);
	(*(ReleaseFn **)ctx)[1](ctx);
}

static void SkipMovieReadback()
{
	if (kGetRenderContextSlot < 0 || kReadPixelsAndStretchSlot < 0)
	{
		META_CONPRINTF("[srl_tickrate] SRL_SKIP_READBACK: no Windows vtable slots in this build, readback left on\n");
		return;
	}
	if (!g_Materials)
	{
		META_CONPRINTF("[srl_tickrate] SRL_SKIP_READBACK: material system not found, readback left on\n");
		return;
	}
	g_SkipReadback = true;
	SkipReadbackOnCurrentContext();
}

// The end of every frame on the main thread: the material system's SwapBuffers.
// With threaded drawing the D3D9 Present the clock hooks runs on another
// thread, so the clock ends its frames here instead (srl_clock.c).
static void (*g_RealSwapBuffers)(void *) = nullptr;
static void (*g_ClockMainFrame)() = nullptr;

static void Hook_SwapBuffers(void *materials)
{
	g_RealSwapBuffers(materials);
	if (g_SkipReadback)
		SkipReadbackOnCurrentContext();
	g_ClockMainFrame();
}

static void HookMainFrame(void *clock_main_frame)
{
	if (!clock_main_frame || !g_Materials || kSwapBuffersSlot < 0)
		return;
	void **slot = *(void ***)g_Materials + kSwapBuffersSlot;
	g_RealSwapBuffers = (void (*)(void *))*slot;
	g_ClockMainFrame = (void (*)())clock_main_frame;
	if (WriteSlot(slot, (void *)&Hook_SwapBuffers))
		META_CONPRINTF("[srl_tickrate] the clock is told of every frame's end on the main thread (SwapBuffers slot %d)\n", kSwapBuffersSlot);
	else
		META_CONPRINTF("[srl_tickrate] can't hook SwapBuffers; no threaded drawing\n");
}

static ICvar *g_Cvars = nullptr;
static ConVar *g_HostFramerate = nullptr;
// The plain frame: fullbright, and the exposure held, as fullbright resets the
// tone map scale to 1 and the frames after would climb back from it (darker).
static ConVar *g_Fullbright = nullptr;
static ConVar *g_DynamicTonemap = nullptr;
static bool g_Plain = false;
static bool g_PlainDirect = false;  // drawn by srl_tickrate_plain.h, not mat_fullbright
static int g_TonemapWas = 1;

#include "srl_tickrate_plain.h"

static void SetPlain(bool plain)
{
	if (!g_Fullbright || !g_DynamicTonemap || plain == g_Plain)
		return;
	if (plain)
		g_TonemapWas = g_DynamicTonemap->GetInt();
	if (g_PlainDirect)
		PlainDirectSet(plain);
	else
		g_Fullbright->SetValue(plain ? 1 : 0);
	g_DynamicTonemap->SetValue(plain ? 0 : g_TonemapWas);
	g_Plain = plain;
}

// The clock's hook also passes how many frames the step covers: more than one
// is the long frame (the plain one, if asked for).
static void SetHostFramerate(double rate, int steps)
{
	if (g_HostFramerate)
		g_HostFramerate->SetValue((float)rate);
	SetPlain(steps > 1);
}

static void HookClockSteps(ISmmAPI *ismm)
{
#ifdef _WIN32
	auto set_hook = (void (*)(void (*)(double, int)))FindExport("srl_clock_set_rate_hook");
	if (!set_hook)
		return;  // the capture layer's clock isn't loaded
#else
	auto set_hook = (void (*)(void (*)(double, int)))dlsym(RTLD_DEFAULT, "srl_clock_set_rate_hook");
	if (!set_hook)
		return;  // srl_clock.so isn't preloaded
#endif
	g_Cvars = (ICvar *)ismm->GetEngineFactory()(CVAR_INTERFACE_VERSION, nullptr);
	g_HostFramerate = g_Cvars ? g_Cvars->FindVar("host_framerate") : nullptr;
	if (!g_HostFramerate)
	{
		META_CONPRINTF("[srl_tickrate] host_framerate not found; no frame skipping\n");
		return;
	}
	const char *plain = getenv("SRL_PLAIN_FRAME");
	if (plain && strcmp(plain, "1") == 0)
	{
		g_PlainDirect = PlainDirectFind(ismm->GetEngineFactory());
		g_Fullbright = g_Cvars->FindVar("mat_fullbright");
		g_DynamicTonemap = g_Cvars->FindVar("mat_dynamic_tonemapping");
		const char *way = !g_Fullbright || !g_DynamicTonemap ? "mat_fullbright not found, none"
			: g_PlainDirect ? "motion blur's long frame is drawn plain (white lightmaps, models unlit)"
			: "motion blur's long frame is drawn with mat_fullbright";
		// Also on stderr, which the render's log keeps (the console's isn't saved).
		META_CONPRINTF("[srl_tickrate] plain frame: %s\n", way);
		fprintf(stderr, "[srl_tickrate] plain frame: %s\n", way);
	}
	set_hook(&SetHostFramerate);
#ifdef _WIN32
	HookMainFrame(FindExport("srl_clock_main_frame"));
#else
	HookMainFrame(dlsym(RTLD_DEFAULT, "srl_clock_main_frame"));
#endif
	META_CONPRINTF("[srl_tickrate] frame skipping available (host_framerate hook set)\n");
}

static float Hook_GetTickInterval()
{
	RETURN_META_VALUE(MRES_SUPERCEDE, g_Interval);
}

#ifdef _WIN32
// On Windows the slot (10, MSVC's layout) is written directly, as the readback
// slots are. SourceHook finds slots by reading the compiler's call thunks and
// knows only MSVC's ("mov rax,[rcx]; jmp [rax+50h]"); clang-cl's ("mov rax,[rcx];
// mov rax,[rax+50h]; jmp rax") read as none. That hid the target's slot (the
// hook was never added: 66.6 tick), and a manual hook still reads its own
// handler's slot that way, so it wrote a stray pointer into the game's table
// and the game died at the first call (2026-11-26 test).
static const int kGetTickIntervalSlot = 10;
static void *g_RealGetTickInterval = nullptr;

static float Slot_GetTickInterval(void *)
{
	return g_Interval;
}

static bool SetTickIntervalSlot(void *fn)
{
	void **slot = *(void ***)g_GameDll + kGetTickIntervalSlot;
	if (!g_RealGetTickInterval)
		g_RealGetTickInterval = *slot;
	return WriteSlot(slot, fn);
}
#endif

bool SrlTickrate::Load(PluginId id, ISmmAPI *ismm, char *error, size_t maxlen, bool late)
{
	PLUGIN_SAVEVARS();
	GET_V_IFACE_ANY(GetServerFactory, g_GameDll, IServerGameDLL, INTERFACEVERSION_SERVERGAMEDLL);

	g_Materials = FindMaterials();
	const char *skip = getenv("SRL_SKIP_READBACK");
	if (skip && strcmp(skip, "1") == 0)
		SkipMovieReadback();

	HookClockSteps(ismm);

	float rate = CommandLineTickrate();
	// The engine's own limits on the tick interval are 0.001 to 0.1 s.
	if (rate < 10.0f || rate > 1000.0f)
	{
		META_CONPRINTF("[srl_tickrate] no -tickrate on the command line, leaving the game's %.1f\n",
			1.0f / g_GameDll->GetTickInterval());
		return true;
	}
	g_Interval = 1.0f / rate;
#ifdef _WIN32
	int hooked = SetTickIntervalSlot((void *)&Slot_GetTickInterval);
#else
	int hooked = SH_ADD_HOOK(IServerGameDLL, GetTickInterval, g_GameDll, SH_STATIC(Hook_GetTickInterval), false);
#endif
	// Asked through the game's own interface, as the engine asks: the hook's answer if it took.
	float answer = g_GameDll->GetTickInterval();
	if (!hooked || answer != g_Interval)
	{
		META_CONPRINTF("[srl_tickrate] FAILED to set the tick interval: the game still answers %.6f s (%.1f tick)\n",
			answer, 1.0f / answer);
		g_Interval = 0.0f;
		return true;
	}
	META_CONPRINTF("[srl_tickrate] tick interval %.6f s (%.1f tick), checked%s\n", g_Interval, rate,
		late ? "; loaded late, the engine has already read the old value" : "");
	return true;
}

bool SrlTickrate::Unload(char *error, size_t maxlen)
{
	if (g_Interval > 0.0f)
	{
#ifdef _WIN32
		SetTickIntervalSlot(g_RealGetTickInterval);
#else
		SH_REMOVE_HOOK(IServerGameDLL, GetTickInterval, g_GameDll, SH_STATIC(Hook_GetTickInterval), false);
#endif
	}
	return true;
}

// The interface registry Metamod finds the plugin through; normally tier1.a's
// interface.cpp, written out here so the plugin links against nothing.
InterfaceReg *InterfaceReg::s_pInterfaceRegs = nullptr;

InterfaceReg::InterfaceReg(InstantiateInterfaceFn fn, const char *pName) : m_pName(pName)
{
	m_CreateFn = fn;
	m_pNext = s_pInterfaceRegs;
	s_pInterfaceRegs = this;
}

SRL_EXPORT void *CreateInterface(const char *pName, int *pReturnCode)
{
	for (InterfaceReg *cur = InterfaceReg::s_pInterfaceRegs; cur; cur = cur->m_pNext)
	{
		if (strcmp(cur->m_pName, pName) == 0)
		{
			if (pReturnCode)
				*pReturnCode = IFACE_OK;
			return cur->m_CreateFn();
		}
	}
	if (pReturnCode)
		*pReturnCode = IFACE_FAILED;
	return nullptr;
}

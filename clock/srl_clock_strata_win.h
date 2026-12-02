// Source Render Lab: Strata Source (Momentum Mod) on Windows: the frame hook, the key press and the mark (included by srl_clock_win.h).
//
// Momentum on Windows draws with D3D11 itself; the runner starts it from a
// mirror of its install with DXVK's dxgi.dll and d3d11.dll beside the program
// (runner/src/game/mirror.rs), so it presents through Vulkan, where the layer
// records, and the layer loads this library as for CS:S. The end of each frame
// is the swap chain's Present on the game's main thread, as on Linux
// (srl_clock_dxgi.h), reached through D3D11CreateDevice (below).
//
// No SDL on Windows: the clock's key press (SRL_CLOCK_KEY_FRAMES, Scroll Lock)
// is posted to the game window as a key down and up, which the game reads at
// the start of its next frame, as Linux's SDL_PollEvent hand-over. The mark
// file (SRL_CLOCK_RECORD_MARK) is seen when the game's file system opens it,
// through CreateFileA/W in its import tables. Its sound: srl_clock_dsound_win.h.

static int started_insecure_win(void)
{
	const char *cl = GetCommandLineA();
	const char *p = strstr(cl, "-insecure");
	return p && (p[9] == ' ' || p[9] == '\0') && (p == cl || p[-1] == ' ');
}

// ---- the end of each frame ----

static double present_start(void)
{
	if (g_timing < 0)
		g_timing = getenv("SRL_CLOCK_TIMING") != NULL;
	return g_timing ? mono_ms() : 0.0;
}

static void key_after_frame(void);

static void present_done(double t0, const char *how)
{
	if (g_timing)
		timing_frame(t0, mono_ms());
	if (atomic_fetch_add(&g_present_calls, 1) == 0)
		fprintf(stderr, "[srl_clock] the game presents with %s\n", how);
	frame_end();
	key_after_frame();
}

#include "srl_clock_dxgi.h"

// ---- the key press ----

#define DXGI_DESC_WINDOW 48  // DXGI_SWAP_CHAIN_DESC's OutputWindow
#define SCROLL_LOCK_SCAN 0x46

static HWND game_window(void)
{
	static HWND wnd;
	if (!wnd && g_swap_chain)
	{
		// IDXGISwapChain::GetDesc is slot 12.
		uint8_t desc[72] = {0};
		long (*get_desc)(void *, void *) = (long (*)(void *, void *))(*(void ***)g_swap_chain)[12];
		if (get_desc(g_swap_chain, desc) >= 0)
			memcpy(&wnd, desc + DXGI_DESC_WINDOW, sizeof wnd);
	}
	return wnd;
}

// After the frame that decided a press is due: the press and the release,
// read by the game as its next frame starts.
static void key_after_frame(void)
{
	if (atomic_load(&g_key_due) != 1)
		return;
	HWND w = game_window();
	if (!w)
	{
		fprintf(stderr, "[srl_clock] no game window for the key press\n");
		atomic_store(&g_key_due, 0);
		return;
	}
	LPARAM down = 1 | (SCROLL_LOCK_SCAN << 16);
	LPARAM up = down | (1u << 30) | (1u << 31);
	PostMessageW(w, WM_KEYDOWN, VK_SCROLL, down);
	PostMessageW(w, WM_KEYUP, VK_SCROLL, up);
	atomic_store(&g_key_due, 0);
	atomic_fetch_add(&g_keys_pressed, 1);
	fprintf(stderr, "[srl_clock] pressed the key at frame %llu\n", (unsigned long long)g_frames);
}

// ---- the mark ----

static HANDLE(WINAPI *real_create_file_a)(LPCSTR, DWORD, DWORD, LPSECURITY_ATTRIBUTES, DWORD, DWORD, HANDLE);
static HANDLE(WINAPI *real_create_file_w)(LPCWSTR, DWORD, DWORD, LPSECURITY_ATTRIBUTES, DWORD, DWORD, HANDLE);

static int mark_due(void)
{
	return g_record_mark && g_key_count && atomic_load(&g_keys_pressed) == g_key_count && !atomic_load(&g_mark_seen);
}

static HANDLE WINAPI hook_create_file_a(LPCSTR path, DWORD a, DWORD sh, LPSECURITY_ATTRIBUTES sa, DWORD c, DWORD f, HANDLE t)
{
	if (mark_due() && path && strstr(path, g_record_mark))
		atomic_store(&g_mark_seen, 1);
	return real_create_file_a(path, a, sh, sa, c, f, t);
}

static HANDLE WINAPI hook_create_file_w(LPCWSTR path, DWORD a, DWORD sh, LPSECURITY_ATTRIBUTES sa, DWORD c, DWORD f, HANDLE t)
{
	if (mark_due() && path)
	{
		char narrow[MAX_PATH * 2];
		if (WideCharToMultiByte(CP_UTF8, 0, path, -1, narrow, sizeof narrow, NULL, NULL) > 0 && strstr(narrow, g_record_mark))
			atomic_store(&g_mark_seen, 1);
	}
	return real_create_file_w(path, a, sh, sa, c, f, t);
}

// Every loaded module's CreateFileA/W imports (kernel32's or kernelbase's) at ours.
static void hook_file_opens(void)
{
	if (!g_record_mark)
		return;
	HMODULE self = NULL;
	GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
		(LPCSTR)hook_file_opens, &self);
	HMODULE libs[2] = {GetModuleHandleA("kernel32.dll"), GetModuleHandleA("kernelbase.dll")};
	HMODULE mods[1024];
	DWORD bytes = 0;
	if (!EnumProcessModules(GetCurrentProcess(), mods, sizeof mods, &bytes))
		return;
	DWORD count = bytes / sizeof(HMODULE);
	int n = 0;
	for (int l = 0; l < 2; l++)
	{
		if (!libs[l])
			continue;
		void *a = (void *)GetProcAddress(libs[l], "CreateFileA");
		void *w = (void *)GetProcAddress(libs[l], "CreateFileW");
		if (!real_create_file_a && a)
			real_create_file_a = a;
		if (!real_create_file_w && w)
			real_create_file_w = w;
		for (DWORD j = 0; j < count; j++)
		{
			if (mods[j] == self || mods[j] == libs[0] || mods[j] == libs[1])
				continue;
			n += a ? patch_imports(mods[j], a, (void *)hook_create_file_a) : 0;
			n += w ? patch_imports(mods[j], w, (void *)hook_create_file_w) : 0;
		}
	}
	fprintf(stderr, "[srl_clock] the mark (%s): %d file-open imports watched\n", g_record_mark, n);
}

// ---- DXVK's factory ----
//
// The layer loads this library while DXVK makes the game's first DXGI factory
// (DXVK makes its Vulkan instance then), too late to wrap that call. The
// renderer next calls D3D11CreateDevice with an adapter of that factory: its
// wrapper hooks the factory (all of DXVK's factories share one vtable), before
// the swap chain is made. Factories made later (CreateDXGIFactory1) too.

typedef long (*CreateFactoryFn)(const void *iid, void **out);
typedef long (*CreateDeviceFn11)(void *adapter, int type, void *soft, unsigned flags, const void *levels, unsigned n,
	unsigned sdk, void **dev, void *level, void **ctx);
static CreateFactoryFn real_factory1;
static CreateDeviceFn11 real_create_device11;
static const Guid IID_FACTORY = {0x7b7166ec, 0x21c7, 0x44ae, {0xb2, 0x1a, 0xc9, 0xae, 0x32, 0x1a, 0xe3, 0x69}};

static long hook_factory1(const void *iid, void **out)
{
	long r = real_factory1(iid, out);
	if (r >= 0 && out)
		hook_factory(*out);
	return r;
}

static long hook_create_device11(void *adapter, int type, void *soft, unsigned flags, const void *levels, unsigned n,
	unsigned sdk, void **dev, void *level, void **ctx)
{
	if (adapter)
	{
		// IDXGIObject::GetParent is slot 6.
		void *f = NULL;
		long (*get_parent)(void *, const Guid *, void **) = (long (*)(void *, const Guid *, void **))(*(void ***)adapter)[6];
		if (get_parent(adapter, &IID_FACTORY, &f) >= 0 && f)
		{
			hook_factory(f);
			((ReleaseFn)(*(void ***)f)[2])(f);
		}
	}
	return real_create_device11(adapter, type, soft, flags, levels, n, sdk, dev, level, ctx);
}

// `name` of module `lib`: every loaded module's imports of it and its export at `ours`.
static int redirect_export(HMODULE lib, const char *name, void **real_fn, void *ours)
{
	void *orig = (void *)GetProcAddress(lib, name);
	if (!orig)
		return 0;
	*real_fn = orig;
	HMODULE mods[1024];
	DWORD bytes = 0;
	int imports = 0;
	if (EnumProcessModules(GetCurrentProcess(), mods, sizeof mods, &bytes))
		for (DWORD j = 0; j < bytes / sizeof(HMODULE); j++)
			if (mods[j] != lib)
				imports += patch_imports(mods[j], orig, ours);
	int exported = patch_export(lib, name, ours);
	fprintf(stderr, "[srl_clock] %s: %d import entries%s\n", name, imports, exported ? ", export table too" : "; export table NOT patched");
	return imports > 0 || exported;
}

static void hook_dsound(void);

// From srl_clock_install(): 1 if the frame hook is set up.
static int hook_strata(void)
{
	HMODULE d3d11 = GetModuleHandleA("d3d11.dll"), dxgi = GetModuleHandleA("dxgi.dll");
	if (!d3d11 || !dxgi)
	{
		fprintf(stderr, "[srl_clock] Strata without d3d11 and dxgi loaded; no frame hook\n");
		return 0;
	}
	int ok = redirect_export(d3d11, "D3D11CreateDevice", (void **)&real_create_device11, (void *)hook_create_device11);
	redirect_export(dxgi, "CreateDXGIFactory1", (void **)&real_factory1, (void *)hook_factory1);
	hook_file_opens();
	hook_dsound();
	return ok;
}

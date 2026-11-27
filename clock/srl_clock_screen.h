// Source Render Lab: a screen at least as big as the video (included by srl_clock.c on Linux, srl_clock_win.h on Windows).
//
// The game refuses a window bigger than the desktop: asked for 2560x1440 on a
// 1920x1080 screen it quietly draws at 1920x1080. It learns the desktop's size
// from SDL (the launcher, engine, shader API and DXVK each ask), so with
// SRL_CLOCK_SCREEN=<w>x<h> (the runner sets the video's size) this library
// stands in for those calls and reports every screen as at least that big.
// The window itself is not limited by X11 or Wayland, so the game then draws
// at the size asked and the layer records it. On Windows the clock comes in
// later (at vkCreateInstance). No module imports those SDL calls there (the
// 2026-11-26 test: 0 entries), so SDL2.dll's own jump table is changed, which
// every caller goes through however it found the function; and DXVK asks
// Windows, not SDL, so its imports of the Win32 calls for the screen's size
// are redirected too. The log names each call the game makes.

// SDL2's SDL_DisplayMode and SDL_Rect.
typedef struct
{
	uint32_t format;
	int w, h, refresh_rate;
	void *driverdata;
} SdlMode;

typedef struct
{
	int x, y, w, h;
} SdlRect;

static int live_insecure(void);  // srl_clock_live.h: started with -insecure

// The size asked for, 0 x 0 when not set (or not -insecure): leave SDL alone.
static void screen_asked(int *w, int *h)
{
	static int done, aw, ah;
	if (!done)
	{
		const char *v = getenv("SRL_CLOCK_SCREEN");
		if (v && sscanf(v, "%dx%d", &aw, &ah) == 2 && aw > 0 && ah > 0 && aw <= 16384 && ah <= 16384 && live_insecure())
			fprintf(stderr, "[srl_clock] screen reported as at least %dx%d\n", aw, ah);
		else
			aw = ah = 0;
		done = 1;
	}
	*w = aw;
	*h = ah;
}

// Grows *mw x *mh to at least the size asked; `said` keeps the log to one line per call.
static void screen_grow(const char *call, int *said, int *mw, int *mh)
{
	int w, h;
	screen_asked(&w, &h);
	if (!w || (*mw >= w && *mh >= h))
		return;
	if (!*said)
	{
		*said = 1;
		fprintf(stderr, "[srl_clock] screen: the game asked %s for the screen's size (%dx%d); answered at least %dx%d\n",
			call, *mw, *mh, w, h);
	}
	*mw = *mw > w ? *mw : w;
	*mh = *mh > h ? *mh : h;
}

static void screen_grow_mode(const char *call, int *said, SdlMode *m)
{
	if (m)
		screen_grow(call, said, &m->w, &m->h);
}

static void screen_grow_rect(const char *call, int *said, SdlRect *r)
{
	if (r)
		screen_grow(call, said, &r->w, &r->h);
}

#ifndef _WIN32
#define SCREEN_MODE_CALL(name)                                                    \
	__attribute__((visibility("default"))) int name(int display, SdlMode *mode) \
	{                                                                             \
		static int (*real)(int, SdlMode *);                                       \
		if (!real)                                                                \
			real = (int (*)(int, SdlMode *))sdl_real(#name);                      \
		static int said;                                                          \
		int r = real ? real(display, mode) : -1;                                  \
		if (r == 0)                                                               \
			screen_grow_mode(#name, &said, mode);                                 \
		return r;                                                                 \
	}

SCREEN_MODE_CALL(SDL_GetDesktopDisplayMode)
SCREEN_MODE_CALL(SDL_GetCurrentDisplayMode)

__attribute__((visibility("default"))) int SDL_GetDisplayBounds(int display, SdlRect *rect)
{
	static int (*real)(int, SdlRect *);
	if (!real)
		real = (int (*)(int, SdlRect *))sdl_real("SDL_GetDisplayBounds");
	static int said;
	int r = real ? real(display, rect) : -1;
	if (r == 0)
		screen_grow_rect("SDL_GetDisplayBounds", &said, rect);
	return r;
}
#else
static int (*real_desktop_mode)(int, SdlMode *), (*real_current_mode)(int, SdlMode *), (*real_bounds)(int, SdlRect *);

static int screen_desktop_mode(int display, SdlMode *mode)
{
	static int said;
	int r = real_desktop_mode(display, mode);
	if (r == 0)
		screen_grow_mode("SDL_GetDesktopDisplayMode", &said, mode);
	return r;
}

static int screen_current_mode(int display, SdlMode *mode)
{
	static int said;
	int r = real_current_mode(display, mode);
	if (r == 0)
		screen_grow_mode("SDL_GetCurrentDisplayMode", &said, mode);
	return r;
}

static int screen_bounds(int display, SdlRect *rect)
{
	static int said;
	int r = real_bounds(display, rect);
	if (r == 0)
		screen_grow_rect("SDL_GetDisplayBounds", &said, rect);
	return r;
}

// Windows' own answers, as DXVK asks them: the current or saved mode, and a monitor's rectangle.
static BOOL(WINAPI *real_enum_settings)(LPCWSTR, DWORD, DEVMODEW *);
static BOOL(WINAPI *real_enum_settings_ex)(LPCWSTR, DWORD, DEVMODEW *, DWORD);
static BOOL(WINAPI *real_monitor_info)(HMONITOR, LPMONITORINFO);

static void screen_grow_devmode(const char *call, int *said, DWORD mode, DEVMODEW *dm)
{
	if (!dm || (mode != ENUM_CURRENT_SETTINGS && mode != ENUM_REGISTRY_SETTINGS))
		return;
	int w = (int)dm->dmPelsWidth, h = (int)dm->dmPelsHeight;
	screen_grow(call, said, &w, &h);
	dm->dmPelsWidth = (DWORD)w;
	dm->dmPelsHeight = (DWORD)h;
}

static BOOL WINAPI screen_enum_settings(LPCWSTR device, DWORD mode, DEVMODEW *dm)
{
	static int said;
	BOOL r = real_enum_settings(device, mode, dm);
	if (r)
		screen_grow_devmode("EnumDisplaySettingsW", &said, mode, dm);
	return r;
}

static BOOL WINAPI screen_enum_settings_ex(LPCWSTR device, DWORD mode, DEVMODEW *dm, DWORD flags)
{
	static int said;
	BOOL r = real_enum_settings_ex(device, mode, dm, flags);
	if (r)
		screen_grow_devmode("EnumDisplaySettingsExW", &said, mode, dm);
	return r;
}

static BOOL WINAPI screen_monitor_info(HMONITOR mon, LPMONITORINFO info)
{
	static int said;
	BOOL r = real_monitor_info(mon, info);
	if (r && info)
	{
		int w = info->rcMonitor.right - info->rcMonitor.left, h = info->rcMonitor.bottom - info->rcMonitor.top;
		screen_grow("GetMonitorInfoW", &said, &w, &h);
		info->rcMonitor.right = info->rcMonitor.left + w;
		info->rcMonitor.bottom = info->rcMonitor.top + h;
	}
	return r;
}

// SDL2's exports jump through its dynamic API table ("jmp [rip+disp32]"): the
// table's entry for that export, or NULL when the code looks otherwise.
static void **sdl_jump_slot(void *fn, const char *name)
{
	BYTE *c = (BYTE *)fn;
	int at = c[0] == 0x48 ? 1 : 0;  // a REX prefix some compilers add
	if (c[at] == 0xFF && c[at + 1] == 0x25)
	{
		int32_t disp;
		memcpy(&disp, c + at + 2, 4);
		return (void **)(c + at + 6 + disp);
	}
	fprintf(stderr, "[srl_clock] screen: SDL2.dll!%s starts %02x %02x %02x %02x %02x %02x %02x %02x, not a jump through a table\n",
		name, c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]);
	return NULL;
}

// Points every module's imports of `from` at `to` (not this library's own).
static int screen_patch_all(HMODULE skip, void *from, void *to)
{
	HMODULE self = NULL, mods[1024];
	GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
		(LPCSTR)screen_patch_all, &self);
	DWORD needed = 0;
	K32EnumProcessModules(GetCurrentProcess(), mods, sizeof(mods), &needed);
	DWORD count = needed / sizeof(HMODULE) > 1024 ? 1024 : needed / sizeof(HMODULE);
	int n = 0;
	for (DWORD j = 0; j < count; j++)
		if (mods[j] != skip && mods[j] != self)
			n += patch_imports(mods[j], from, to);
	return n;
}

static void screen_redirect(void)
{
	int w, h;
	screen_asked(&w, &h);
	if (!w)
		return;
	HMODULE sdl = GetModuleHandleA("SDL2.dll");
	struct { const char *name; void **real; void *ours; } fns[] = {
		{"SDL_GetDesktopDisplayMode", (void **)&real_desktop_mode, (void *)screen_desktop_mode},
		{"SDL_GetCurrentDisplayMode", (void **)&real_current_mode, (void *)screen_current_mode},
		{"SDL_GetDisplayBounds", (void **)&real_bounds, (void *)screen_bounds},
	};
	for (int i = 0; sdl && i < 3; i++)
	{
		void *orig = (void *)GetProcAddress(sdl, fns[i].name);
		void **slot = orig ? sdl_jump_slot(orig, fns[i].name) : NULL;
		if (!slot)
			continue;
		*fns[i].real = *slot;
		if (write_ptr(slot, fns[i].ours))
			fprintf(stderr, "[srl_clock] screen: SDL2.dll!%s redirected in its jump table\n", fns[i].name);
	}
	if (!sdl)
		fprintf(stderr, "[srl_clock] screen: SDL2.dll isn't loaded\n");
	HMODULE user = GetModuleHandleA("user32.dll");
	struct { const char *name; void **real; void *ours; } win[] = {
		{"EnumDisplaySettingsW", (void **)&real_enum_settings, (void *)screen_enum_settings},
		{"EnumDisplaySettingsExW", (void **)&real_enum_settings_ex, (void *)screen_enum_settings_ex},
		{"GetMonitorInfoW", (void **)&real_monitor_info, (void *)screen_monitor_info},
	};
	for (int i = 0; user && i < 3; i++)
	{
		void *orig = (void *)GetProcAddress(user, win[i].name);
		if (!orig)
			continue;
		*win[i].real = orig;
		fprintf(stderr, "[srl_clock] screen: user32.dll!%s: %d import entries redirected\n", win[i].name,
			screen_patch_all(user, orig, win[i].ours));
	}
}
#endif

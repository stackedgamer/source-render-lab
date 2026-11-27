// Source Render Lab: cues between the clock and a game without rcon (Linux, included by srl_clock.c).
//
// Momentum Mod has no rcon and no way to run a console command later from a
// config (`wait` and test scripts are refused, map entities' commands too), so
// a render config binds Scroll Lock to what must happen later and the clock
// presses it on the frames it decides (SRL_CLOCK_KEY_FRAMES). The game's input
// system reads events through SDL_PollEvent, which this library stands in for:
// it hands over the press and the release, then the real events again.
//
// The recording starts on the frame the last press's commands run: they `exec`
// a mark file (SRL_CLOCK_RECORD_MARK, its name), which the game opens right
// then on its main thread, where a start file the game writes appears up to
// 20 frames later (host_writeconfig writes in the background).

#define SDL_KEYDOWN_EVENT 0x300
#define SDL_KEYUP_EVENT 0x301
#define SDL_SCANCODE_SCROLLLOCK 71
#define SDL_KEYCODE_SCROLLLOCK (SDL_SCANCODE_SCROLLLOCK | (1 << 30))

// SDL2's SDL_Event: 56 bytes; the type first; window and keyboard events carry
// the window at byte 8; a keyboard event's state at 12 and keysym at 16.
typedef union
{
	uint32_t type;
	uint8_t bytes[56];
} SdlEvent;

static uint32_t g_key_window;  // the game window's SDL id, from its own events

// SDL's own function: the game loads SDL itself, so it may not be in the
// global scope a preloaded library searches first.
static void *sdl_real(const char *name)
{
	void *f = dlsym(RTLD_NEXT, name);
	if (!f)
	{
		void *lib = dlopen("libSDL2-2.0.so.0", RTLD_NOW | RTLD_NOLOAD);
		if (lib)
			f = dlsym(lib, name);
	}
	if (!f)
		fprintf(stderr, "[srl_clock] can't find SDL's %s\n", name);
	return f;
}

static void key_event(SdlEvent *e, uint32_t type)
{
	memset(e, 0, sizeof *e);
	e->type = type;
	memcpy(e->bytes + 8, &g_key_window, 4);
	e->bytes[12] = type == SDL_KEYDOWN_EVENT;  // SDL_PRESSED
	int32_t scancode = SDL_SCANCODE_SCROLLLOCK, sym = SDL_KEYCODE_SCROLLLOCK;
	memcpy(e->bytes + 16, &scancode, 4);
	memcpy(e->bytes + 20, &sym, 4);
}

static int fly_event(SdlEvent *e);          // srl_clock_fly.h: the live viewfinder's input
static int fly_next_injected(SdlEvent *e);

__attribute__((visibility("default"))) int SDL_PollEvent(SdlEvent *e)
{
	static int (*real_poll)(SdlEvent *);
	if (!real_poll)
		real_poll = (int (*)(SdlEvent *))sdl_real("SDL_PollEvent");
	int due = atomic_load(&g_key_due);
	if (due == 1 || due == 2)
	{
		if (!e)
			return 1;
		key_event(e, due == 1 ? SDL_KEYDOWN_EVENT : SDL_KEYUP_EVENT);
		atomic_store(&g_key_due, due == 1 ? 2 : 0);
		if (due == 1)
			fprintf(stderr, "[srl_clock] pressed the key at frame %llu\n", (unsigned long long)g_frames);
		else
			atomic_fetch_add(&g_keys_pressed, 1);
		return 1;
	}
	for (;;)
	{
		int r = fly_next_injected(e) ? 1 : real_poll ? real_poll(e) : 0;
		if (r && e && e->type >= 0x200 && e->type < 0x400)
			memcpy(&g_key_window, e->bytes + 8, 4);
		if (!r || !fly_event(e))
			return r;
	}
}

// ---- message boxes ----
//
// A render must never wait on a dialog: Momentum's HUD scripts throw in demo
// playback (its customizer loads only on the map's own load event) and the
// Playtest shows each exception in an SDL message box until someone clicks.
// In a render the box isn't shown: its text goes to the log and it's answered
// with the button offering to ignore such boxes from now on, else the default.

// SDL2's SDL_MessageBoxData and SDL_MessageBoxButtonData.
typedef struct
{
	uint32_t flags;
	int buttonid;
	const char *text;
} SdlBoxButton;

typedef struct
{
	uint32_t flags;
	void *window;
	const char *title;
	const char *message;
	int numbuttons;
	const SdlBoxButton *buttons;
	const void *color_scheme;
} SdlBox;

#define SDL_BOX_RETURNKEY_DEFAULT 1

__attribute__((visibility("default"))) int SDL_ShowMessageBox(const SdlBox *box, int *buttonid)
{
	static int (*real_box)(const SdlBox *, int *);
	if (!real_box)
		real_box = (int (*)(const SdlBox *, int *))sdl_real("SDL_ShowMessageBox");
	init_settings();
	if (!g_clock_file || !box)
		return real_box ? real_box(box, buttonid) : -1;
	const SdlBoxButton *pick = NULL;
	for (int i = 0; i < box->numbuttons; i++)
	{
		const SdlBoxButton *b = &box->buttons[i];
		if (b->text && strstr(b->text, "Ignore"))
		{
			pick = b;
			break;
		}
		if (!pick || (b->flags & SDL_BOX_RETURNKEY_DEFAULT))
			pick = b;
	}
	fprintf(stderr, "[srl_clock] a message box, not shown (answered \"%s\"): %s: %s\n", pick && pick->text ? pick->text : "",
		box->title ? box->title : "", box->message ? box->message : "");
	if (buttonid)
		*buttonid = pick ? pick->buttonid : -1;
	return 0;
}

// ---- the mark ----

static void note_open(const char *path)
{
	if (g_record_mark && path && g_key_count && atomic_load(&g_keys_pressed) == g_key_count && strstr(path, g_record_mark))
		atomic_store(&g_mark_seen, 1);
}

__attribute__((visibility("default"))) FILE *fopen(const char *path, const char *mode)
{
	static FILE *(*real_fopen)(const char *, const char *);
	if (!real_fopen)
		real_fopen = (FILE * (*)(const char *, const char *)) dlsym(RTLD_NEXT, "fopen");
	note_open(path);
	return real_fopen(path, mode);
}

__attribute__((visibility("default"))) FILE *fopen64(const char *path, const char *mode)
{
	static FILE *(*real_fopen64)(const char *, const char *);
	if (!real_fopen64)
		real_fopen64 = (FILE * (*)(const char *, const char *)) dlsym(RTLD_NEXT, "fopen64");
	note_open(path);
	return real_fopen64(path, mode);
}

// open's mode is only passed when the call creates a file.
static mode_t open_mode(int flags, va_list ap)
{
	return (flags & O_CREAT) || (flags & O_TMPFILE) == O_TMPFILE ? (mode_t)va_arg(ap, int) : 0;
}

__attribute__((visibility("default"))) int open(const char *path, int flags, ...)
{
	static int (*real_open)(const char *, int, ...);
	if (!real_open)
		real_open = (int (*)(const char *, int, ...))dlsym(RTLD_NEXT, "open");
	va_list ap;
	va_start(ap, flags);
	mode_t mode = open_mode(flags, ap);
	va_end(ap);
	note_open(path);
	return real_open(path, flags, mode);
}

__attribute__((visibility("default"))) int open64(const char *path, int flags, ...)
{
	static int (*real_open64)(const char *, int, ...);
	if (!real_open64)
		real_open64 = (int (*)(const char *, int, ...))dlsym(RTLD_NEXT, "open64");
	va_list ap;
	va_start(ap, flags);
	mode_t mode = open_mode(flags, ap);
	va_end(ap);
	note_open(path);
	return real_open64(path, flags, mode);
}

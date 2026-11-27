// Flying the live viewfinder's camera from the game window; included by srl_clock_live.h.
//
// While the right mouse button is held over the game, the clock keeps the
// mouse and keys from the game and moves the camera itself, in the frame:
// mouse to look, W A S D to move along the view, Space / C up and down, Shift
// faster, Alt slower, wheel to zoom, Q E to roll, R level again, F aim at the
// player. K sets a key anywhere in the window (the app hears `key`). Let go
// and the arrows, , . Up Down Space Esc Tab go to the app (it moves the
// playhead, previews, switches the view), R and F still level and aim, H
// hides the note; the game keeps the rest.
//
// Where the input comes from: Linux, the game's SDL_PollEvent, which
// srl_clock_cue.h stands in for; Windows, the game window's messages, through a
// window procedure put in front of the game's own (fly_attach). Keys are
// matched by position (SDL scancodes; Windows' hardware scan codes mapped to
// them), so W A S D sit in the same place on any keyboard layout.

enum
{
	SC_A = 4, SC_C = 6, SC_D = 7, SC_E = 8, SC_F = 9, SC_H = 11, SC_K = 14, SC_Q = 20, SC_R = 21, SC_S = 22, SC_W = 26,
	SC_ESCAPE = 41, SC_TAB = 43, SC_SPACE = 44, SC_COMMA = 54, SC_PERIOD = 55,
	SC_RIGHT = 79, SC_LEFT = 80, SC_DOWN = 81, SC_UP = 82,
	SC_LCTRL = 224, SC_LSHIFT = 225, SC_LALT = 226, SC_RSHIFT = 229,
};
static int g_fly_shift;  // a Shift held, flying or not

static int g_fly_on;                  // the right button is held
static unsigned char g_fly_keys[256]; // held while flying, by scancode
static float g_fly_look[2], g_fly_wheel;  // mouse and wheel since the last frame
static int g_fly_key, g_fly_aim, g_fly_level;  // asked for since the last frame

static void fly_relative(int on);  // the mouse held by the window, moving the camera (per system, below)

static void fly_stop(void)
{
	if (g_fly_on)
		fly_relative(0);
	g_fly_on = 0;
	memset(g_fly_keys, 0, sizeof g_fly_keys);
}

// The viewfinder's keys while not flying, to the app as `press NAME SHIFT`
// (the arrows repeat while held; the rest once a press). H hides the note.
// The console open, they are the console's.
static int fly_game_key(int32_t sc, int down, int first)
{
	static const struct
	{
		int sc, repeats;
		const char *name;
	} keys[] = {
		{SC_LEFT, 1, "left"}, {SC_RIGHT, 1, "right"}, {SC_COMMA, 1, "back"}, {SC_PERIOD, 1, "on"},
		{SC_UP, 0, "up"}, {SC_DOWN, 0, "down"}, {SC_SPACE, 0, "space"}, {SC_ESCAPE, 0, "esc"}, {SC_TAB, 0, "tab"},
	};
	if (live_console_open())
		return 0;
	if (sc == SC_H)
	{
		g_live_note_hidden ^= first;
		return 1;
	}
	// Level and aim work without flying too: the game takes a camera of its own from what it shows.
	if (sc == SC_R || sc == SC_F)
	{
		g_fly_level |= first && sc == SC_R;
		g_fly_aim |= first && sc == SC_F;
		return 1;
	}
	for (size_t i = 0; i < sizeof keys / sizeof *keys; i++)
		if (keys[i].sc == sc)
		{
			if (down && (first || keys[i].repeats))
			{
				char m[32];
				snprintf(m, sizeof m, "press %s %d", keys[i].name, g_fly_shift);
				live_say(m);
			}
			return 1;
		}
	return 0;
}

// The input, whichever system it came from. Each returns 1 when it is the
// viewfinder's (the game never sees it).

static int fly_button(int right, int down)
{
	if (!right)
		return g_fly_on;
	if (down && !g_fly_on)
	{
		g_fly_on = 1;
		fly_relative(1);
	}
	else if (!down)
		fly_stop();
	return 1;
}

// Mouse counts: right and down.
static void fly_motion(float right, float down)
{
	g_fly_look[0] += down;
	g_fly_look[1] -= right;
}

// Wheel notches, away from the player positive.
static void fly_wheel(float notches)
{
	g_fly_wheel += notches;
}

// A key by scancode (below 0: one the viewfinder doesn't know); `first`: not a repeat.
static int fly_key(int32_t sc, int down, int first)
{
	if (sc == SC_K && !live_console_open())
	{
		g_fly_key |= first;
		return 1;
	}
	if (sc == SC_LSHIFT || sc == SC_RSHIFT)
		g_fly_shift = down;
	if (!g_fly_on)
		return sc >= 0 ? fly_game_key(sc, down, first) : 0;
	if (sc >= 0 && sc < 256)
		g_fly_keys[sc] = (unsigned char)down;
	g_fly_level |= first && sc == SC_R;
	g_fly_aim |= first && sc == SC_F;
	return 1;
}

static void fly_focus_lost(void)
{
	fly_stop();
	g_fly_shift = 0;
}

#ifdef _WIN32
static HWND g_fly_hwnd;
static WNDPROC g_fly_old_proc;
static int g_fly_unicode, g_fly_raw, g_fly_hidden;
static POINT g_fly_saved, g_fly_center;
static RECT g_fly_old_clip;

// Held: cursor hidden and kept in the middle of the window, its movement read
// (from raw input when the game asked for it, else from the cursor itself).
static void fly_relative(int on)
{
	if (!g_fly_hwnd)
		return;
	if (on)
	{
		GetCursorPos(&g_fly_saved);
		GetClipCursor(&g_fly_old_clip);
		RECT r;
		GetClientRect(g_fly_hwnd, &r);
		MapWindowPoints(g_fly_hwnd, NULL, (POINT *)&r, 2);
		g_fly_center.x = (r.left + r.right) / 2;
		g_fly_center.y = (r.top + r.bottom) / 2;
		ClipCursor(&r);
		SetCapture(g_fly_hwnd);
		for (g_fly_hidden = 0; ShowCursor(FALSE) >= 0; g_fly_hidden++)
			;
		g_fly_hidden++;
		SetCursorPos(g_fly_center.x, g_fly_center.y);
		g_fly_raw = 0;
	}
	else
	{
		ClipCursor(&g_fly_old_clip);
		ReleaseCapture();
		SetCursorPos(g_fly_saved.x, g_fly_saved.y);
		for (; g_fly_hidden > 0; g_fly_hidden--)
			ShowCursor(TRUE);
	}
}

// The hardware scan code in a key message, as an SDL scancode (only the keys used here).
static int32_t fly_scancode(LPARAM l)
{
	int sc = (int)((l >> 16) & 0xFF), extended = (int)((l >> 24) & 1);
	if (extended)
		switch (sc)
		{
		case 0x48: return SC_UP;
		case 0x50: return SC_DOWN;
		case 0x4B: return SC_LEFT;
		case 0x4D: return SC_RIGHT;
		default: return -1;  // right Ctrl, right Alt and the like
		}
	switch (sc)
	{
	case 0x1E: return SC_A;
	case 0x2E: return SC_C;
	case 0x20: return SC_D;
	case 0x12: return SC_E;
	case 0x21: return SC_F;
	case 0x23: return SC_H;
	case 0x25: return SC_K;
	case 0x10: return SC_Q;
	case 0x13: return SC_R;
	case 0x1F: return SC_S;
	case 0x11: return SC_W;
	case 0x01: return SC_ESCAPE;
	case 0x0F: return SC_TAB;
	case 0x39: return SC_SPACE;
	case 0x33: return SC_COMMA;
	case 0x34: return SC_PERIOD;
	case 0x1D: return SC_LCTRL;
	case 0x2A: return SC_LSHIFT;
	case 0x36: return SC_RSHIFT;
	case 0x38: return SC_LALT;
	default: return -1;
	}
}

static LRESULT CALLBACK fly_proc(HWND h, UINT msg, WPARAM w, LPARAM l)
{
	int eat = 0;
	if (g_live_on)
		switch (msg)
		{
		case WM_RBUTTONDOWN:
		case WM_RBUTTONDBLCLK:
		case WM_RBUTTONUP:
			eat = fly_button(1, msg != WM_RBUTTONUP);
			break;
		case WM_LBUTTONDOWN:
		case WM_LBUTTONUP:
		case WM_LBUTTONDBLCLK:
		case WM_MBUTTONDOWN:
		case WM_MBUTTONUP:
		case WM_XBUTTONDOWN:
		case WM_XBUTTONUP:
			eat = fly_button(0, 0);
			break;
		case WM_INPUT:
			if (g_fly_on)
			{
				RAWINPUT ri;
				UINT size = sizeof ri;
				if (GetRawInputData((HRAWINPUT)l, RID_INPUT, &ri, &size, sizeof(RAWINPUTHEADER)) != (UINT)-1 &&
					ri.header.dwType == RIM_TYPEMOUSE && !(ri.data.mouse.usFlags & MOUSE_MOVE_ABSOLUTE))
				{
					g_fly_raw = 1;
					fly_motion((float)ri.data.mouse.lLastX, (float)ri.data.mouse.lLastY);
				}
				// Kept from the game, but the system still gets to clean up after it.
				return g_fly_unicode ? DefWindowProcW(h, msg, w, l) : DefWindowProcA(h, msg, w, l);
			}
			break;
		case WM_MOUSEMOVE:
			if (g_fly_on)
			{
				POINT p;
				GetCursorPos(&p);
				if (p.x != g_fly_center.x || p.y != g_fly_center.y)
				{
					if (!g_fly_raw)
						fly_motion((float)(p.x - g_fly_center.x), (float)(p.y - g_fly_center.y));
					SetCursorPos(g_fly_center.x, g_fly_center.y);
				}
				eat = 1;
			}
			break;
		case WM_MOUSEWHEEL:
			if (g_fly_on)
			{
				fly_wheel((float)GET_WHEEL_DELTA_WPARAM(w) / (float)WHEEL_DELTA);
				eat = 1;
			}
			break;
		case WM_KEYDOWN:
		case WM_SYSKEYDOWN:
		case WM_KEYUP:
		case WM_SYSKEYUP:
		{
			int down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
			eat = fly_key(fly_scancode(l), down, down && !(l & (1L << 30)));
			break;
		}
		case WM_CHAR:
		case WM_SYSCHAR:
		case WM_DEADCHAR:
			eat = g_fly_on;
			break;
		case WM_KILLFOCUS:
			fly_focus_lost();
			break;
		case WM_ACTIVATEAPP:
			if (!w)
				fly_focus_lost();
			break;
		case WM_CLOSE:
			eat = live_quit();
			break;
		}
	if (eat)
		return 0;
	return g_fly_unicode ? CallWindowProcW(g_fly_old_proc, h, msg, w, l) : CallWindowProcA(g_fly_old_proc, h, msg, w, l);
}

static BOOL CALLBACK fly_find_window(HWND h, LPARAM out)
{
	DWORD pid = 0;
	GetWindowThreadProcessId(h, &pid);
	if (pid != GetCurrentProcessId() || !IsWindowVisible(h) || GetWindow(h, GW_OWNER))
		return TRUE;
	*(HWND *)out = h;
	return FALSE;
}

// Every frame until it is done: the game's window found and our procedure put in front of its own.
static void fly_attach(void)
{
	static unsigned tries;
	if (g_fly_hwnd || tries++ % 60)
		return;
	HWND h = NULL;
	EnumWindows(fly_find_window, (LPARAM)&h);
	if (!h)
		return;
	g_fly_unicode = IsWindowUnicode(h);
	LONG_PTR old = g_fly_unicode ? SetWindowLongPtrW(h, GWLP_WNDPROC, (LONG_PTR)fly_proc)
								 : SetWindowLongPtrA(h, GWLP_WNDPROC, (LONG_PTR)fly_proc);
	if (!old)
	{
		fprintf(stderr, "[srl_clock] live camera: can't take the game window's input\n");
		return;
	}
	g_fly_old_proc = (WNDPROC)old;
	g_fly_hwnd = h;
	char name[64] = "";
	GetClassNameA(h, name, sizeof name);
	fprintf(stderr, "[srl_clock] live camera: flying from the game window (%s)\n", name);
}

// Test input (`input TYPE A B` over the socket), as on Linux: TYPE is SDL's
// event type in decimal: a right button (1025/1026, 0x401/0x402, with A = 3),
// mouse motion (1024, A B relative), wheel (1027, B), key (768/769, A the
// scancode). Handed straight to the viewfinder.
static void fly_inject(unsigned type, int a, int b)
{
	if (type == 0x401 || type == 0x402)
		fly_button(a == 3, type == 0x401);
	else if (type == 0x400)
		fly_motion((float)a, (float)b);
	else if (type == 0x403)
		fly_wheel((float)b);
	else if (type == 0x300 || type == 0x301)
		fly_key(a, type == 0x300, type == 0x300);
}
#else
#define SDL_QUIT_EVENT 0x100
#define SDL_WINDOW_EVENT 0x200
#define SDL_TEXTINPUT_EVENT 0x303
#define SDL_MOUSEMOTION_EVENT 0x400
#define SDL_MOUSEDOWN_EVENT 0x401
#define SDL_MOUSEUP_EVENT 0x402
#define SDL_MOUSEWHEEL_EVENT 0x403
#define SDL_WINDOW_FOCUS_LOST 13
#define SDL_BUTTON_RIGHT 3

static int g_fly_was_relative;
static SdlEvent g_fly_queue[64];  // test input from the socket (`input`), handed out first
static int g_fly_queued;

static void fly_relative(int on)
{
	static int (*set)(int), (*get)(void);
	if (!set)
	{
		set = (int (*)(int))sdl_real("SDL_SetRelativeMouseMode");
		get = (int (*)(void))sdl_real("SDL_GetRelativeMouseMode");
	}
	if (!set || !get)
		return;
	if (on)
		g_fly_was_relative = get();
	set(on ? 1 : g_fly_was_relative);
}

static void fly_attach(void) {}

static int32_t fly_int(const SdlEvent *e, int at)
{
	int32_t v;
	memcpy(&v, e->bytes + at, 4);
	return v;
}

// One event from the game's queue: 1 when it is the viewfinder's (the game never sees it).
static int fly_event(SdlEvent *e)
{
	if (!g_live_on || !e)
		return 0;
	uint32_t t = e->type;
	if (t == SDL_QUIT_EVENT)
		return live_quit();
	if (t == SDL_WINDOW_EVENT && e->bytes[12] == SDL_WINDOW_FOCUS_LOST)
	{
		fly_focus_lost();
		return 0;
	}
	if (t == SDL_MOUSEDOWN_EVENT || t == SDL_MOUSEUP_EVENT)
		return fly_button(e->bytes[16] == SDL_BUTTON_RIGHT, t == SDL_MOUSEDOWN_EVENT);
	if (t == SDL_MOUSEMOTION_EVENT && g_fly_on)
	{
		fly_motion((float)fly_int(e, 28), (float)fly_int(e, 32));
		return 1;
	}
	if (t == SDL_MOUSEWHEEL_EVENT && g_fly_on)
	{
		fly_wheel((float)fly_int(e, 20));
		return 1;
	}
	if (t == SDL_KEYDOWN_EVENT || t == SDL_KEYUP_EVENT)
	{
		int down = t == SDL_KEYDOWN_EVENT;
		return fly_key(fly_int(e, 16), down, down && !e->bytes[13]);
	}
	return t == SDL_TEXTINPUT_EVENT && g_fly_on;
}

// Test input (`input TYPE A B` over the socket): TYPE is SDL's event type in
// decimal: a right button (1025/1026, 0x401/0x402, with A = 3), mouse motion
// (1024, A B relative), wheel (1027, B), key (768/769, A the scancode), handed
// to the game's next SDL_PollEvent as a real event.
static void fly_inject(unsigned type, int a, int b)
{
	if (g_fly_queued >= 64)
		return;
	SdlEvent *e = &g_fly_queue[g_fly_queued++];
	memset(e, 0, sizeof *e);
	e->type = type;
	memcpy(e->bytes + 8, &g_key_window, 4);
	if (type == SDL_MOUSEDOWN_EVENT || type == SDL_MOUSEUP_EVENT)
		e->bytes[16] = (uint8_t)a;
	else if (type == SDL_MOUSEMOTION_EVENT)
	{
		memcpy(e->bytes + 28, &a, 4);
		memcpy(e->bytes + 32, &b, 4);
	}
	else if (type == SDL_MOUSEWHEEL_EVENT)
		memcpy(e->bytes + 20, &b, 4);
	else
	{
		e->bytes[12] = type == SDL_KEYDOWN_EVENT;
		memcpy(e->bytes + 16, &a, 4);
	}
}

// For SDL_PollEvent: the next test event, if any.
static int fly_next_injected(SdlEvent *e)
{
	if (!g_fly_queued || !e)
		return 0;
	*e = g_fly_queue[0];
	memmove(g_fly_queue, g_fly_queue + 1, (size_t)(--g_fly_queued) * sizeof *g_fly_queue);
	return 1;
}
#endif

// Once a frame, `dt` real seconds after the last: moves `pose` (x y z pitch yaw
// roll fov); `aim_at`: the point F aims at. Returns 1 while flying.
static int fly_frame(float pose[7], const float aim_at[3], float dt)
{
	if (!g_fly_on && !g_fly_aim && !g_fly_level)
		return 0;
	if (dt > 0.1f)
		dt = 0.1f;
	float turn = 0.044f * pose[6] / 90.0f;  // degrees per mouse count, finer when zoomed in
	pose[3] += g_fly_look[0] * turn;
	pose[4] += g_fly_look[1] * turn;
	pose[3] = pose[3] < -89.0f ? -89.0f : pose[3] > 89.0f ? 89.0f : pose[3];
	pose[6] *= powf(0.9f, g_fly_wheel);
	pose[6] = pose[6] < 5.0f ? 5.0f : pose[6] > 150.0f ? 150.0f : pose[6];
	g_fly_look[0] = g_fly_look[1] = g_fly_wheel = 0.0f;
	const unsigned char *k = g_fly_keys;
	pose[5] += (float)(k[SC_E] - k[SC_Q]) * 45.0f * dt;
	if (g_fly_level)
		pose[5] = 0.0f;
	float speed = 320.0f * (k[SC_LSHIFT] ? 4.0f : 1.0f) * (k[SC_LALT] ? 0.25f : 1.0f) * dt;
	float p = pose[3] * (float)M_PI / 180.0f, y = pose[4] * (float)M_PI / 180.0f;
	float fwd[3] = {cosf(p) * cosf(y), cosf(p) * sinf(y), -sinf(p)}, right[3] = {sinf(y), -cosf(y), 0.0f};
	float f = (float)(k[SC_W] - k[SC_S]), r = (float)(k[SC_D] - k[SC_A]);
	float up = (float)(k[SC_SPACE] - (k[SC_C] | k[SC_LCTRL]));
	for (int i = 0; i < 3; i++)
		pose[i] += (fwd[i] * f + right[i] * r + (i == 2 ? up : 0.0f)) * speed;
	if (g_fly_aim)
	{
		float d[3] = {aim_at[0] - pose[0], aim_at[1] - pose[1], aim_at[2] - pose[2]};
		pose[3] = atan2f(-d[2], hypotf(d[0], d[1])) * 180.0f / (float)M_PI;
		pose[4] = atan2f(d[1], d[0]) * 180.0f / (float)M_PI;
	}
	g_fly_aim = g_fly_level = 0;
	return 1;
}

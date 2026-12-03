// Source Render Lab: the Windows-only half of srl_clock.c (included from there; see the
// comment at its top). Built into srl_clock.dll by clock/build-windows.sh.
//
// srl_clock_install() does, once:
//   1. refuses unless the process was started with -insecure;
//   2. points every loaded module's imports of tier0.dll's Plat_FloatTime,
//      Plat_MSTime and Plat_USTime at this library's, and tier0's export table
//      too, so modules loaded later (server.dll, client.dll, the plugins) and
//      GetProcAddress get them as well: what LD_PRELOAD does on Linux;
//   3. hooks the game's IShaderDevice::Present (vtable slot 9 of shaderapivk's
//      "ShaderDevice001"), which the material system calls on the main thread
//      at the end of every frame and which calls the D3D9 device's Present;
//      Strata (Momentum) instead: srl_clock_strata_win.h.
// Nothing outside this process and nothing on disk is touched.

#include <psapi.h>

typedef void *(*CreateInterfaceFn)(const char *name, int *ret);
typedef void (*ShaderPresentFn)(void *self);

static ShaderPresentFn real_shader_present;
static atomic_ullong g_present_calls;

// IShaderDevice::Present (thiscall on x64 is the plain calling convention).
static void hook_shader_present(void *self)
{
	if (g_timing < 0)
		g_timing = getenv("SRL_CLOCK_TIMING") != NULL;
	double t0 = g_timing ? mono_ms() : 0.0;
	real_shader_present(self);
	if (g_timing && !atomic_load(&g_queued))
		timing_frame(t0, mono_ms());
	if (atomic_fetch_add(&g_present_calls, 1) == 0)
		fprintf(stderr, "[srl_clock] the game presents with IShaderDevice::Present\n");
	// Threaded drawing: Present runs on the material system's thread, so frames end on the main thread instead
	// (srl_clock_main_frame, from srl_tickrate's SwapBuffers hook), as on Linux.
	uintptr_t main_thread = atomic_load(&g_main_thread);
	if (main_thread && main_thread != this_thread() && !atomic_exchange(&g_queued, 1))
		fprintf(stderr, "[srl_clock] Present runs off the main thread (threaded drawing): frames end on the main thread%s\n",
			atomic_load(&g_virtual) ? "; TOO LATE, the clock is already running: this render is wrong" : "");
	if (!atomic_load(&g_queued))
		frame_end();
}

static int write_ptr(void **where, void *value)
{
	DWORD old;
	if (!VirtualProtect(where, sizeof(void *), PAGE_READWRITE, &old))
		return 0;
	*where = value;
	VirtualProtect(where, sizeof(void *), old, &old);
	return 1;
}

// Points vtable slot `slot` of `obj` at `fn`: the function it held, or NULL (already ours, or not writable).
static void *patch(void *obj, int slot, void *fn)
{
	void **vt = *(void ***)obj;
	void *old = vt[slot];
	if (old == fn || !write_ptr(&vt[slot], fn))
		return NULL;
	return old;
}

static const char *module_name(HMODULE m, char *buf, DWORD size)
{
	if (!GetModuleFileNameA(m, buf, size))
		return "?";
	const char *slash = strrchr(buf, '\\');
	return slash ? slash + 1 : buf;
}

// "module+0xoffset" for a code address, for the log.
static const char *where_is(void *addr, char *buf, size_t size)
{
	HMODULE m = NULL;
	char name[MAX_PATH];
	if (!GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
			(LPCSTR)addr, &m))
	{
		snprintf(buf, size, "%p", addr);
		return buf;
	}
	snprintf(buf, size, "%s+0x%llx", module_name(m, name, sizeof(name)),
		(unsigned long long)((uintptr_t)addr - (uintptr_t)m));
	return buf;
}

static IMAGE_NT_HEADERS64 *nt_headers(HMODULE m)
{
	IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)m;
	return (IMAGE_NT_HEADERS64 *)((BYTE *)m + dos->e_lfanew);
}

// Replaces every import-table entry of module `m` that points at `from`.
static int patch_imports(HMODULE m, void *from, void *to)
{
	BYTE *base = (BYTE *)m;
	IMAGE_DATA_DIRECTORY dir = nt_headers(m)->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT];
	if (!dir.VirtualAddress)
		return 0;
	int n = 0;
	for (IMAGE_IMPORT_DESCRIPTOR *d = (IMAGE_IMPORT_DESCRIPTOR *)(base + dir.VirtualAddress); d->Name; d++)
	{
		for (IMAGE_THUNK_DATA64 *t = (IMAGE_THUNK_DATA64 *)(base + d->FirstThunk); t->u1.Function; t++)
		{
			if ((void *)(uintptr_t)t->u1.Function == from && write_ptr((void **)&t->u1.Function, to))
				n++;
		}
	}
	return n;
}

// Export-table entries are 32-bit offsets from the module's base, so the
// replacement has to sit within 4 GB above it: a small jump stub there.
static BYTE *g_stubs;
static int g_stub_used;

static void *stub_near(HMODULE m, void *target)
{
	if (!g_stubs)
	{
		uintptr_t base = (uintptr_t)m;
		uintptr_t a = (base + nt_headers(m)->OptionalHeader.SizeOfImage + 0xFFFF) & ~(uintptr_t)0xFFFF;
		for (; a < base + 0x7FFF0000u && !g_stubs; a += 0x10000)
			g_stubs = (BYTE *)VirtualAlloc((void *)a, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
		if (!g_stubs)
			return NULL;
	}
	BYTE *s = g_stubs + 16 * g_stub_used++;
	s[0] = 0xFF;  // jmp qword ptr [rip+0]
	s[1] = 0x25;
	memset(s + 2, 0, 4);
	memcpy(s + 6, &target, 8);
	return s;
}

static int patch_export(HMODULE m, const char *name, void *to)
{
	BYTE *base = (BYTE *)m;
	IMAGE_DATA_DIRECTORY dir = nt_headers(m)->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_EXPORT];
	if (!dir.VirtualAddress)
		return 0;
	IMAGE_EXPORT_DIRECTORY *e = (IMAGE_EXPORT_DIRECTORY *)(base + dir.VirtualAddress);
	DWORD *names = (DWORD *)(base + e->AddressOfNames);
	WORD *ords = (WORD *)(base + e->AddressOfNameOrdinals);
	DWORD *funcs = (DWORD *)(base + e->AddressOfFunctions);
	for (DWORD i = 0; i < e->NumberOfNames; i++)
	{
		if (strcmp((char *)(base + names[i]), name) != 0)
			continue;
		BYTE *stub = (BYTE *)stub_near(m, to);
		if (!stub)
			return 0;
		DWORD rva = (DWORD)(stub - base), old;
		DWORD *slot = &funcs[ords[i]];
		if (!VirtualProtect(slot, sizeof(DWORD), PAGE_READWRITE, &old))
			return 0;
		*slot = rva;
		VirtualProtect(slot, sizeof(DWORD), old, &old);
		return 1;
	}
	return 0;
}

// Points tier0 module `t0`'s three time functions at ours, everywhere.
static void redirect_tier0(HMODULE t0)
{
	char name[MAX_PATH];
	struct { const char *name; void **real; void *ours; } fns[] = {
		{"Plat_FloatTime", (void **)&real_float, (void *)Plat_FloatTime},
		{"Plat_MSTime", (void **)&real_ms, (void *)Plat_MSTime},
		{"Plat_USTime", (void **)&real_us, (void *)Plat_USTime},
	};
	HMODULE self = NULL;
	GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
		(LPCSTR)redirect_tier0, &self);
	HMODULE mods[1024];
	DWORD needed = 0;
	K32EnumProcessModules(GetCurrentProcess(), mods, sizeof(mods), &needed);
	DWORD count = needed / sizeof(HMODULE);
	if (count > 1024)
		count = 1024;
	for (int i = 0; i < 3; i++)
	{
		void *orig = (void *)GetProcAddress(t0, fns[i].name);
		if (!orig)
		{
			fprintf(stderr, "[srl_clock] %s has no %s\n", module_name(t0, name, sizeof(name)), fns[i].name);
			continue;
		}
		if (!*fns[i].real)
			*fns[i].real = orig;
		int imports = 0;
		for (DWORD j = 0; j < count; j++)
			if (mods[j] != t0 && mods[j] != self)
				imports += patch_imports(mods[j], orig, fns[i].ours);
		int exported = patch_export(t0, fns[i].name, fns[i].ours);
		fprintf(stderr, "[srl_clock] %s!%s: %d import entries redirected%s\n", module_name(t0, name, sizeof(name)),
			fns[i].name, imports, exported ? ", export table too" : "; export table NOT patched");
	}
}

static int hook_shader_device(void)
{
	char buf[MAX_PATH + 32];
	HMODULE sh = GetModuleHandleA("shaderapivk.dll");
	if (!sh)
		sh = GetModuleHandleA("shaderapidx9.dll");
	CreateInterfaceFn create = sh ? (CreateInterfaceFn)GetProcAddress(sh, "CreateInterface") : NULL;
	void *dev = create ? create("ShaderDevice001", NULL) : NULL;
	if (!dev)
	{
		fprintf(stderr, "[srl_clock] the game's shader device (ShaderDevice001) not found; no frame hook\n");
		return 0;
	}
	void **vt = *(void ***)dev;
	real_shader_present = (ShaderPresentFn)vt[9];
	if (!write_ptr(&vt[9], (void *)hook_shader_present))
	{
		fprintf(stderr, "[srl_clock] can't patch the shader device's vtable\n");
		return 0;
	}
	fprintf(stderr, "[srl_clock] hooked IShaderDevice::Present (slot 9, was %s)\n",
		where_is((void *)real_shader_present, buf, sizeof(buf)));
	return 1;
}

#include "srl_clock_screen.h"
#include "srl_clock_strata_win.h"
#include "srl_clock_dsound_win.h"

// Called by the capture layer when the game creates its Vulkan instance.
// Returns 1 if the clock is installed.
EXPORT int srl_clock_install(void)
{
	static int done = 0;
	if (done)
		return done > 0;
	done = -1;
	// Same rule as the layer: never inside a game that wasn't started with -insecure.
	if (!started_insecure_win())
	{
		fprintf(stderr, "[srl_clock] refusing: the process wasn't started with -insecure\n");
		return 0;
	}
	init_settings();
	if (g_rate <= 0.0)
		return 0;
	// Unbuffered: a game that is killed (Momentum) would lose what's buffered.
	setvbuf(stderr, NULL, _IONBF, 0);
	HMODULE t0 = GetModuleHandleA("tier0.dll");
	if (!t0)
	{
		fprintf(stderr, "[srl_clock] tier0.dll isn't loaded; no clock\n");
		return 0;
	}
	redirect_tier0(t0);
	HMODULE t0s = GetModuleHandleA("tier0_s64.dll");
	if (t0s)
		redirect_tier0(t0s);
	if (!real_float || !real_ms || !real_us)
		return 0;
	// Strata (Momentum): its frames end at the DXGI swap chain's Present (srl_clock_strata_win.h).
	if (GetModuleHandleA("shaderapidx11.dll") ? !hook_strata() : !hook_shader_device())
		return 0;
	screen_redirect();
	atexit(timing_report);
	done = 1;
	fprintf(stderr, "[srl_clock] installed: %.0f game frames per second of game time\n", g_rate);
	return 1;
}

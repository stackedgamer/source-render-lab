// Source Render Lab: the DXGI swap chain's Present as the end of each frame, for Strata Source (Momentum Mod); both systems (included by srl_clock.c).
//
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

// The game's swap chain, for its window (Windows: the key press goes there).
static void *g_swap_chain;

// IDXGISwapChain: Present is slot 8; IDXGISwapChain1: Present1 is 22.
static void hook_swap_chain(void *sc)
{
	g_swap_chain = sc;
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

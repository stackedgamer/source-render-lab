// The plain frame drawn without mat_fullbright (docs/weather.md), included by srl_tickrate.cpp.
//
// Whenever the material system's fullbright flag changes (by the cvar or
// set directly), the game redoes something costly: on japan 150 ms a video
// frame, 5 fps against 29. What the plain frame needs is cheaper: world
// surfaces drawn with a white lightmap and models unlit. So, for that frame
// only, the render context's BindLightmapPage is handed the material
// system's white page (its bump-mapped one for bump-mapped materials), and
// the model renderer's own fullbright flag, which costs nothing to change, is
// set. Both act on the main thread as the frame is built, so with threaded
// drawing they land on exactly that frame. The frame is drawn at one fixed
// exposure (mat_fullbright's moved with the map: an HDR map's plain colours,
// and with them the snow's light, differed). CS:S on Linux only (the slot
// comes from the compiler's member pointers, checked against that game);
// Windows and the TF2 build keep mat_fullbright.

#include <materialsystem/imaterialsystem.h>
#include <materialsystem/imaterial.h>
#include <istudiorender.h>

static IMaterialSystem *g_PlainMaterials = nullptr;
static IStudioRender *g_PlainStudio = nullptr;
static bool g_PlainNow = false;  // this frame is the plain one
static Vector g_PlainToneWas(1.0f, 1.0f, 1.0f);  // the game's exposure before it
// The plain frame's exposure: as mat_fullbright's came out on japan (its
// snow's look unchanged; maps without HDR take none). The white page is twice
// a lit surface's full light in HDR, so at 1 bright colours clipped.
static const float kPlainExposure = 0.59f;

// The render contexts' classes seen so far (queued drawing has its own) and
// their own BindLightmapPage.
typedef void (*BindLightmapPageFn)(IMatRenderContext *, int);
static void **g_PlainTables[4];
static BindLightmapPageFn g_PlainReal[4];

static void PlainBindLightmapPage(IMatRenderContext *self, int page)
{
	void **table = *(void ***)self;
	BindLightmapPageFn real = nullptr;
	for (int i = 0; i < 4 && !real; i++)
		if (g_PlainTables[i] == table)
			real = g_PlainReal[i];
	if (g_PlainNow && page >= 0)
	{
		IMaterial *m = self->GetCurrentMaterial();
		bool bumped = m && m->GetPropertyFlag(MATERIAL_PROPERTY_NEEDS_BUMPED_LIGHTMAPS);
		page = bumped ? MATERIAL_SYSTEM_LIGHTMAP_PAGE_WHITE_BUMP : MATERIAL_SYSTEM_LIGHTMAP_PAGE_WHITE;
	}
	real(self, page);
}

#ifndef _WIN32
// BindLightmapPage's place in the render context's table (Itanium: a virtual
// member pointer holds its byte offset plus one).
static int PlainBindSlot()
{
	void (IMatRenderContext::*pm)(int) = &IMatRenderContext::BindLightmapPage;
	ptrdiff_t raw;
	memcpy(&raw, &pm, sizeof raw);
	return (int)((raw - 1) / (ptrdiff_t)sizeof(void *));
}
#endif

// Puts the hook into the current render context's class, once per class.
static void PlainHookContext(IMatRenderContext *context)
{
#ifndef _WIN32
	void **table = *(void ***)context;
	for (int i = 0; i < 4; i++)
	{
		if (g_PlainTables[i] == table)
			return;
		if (!g_PlainTables[i])
		{
			void **slot = table + PlainBindSlot();
			g_PlainReal[i] = (BindLightmapPageFn)*slot;
			if (WriteSlot(slot, (void *)&PlainBindLightmapPage))
				g_PlainTables[i] = table;
			return;
		}
	}
#endif
}

// Finds both through the engine's factory; false if either is missing (or on Windows, or not CS:S).
static bool PlainDirectFind(CreateInterfaceFn factory)
{
#if defined(_WIN32) || SOURCE_ENGINE != SE_CSS
	(void)factory;
	return false;
#else
	g_PlainMaterials = (IMaterialSystem *)factory(MATERIAL_SYSTEM_INTERFACE_VERSION_OLD, nullptr);
	if (!g_PlainMaterials)
		g_PlainMaterials = (IMaterialSystem *)factory(MATERIAL_SYSTEM_INTERFACE_VERSION, nullptr);
	g_PlainStudio = (IStudioRender *)factory(STUDIO_RENDER_INTERFACE_VERSION, nullptr);
	return g_PlainMaterials && g_PlainStudio;
#endif
}

// On the main thread as the long frame starts, and after it.
static void PlainDirectSet(bool plain)
{
	IMatRenderContext *context = g_PlainMaterials->GetRenderContext();
	if (context)
	{
		PlainHookContext(context);
		// The game's own exposure put back after (mat_fullbright had left it
		// reset, the frames after 5-9% darker as it chased back).
		if (plain)
		{
			g_PlainToneWas = context->GetToneMappingScaleLinear();
			context->ResetToneMappingScale(kPlainExposure);
		}
		else
			context->ResetToneMappingScale(g_PlainToneWas.x);
		context->Release();
	}
	g_PlainNow = plain;
	StudioRenderConfig_t config;
	g_PlainStudio->GetCurrentConfig(config);
	config.fullbright = plain ? 1 : 0;
	g_PlainStudio->UpdateConfig(config);
}

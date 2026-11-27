// Source Render Lab: the engine's vtable slots the clock calls or wraps, Linux and Windows (included by srl_clock.c).
//
// GCC (Linux) gives a virtual destructor two slots, MSVC (Windows) one, and
// MSVC puts overloads of one name together in reverse order. Worked out from
// downloads/sdk/hl2sdk-css (public/...); the Linux numbers are the proven ones.
// Interfaces without a destructor or overloads before the slot are the same on
// both: IVEngineClient013 (11 Con_IsVisible, 12 GetLocalPlayer, 80 GetDemoPlaybackTick, 84
// IsPaused, 106 ClientCmd_Unrestricted; GetMouseDelta, only with SDL, is 127),
// IVDebugOverlay (6 AddScreenTextOverlay, 14 ClearAllOverlays: its overloads
// swap places in pairs), IClientEntityList (3 GetClientEntity),
// IClientRenderable (1 GetRenderOrigin, 9 GetModel, 10 DrawModel), IBaseClientDLL (8 GetAllClasses, 59
// GetPlayerView). RecvProp, RecvTable and ClientClass lay out the same.

#define SLOT_ENGINE_CON_VISIBLE 11
#define SLOT_ENGINE_LOCAL_PLAYER 12
#define SLOT_ENGINE_DEMO_TICK 80
#define SLOT_ENGINE_PAUSED 84
#define SLOT_ENGINE_CMD 106
#define SLOT_OVERLAY_SCREEN_TEXT 6
#define SLOT_OVERLAY_CLEAR_ALL 14
#define SLOT_ENTITIES_GET 3
#define SLOT_RENDERABLE_ORIGIN 1
#define SLOT_RENDERABLE_MODEL 9
#define SLOT_RENDERABLE_DRAW 10
#define SLOT_CLIENT_ALL_CLASSES 8
#define SLOT_CLIENT_PLAYER_VIEW 59

#ifdef _WIN32
// IClientEngineTools : IBaseInterface (virtual ~IBaseInterface).
#define SLOT_TOOLS_SETUP_VIEW 9
// IClientUnknown : IHandleEntity (virtual ~IHandleEntity, SetRefEHandle, GetRefEHandle).
#define SLOT_UNKNOWN_RENDERABLE 5
// IVModelInfo (virtual ~IVModelInfo first; GetVCollide's two overloads swap 4 and 5).
#define SLOT_MODEL_GET 1
#define SLOT_MODEL_INDEX 2
#define SLOT_MODEL_NAME 3
#define SLOT_MODEL_STUDIO 28
// IVModelInfoClient::FindOrLoadModel, after IsUsingFBTexture (hl2sdk-css ivmodelinfo.h).
#define SLOT_MODEL_FIND_OR_LOAD 39
#else
#define SLOT_TOOLS_SETUP_VIEW 10
#define SLOT_UNKNOWN_RENDERABLE 6
#define SLOT_MODEL_GET 2
#define SLOT_MODEL_INDEX 3
#define SLOT_MODEL_NAME 4
#define SLOT_MODEL_STUDIO 29
#define SLOT_MODEL_FIND_OR_LOAD 40
#endif

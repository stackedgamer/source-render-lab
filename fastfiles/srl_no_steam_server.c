// Source Render Lab: a render's listen server starts without Steam's game-server side
// (part of srl_fastfiles.so; only when SRL_NO_STEAM_SERVER=1, which renders set).
//
// When the map loads, the engine starts Steam's game server inside the game
// process (SteamInternal_GameServer_Init in libsteam_api.so). That reads
// Steam's whole app-info cache (~/.local/share/Steam/appcache/appinfo.vdf,
// 200 MB here) and writes Steam's config.vdf before the map can finish
// loading: 0.6 s with the cache in memory, several seconds without. A
// render's server is LAN-only with -insecure: no master server, no
// authentication, no players but our own client and the bot. Declined, the
// engine carries on without Steam for its server, as it does when Steam can't
// be reached; Steam itself (the client side) is untouched.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define EXPORT __attribute__((visibility("default")))

typedef int (*gs_init_fn)(uint32_t, uint16_t, uint16_t, uint16_t, int, const char *);

// The engine calls this through its import of libsteam_api.so, and a preloaded
// definition comes first. Signature: steam_api.h (Steamworks SDK).
EXPORT int SteamInternal_GameServer_Init(uint32_t ip, uint16_t steam_port, uint16_t game_port, uint16_t query_port,
					 int server_mode, const char *version)
{
	const char *off = getenv("SRL_NO_STEAM_SERVER");
	if (off && strcmp(off, "1") == 0) {
		fprintf(stderr, "[srl_fastfiles] the listen server starts without Steam's game server\n");
		return 0;
	}
	// libsteam_api.so is loaded privately (by the engine's libraries), so the
	// real function is looked up in it directly, not with RTLD_NEXT.
	void *lib = dlopen("libsteam_api.so", RTLD_NOW | RTLD_NOLOAD);
	gs_init_fn real = lib ? (gs_init_fn)dlsym(lib, "SteamInternal_GameServer_Init") : NULL;
	return real ? real(ip, steam_port, game_port, query_port, server_mode, version) : 0;
}

// The followed player's body on a camera path (docs/camera.md): a chosen model, or a stock team model in place of one the game lacks, drawn solid, holding its weapon; included by srl_clock_camera.h.
//
// A custom player model the install lacks draws as the ERROR model: the
// engine keeps the custom path as the model's name, but its studio data is
// error.mdl's. Entities take their model through the engine's model info
// (C_BaseEntity::SetModelIndex calls IVModelInfoClient::GetModel, SLOT_MODEL_GET, on
// every network update), so wrapping GetModel hands them the followed
// player's stock team model in its place, through the client's own path
// (OnNewModel and all). Only models under models/player/ are touched.
//
// A chosen model (SRL_CLOCK_BODY_MODEL, the runner's player_model) goes the
// same way: GetModel hands out that model for the followed player's own
// model index (m_nModelIndex), so anyone wearing the same model wears it too.
//
// Some servers send players see-through (render mode 1, alpha 69): the
// entity's networked colour (m_clrRender, found through the client's
// RecvTables like the other fields here) gets alpha 255 every frame before
// drawing, after the game's own updates have written it back.

static void *g_body_models;      // the engine's IVModelInfoClient
static void *g_body_entities;    // the client's entity list
static int g_body_off_color = -1, g_body_off_mode = -1, g_body_off_team = -1, g_body_off_model = -1;
static const char *g_body_choice;  // SRL_CLOCK_BODY_MODEL (or the live viewfinder's model), or NULL
static char g_body_choice_live[128];
static int g_body_live;  // the viewfinder chose (over SRL_CLOCK_BODY_MODEL)
static int g_body_choice_index = -2; // its model index; -2 not looked up yet, -1 not loaded by the map
static const void *g_body_choice_loaded; // a chosen model the map hadn't loaded, loaded by us (or NULL)
static int g_body_stock[2] = {-1, -1};   // T's and CT's stock model indices
static signed char g_body_missing[8192]; // per model index: 0 not looked at, 1 missing, -1 fine
typedef const void *(*GetModelFn)(void *, int);
static GetModelFn real_get_model;

// The offset of field `name` in a client RecvTable, its base tables included.
static int body_field(const char *table, const char *name)
{
	// RecvTable: props, count; RecvProp (96 bytes): name at 0, data table at 64, offset at 72.
	const char *props = *(const char *const *)table;
	int n = *(const int *)(table + 8);
	for (int i = 0; i < n; i++)
	{
		const char *p = props + 96 * i;
		const char *pname = *(const char *const *)p;
		const char *sub = *(const char *const *)(p + 64);
		int off = *(const int *)(p + 72);
		if (pname && strcmp(pname, name) == 0)
			return off;
		if (sub && pname && strcmp(pname, "baseclass") == 0)
		{
			int o = body_field(sub, name);
			if (o >= 0)
				return off + o;
		}
	}
	return -1;
}

// A field of the followed player (g_cam_entity: the live viewfinder changes it), or -1.
static int body_int(int off)
{
	typedef void *(*GetEntFn)(void *, int);
	void *ent = g_cam_entity > 0 ? (*(GetEntFn **)g_body_entities)[SLOT_ENTITIES_GET](g_body_entities, g_cam_entity) : NULL;
	return ent && off >= 0 ? *(const int *)((const char *)ent + off) : -1;
}

// The followed player's team: 2 T, 3 CT, else 0 or -1.
static int body_team(void)
{
	return body_int(g_body_off_team);
}

static const void *hook_get_model(void *self, int index)
{
	const void *m = real_get_model(self, index);
	if (!m || index < 0 || index >= (int)sizeof g_body_missing)
		return m;
	// m_nModelIndex is 16 bits in CS:S (the next two bytes are something else).
	if (g_body_choice && index == (body_int(g_body_off_model) & 0xFFFF))
	{
		// Looked up here: the models are precached once the map is loaded.
		if (g_body_choice_index == -2)
		{
			typedef int (*IndexFn)(void *, const char *);
			g_body_choice_index = (*(IndexFn **)self)[SLOT_MODEL_INDEX](self, g_body_choice);
			g_body_choice_loaded = NULL;
			if (g_body_choice_index < 0)
			{
				// A custom model the map and demo never loaded: the client loads it
				// itself (as for its own client-side models). A file the game can't
				// find comes back as error.mdl: then as recorded.
				typedef const void *(*LoadFn)(void *, const char *);
				typedef const char *(*StudioFn)(void *, const void *);
				const void *l = (*(LoadFn **)self)[SLOT_MODEL_FIND_OR_LOAD](self, g_body_choice);
				const char *hdr = l ? (*(StudioFn **)self)[SLOT_MODEL_STUDIO](self, l) : NULL;
				const char *hname = hdr ? hdr + 12 : "";
				size_t len = strnlen(hname, 64);
				g_body_choice_loaded = hdr && !(len >= 9 && strcmp(hname + len - 9, "error.mdl") == 0) ? l : NULL;
			}
			fprintf(stderr, "[srl_clock] body: the followed player wears %s%s\n", g_body_choice,
				g_body_choice_index >= 0 ? "" : g_body_choice_loaded ? " (loaded for the camera)" : ": the game can't find it, so as recorded");
		}
		const void *c = g_body_choice_index >= 0 ? real_get_model(self, g_body_choice_index) : g_body_choice_loaded;
		if (c)
			return c;
	}
	if (!g_body_missing[index])
	{
		typedef const char *(*NameFn)(void *, const void *);
		typedef const char *(*StudioFn)(void *, const void *);
		const char *name = (*(NameFn **)self)[SLOT_MODEL_NAME](self, m);
		int missing = 0;
		if (name && strncmp(name, "models/player/", 14) == 0)
		{
			// studiohdr_t: id, version, checksum, then its name.
			const char *hdr = (*(StudioFn **)self)[SLOT_MODEL_STUDIO](self, m);
			const char *hname = hdr ? hdr + 12 : "";
			size_t len = strnlen(hname, 64);
			missing = len >= 9 && strcmp(hname + len - 9, "error.mdl") == 0;
			if (missing)
				fprintf(stderr, "[srl_clock] body: %s is missing (drawn as %s): the followed player's stock model instead\n", name,
					hname);
		}
		g_body_missing[index] = missing ? 1 : -1;
	}
	if (g_body_missing[index] < 0)
		return m;
	int team = body_team();
	if (team != 2 && team != 3)
		return m;
	// Looked up here: the models are precached once the map is loaded.
	static const char *const names[2] = {"models/player/t_phoenix.mdl", "models/player/ct_urban.mdl"};
	int *stock_index = &g_body_stock[team - 2];
	if (*stock_index < 0)
	{
		typedef int (*IndexFn)(void *, const char *);
		*stock_index = (*(IndexFn **)self)[SLOT_MODEL_INDEX](self, names[team - 2]);
	}
	int stock = *stock_index;
	const void *s = stock >= 0 ? real_get_model(self, stock) : NULL;
	return s ? s : m;
}

// The live viewfinder's Player model changed: worn from the next model
// lookup ("" as recorded). The game asks again on each update of the player,
// and the paused replay's bot gets one on every seek.
static void body_choose(const char *path)
{
	size_t n = strlen(path);
	if (n >= sizeof g_body_choice_live)
		return;
	memcpy(g_body_choice_live, path, n + 1);
	g_body_live = 1;
	g_body_choice = n ? g_body_choice_live : NULL;
	g_body_choice_index = -2;
	fprintf(stderr, "[srl_clock] body: the chosen model is now %s\n", g_body_choice ? g_body_choice : "as recorded");
}

// Once the client and engine are loaded: the fields, the stock models, the hook.
static void body_init(void *entities)
{
	g_body_entities = entities;
	const char *choice = getenv("SRL_CLOCK_BODY_MODEL");
	if (!g_body_live)
		g_body_choice = choice && *choice ? choice : NULL;
	CreateInterfaceFn client = client_factory();
	void *dll = client ? client("VClient017", NULL) : NULL;
	typedef const char *(*ClassesFn)(void *);
	// ClientClass: network name at 16, RecvTable at 24, next at 32.
	for (const char *c = dll ? (*(ClassesFn **)dll)[SLOT_CLIENT_ALL_CLASSES](dll) : NULL; c; c = *(const char *const *)(c + 32))
	{
		const char *cname = *(const char *const *)(c + 16), *table = *(const char *const *)(c + 24);
		// Any class sent from CBaseEntity has them (players do).
		if (cname && table && g_body_off_team < 0)
		{
			g_body_off_color = body_field(table, "m_clrRender");
			g_body_off_mode = body_field(table, "m_nRenderMode");
			g_body_off_team = body_field(table, "m_iTeamNum");
			g_body_off_model = body_field(table, "m_nModelIndex");
		}
	}
	fprintf(stderr, "[srl_clock] body: colour at %d, render mode at %d, team at %d, model at %d; chosen model %s\n",
		g_body_off_color, g_body_off_mode, g_body_off_team, g_body_off_model, g_body_choice ? g_body_choice : "none");
	g_body_models = cam_engine_interface("VModelInfoClient006");
	if (!g_body_models)
		return;
	if (g_body_off_team >= 0)
		real_get_model = (GetModelFn)patch(g_body_models, SLOT_MODEL_GET, (void *)hook_get_model);
	fprintf(stderr, "[srl_clock] body: missing player models %s\n", real_get_model ? "get a stock team model" : "left alone");
}

static int g_body_mode = -1;  // the server's render mode while faded

// Every frame before drawing: the followed player drawn solid, or faded
// (render mode 1, kRenderTransColor, with that alpha) near their eye.
static void body_frame(void *ent)
{
	if (!ent || g_body_off_color < 0 || g_body_off_mode < 0)
		return;
	unsigned char *alpha = (unsigned char *)ent + g_body_off_color + 3;
	unsigned char *mode = (unsigned char *)ent + g_body_off_mode;
	if (g_body_fade < 255)
	{
		if (g_body_mode < 0)
			g_body_mode = *mode;
		*mode = 1;
		*alpha = (unsigned char)g_body_fade;
		return;
	}
	if (g_body_mode >= 0)
	{
		*mode = (unsigned char)g_body_mode;
		g_body_mode = -1;
	}
	if (*mode != 0 && *alpha != 255)
		*alpha = 255;
}

// The weapon in the followed player's hand. The client never draws a player's
// weapon while the local player watches them in their eyes
// (C_BaseCombatWeapon::DrawModel checks OBS_MODE_IN_EYE and the observer
// target): a replay is watched that way, so on a camera key the body held
// nothing. The active weapon's IClientRenderable::DrawModel (one wrap per
// weapon class) shows the local player as chasing (OBS_MODE_CHASE) for that
// call alone, while the body is drawn; the view, worked out before, is
// untouched. At the eye the body is hidden and the weapon too, as the game does.
#define WEAPON_CLASSES 32
typedef int (*DrawModelFn)(void *, int);
static void **g_weapon_vt[WEAPON_CLASSES];
static DrawModelFn g_weapon_real[WEAPON_CLASSES];
static int g_weapon_n;
static int g_weapon_off_mode = -1, g_weapon_off_active = -1;
static void *g_weapon_engine, *g_weapon_entities, *g_weapon_models;
static unsigned int g_weapon_last = 0xFFFFFFFFu;  // the weapon last logged
static int *g_weapon_mode;  // the local player's observer mode while the body is drawn, else NULL

static int hook_weapon_draw(void *self, int flags)
{
	void **vt = *(void ***)self;
	DrawModelFn real = NULL;
	for (int i = 0; i < g_weapon_n && !real; i++)
		if (g_weapon_vt[i] == vt)
			real = g_weapon_real[i];
	if (!real)
		return 0;
	int *mode = g_weapon_mode;
	if (!mode || *mode != 4)
		return real(self, flags);
	*mode = 5;
	int r = real(self, flags);
	*mode = 4;
	return r;
}

// Once the client is loaded: the local player's observer mode and a player's
// active weapon, from the player class's tables.
static void weapon_init(void *entities)
{
	g_weapon_entities = entities;
	g_weapon_engine = cam_engine_interface("VEngineClient014");
	g_weapon_models = cam_engine_interface("VModelInfoClient006");
	CreateInterfaceFn client = client_factory();
	void *dll = client ? client("VClient017", NULL) : NULL;
	typedef const char *(*ClassesFn)(void *);
	for (const char *c = dll ? (*(ClassesFn **)dll)[SLOT_CLIENT_ALL_CLASSES](dll) : NULL; c && g_weapon_off_mode < 0;
		c = *(const char *const *)(c + 32))
	{
		const char *table = *(const char *const *)(c + 24);
		int mode = table ? body_field(table, "m_iObserverMode") : -1, active = table ? body_field(table, "m_hActiveWeapon") : -1;
		if (mode >= 0 && active >= 0)
		{
			g_weapon_off_mode = mode;
			g_weapon_off_active = active;
		}
	}
	fprintf(stderr, "[srl_clock] weapon: observer mode at %d, active weapon at %d%s\n", g_weapon_off_mode, g_weapon_off_active,
		g_weapon_engine ? "" : " (no engine: the weapon stays hidden on the body)");
}

// Every frame before drawing: the followed player's weapon wrapped, and the
// local player's observer mode handed to the wrap while the body is drawn.
static void weapon_frame(int body_drawn)
{
	g_weapon_mode = NULL;
	if (!g_weapon_engine || g_weapon_off_mode < 0 || !g_cam_entity)
		return;
	typedef void *(*GetEntFn)(void *, int);
	typedef int (*LocalFn)(void *);
	GetEntFn get = (*(GetEntFn **)g_weapon_entities)[SLOT_ENTITIES_GET];
	void *player = get(g_weapon_entities, g_cam_entity);
	unsigned int handle = player ? *(const unsigned int *)((const char *)player + g_weapon_off_active) : 0xFFFFFFFFu;
	void *weapon = handle != 0xFFFFFFFFu ? get(g_weapon_entities, (int)(handle & 0xFFF)) : NULL;
	void *rend = weapon ? (*(void *(***)(void *))weapon)[SLOT_UNKNOWN_RENDERABLE](weapon) : NULL;
	if (handle != g_weapon_last)
	{
		// Which weapon, by its model (an empty hand or a model the game lacks shows here).
		typedef const void *(*ModelFn)(void *);
		typedef const char *(*NameFn)(void *, const void *);
		const void *m = rend ? (*(ModelFn **)rend)[SLOT_RENDERABLE_MODEL](rend) : NULL;
		const char *name = m && g_weapon_models ? (*(NameFn **)g_weapon_models)[SLOT_MODEL_NAME](g_weapon_models, m) : NULL;
		fprintf(stderr, "[srl_clock] weapon: the followed player holds %s\n", name ? name : handle == 0xFFFFFFFFu ? "nothing" : "a weapon without a model");
		g_weapon_last = handle;
	}
	if (!rend)
		return;
	void **vt = *(void ***)rend;
	int known = 0;
	for (int i = 0; i < g_weapon_n; i++)
		known |= g_weapon_vt[i] == vt;
	if (!known && g_weapon_n < WEAPON_CLASSES)
	{
		void *real = patch(rend, SLOT_RENDERABLE_DRAW, (void *)hook_weapon_draw);
		if (real)
		{
			g_weapon_vt[g_weapon_n] = vt;
			g_weapon_real[g_weapon_n++] = (DrawModelFn)real;
			fprintf(stderr, "[srl_clock] weapon: the followed player's weapon (entity %u) is drawn on the body\n", handle & 0xFFF);
		}
	}
	int local = ((LocalFn)(*(void ***)g_weapon_engine)[SLOT_ENGINE_LOCAL_PLAYER])(g_weapon_engine);
	void *me = body_drawn && local > 0 ? get(g_weapon_entities, local) : NULL;
	g_weapon_mode = me ? (int *)((char *)me + g_weapon_off_mode) : NULL;
}

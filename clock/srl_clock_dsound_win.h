// Source Render Lab: the clock as Strata's DirectSound buffer on Windows (included by srl_clock_win.h; the wav: srl_clock_audio.h).
//
// Momentum on Windows plays through XAudio2, whose own thread takes the sound
// in real time; started with -directsound (the runner does) it plays through a
// looping DirectSound buffer instead, and its mixer writes ahead of the buffer's
// play cursor, which it reads with GetCurrentPosition. So the clock stands in
// for that cursor: once the clock runs, the cursor the game sees moves only by
// the engine time each frame covers, and audio_pull() takes the samples it
// passes straight from the buffer's memory. The real buffer plays muted
// throughout. The game makes two such buffers at start and plays the second:
// each new one is taken over in place of the last. Nothing is started or written outside the game's own objects:
// the hooks are its DirectSoundCreate8 import and the objects' vtables.

typedef long(WINAPI *DsCreate8Fn)(const void *guid, void **ds, void *outer);
typedef long (*DsCreateBufferFn)(void *ds, const void *desc, void **buf, void *outer);
typedef long (*DsPositionFn)(void *buf, DWORD *play, DWORD *write);
typedef long (*DsVolumeFn)(void *buf, LONG volume);
typedef long (*DsLockFn)(void *buf, DWORD at, DWORD bytes, void **p1, DWORD *n1, void **p2, DWORD *n2, DWORD flags);
typedef long (*DsUnlockFn)(void *buf, void *p1, DWORD n1, void *p2, DWORD n2);

// IDirectSound8::CreateSoundBuffer; IDirectSoundBuffer's GetCurrentPosition,
// Lock, SetVolume, Unlock.
#define DS_SLOT_CREATE_BUFFER 3
#define DSB_SLOT_POSITION 4
#define DSB_SLOT_LOCK 11
#define DSB_SLOT_VOLUME 15
#define DSB_SLOT_UNLOCK 19
#define DSBCAPS_PRIMARY 0x1
#define DSBLOCK_WHOLE 0x2
#define DSB_VOLUME_MIN (-10000)

static DsCreate8Fn real_ds_create8;
static DsCreateBufferFn real_ds_create_buffer;
static DsPositionFn real_dsb_position, real_dsb8_position;
static DsVolumeFn real_dsb_volume, real_dsb8_volume;

static void *g_ds_buf, *g_ds_buf8;  // the game's buffer, and as IDirectSoundBuffer8
static uint8_t *g_ds_mem;            // its samples
static DWORD g_ds_size;              // bytes
static DWORD g_ds_lead;              // write cursor past play cursor, as last seen
static atomic_uint g_ds_play;        // the cursor the game sees once the clock runs
static atomic_int g_ds_virtual;
static atomic_ullong g_ds_reads;     // the game's cursor reads in game time

static const Guid IID_DSBUFFER8 = {0x6825a449, 0x7524, 0x4d82, {0x92, 0x0f, 0x50, 0xe3, 0x6a, 0xb3, 0xab, 0x36}};

static long position(DsPositionFn real_fn, void *buf, DWORD *play, DWORD *write)
{
	long r = real_fn(buf, play, write);
	if ((buf != g_ds_buf && buf != g_ds_buf8) || r < 0)
		return r;
	if (!atomic_load(&g_ds_virtual))
	{
		if (play && write)
			g_ds_lead = (*write + g_ds_size - *play) % g_ds_size;
		return r;
	}
	DWORD p = atomic_load(&g_ds_play);
	if (play)
		*play = p;
	if (write)
		*write = (p + g_ds_lead) % g_ds_size;
	atomic_fetch_add(&g_ds_reads, 1);
	return r;
}

static long hook_dsb_position(void *buf, DWORD *play, DWORD *write)
{
	return position(real_dsb_position, buf, play, write);
}

static long hook_dsb8_position(void *buf, DWORD *play, DWORD *write)
{
	return position(real_dsb8_position, buf, play, write);
}

// The real buffer stays muted, whatever the game sets.
static long hook_dsb_volume(void *buf, LONG v)
{
	return real_dsb_volume(buf, buf == g_ds_buf || buf == g_ds_buf8 ? DSB_VOLUME_MIN : v);
}

static long hook_dsb8_volume(void *buf, LONG v)
{
	return real_dsb8_volume(buf, buf == g_ds_buf || buf == g_ds_buf8 ? DSB_VOLUME_MIN : v);
}

// The buffer's format: 16-bit or float samples, from its WAVEFORMATEX(TENSIBLE).
static int ds_format(const uint8_t *wfx)
{
	uint16_t tag, channels, bits;
	uint32_t rate, sub = 0;
	memcpy(&tag, wfx, 2);
	memcpy(&channels, wfx + 2, 2);
	memcpy(&rate, wfx + 4, 4);
	memcpy(&bits, wfx + 14, 2);
	if (tag == 0xFFFE)
		memcpy(&sub, wfx + 24, 4);  // the SubFormat GUID's first field: 1 PCM, 3 float
	int pcm16 = (tag == 1 || sub == 1) && bits == 16, f32 = (tag == 3 || sub == 3) && bits == 32;
	fprintf(stderr, "[srl_clock] sound: the game's DirectSound buffer: %u Hz, %u channels, %u bits (tag 0x%x), %lu bytes\n",
		rate, channels, bits, tag, (unsigned long)g_ds_size);
	if (!pcm16 && !f32)
		return 0;
	g_audio_rate = (int)rate;
	g_audio_float = f32;
	g_audio_frame_bytes = channels * (f32 ? 4 : 2);
	return 1;
}

static long hook_ds_create_buffer(void *ds, const void *desc, void **out, void *outer)
{
	long r = real_ds_create_buffer(ds, desc, out, outer);
	if (r < 0 || !out || !*out || !desc)
		return r;
	DWORD flags, bytes;
	const uint8_t *wfx;
	memcpy(&flags, (const uint8_t *)desc + 4, 4);
	memcpy(&bytes, (const uint8_t *)desc + 8, 4);
	memcpy(&wfx, (const uint8_t *)desc + 16, sizeof wfx);
	if ((flags & DSBCAPS_PRIMARY) || !wfx || !bytes)
		return r;
	void *buf = *out;
	g_ds_size = bytes;
	if (!ds_format(wfx))
	{
		fprintf(stderr, "[srl_clock] sound: not a format the wav takes; no sound recorded\n");
		return r;
	}
	// Its memory: a software buffer's stays put.
	void *p1 = NULL, *p2 = NULL;
	DWORD n1 = 0, n2 = 0;
	DsLockFn lock = (DsLockFn)(*(void ***)buf)[DSB_SLOT_LOCK];
	DsUnlockFn unlock = (DsUnlockFn)(*(void ***)buf)[DSB_SLOT_UNLOCK];
	if (lock(buf, 0, 0, &p1, &n1, &p2, &n2, DSBLOCK_WHOLE) < 0 || !p1 || n1 != bytes)
	{
		fprintf(stderr, "[srl_clock] sound: can't reach the buffer's samples; no sound recorded\n");
		return r;
	}
	unlock(buf, p1, n1, p2, n2);
	g_ds_mem = p1;
	g_ds_buf = buf;
	g_ds_buf8 = NULL;
	atomic_store(&g_ds_virtual, 0);
	void *p;
	DsPositionFn old_pos = patch(buf, DSB_SLOT_POSITION, (void *)hook_dsb_position);
	DsVolumeFn old_vol = patch(buf, DSB_SLOT_VOLUME, (void *)hook_dsb_volume);
	real_dsb_position = old_pos ? old_pos : real_dsb_position;
	real_dsb_volume = old_vol ? old_vol : real_dsb_volume;
	// IDirectSoundBuffer8 may be another object with its own table.
	long (*qi)(void *, const Guid *, void **) = (long (*)(void *, const Guid *, void **))(*(void ***)buf)[0];
	if (qi(buf, &IID_DSBUFFER8, &p) >= 0 && p)
	{
		g_ds_buf8 = p;
		if (*(void ***)p != *(void ***)buf)
		{
			DsPositionFn p8 = patch(p, DSB_SLOT_POSITION, (void *)hook_dsb8_position);
			DsVolumeFn v8 = patch(p, DSB_SLOT_VOLUME, (void *)hook_dsb8_volume);
			real_dsb8_position = p8 ? p8 : real_dsb8_position;
			real_dsb8_volume = v8 ? v8 : real_dsb8_volume;
		}
		((ReleaseFn)(*(void ***)p)[2])(p);
	}
	if (!real_dsb_position || !real_dsb_volume)
	{
		fprintf(stderr, "[srl_clock] sound: can't hook the buffer; no sound recorded\n");
		g_ds_buf = g_ds_buf8 = NULL;
		return r;
	}
	real_dsb_volume(buf, DSB_VOLUME_MIN);
	atomic_store(&g_audio_device, 1);
	fprintf(stderr, "[srl_clock] sound: the game's DirectSound buffer %p taken over%s\n", buf,
		g_ds_buf8 && *(void ***)g_ds_buf8 != *(void ***)buf ? " (and its IDirectSoundBuffer8)" : "");
	return r;
}

static long WINAPI hook_ds_create8(const void *guid, void **ds, void *outer)
{
	long r = real_ds_create8(guid, ds, outer);
	if (r >= 0 && ds && *ds && !real_ds_create_buffer)
	{
		real_ds_create_buffer = patch(*ds, DS_SLOT_CREATE_BUFFER, (void *)hook_ds_create_buffer);
		fprintf(stderr, "[srl_clock] sound: the game made its DirectSound device%s\n",
			real_ds_create_buffer ? "" : "; can't hook it, no sound recorded");
	}
	return r;
}

// The next n samples: the buffer's, from the cursor, which moves past them.
static void audio_pull(uint8_t *buf, size_t n)
{
	size_t bytes = n * (size_t)g_audio_frame_bytes, done = 0;
	if (!atomic_load(&g_ds_virtual))
	{
		// From where the real device is now on, in game time.
		DWORD p = 0, w = 0;
		real_dsb_position(g_ds_buf, &p, &w);
		atomic_store(&g_ds_play, p - p % (DWORD)g_audio_frame_bytes);
		atomic_store(&g_ds_virtual, 1);
	}
	DWORD p = atomic_load(&g_ds_play);
	while (done < bytes)
	{
		size_t c = bytes - done < g_ds_size - p ? bytes - done : g_ds_size - p;
		memcpy(buf + done, g_ds_mem + p, c);
		done += c;
		p = (DWORD)((p + c) % g_ds_size);
	}
	atomic_store(&g_ds_play, p);
}

// From hook_strata(): the game's DirectSoundCreate8 import, when there's a wav to write.
static void hook_dsound(void)
{
	if (!g_audio_out)
		return;
	HMODULE ds = GetModuleHandleA("dsound.dll");
	void *create = ds ? (void *)GetProcAddress(ds, "DirectSoundCreate8") : NULL;
	if (!create)
	{
		fprintf(stderr, "[srl_clock] sound: dsound.dll isn't loaded (no -directsound?); no sound recorded\n");
		return;
	}
	real_ds_create8 = (DsCreate8Fn)create;
	HMODULE mods[1024];
	DWORD bytes = 0;
	int n = 0;
	if (EnumProcessModules(GetCurrentProcess(), mods, sizeof mods, &bytes))
		for (DWORD j = 0; j < bytes / sizeof(HMODULE); j++)
			if (mods[j] != ds)
				n += patch_imports(mods[j], create, (void *)hook_ds_create8);
	fprintf(stderr, "[srl_clock] sound: DirectSoundCreate8: %d import entries\n", n);
}

// Source Render Lab: the clock as Strata's SDL sound device on Linux (included by srl_clock.c; the wav: srl_clock_audio.h).
//
// The game opens its SDL device as usual, but the real one only plays
// silence; after each frame audio_frame() asks the game's own callback for the
// engine time that frame covered. Before the clock runs (loading) the callback
// is still fed in real time, its sound thrown away, so the game's sound system
// sees a working device.

typedef struct
{
	int freq;
	uint16_t format;
	uint8_t channels;
	uint8_t silence;
	uint16_t samples;
	uint16_t padding;
	uint32_t size;
	void (*callback)(void *userdata, uint8_t *stream, int len);
	void *userdata;
} SdlAudioSpec;

#define SDL_AUDIO_S16LSB 0x8010
#define SDL_AUDIO_F32LSB 0x8120

static void (*g_game_audio_cb)(void *, uint8_t *, int);
static void *g_game_audio_data;

// The real device's callback: silence; before the clock runs, the game's own
// callback is fed in real time as well.
static void audio_silence(void *userdata, uint8_t *stream, int len)
{
	(void)userdata;
	if (!atomic_load(&g_virtual) && g_game_audio_cb)
		g_game_audio_cb(g_game_audio_data, stream, len);
	memset(stream, 0, (size_t)len);  // silence in both formats
}

__attribute__((visibility("default"))) uint32_t SDL_OpenAudioDevice(const char *device, int iscapture,
	const SdlAudioSpec *desired, SdlAudioSpec *obtained, int allowed_changes)
{
	static uint32_t (*real_open_audio)(const char *, int, const SdlAudioSpec *, SdlAudioSpec *, int);
	if (!real_open_audio)
		real_open_audio = (uint32_t (*)(const char *, int, const SdlAudioSpec *, SdlAudioSpec *, int))sdl_real(
			"SDL_OpenAudioDevice");
	if (!real_open_audio)
		return 0;
	init_settings();
	if (iscapture || !g_audio_out || !desired || !desired->callback || atomic_load(&g_audio_device))
		return real_open_audio(device, iscapture, desired, obtained, allowed_changes);
	// The format the wav gets: exactly what the game asked for, no changes.
	SdlAudioSpec want = *desired;
	want.callback = audio_silence;
	want.userdata = NULL;
	SdlAudioSpec got;
	memset(&got, 0, sizeof got);
	uint32_t id = real_open_audio(device, 0, &want, &got, 0);
	if (!id)
		return 0;
	if (obtained)
	{
		*obtained = got;
		obtained->callback = desired->callback;
		obtained->userdata = desired->userdata;
	}
	if (got.format != SDL_AUDIO_S16LSB && got.format != SDL_AUDIO_F32LSB)
	{
		fprintf(stderr, "[srl_clock] sound: the game's format 0x%x isn't one the wav takes; no sound recorded\n", got.format);
		return id;
	}
	g_game_audio_data = desired->userdata;
	g_game_audio_cb = desired->callback;
	g_audio_rate = got.freq;
	g_audio_float = got.format == SDL_AUDIO_F32LSB;
	g_audio_frame_bytes = got.channels * (g_audio_float ? 4 : 2);
	atomic_store(&g_audio_device, 1);
	fprintf(stderr, "[srl_clock] sound: the game's device taken over: %d Hz, %d channels, %s, %d-sample buffer\n", got.freq,
		got.channels, g_audio_float ? "float" : "16 bit", desired->samples);
	return id;
}

// The next n samples, from the game's callback.
static void audio_pull(uint8_t *buf, size_t n)
{
	memset(buf, 0, n * (size_t)g_audio_frame_bytes);
	g_game_audio_cb(g_game_audio_data, buf, (int)(n * (size_t)g_audio_frame_bytes));
}

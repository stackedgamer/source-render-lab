// Source Render Lab: the game's sound in game time, taken from its SDL sound device (Linux, included by srl_clock.c).
//
// Strata Source (Momentum Mod) has no sound recording that keeps to its own
// frame time: startmovie mixes a fixed 1/60 s per frame, or half of
// host_framerate when that is set, whatever the frame covers. So the clock
// stands in for the sound device instead (SRL_CLOCK_AUDIO_OUT, the wav to
// write): the game opens its SDL device as usual, but the real one only plays
// silence, and after each frame the clock asks the game's own callback for
// the engine time that frame covered (its steps). The game plays its sounds
// slowed by host_timescale (SRL_CLOCK_AUDIO_SCALE), so in engine time each
// lasts as long as it should in game time: the wav says the device's rate
// divided by the scale (176.4 kHz at 0.25), which puts it in game time at the
// right pitch, to be resampled for the video. The game mixes a fixed time
// ahead of what has been taken (its sound buffer: SRL_CLOCK_AUDIO_SKIP, engine
// seconds), so a sound comes out that much after its frame: the wav starts
// that much later. Before the clock runs
// (loading) the game's callback is still fed in real time, its sound thrown
// away, so the game's sound system sees a working device. From the recorded
// frame on the sound goes to the wav, which is valid after every write (the
// game is killed, not closed); after the video's length it is thrown away.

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
static int g_audio_rate, g_audio_frame_bytes, g_audio_float;
static double g_wav_rate;  // the device's rate over the timescale: game time
static atomic_int g_audio_device;  // the game's output device is ours
static int g_audio_fd = -1;
static double g_audio_due;          // samples the game time so far covers
static uint64_t g_audio_pulled;     // samples taken from the game
static uint64_t g_audio_written;    // samples in the wav
static uint64_t g_audio_wanted;     // samples the video's length covers
static uint64_t g_audio_skipped;    // of the first recorded ones, left out
// Said once the wav has the video's length: the runner closes the game then.
#define AUDIO_DONE "[srl_clock] sound: the wav is complete"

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

static void put_u32(uint8_t *p, uint32_t v)
{
	p[0] = (uint8_t)v, p[1] = (uint8_t)(v >> 8), p[2] = (uint8_t)(v >> 16), p[3] = (uint8_t)(v >> 24);
}

// The header with the sizes of what has been written.
static void audio_header(void)
{
	uint8_t h[44];
	int channels = g_audio_frame_bytes / (g_audio_float ? 4 : 2), bits = g_audio_float ? 32 : 16;
	uint32_t data = (uint32_t)(g_audio_written * (uint64_t)g_audio_frame_bytes);
	memcpy(h, "RIFF", 4);
	put_u32(h + 4, 36 + data);
	memcpy(h + 8, "WAVEfmt ", 8);
	put_u32(h + 16, 16);
	h[20] = g_audio_float ? 3 : 1, h[21] = 0;
	h[22] = (uint8_t)channels, h[23] = 0;
	put_u32(h + 24, (uint32_t)llround(g_wav_rate));
	put_u32(h + 28, (uint32_t)llround(g_wav_rate * g_audio_frame_bytes));
	h[32] = (uint8_t)g_audio_frame_bytes, h[33] = 0;
	h[34] = (uint8_t)bits, h[35] = 0;
	memcpy(h + 36, "data", 4);
	put_u32(h + 40, data);
	if (pwrite(g_audio_fd, h, sizeof h, 0) != (ssize_t)sizeof h)
		fprintf(stderr, "[srl_clock] sound: writing the wav header failed\n");
}

// After every frame once the clock runs: the game time the frame covered, from
// the game's callback; recording: from the first recorded frame (from >= 0).
static void audio_frame(uint64_t steps, int recording)
{
	if (!atomic_load(&g_audio_device))
		return;
	g_audio_due += (double)steps * g_step * (double)g_audio_rate;
	uint64_t due = (uint64_t)g_audio_due;
	if (due <= g_audio_pulled)
		return;
	size_t n = (size_t)(due - g_audio_pulled);
	static uint8_t *buf;
	static size_t cap;
	if (n * (size_t)g_audio_frame_bytes > cap)
	{
		cap = n * (size_t)g_audio_frame_bytes * 2;
		buf = realloc(buf, cap);
	}
	memset(buf, 0, n * (size_t)g_audio_frame_bytes);
	g_game_audio_cb(g_game_audio_data, buf, (int)(n * (size_t)g_audio_frame_bytes));
	g_audio_pulled = due;
	if (!recording)
		return;
	if (g_audio_fd < 0)
	{
		g_audio_fd = open(g_audio_out, O_WRONLY | O_CREAT | O_TRUNC, 0644);
		if (g_audio_fd < 0)
		{
			fprintf(stderr, "[srl_clock] sound: can't write %s\n", g_audio_out);
			atomic_store(&g_audio_device, 0);
			return;
		}
		g_wav_rate = g_audio_rate / g_audio_scale;
		g_audio_wanted = g_frames_wanted && g_fps > 0 ? (uint64_t)llround((double)g_frames_wanted / g_fps * g_wav_rate) : UINT64_MAX;
		audio_header();
	}
	// The game mixes this far ahead of what has been taken: a sound started on
	// a frame comes out this much later, so the wav leaves it out.
	size_t skip = 0;
	uint64_t skip_total = (uint64_t)llround(g_audio_skip * g_audio_rate);
	if (g_audio_skipped < skip_total)
	{
		skip = (size_t)(skip_total - g_audio_skipped);
		if (skip > n)
			skip = n;
		g_audio_skipped += skip;
	}
	if (g_audio_written >= g_audio_wanted || skip == n)
		return;
	size_t keep = n - skip;
	if (g_audio_written + keep > g_audio_wanted)
		keep = (size_t)(g_audio_wanted - g_audio_written);
	if (pwrite(g_audio_fd, buf + skip * (size_t)g_audio_frame_bytes, keep * (size_t)g_audio_frame_bytes,
		    44 + (off_t)(g_audio_written * (uint64_t)g_audio_frame_bytes)) < 0)
		fprintf(stderr, "[srl_clock] sound: writing the wav failed\n");
	g_audio_written += keep;
	audio_header();
	if (g_audio_written >= g_audio_wanted)
		fprintf(stderr, "%s\n", AUDIO_DONE);
}

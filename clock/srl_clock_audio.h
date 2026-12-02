// Source Render Lab: the game's sound in game time, from its own sound device into a wav (included by srl_clock.c).
//
// Strata Source (Momentum Mod) has no sound recording that keeps to its own
// frame time: startmovie mixes a fixed 1/60 s per frame, or half of
// host_framerate when that is set, whatever the frame covers. So the clock
// stands in for the sound device instead (SRL_CLOCK_AUDIO_OUT, the wav to
// write): on Linux its SDL device (srl_clock_audio_sdl.h), on Windows its
// DirectSound buffer (srl_clock_dsound_win.h). The real device only plays
// silence, and after each frame the clock takes the engine time that frame
// covered (its steps) from the game: audio_pull(). The game plays its sounds
// slowed by host_timescale (SRL_CLOCK_AUDIO_SCALE), so in engine time each
// lasts as long as it should in game time: the wav says the device's rate
// divided by the scale (176.4 kHz at 0.25), which puts it in game time at the
// right pitch, to be resampled for the video. The game mixes a fixed time
// ahead of what has been taken (its sound buffer: SRL_CLOCK_AUDIO_SKIP, engine
// seconds), so a sound comes out that much after its frame: the wav starts
// that much later. From the recorded frame on the sound goes to the wav, which
// is valid after every write (the game is killed, not closed); after the
// video's length it is thrown away.

static int g_audio_rate, g_audio_frame_bytes, g_audio_float;
static double g_wav_rate;  // the device's rate over the timescale: game time
static atomic_int g_audio_device;  // the game's output device is ours
static double g_audio_due;          // samples the game time so far covers
static uint64_t g_audio_pulled;     // samples taken from the game
static uint64_t g_audio_written;    // samples in the wav
static uint64_t g_audio_wanted;     // samples the video's length covers
static uint64_t g_audio_skipped;    // of the first recorded ones, left out
// Said once the wav has the video's length: the runner closes the game then.
#define AUDIO_DONE "[srl_clock] sound: the wav is complete"

// The device's next n samples (the device's header).
static void audio_pull(uint8_t *buf, size_t n);

#ifdef _WIN32
static HANDLE g_audio_file = INVALID_HANDLE_VALUE;

static int wav_create(void)
{
	wchar_t path[MAX_PATH * 2];
	if (!MultiByteToWideChar(CP_UTF8, 0, g_audio_out, -1, path, MAX_PATH * 2))
		return 0;
	g_audio_file = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
	return g_audio_file != INVALID_HANDLE_VALUE;
}

static int wav_write(const void *data, size_t len, uint64_t at)
{
	OVERLAPPED o = {0};
	o.Offset = (DWORD)at;
	o.OffsetHigh = (DWORD)(at >> 32);
	DWORD done = 0;
	return WriteFile(g_audio_file, data, (DWORD)len, &done, &o) && done == len;
}
#else
static int g_audio_fd = -1;

static int wav_create(void)
{
	g_audio_fd = open(g_audio_out, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	return g_audio_fd >= 0;
}

static int wav_write(const void *data, size_t len, uint64_t at)
{
	return pwrite(g_audio_fd, data, len, (off_t)at) == (ssize_t)len;
}
#endif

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
	if (!wav_write(h, sizeof h, 0))
		fprintf(stderr, "[srl_clock] sound: writing the wav header failed\n");
}

// After every frame once the clock runs: the game time the frame covered, from
// the game's device; recording: from the first recorded frame (from >= 0).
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
	audio_pull(buf, n);
	g_audio_pulled = due;
	if (!recording)
		return;
	if (!g_wav_rate)
	{
		if (!wav_create())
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
	if (!wav_write(buf + skip * (size_t)g_audio_frame_bytes, keep * (size_t)g_audio_frame_bytes,
		    44 + g_audio_written * (uint64_t)g_audio_frame_bytes))
		fprintf(stderr, "[srl_clock] sound: writing the wav failed\n");
	g_audio_written += keep;
	audio_header();
	if (g_audio_written >= g_audio_wanted)
		fprintf(stderr, "%s\n", AUDIO_DONE);
}

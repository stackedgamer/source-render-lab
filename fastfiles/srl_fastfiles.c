// Source Render Lab: cheaper file reads from the game's install on Linux, every byte
// and every answer the same (LD_PRELOAD by the runner, which sets
// SRL_FAST_FILES_ROOT to the install's folder; without it this does nothing).
//
// Both costs are round trips into a FUSE file system's daemon (ntfs-3g, for a
// Steam library on an NTFS disk). Measured on TF2 starting to 2fort (106 s):
//  - Archive blocks: TF2 reads its VPK archives in whole 1 MB blocks and keeps
//    few, so the same blocks are read again and again (15,700 reads, 25 s).
//    Each read() goes to the daemon even when the data is in memory; a memory
//    map is served from the kernel's page cache. So a big fread from an
//    archive in the install is copied from a read-only map of the file.
//  - Misses: each file is looked for in every search path (the install's
//    root, platform/, custom/workshop/...), and Valve's Linux code then opens
//    the parent folder to retry with other letter case (150,000 failed
//    lookups, 28 s). A folder of the install found missing is remembered, and
//    a lookup below it fails at once with the same ENOENT. The install is
//    read-only while the game runs (the game writes only to our folder), so a
//    missing folder stays missing.

#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>

#define EXPORT __attribute__((visibility("default")))
#define REAL(name) ((__typeof__(real_##name))resolve((void **)&real_##name, #name))
#define BIG_READ (64 * 1024)
#define MAX_ARCHIVES 1024
#define MISSING_SLOTS (1 << 16)

static char g_root[PATH_MAX];
static size_t g_root_len;  // 0: not active
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static atomic_long g_reads_mapped, g_misses_answered;

// The next library's function (libc's), looked up on first use: the game's
// other libraries can call in before this one's constructor runs.
static void *resolve(void **slot, const char *name)
{
	if (!*slot)
		*slot = dlsym(RTLD_NEXT, name);
	return *slot;
}

__attribute__((constructor)) static void init(void)
{
	const char *root = getenv("SRL_FAST_FILES_ROOT");
	if (root && *root && realpath(root, g_root))
		g_root_len = strlen(g_root);
}

__attribute__((destructor)) static void report(void)
{
	if (g_root_len)
		fprintf(stderr, "[srl_fastfiles] %ld archive reads from memory, %ld lookups answered\n",
			atomic_load(&g_reads_mapped), atomic_load(&g_misses_answered));
}

static int in_install(const char *path)
{
	return g_root_len && path && strncmp(path, g_root, g_root_len) == 0 && path[g_root_len] == '/';
}

// ---- misses ----

static char *g_missing[MISSING_SLOTS];  // folders that aren't there, open addressing
static int g_missing_count;

static uint32_t hash(const char *s, size_t n)
{
	uint32_t h = 2166136261u;
	for (size_t i = 0; i < n; i++)
		h = (h ^ (unsigned char)s[i]) * 16777619u;
	return h;
}

// Caller holds g_lock.
static int missing_has(const char *s, size_t n)
{
	for (uint32_t i = hash(s, n);; i++) {
		const char *e = g_missing[i & (MISSING_SLOTS - 1)];
		if (!e)
			return 0;
		if (strlen(e) == n && memcmp(e, s, n) == 0)
			return 1;
	}
}

static void missing_add(const char *path)
{
	size_t n = strlen(path);
	pthread_mutex_lock(&g_lock);
	if (g_missing_count < MISSING_SLOTS / 2 && !missing_has(path, n)) {
		uint32_t i = hash(path, n);
		while (g_missing[i & (MISSING_SLOTS - 1)])
			i++;
		g_missing[i & (MISSING_SLOTS - 1)] = strdup(path);
		g_missing_count++;
	}
	pthread_mutex_unlock(&g_lock);
}

// The path, or a folder it's in, is known to be missing: the lookup can only
// fail with ENOENT.
static int known_missing(const char *path)
{
	if (!in_install(path))
		return 0;
	int found = 0;
	pthread_mutex_lock(&g_lock);
	if (g_missing_count)
		for (size_t i = g_root_len + 1; !found; i++) {
			if (path[i] == '/' || path[i] == 0)
				found = missing_has(path, i);
			if (path[i] == 0)
				break;
		}
	pthread_mutex_unlock(&g_lock);
	if (found) {
		atomic_fetch_add(&g_misses_answered, 1);
		errno = ENOENT;
	}
	return found;
}

static DIR *(*real_opendir)(const char *);

EXPORT DIR *opendir(const char *path)
{
	if (known_missing(path))
		return NULL;
	DIR *d = REAL(opendir)(path);
	if (!d && errno == ENOENT && in_install(path)) {
		missing_add(path);
		errno = ENOENT;
	}
	return d;
}

#define STAT_HOOK(name, type) \
	static int (*real_##name)(int, const char *, type *); \
	EXPORT int name(int ver, const char *path, type *st) \
	{ \
		return known_missing(path) ? -1 : REAL(name)(ver, path, st); \
	}
STAT_HOOK(__xstat, struct stat)
STAT_HOOK(__xstat64, struct stat64)
STAT_HOOK(__lxstat, struct stat)
STAT_HOOK(__lxstat64, struct stat64)

// ---- archive blocks ----

struct archive {
	dev_t dev;
	ino_t ino;
	const unsigned char *data;  // NULL: couldn't be mapped
	size_t size;
};
static struct archive g_archives[MAX_ARCHIVES];  // mapped once, kept to the end
static int g_archive_count;
static struct {
	FILE *f;
	struct archive *a;
} g_open[MAX_ARCHIVES];

static int is_archive(const char *path, const char *mode)
{
	size_t n = strlen(path);
	return in_install(path) && n > 4 && strcasecmp(path + n - 4, ".vpk") == 0 && mode[0] == 'r' &&
	       !strchr(mode, '+');
}

static void forget(FILE *f)
{
	pthread_mutex_lock(&g_lock);
	for (int i = 0; i < MAX_ARCHIVES; i++)
		if (g_open[i].f == f)
			g_open[i].f = NULL;
	pthread_mutex_unlock(&g_lock);
}

static void track(FILE *f)
{
	struct stat st;
	if (fstat(fileno(f), &st) != 0 || !S_ISREG(st.st_mode) || st.st_size == 0)
		return;
	forget(f);
	pthread_mutex_lock(&g_lock);
	struct archive *a = NULL;
	for (int i = 0; i < g_archive_count && !a; i++)
		if (g_archives[i].dev == st.st_dev && g_archives[i].ino == st.st_ino)
			a = &g_archives[i];
	if (!a && g_archive_count < MAX_ARCHIVES) {
		void *m = mmap(NULL, st.st_size, PROT_READ, MAP_SHARED, fileno(f), 0);
		a = &g_archives[g_archive_count++];
		*a = (struct archive){st.st_dev, st.st_ino, m == MAP_FAILED ? NULL : m, st.st_size};
	}
	for (int i = 0; a && a->data && i < MAX_ARCHIVES; i++)
		if (!g_open[i].f) {
			g_open[i].f = f;
			g_open[i].a = a;
			break;
		}
	pthread_mutex_unlock(&g_lock);
}

static struct archive *archive_of(FILE *f)
{
	struct archive *a = NULL;
	pthread_mutex_lock(&g_lock);
	for (int i = 0; i < MAX_ARCHIVES && !a; i++)
		if (g_open[i].f == f)
			a = g_open[i].a;
	pthread_mutex_unlock(&g_lock);
	return a;
}

#define FOPEN_HOOK(name) \
	static FILE *(*real_##name)(const char *, const char *); \
	EXPORT FILE *name(const char *path, const char *mode) \
	{ \
		if (known_missing(path)) \
			return NULL; \
		FILE *f = REAL(name)(path, mode); \
		if (f && is_archive(path, mode)) \
			track(f); \
		return f; \
	}
FOPEN_HOOK(fopen)
FOPEN_HOOK(fopen64)

static FILE *(*real_freopen)(const char *, const char *, FILE *);
static int (*real_fclose)(FILE *);
static size_t (*real_fread)(void *, size_t, size_t, FILE *);

EXPORT FILE *freopen(const char *path, const char *mode, FILE *f)
{
	if (g_root_len)
		forget(f);
	return REAL(freopen)(path, mode, f);
}

EXPORT int fclose(FILE *f)
{
	if (g_root_len)
		forget(f);
	return REAL(fclose)(f);
}

// The same bytes and the same stream position as the real fread; only reads
// that lie wholly inside the file (so no end-of-file state to copy).
EXPORT size_t fread(void *buf, size_t size, size_t n, FILE *f)
{
	size_t bytes = size * n;
	struct archive *a;
	if (g_root_len && n && bytes >= BIG_READ && bytes / n == size && (a = archive_of(f))) {
		flockfile(f);
		off_t pos = ftello(f);
		int ok = pos >= 0 && (size_t)pos <= a->size && bytes <= a->size - (size_t)pos &&
			 fseeko(f, pos + (off_t)bytes, SEEK_SET) == 0;
		if (ok)
			memcpy(buf, a->data + pos, bytes);
		funlockfile(f);
		if (ok) {
			atomic_fetch_add(&g_reads_mapped, 1);
			return n;
		}
	}
	return REAL(fread)(buf, size, n, f);
}

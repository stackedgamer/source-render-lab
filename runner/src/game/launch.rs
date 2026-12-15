// Starting the game with the capture layer (always -insecure), waiting for the recording, and closing it.

use crate::error::{Kind, RenderError, Result};
use crate::game::install::{
    clean_install, find_any_case, find_install, game_pids, remove_any_case, reset_config, snapshot, tool,
};
use crate::game::profile::Profile;
use crate::game::rcon::{rcon, PASSWORD};
use crate::game::video::{write_videoconfig, Detail};
use crate::session::Session;
use crate::settings::{num, Settings};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// The engine's movie wav: 44.1 kHz, 16-bit stereo.
const WAV_BYTES_PER_SECOND: f64 = 44100.0 * 2.0 * 2.0;

/// The look effects' variables for the layer (and the clock's field of view),
/// the light shafts' sun and the open-sky grid from the map; lines saying
/// which sun, if shafts are on, and how the grid was found.
pub fn look_env(
    s: &Session,
    game: &'static Profile,
    map: &str,
    settings: &Settings,
    mut set: impl FnMut(&str, String),
) -> Option<String> {
    settings.look.env(&mut set);
    let sun = (settings.look.light_shafts > 0.0)
        .then(|| crate::game::install::map_file(&s.lab, game, map).and_then(|f| crate::game::sun::map_sun(&f)))
        .flatten();
    let said = settings.look.with_sun(sun.as_ref(), &mut set);
    // The 3D skybox's scenery, for haze and settled snow to take as part of the world.
    if settings.look.haze > 0.0 || settings.look.weather.any() {
        let bsp = crate::game::install::map_file(&s.lab, game, map);
        if let Some(scale) = bsp.and_then(|f| crate::game::sky_camera::map_skybox_scale(&f)) {
            set("SRL_CAPTURE_SKYBOX", scale.to_string());
        }
    }
    // The open-sky grid, for weather (docs/weather.md) or its check tint (a job's env).
    if !settings.look.weather.any() && !settings.env.get("SRL_CAPTURE_OPEN_SKY_SHOW").is_some_and(|v| v == "1") {
        return said;
    }
    set("SRL_CLOCK_FOV", "1".into());
    let sky = open_sky_env(s, game, map, set);
    Some(said.map_or(sky.clone(), |l| format!("{l}\n{sky}")))
}

/// The map's open-sky grid for the layer (made or found in its cache); a line saying how.
pub fn open_sky_env(s: &Session, game: &'static Profile, map: &str, mut set: impl FnMut(&str, String)) -> String {
    match crate::weather::open_sky::for_map(&s.lab, game, map) {
        Ok((path, line)) => {
            set("SRL_CAPTURE_OPEN_SKY", path.display().to_string());
            line
        }
        Err(e) => format!("open sky: {e}; no weather"),
    }
}

/// The variables the game, the capture layer and the clock read, all set
/// here from the settings. Launch drops any SRL_* left in this process's own
/// environment, so only the settings count.
#[allow(clippy::too_many_arguments)]
pub fn game_env(
    s: &mut Session,
    game: &'static Profile,
    map: &str,
    settings: &Settings,
    capture_args: &str,
    video: &Path,
    frames: u64,
    clock_start_file: &Path,
) -> BTreeMap<String, String> {
    let mut e = BTreeMap::new();
    let mut set = |k: &str, v: String| {
        e.insert(k.to_string(), v);
    };
    set("SRL_SKIP_READBACK", (if settings.skip_readback { "1" } else { "0" }).into());
    set("SRL_FAST_FILES", (if settings.fast_files { "1" } else { "0" }).into());
    // A render's listen server is LAN-only: Steam's game-server side would
    // only cost the start time (fastfiles/srl_no_steam_server.c).
    set("SRL_NO_STEAM_SERVER", "1".into());
    set("SRL_CAPTURE_OUT", video.display().to_string());
    // Recording starts when `startmovie srlmovie wav` creates this file.
    set("SRL_CAPTURE_START_FILE", s.lab.game_dir(game).join("srlmovie.wav").display().to_string());
    set("SRL_CAPTURE_FPS", settings.fps.to_string());
    set("SRL_CAPTURE_FRAMES", frames.to_string());
    set("SRL_CAPTURE_BLUR_MULT", settings.blur_samples.to_string());
    set("SRL_CAPTURE_BLUR_EXPOSURE", num(settings.exposure));
    set("SRL_CAPTURE_ARGS", capture_args.to_string());
    if settings.bit_depth == 10 {
        set("SRL_CAPTURE_BITS", "10".into());
    }
    if settings.shutter_fade > 0.0 {
        set("SRL_CAPTURE_SHUTTER_FADE", num(settings.shutter_fade));
    }
    if settings.blur_antialias > 0.0 {
        set("SRL_CAPTURE_JITTER", num(settings.blur_antialias));
    }
    let said = look_env(s, game, map, settings, &mut set);
    set("SRL_CLOCK_START_FILE", clock_start_file.display().to_string());
    if settings.clock {
        set("SRL_CLOCK_RATE", (settings.fps * settings.blur_samples).to_string());
    }
    for (k, v) in &settings.env {
        set(k, v.clone());
    }
    if let Some(line) = said {
        s.say(line);
    }
    e
}

/// How a launch is set up.
pub struct Launch<'a> {
    pub game: &'static Profile,
    pub args: Vec<String>,
    pub log: Option<&'a Path>,
    /// The variables from game_env (a render); None (run-css) passes this
    /// process's environment through as it is.
    pub env: Option<BTreeMap<String, String>>,
    /// The window; default CSS_W x CSS_H, else 1280x720.
    pub size: Option<(u32, u32)>,
    pub detail: Detail,
    pub msaa: u32,
    /// The game's HDR (mat_hdr_level 2, else 0).
    pub hdr: bool,
}

/// A running game. finish() must run once it's gone.
pub struct Game {
    pub child: Child,
    /// Our folder it runs from (css/cstrike).
    pub dir: PathBuf,
    install: PathBuf,
    /// Strata: no rcon, and SIGTERM is ignored, so close() kills it.
    strata: bool,
    before: Option<HashSet<PathBuf>>,
    launched: SystemTime,
    /// rcon quit has been sent (ask_to_quit).
    quit_asked: bool,
    /// The window size asked for (`-w`, `-h`): the recording must be this size.
    size: (u32, u32),
    /// The layer's video (SRL_CAPTURE_OUT): its growth shows the recording moves on.
    video: Option<PathBuf>,
    /// As administrator, the layer listed in the machine's registry until the game is done (game/elevation.rs).
    _layer_listing: Option<crate::game::elevation::LayerListing>,
}

/// Starts the game directly (not through the Steam client) with the capture layer.
/// -insecure is always passed, first, and can't be left out; the layer also
/// refuses to do anything in a process without it. The game runs from our
/// folder (css/cstrike, tf2/tf; see its gameinfo.txt), so nothing is written to the real
/// install (and what the engine writes there anyway is removed afterwards).
/// The game listens for rcon on 127.0.0.1:27015 only.
pub fn run_game(s: &mut Session, l: Launch) -> Result<Game> {
    let game = l.game;
    // One game at a time (a second copy would only show "Only one instance"
    // and hang).
    let pids = game_pids();
    if !pids.is_empty() {
        let p: Vec<String> = pids.iter().map(|p| p.to_string()).collect();
        return Err(RenderError::new(
            Kind::AlreadyRunning,
            format!("a game is already running (pid {}); close it first", p.join(" ")),
        ));
    }
    if !crate::game::install::steam_running() {
        let how = if cfg!(windows) {
            "Steam isn't running: start Steam and sign in, then render again"
        } else {
            "Steam isn't running; start it first (steam -silent starts it without a window)"
        };
        return Err(RenderError::new(Kind::Game, how));
    }
    let game_dir = s.lab.game_dir(game);
    let out_dir = s.lab.out_dir();
    // out/ may be a link to another drive; say so plainly when that drive
    // isn't there.
    if out_dir.is_symlink() && !out_dir.is_dir() {
        let target = std::fs::read_link(&out_dir).unwrap_or_default();
        return Err(RenderError::new(
            Kind::Output,
            format!("the output folder {} isn't there (is its drive connected?)", target.display()),
        ));
    }
    let install = find_install(game)?;
    // Windows: Strata draws with D3D11 itself; it runs from a mirror of its
    // install with DXVK's two libraries beside the program, which Windows
    // then loads instead of its own, so it draws through Vulkan, where the
    // layer records (game/mirror.rs). The install itself is untouched.
    let run_from =
        if game.strata && cfg!(windows) { crate::game::mirror::with_dxvk(s, game, &install)? } else { install.clone() };
    if game.srl_tickrate {
        let missing: Vec<String> =
            Profile::plugin_files(cfg!(windows)).into_iter().filter(|f| !game_dir.join(f).is_file()).collect();
        if !missing.is_empty() {
            let (build, metamod) = if cfg!(windows) {
                ("tickrate/build-windows.sh", "its addons/metamod/bin/win64 folder, copied as x64")
            } else {
                ("tickrate/build.sh", "its addons/metamod/bin/linux64 folder")
            };
            let list: String = missing.iter().map(|f| format!("\n•  {f}")).collect();
            return Err(RenderError::new(Kind::Game, format!("{} isn't set up for renders", game.name)).with_detail(
                format!(
                    "Render Lab runs {name} from its own game folder, {dir}, with two add-ons that keep the game's \
                     clock exact, so every frame lands where it should: Metamod:Source and srl_tickrate. These files \
                     are missing:{list}\n\n\
                     They come with the download. Download Render Lab again and keep its {lab} folder whole.\n\n\
                     Building it yourself: Metamod:Source 1.12, {metamod}; srl_tickrate: {build} {lab} \
                     (docs/game-hooks.md).",
                    name = game.name,
                    dir = game_dir.display(),
                    lab = game.lab_folder,
                ),
            ));
        }
    }
    reset_config(&game_dir);
    write_videoconfig(&game_dir, l.detail, l.msaa, l.hdr).map_err(|e| RenderError::new(Kind::Game, e))?;
    crate::game::note_font::write(game.folder, &install, &game_dir);
    let mut cmd = if cfg!(windows) {
        // -vulkan: the game's Vulkan renderer (DXVK, bin/x64/dxvk_d3d9.dll);
        // Strata has none (DXVK is beside its program in the mirror).
        let mut c = Command::new(run_from.join(game.exe_path()));
        c.arg("-game").arg(&game_dir).arg("-insecure");
        if !game.strata {
            c.arg("-vulkan");
        }
        c
    } else {
        let mut c = Command::new(game.linux_script.map_or_else(|| install.join(game.exe_path()), PathBuf::from));
        c.arg("-game").arg(&game_dir).arg("-insecure");
        c
    };
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(env) = &l.env {
        for (k, _) in std::env::vars_os() {
            let k = k.to_string_lossy();
            if k.starts_with("SRL_") || k == "CSS_W" || k == "CSS_H" {
                cmd.env_remove(&*k);
            }
        }
        cmd.envs(env);
        remove_any_case(&game_dir, "srlmovie.wav");
    } else if let Some(out) = var("SRL_CAPTURE_OUT") {
        cmd.env("SRL_CAPTURE_OUT", std::path::absolute(&out).unwrap_or(out.into()));
        cmd.env("SRL_CAPTURE_START_FILE", game_dir.join("srlmovie.wav"));
        remove_any_case(&game_dir, "srlmovie.wav");
    }
    let has = |k: &str| l.env.as_ref().and_then(|e| e.get(k)).cloned().or_else(|| var(k));
    cmd.env("SteamAppId", game.app_id).env("SteamGameId", game.app_id);
    if has("SRL_CAPTURE_FFMPEG").is_none() {
        cmd.env("SRL_CAPTURE_FFMPEG", tool(&s.lab, "ffmpeg"));
    }
    let clock = has("SRL_CLOCK_RATE").is_some();
    let prepend = |k: &str, first: &[PathBuf]| {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let mut parts: Vec<String> = first.iter().map(|p| p.display().to_string()).collect();
        parts.extend(var(k));
        parts.join(sep)
    };
    let lab = &s.lab.root;
    let mut layer_listing = None;
    if cfg!(windows) {
        // DXVK writes its log next to the game unless told otherwise.
        if var("DXVK_LOG_PATH").is_none() {
            cmd.env("DXVK_LOG_PATH", &out_dir);
        }
        let manifests = lab.join("capture").join("manifest").join("windows");
        layer_listing = crate::game::elevation::list_layer(&manifests.join("VkLayer_SRL_capture.json"))
            .map_err(|e| RenderError::new(Kind::Game, e))?;
        // The variables every loader knows: a tester's Momentum (loader 1.4.357, run as administrator) ignored
        // VK_LOADER_LAYERS_* (Steam's layers loaded, ours didn't) and took VK_INSTANCE_LAYERS. Why isn't known.
        cmd.env("VK_LAYER_PATH", manifests);
        cmd.env("VK_INSTANCE_LAYERS", "VK_LAYER_SRL_capture");
        // No layer the system adds by itself: Steam's overlay drew its
        // notices into the recorded frames (Momentum, 2026-12-02). Each
        // layer's own switch too, for where the loader ignores the filter.
        cmd.env("VK_LOADER_LAYERS_DISABLE", "~implicit~");
        cmd.env("DISABLE_VK_LAYER_VALVE_steam_overlay_1", "1");
        cmd.env("DISABLE_VK_LAYER_VALVE_steam_fossilize_1", "1");
        // The layer loads the game-time clock, which hooks the engine itself
        // (Windows has no LD_PRELOAD; see clock/srl_clock_win.h).
        if clock {
            cmd.env("SRL_CLOCK_LIB", lab.join("clock").join("srl_clock.dll"));
        }
    } else {
        // Metamod's 64-bit loader asks for the dedicated server's library
        // names; css/libs maps them to the client's. Started without its
        // script, the game needs the install's libraries (what the script adds).
        let mut libs = vec![];
        if !game.strata {
            #[cfg(unix)]
            crate::game::install::link_server_libs(&lab.join(game.lab_folder).join("libs"), &install);
            libs.push(lab.join(game.lab_folder).join("libs"));
        }
        if game.linux_script.is_none() {
            libs.push(install.join("bin").join("linux64"));
        } else {
            #[cfg(unix)]
            crate::game::install::link_game_bin(
                &lab.join(game.lab_folder).join(game.folder),
                &install.join(game.folder),
            );
        }
        // Preload the game-time clock, which the layer starts with the recording,
        // and the cheaper reads from the install (fastfiles/srl_fastfiles.c).
        // Strata's launcher preloads its allocator (from bin/linux64, found
        // through LD_LIBRARY_PATH); started directly, we do.
        let mut preload = if game.strata { vec![PathBuf::from("libmimalloc.so")] } else { vec![] };
        if clock {
            preload.push(lab.join("clock").join("srl_clock.so"));
        }
        let fast_files = lab.join("fastfiles").join("srl_fastfiles.so");
        if !game.strata && has("SRL_FAST_FILES").is_none_or(|v| v != "0") {
            if fast_files.exists() {
                preload.push(fast_files);
                cmd.env("SRL_FAST_FILES_ROOT", &install);
            } else {
                eprintln!("note: {} isn't built (fastfiles/build.sh); the game starts slower", fast_files.display());
            }
        }
        // LD_PRELOAD splits on spaces: a library in a folder whose path has one (the download unpacked into
        // "My Games") goes by its name alone, its folder searched through LD_LIBRARY_PATH (colons only).
        let preload: Vec<PathBuf> = preload
            .into_iter()
            .map(|p| match (p.to_string_lossy().contains(char::is_whitespace), p.parent(), p.file_name()) {
                (true, Some(dir), Some(name)) => {
                    libs.push(dir.to_path_buf());
                    PathBuf::from(name)
                }
                _ => p,
            })
            .collect();
        cmd.env("LD_LIBRARY_PATH", prepend("LD_LIBRARY_PATH", &libs));
        if !preload.is_empty() {
            cmd.env("LD_PRELOAD", prepend("LD_PRELOAD", &preload));
        }
        cmd.env("VK_ADD_LAYER_PATH", lab.join("capture").join("manifest").join("linux"));
    }
    cmd.env("VK_LOADER_LAYERS_ENABLE", "VK_LAYER_SRL_capture");
    let (w, h) = l.size.map(|(w, h)| (w.to_string(), h.to_string())).unwrap_or_else(|| {
        (var("CSS_W").unwrap_or_else(|| "1280".into()), var("CSS_H").unwrap_or_else(|| "720".into()))
    });
    // The game won't open a window bigger than the desktop; the clock reports
    // the desktop as at least this big (clock/srl_clock_screen.h).
    cmd.env("SRL_CLOCK_SCREEN", format!("{w}x{h}"));
    let size = (w.parse().unwrap_or(0), h.parse().unwrap_or(0));
    if game.strata {
        // No rcon in Strata: the render's config runs from cfg/game_postent.cfg.
        cmd.args(["-novid", "-windowed", "-noborder", "-w", &w, "-h", &h, "-condebug"]);
    } else {
        cmd.args(["-steam", "-novid", "-console", "-windowed", "-noborder", "-w", &w, "-h", &h])
            .args(["-usercon", "-ip", "127.0.0.1", "+sv_lan", "1", "+rcon_password", PASSWORD])
            // Never write this folder's config.cfg back to the player's Steam
            // Cloud copy (it did on Windows, 2026-11-12).
            .args(["+cl_cloud_settings", "0"])
            // HDR applies when a map loads; the command line runs after autoexec.cfg.
            .args(["+mat_hdr_level", if l.hdr { "2" } else { "0" }]);
    }
    cmd.args(&l.args).current_dir(&run_from);
    let _ = std::fs::create_dir_all(&out_dir);
    // DXVK reads a dxvk.conf in the folder the game starts from (the install) unless told a file: a player's
    // there (d3d9.shaderModel 0) stopped every render. Renders use this empty one.
    let dxvk_conf = out_dir.join("dxvk.conf");
    let _ = std::fs::write(
        &dxvk_conf,
        "# Source Render Lab: DXVK's settings for renders (none; the install's dxvk.conf is ignored).\n",
    );
    cmd.env("DXVK_CONFIG_FILE", &dxvk_conf).env_remove("DXVK_CONFIG");
    if let Some(log) = l.log {
        let f = File::create(log).map_err(|e| RenderError::io(Kind::Game, "the game's log", e))?;
        let f2 = f.try_clone().map_err(|e| RenderError::io(Kind::Game, "the game's log", e))?;
        cmd.stdout(Stdio::from(f)).stderr(Stdio::from(f2));
    }
    // Its own process group, so Ctrl+C reaches the runner, which then closes
    // the game properly.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    let clean = var("SRL_CLEAN_INSTALL").map(|v| v != "0").unwrap_or(cfg!(windows));
    let before = clean.then(|| snapshot(&install));
    let launched = SystemTime::now();
    let child = cmd.spawn().map_err(|e| RenderError::io(Kind::Game, &format!("starting {}", game.name), e))?;
    let video = l.env.as_ref().and_then(|e| e.get("SRL_CAPTURE_OUT")).map(PathBuf::from);
    Ok(Game {
        child,
        dir: game_dir,
        install,
        strata: game.strata,
        before,
        launched,
        quit_asked: false,
        size,
        video,
        _layer_listing: layer_listing,
    })
}

impl Game {
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Waits up to `d` for the game to exit by itself.
    pub fn wait_exit(&mut self, d: Duration) -> bool {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if !self.running() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        !self.running()
    }

    /// Sends rcon quit without waiting: the engine's own shutdown takes about
    /// 2 s, which the runner spends putting the files together; close() then
    /// waits for the exit.
    pub fn ask_to_quit(&mut self) {
        if !self.strata && !self.quit_asked && self.running() {
            let _ = rcon(&["quit"], Duration::from_secs(5), &|| false);
            self.quit_asked = true;
        }
    }

    /// Asks the game to quit with rcon (a kill mid-frame can crash it into an
    /// error dialog that keeps it running), and forces it only if it hangs.
    pub fn close(&mut self, s: &mut Session) {
        if !self.running() {
            return;
        }
        if self.strata {
            // Its quit crashes it, and nothing it writes on the way out matters.
            self.signal(true);
            let _ = self.child.wait();
            return;
        }
        self.ask_to_quit();
        if self.wait_exit(Duration::from_secs(15)) {
            return;
        }
        s.say("the game didn't quit; forcing it");
        self.signal(true);
        let _ = self.child.wait();
    }

    /// Demo playback has no server, so no rcon: asks it to end (SIGTERM, a
    /// window close on Windows), then forces it after 10 s.
    pub fn terminate(&mut self) {
        if !self.running() {
            return;
        }
        self.signal(false);
        if !self.wait_exit(Duration::from_secs(10)) {
            self.signal(true);
            let _ = self.child.wait();
        }
    }

    /// The whole process group on Linux: the child can be the start script
    /// (cstrike.sh), and the game binary under it must go too. Windows has no signals: asking is a
    /// window close (taskkill without /F, as Alt+F4), forcing takes the tree
    /// (/T: the layer's ffmpeg too, as the group kill does on Linux).
    fn signal(&mut self, force: bool) {
        #[cfg(unix)]
        {
            let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
            // SAFETY: kill(2) on our own child's process group (process_group(0) at spawn).
            unsafe {
                libc::kill(-(self.child.id() as i32), sig);
            }
        }
        #[cfg(windows)]
        {
            let pid = self.child.id().to_string();
            let args: &[&str] = if force { &["/F", "/T", "/PID", &pid] } else { &["/PID", &pid] };
            let asked = crate::child::command("taskkill")
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if force && !asked {
                let _ = self.child.kill();
            }
        }
    }

    /// After the game is gone: the config back to its base, and (if on) what
    /// the game wrote in the real install removed.
    pub fn finish(mut self, s: &mut Session) {
        let _ = self.child.wait();
        reset_config(&self.dir);
        if let Some(before) = &self.before {
            clean_install(s, &self.install, before, self.launched);
        }
    }
}

/// A game left running by a bug (a panic mid-render) is forced closed.
impl Drop for Game {
    fn drop(&mut self) {
        if self.running() {
            self.signal(true);
            let _ = self.child.wait();
        }
    }
}

/// A recording that stopped moving: the game's window was closed (Alt+F4) or
/// it froze, but its process lives on, so `running()` alone would wait forever.
/// Armed once the video exists; a freeze (bullet time) still grows the video.
pub struct Stall {
    /// The video's and the sound's sizes when last seen, and when they last changed.
    sizes: Option<(u64, u64)>,
    since: Instant,
    /// The video has grown since the wait began (a leftover file doesn't count).
    armed: bool,
}

impl Default for Stall {
    fn default() -> Self {
        Self::new()
    }
}

impl Stall {
    /// No new frames or sound for this long: the game is taken as gone.
    const LIMIT: Duration = Duration::from_secs(30);

    pub fn new() -> Self {
        Stall { sizes: None, since: Instant::now(), armed: false }
    }

    /// Armed at once: for waits after the recording, when the video has stopped growing already.
    pub fn after_recording() -> Self {
        Stall { armed: true, ..Self::new() }
    }

    pub fn check(&mut self, game: &Game) -> Result<()> {
        let size = |p: Option<PathBuf>| p.and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
        let sizes = (size(game.video.clone()), size(find_any_case(&game.dir, "srlmovie.wav")));
        match self.sizes {
            Some(before) if before == sizes => {}
            before => {
                self.armed |= before.is_some_and(|b| b.0 != sizes.0);
                self.sizes = Some(sizes);
                self.since = Instant::now();
                return Ok(());
            }
        }
        if !self.armed || self.since.elapsed() < Self::LIMIT {
            return Ok(());
        }
        Err(RenderError::new(
            Kind::Game,
            "the game stopped recording (closed or frozen): no new frames for 30 s; it was closed",
        ))
    }
}

/// Until the layer says the recording is done (finished_only: the encoder has
/// exited too); returns the log's text. Reports progress about every 2 s while
/// the engine's wav grows (seconds: the recording's length).
/// Strata (no rcon, so nothing to ask): once the game-time clock is on, the
/// key presses start the recording within seconds. A game that hasn't by
/// RECORDING_DUE is stuck (a command a game update removed: playdemo in
/// 0.10.10): the render stops, with the game's complaint.
const RECORDING_DUE: Duration = Duration::from_secs(60);

fn not_recording(game: &Game, text: &str, clock_on: &mut Option<Instant>) -> Result<()> {
    if clock_on.is_none() && text.contains("[srl_clock] game-time clock on") {
        *clock_on = Some(Instant::now());
    }
    if text.contains("[srl-capture] recording") || clock_on.is_none_or(|t| t.elapsed() < RECORDING_DUE) {
        return Ok(());
    }
    let console =
        String::from_utf8_lossy(&std::fs::read(game.dir.join("console.log")).unwrap_or_default()).into_owned();
    let said: Vec<&str> = console.lines().rev().take(200).filter(|l| l.contains("Unknown command")).take(3).collect();
    let why = if said.is_empty() { String::new() } else { format!("; the game said: {}", said.join(" / ")) };
    Err(RenderError::new(
        Kind::Game,
        format!("the game didn't start the recording within {} s of its clock starting{why}", RECORDING_DUE.as_secs()),
    ))
}

/// The layer says it loaded as the game creates its Vulkan instance, seconds after starting. Without it nothing
/// records, and a Momentum replay just waits on its first tick (no clock to press its key).
const LAYER_DUE: Duration = Duration::from_secs(90);

fn layer_loaded(game: &Game, text: &str) -> Result<()> {
    if text.contains("[srl-capture] loaded") || game.launched.elapsed().is_ok_and(|t| t < LAYER_DUE) {
        return Ok(());
    }
    Err(RenderError::new(
        Kind::Game,
        format!("the recorder didn't load into the game within {} s (see the log)", LAYER_DUE.as_secs()),
    ))
}

pub fn wait_for_capture(
    s: &mut Session,
    game: &mut Game,
    log: &Path,
    finished_only: bool,
    seconds: f64,
) -> Result<String> {
    let mut last: Option<Instant> = None;
    let mut stall = Stall::new();
    let mut clock_on: Option<Instant> = None;
    let wav_dir = game.dir.clone();
    let read = || String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).into_owned();
    let ended =
        |text: &str| text.contains("[srl-capture] done") || (!finished_only && text.contains("[srl-capture] stopping"));
    let text = loop {
        let text = read();
        crate::game::window_size::check(&text, game.size)?;
        if ended(&text) {
            break text;
        }
        if !game.running() {
            // It may have written the line and quit since the read.
            let text = read();
            if ended(&text) {
                break text;
            }
            return Err(RenderError::new(Kind::Game, "the game exited before the recording was done (see the log)"));
        }
        stall.check(game)?;
        layer_loaded(game, &text)?;
        if game.strata {
            not_recording(game, &text, &mut clock_on)?;
        }
        if seconds > 0.0 && last.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            if let Some(len) = find_any_case(&wav_dir, "srlmovie.wav").and_then(|w| std::fs::metadata(w).ok()) {
                let done = (len.len().saturating_sub(44)) as f64 / WAV_BYTES_PER_SECOND / seconds;
                s.progress(done.clamp(0.0, 1.0));
                last = Some(Instant::now());
            }
        }
        s.sleep(Session::POLL)?;
    };
    for line in text.lines() {
        if ["[srl-capture] done", "[srl-capture] stopping", "[srl-capture] window presents"]
            .iter()
            .any(|k| line.contains(k))
        {
            s.line(line.to_string());
        }
    }
    Ok(text)
}

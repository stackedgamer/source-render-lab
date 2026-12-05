// The link to the game-time clock (clock/srl_clock): which presented frames are recorded, and whether frame skipping is on.

/// `clock/srl_clock.so`, when preloaded: it watches the game's main thread and
/// says for each present whether that frame is part of the recording (DXVK
/// presents from its own thread, at moments that drift against the game's frame
/// loop, so the layer can't time anything itself). See clock/srl_clock.c.
use std::{
    ffi::{CStr, c_void},
    mem::transmute,
    sync::LazyLock,
};
pub(crate) struct FrameRoles {
    pub(crate) role: unsafe extern "C" fn() -> i32,
    pub(crate) skipping: unsafe extern "C" fn() -> i32,
    /// The camera of the present `role` was asked about last (srl_clock_view.h).
    view: Option<unsafe extern "C" fn(*mut f32) -> f32>,
    yaw: Option<unsafe extern "C" fn() -> f32>,
    roll: Option<unsafe extern "C" fn() -> f32>,
    focus: Option<unsafe extern "C" fn() -> f32>,
    origin: Option<unsafe extern "C" fn(*mut f32)>,
    time: Option<unsafe extern "C" fn() -> f64>,
    far: Option<unsafe extern "C" fn() -> f32>,
    players: Option<unsafe extern "C" fn(*mut f32, i32) -> i32>,
}

pub(crate) static ROLES: LazyLock<Option<FrameRoles>> = LazyLock::new(|| unsafe {
    let role = find_symbol(c"srl_present_role");
    let skipping = find_symbol(c"srl_clock_skipping");
    if role.is_null() || skipping.is_null() {
        return None;
    }
    type Role = unsafe extern "C" fn() -> i32;
    type View = unsafe extern "C" fn(*mut f32) -> f32;
    type Yaw = unsafe extern "C" fn() -> f32;
    let view = find_symbol(c"srl_present_view");
    let yaw = find_symbol(c"srl_present_yaw");
    let roll = find_symbol(c"srl_present_roll");
    let focus = find_symbol(c"srl_present_focus");
    let origin = find_symbol(c"srl_present_origin");
    let time = find_symbol(c"srl_present_time");
    let far = find_symbol(c"srl_present_far");
    let players = find_symbol(c"srl_present_players");
    Some(FrameRoles {
        role: transmute::<*mut c_void, Role>(role),
        skipping: transmute::<*mut c_void, Role>(skipping),
        view: (!view.is_null()).then(|| transmute::<*mut c_void, View>(view)),
        yaw: (!yaw.is_null()).then(|| transmute::<*mut c_void, Yaw>(yaw)),
        roll: (!roll.is_null()).then(|| transmute::<*mut c_void, Yaw>(roll)),
        focus: (!focus.is_null()).then(|| transmute::<*mut c_void, Yaw>(focus)),
        origin: (!origin.is_null()).then(|| transmute::<*mut c_void, unsafe extern "C" fn(*mut f32)>(origin)),
        time: (!time.is_null()).then(|| transmute::<*mut c_void, unsafe extern "C" fn() -> f64>(time)),
        far: (!far.is_null()).then(|| transmute::<*mut c_void, Yaw>(far)),
        players: (!players.is_null())
            .then(|| transmute::<*mut c_void, unsafe extern "C" fn(*mut f32, i32) -> i32>(players)),
    })
});

/// The camera of the frame being presented, right after its role was asked:
/// the field of view if the clock knows it (`SRL_CLOCK_FOV=1`), the pitch, yaw
/// and roll, the position, with a camera path the distance to the followed
/// player, the game time it shows, the far plane and where the players stand.
pub(crate) fn present_view() -> crate::depth::look::View {
    let Some(r) = ROLES.as_ref() else { return Default::default() };
    let Some(f) = r.view else { return Default::default() };
    let mut pitch = 0.0f32;
    let fov = unsafe { f(&mut pitch) };
    let yaw = r.yaw.map_or(0.0, |y| unsafe { y() });
    let roll = r.roll.map_or(0.0, |y| unsafe { y() });
    let focus = r.focus.map(|y| unsafe { y() }).filter(|d| *d > 0.0);
    let mut at = [0.0f32; 3];
    if let Some(o) = r.origin {
        unsafe { o(at.as_mut_ptr()) };
    }
    let time = r.time.map(|t| unsafe { t() }).filter(|t| *t >= 0.0);
    let far = r.far.map(|y| unsafe { y() }).filter(|d| *d > 0.0);
    let mut players = crate::depth::look::Players::default();
    if let Some(f) = r.players {
        let most = crate::depth::look::PLAYERS_MOST;
        let n = unsafe { f(players.at.as_mut_ptr().cast(), most as i32) };
        players.n = (n.max(0) as usize).min(most);
    }
    crate::depth::look::View {
        fov: (fov > 0.0).then_some(fov),
        pitch,
        yaw,
        roll,
        origin: at,
        focus,
        time,
        far,
        players,
    }
}

/// Finds an exported function in any library loaded into the process.
#[cfg(unix)]
pub(crate) unsafe fn find_symbol(name: &CStr) -> *mut c_void {
    libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr())
}

/// Windows has no global symbol lookup: ask each loaded module in turn (the
/// clock may be a separate DLL or live in this layer itself; see win.rs).
#[cfg(windows)]
pub(crate) unsafe fn find_symbol(name: &CStr) -> *mut c_void {
    crate::win::find_export(name)
}

/// Whether srl_clock.so has frame skipping on for the frames being recorded.
pub(crate) fn clock_skipping() -> bool {
    ROLES.as_ref().is_some_and(|r| unsafe { (r.skipping)() } != 0)
}

/// The clock's note in the viewfinder's top left (`srl_present_note`), for the look effects to leave out.
static NOTE: LazyLock<Option<unsafe extern "C" fn(*mut f32) -> i32>> = LazyLock::new(|| unsafe {
    let f = find_symbol(c"srl_present_note");
    (!f.is_null()).then(|| transmute::<*mut c_void, unsafe extern "C" fn(*mut f32) -> i32>(f))
});

/// The note's lines as boxes in a `w`x`h` picture, for nv12.wgsl's `in_note`: its left and first top,
/// line pitch and height (two 16-bit numbers a word), then the 8 lines' widths (two a word). All
/// zero without a note. 4 pixels round the text, so its edges stay sharp too.
pub(crate) fn note_boxes(w: u32, h: u32) -> [u32; 6] {
    let mut out = [0u32; 6];
    let Some(f) = *NOTE else { return out };
    let mut n = [0.0f32; 13];
    if unsafe { f(n.as_mut_ptr()) } == 0 {
        return out;
    }
    let px = |share: f32, of: u32| (share * of as f32).round().clamp(0.0, 65535.0) as u32;
    let x0 = px(n[0], w).saturating_sub(4);
    let y0 = px(n[1], h).saturating_sub(4);
    let pitch = px(n[2], h).max(1);
    let height = (n[4] + 8.0).min(pitch as f32) as u32;
    out[0] = x0 | y0 << 16;
    out[1] = pitch | height << 16;
    for i in 0..8 {
        let width = if n[5 + i] > 0.0 { (n[5 + i] * n[3] + 8.0).min(65535.0) as u32 } else { 0 };
        out[2 + i / 2] |= width << (16 * (i % 2));
    }
    out
}

/// The live viewfinder's moment for the trails and name tags (`srl_present_moment`, srl_clock_live.h).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moment {
    /// Game seconds since the clip's start: paused there.
    Game(f64),
    /// A preview's video time (the trails file's `times` turn it into game time).
    Video(f64),
    Unknown,
}

type MomentFn = unsafe extern "C" fn(*mut f64, *mut u32) -> i32;
static MOMENT: LazyLock<Option<MomentFn>> = LazyLock::new(|| unsafe {
    let f = find_symbol(c"srl_present_moment");
    (!f.is_null()).then(|| transmute::<*mut c_void, MomentFn>(f))
});

/// The moment of the frame the game set up last, and the trails file's number (0: nothing to draw).
pub(crate) fn live_moment() -> (Moment, u32) {
    let Some(f) = *MOMENT else { return (Moment::Unknown, 0) };
    let (mut at, mut file) = (0.0f64, 0u32);
    let kind = unsafe { f(&mut at, &mut file) };
    let m = match kind {
        1 if at.is_finite() => Moment::Game(at),
        2 if at.is_finite() => Moment::Video(at),
        _ => Moment::Unknown,
    };
    (m, file)
}

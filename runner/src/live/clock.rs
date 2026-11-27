// Talking to the clock's live viewfinder over UDP on 127.0.0.1 (clock/srl_clock_live.h): messages out, each frame's report back.

use std::cell::Cell;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

/// The viewfinder's keys in the game window besides K (clock/srl_clock_fly.h names them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameKey {
    /// ← →: a step back or on.
    Left,
    Right,
    /// , and .: one tick back or on.
    TickBack,
    TickOn,
    /// ↑ ↓: a bigger or smaller step.
    Up,
    Down,
    /// Preview, or stop it.
    Space,
    Esc,
    /// What the game shows, the next of three.
    Tab,
}

impl GameKey {
    fn from_name(n: &str) -> Option<GameKey> {
        Some(match n {
            "left" => GameKey::Left,
            "right" => GameKey::Right,
            "back" => GameKey::TickBack,
            "on" => GameKey::TickOn,
            "up" => GameKey::Up,
            "down" => GameKey::Down,
            "space" => GameKey::Space,
            "esc" => GameKey::Esc,
            "tab" => GameKey::Tab,
            _ => return None,
        })
    }
}

/// One frame as the clock reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// Seconds on the clock's own time (`mono_now`) as its camera was set.
    pub mono: f64,
    /// The last pose message the frame used.
    pub seq: u32,
    /// Where the followed player's feet are drawn.
    pub feet: [f64; 3],
    /// The camera drawn: x y z pitch yaw roll fov.
    pub cam: [f64; 7],
    /// A demo's tick (else -1), and whether the game is paused.
    pub tick: i64,
    pub paused: bool,
    /// Flown from the game window right now.
    pub flying: bool,
    /// R or F in the game window gave it a camera of its own (not flying).
    pub taken: bool,
}

/// What the clock said.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Frame(Frame),
    /// K in the game window.
    Key,
    /// Another of the viewfinder's keys in the game window (not flying), and whether Shift was held.
    Press(GameKey, bool),
    /// The path played to its end (its sequence number).
    Done(u32),
}

/// Our UDP port on 127.0.0.1 and, once it has said `hello`, the clock's.
pub struct Clock {
    sock: UdpSocket,
    game: Cell<Option<SocketAddr>>,
    seq: u32,
}

impl Clock {
    /// Our end, bound and ready; the game's clock says `hello` to it when it starts.
    pub fn new() -> std::io::Result<Clock> {
        let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        sock.set_nonblocking(true)?;
        Ok(Clock { sock, game: Cell::new(None), seq: 0 })
    }

    /// For the game's SRL_CLOCK_LIVE: our port.
    pub fn port(&self) -> u16 {
        self.sock.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Sends a message; false while the clock hasn't said where it is yet.
    pub fn send(&self, text: &str) -> bool {
        self.game.get().is_some_and(|g| self.sock.send_to(text.as_bytes(), g).is_ok())
    }

    /// A numbered message (`own`, `pose`, `at`, `play`): its number.
    pub fn send_seq(&mut self, word: &str, rest: &str) -> u32 {
        self.seq += 1;
        self.send(&format!("{word} {} {rest}", self.seq));
        self.seq
    }

    /// Everything waiting.
    pub fn heard(&self) -> Vec<Heard> {
        let mut out = vec![];
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = self.sock.recv_from(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..n]);
            // The game's clock is the first on 127.0.0.1 to say `hello`; nobody else is heard.
            match self.game.get() {
                None if from.ip().is_loopback() && text.starts_with("hello") => self.game.set(Some(from)),
                Some(g) if g == from => {
                    if let Some(h) = parse(&text) {
                        out.push(h);
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn parse(m: &str) -> Option<Heard> {
    let w: Vec<&str> = m.split_whitespace().collect();
    match *w.first()? {
        "key" => Some(Heard::Key),
        "press" => Some(Heard::Press(GameKey::from_name(w.get(1)?)?, w.get(2) == Some(&"1"))),
        "done" => Some(Heard::Done(w.get(1)?.parse().ok()?)),
        "f" if w.len() >= 24 => {
            let n = |i: usize| w[i].parse::<f64>().ok();
            let arr = |from: usize, len: usize| -> Option<Vec<f64>> { (from..from + len).map(n).collect() };
            let feet = arr(4, 3)?;
            let cam = arr(16, 7)?;
            Some(Heard::Frame(Frame {
                mono: n(3)?,
                seq: w[2].parse().ok()?,
                feet: [feet[0], feet[1], feet[2]],
                cam: [cam[0], cam[1], cam[2], cam[3], cam[4], cam[5], cam[6]],
                tick: w[14].parse().ok()?,
                paused: w[15] == "1",
                flying: w[23] == "1",
                taken: w[23] == "2",
            }))
        }
        _ => None,
    }
}

/// A file's path as one word of a message: `%` and spaces escaped (the clock undoes it).
pub fn wire_path(p: &std::path::Path) -> String {
    p.display().to_string().replace('%', "%25").replace(' ', "%20")
}

/// Now on the clock's own time (as the frames report it: CLOCK_MONOTONIC; Windows, QueryPerformanceCounter).
#[cfg(unix)]
pub fn mono_now() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the timespec we pass.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

#[cfg(windows)]
pub fn mono_now() -> f64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceCounter(count: *mut i64) -> i32;
        fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
    }
    let (mut count, mut freq) = (0i64, 1i64);
    // SAFETY: both write the one integer we pass.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut freq);
    }
    count as f64 / freq.max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_report() {
        let f = "f 12 3 100.5 1 2 3 4 5 6 7 8 9 90 1500 1 10 20 30 5 6 7 60 1";
        let Some(Heard::Frame(fr)) = parse(f) else { panic!() };
        assert_eq!((fr.seq, fr.feet, fr.tick, fr.paused, fr.flying), (3, [1.0, 2.0, 3.0], 1500, true, true));
        assert_eq!(fr.cam, [10.0, 20.0, 30.0, 5.0, 6.0, 7.0, 60.0]);
        assert_eq!(parse("done 7"), Some(Heard::Done(7)));
        assert_eq!(parse("key"), Some(Heard::Key));
        assert_eq!(parse("press left 1"), Some(Heard::Press(GameKey::Left, true)));
        assert_eq!(parse("press on 0"), Some(Heard::Press(GameKey::TickOn, false)));
        assert_eq!(parse("press nothing 0"), None);
        assert_eq!(
            wire_path(std::path::Path::new("C:/My Videos/100% sure/cam.txt")),
            "C:/My%20Videos/100%25%20sure/cam.txt"
        );
    }
}

// A minimal Source RCON client for the game's listen server (127.0.0.1:27015, password srllab).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const ADDRESS: ([u8; 4], u16) = ([127, 0, 0, 1], 27015);
pub const PASSWORD: &str = "srllab";

const AUTH: i32 = 3;
const AUTH_RESPONSE: i32 = 2;
const EXEC: i32 = 2;
const RESPONSE: i32 = 0;

fn packet(id: i32, kind: i32, body: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(body.len() + 14);
    data.extend_from_slice(&id.to_le_bytes());
    data.extend_from_slice(&kind.to_le_bytes());
    data.extend_from_slice(body.as_bytes());
    data.extend_from_slice(&[0, 0]);
    let mut out = (data.len() as i32).to_le_bytes().to_vec();
    out.extend(data);
    out
}

fn read(sock: &mut TcpStream) -> std::io::Result<(i32, i32, String)> {
    let mut size = [0u8; 4];
    sock.read_exact(&mut size)?;
    let size = i32::from_le_bytes(size);
    if !(10..=1 << 20).contains(&size) {
        return Err(std::io::Error::other(format!("rcon: odd packet size {size}")));
    }
    let mut data = vec![0u8; size as usize];
    sock.read_exact(&mut data)?;
    let id = i32::from_le_bytes(data[0..4].try_into().unwrap());
    let kind = i32::from_le_bytes(data[4..8].try_into().unwrap());
    let body = String::from_utf8_lossy(&data[8..data.len() - 2]).into_owned();
    Ok((id, kind, body))
}

enum Login {
    Ok(TcpStream),
    WrongPassword,
}

fn login(timeout: Duration) -> std::io::Result<Login> {
    let addr = SocketAddr::from(ADDRESS);
    let mut sock = TcpStream::connect_timeout(&addr, timeout)?;
    sock.set_read_timeout(Some(timeout))?;
    sock.set_write_timeout(Some(timeout))?;
    sock.write_all(&packet(1, AUTH, PASSWORD))?;
    loop {
        let (id, kind, _) = read(&mut sock)?;
        if kind == AUTH_RESPONSE {
            return Ok(if id == -1 { Login::WrongPassword } else { Login::Ok(sock) });
        }
    }
}

/// Runs each command and returns their output (each non-empty answer, trimmed,
/// on its own line). While the game starts it can refuse connections, so this
/// keeps trying until `timeout` (at most 60 s), or until `stop()` says so.
pub fn rcon(cmds: &[&str], timeout: Duration, stop: &dyn Fn() -> bool) -> Result<String, String> {
    let start = Instant::now();
    let connect_by = start + timeout.min(Duration::from_secs(60));
    let mut sock = loop {
        if stop() {
            return Err("stopped".into());
        }
        let left = timeout.saturating_sub(start.elapsed()).max(Duration::from_millis(100));
        match login(left.min(Duration::from_secs(30))) {
            Ok(Login::Ok(s)) => break s,
            Ok(Login::WrongPassword) => return Err("rcon: wrong password".into()),
            // Refused at once while the game loads; tried often, so no time is
            // lost once its server is up.
            Err(_) if Instant::now() < connect_by => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return Err("rcon: server not reachable".into()),
        }
    };
    let mut out = String::new();
    for (i, cmd) in cmds.iter().enumerate() {
        let id = 10 + i as i32;
        let run = |sock: &mut TcpStream| -> std::io::Result<String> {
            sock.write_all(&packet(id, EXEC, cmd))?;
            // An empty marker: its reply ends this command's output. The game
            // answers it twice, the second time with 4 bytes of junk that
            // arrive after this returns: only the command's own replies count.
            sock.write_all(&packet(id + 1000, RESPONSE, ""))?;
            let mut text = String::new();
            loop {
                let (rid, _, body) = read(sock)?;
                if rid == id + 1000 {
                    return Ok(text);
                }
                if rid == id {
                    text.push_str(&body);
                }
            }
        };
        let text = run(&mut sock).map_err(|e| format!("rcon: {e}"))?;
        let text = text.trim();
        if !text.is_empty() {
            out.push_str(text);
            out.push('\n');
        }
        if start.elapsed() > timeout {
            return Err("rcon: the game stopped answering".into());
        }
    }
    Ok(out)
}

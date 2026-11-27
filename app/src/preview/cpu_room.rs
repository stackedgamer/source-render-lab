// The preview's room: its walls, floor, pillars and blocks, and the colour a ray from the camera sees in it.

#[derive(Clone, Copy)]
pub(super) struct V3(pub f32, pub f32, pub f32);
impl V3 {
    pub(super) fn add(self, o: V3) -> V3 {
        V3(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
    pub(super) fn mul(self, k: f32) -> V3 {
        V3(self.0 * k, self.1 * k, self.2 * k)
    }
    pub(super) fn dot(self, o: V3) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    pub(super) fn norm(self) -> V3 {
        let l = self.dot(self).sqrt();
        self.mul(1.0 / l)
    }
}

fn srgb_to_lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn hex(h: u32) -> V3 {
    V3(
        srgb_to_lin(((h >> 16) & 255) as f32 / 255.0),
        srgb_to_lin(((h >> 8) & 255) as f32 / 255.0),
        srgb_to_lin((h & 255) as f32 / 255.0),
    )
}
fn mix(a: V3, b: V3, t: f32) -> V3 {
    a.mul(1.0 - t).add(b.mul(t))
}

// ---------------------------------------------------------------------------
// The room

const ROOM: f32 = 1536.0; // half width
const ROOM_H: f32 = 640.0;

pub(super) struct Block {
    pub min: V3,
    pub max: V3,
    color: V3,
    tall: bool,
}

pub(super) fn blocks() -> &'static [Block] {
    static B: std::sync::OnceLock<Vec<Block>> = std::sync::OnceLock::new();
    B.get_or_init(|| {
        let b = |x0: f32, y0: f32, z0: f32, x1: f32, y1: f32, z1: f32, c: u32| Block {
            min: V3(x0, y0, z0),
            max: V3(x1, y1, z1),
            color: hex(c),
            tall: z1 >= ROOM_H,
        };
        vec![
            // a pillar the camera passes close by, on the left
            b(-40.0, 150.0, 0.0, 40.0, 230.0, ROOM_H, 0xb9bcc1),
            // pillars further on
            b(430.0, 210.0, 0.0, 530.0, 310.0, ROOM_H, 0x4fb3a9),
            b(560.0, -420.0, 0.0, 660.0, -320.0, ROOM_H, 0xe08a3c),
            b(1050.0, 420.0, 0.0, 1150.0, 520.0, ROOM_H, 0xb9bcc1),
            b(900.0, -40.0, 0.0, 960.0, 20.0, ROOM_H, 0x8f6fd1),
            b(-520.0, 600.0, 0.0, -420.0, 700.0, ROOM_H, 0x8f6fd1),
            b(-760.0, -560.0, 0.0, -660.0, -460.0, ROOM_H, 0xb9bcc1),
            b(150.0, 820.0, 0.0, 250.0, 920.0, ROOM_H, 0xd65f5f),
            b(220.0, -980.0, 0.0, 320.0, -880.0, ROOM_H, 0x5f8fd6),
            // low blocks to jump on
            b(140.0, -200.0, 0.0, 400.0, -70.0, 48.0, 0xd8b23a),
            b(560.0, 30.0, 0.0, 760.0, 160.0, 96.0, 0x9aa0a8),
            b(780.0, -260.0, 0.0, 980.0, -120.0, 72.0, 0x9aa0a8),
            b(1200.0, -700.0, 0.0, 1400.0, -380.0, 160.0, 0x7d858f),
            b(-400.0, -260.0, 0.0, -200.0, -60.0, 64.0, 0xd8b23a),
        ]
    })
}

/// Lines on a surface: 1 on a line, 0 away, softened by how big a pixel is
/// there (`fp`, in units) so far floors don't shimmer.
fn line(u: f32, period: f32, width: f32, fp: f32) -> f32 {
    let d = (u - (u / period).round() * period).abs();
    let w = width.max(fp);
    let edge = (w - d) / fp.max(0.5);
    edge.clamp(0.0, 1.0) * (width / w).min(1.0)
}

fn shade(base: V3, n: V3) -> V3 {
    let light = V3(0.45, 0.25, 0.86).norm();
    base.mul(0.42 + 0.58 * n.dot(light).max(0.0))
}

/// Colour (linear) seen from `o` along `d`; `px` is a pixel's angular size.
pub(super) fn trace(o: V3, d: V3, px: f32) -> V3 {
    // Inside of the room: the nearest wall, floor or ceiling.
    let mut t = f32::INFINITY;
    let mut surf = 0; // 1 floor, 2 ceiling, 3..6 walls
    {
        let mut consider = |tt: f32, s: i32| {
            if tt > 0.0 && tt < t {
                t = tt;
                surf = s;
            }
        };
        if d.2 < 0.0 {
            consider(-o.2 / d.2, 1);
        }
        if d.2 > 0.0 {
            consider((ROOM_H - o.2) / d.2, 2);
        }
        if d.0 > 0.0 {
            consider((ROOM - o.0) / d.0, 3);
        }
        if d.0 < 0.0 {
            consider((-ROOM - o.0) / d.0, 4);
        }
        if d.1 > 0.0 {
            consider((ROOM - o.1) / d.1, 5);
        }
        if d.1 < 0.0 {
            consider((-ROOM - o.1) / d.1, 6);
        }
    }
    // Blocks (slab test; the entry face gives the normal).
    let inv = V3(1.0 / d.0, 1.0 / d.1, 1.0 / d.2);
    let mut hit: Option<(usize, V3)> = None;
    for (i, b) in blocks().iter().enumerate() {
        let tx0 = (b.min.0 - o.0) * inv.0;
        let tx1 = (b.max.0 - o.0) * inv.0;
        let ty0 = (b.min.1 - o.1) * inv.1;
        let ty1 = (b.max.1 - o.1) * inv.1;
        let tz0 = (b.min.2 - o.2) * inv.2;
        let tz1 = (b.max.2 - o.2) * inv.2;
        let (ax, bx) = (tx0.min(tx1), tx0.max(tx1));
        let (ay, by) = (ty0.min(ty1), ty0.max(ty1));
        let (az, bz) = (tz0.min(tz1), tz0.max(tz1));
        let enter = ax.max(ay).max(az);
        let exit = bx.min(by).min(bz);
        if enter <= exit && enter > 0.0 && enter < t {
            t = enter;
            let n = if enter == ax {
                V3(-d.0.signum(), 0.0, 0.0)
            } else if enter == ay {
                V3(0.0, -d.1.signum(), 0.0)
            } else {
                V3(0.0, 0.0, -d.2.signum())
            };
            hit = Some((i, n));
        }
    }
    let p = o.add(d.mul(t));
    let fp = t * px;
    let c = if let Some((i, n)) = hit {
        let b = &blocks()[i];
        let mut base = b.color;
        let (u, v, umin, umax, vmin, vmax) = if n.2.abs() > 0.5 {
            (p.0, p.1, b.min.0, b.max.0, b.min.1, b.max.1)
        } else if n.0.abs() > 0.5 {
            (p.1, p.2, b.min.1, b.max.1, b.min.2, b.max.2)
        } else {
            (p.0, p.2, b.min.0, b.max.0, b.min.2, b.max.2)
        };
        let e = (u - umin).min(umax - u).min(v - vmin).min(vmax - v);
        let edge = ((3.0f32.max(fp) - e) / fp.max(0.5)).clamp(0.0, 1.0);
        base = mix(base, base.mul(0.55), edge);
        if b.tall && n.2.abs() < 0.5 {
            base = mix(base, base.mul(0.78), line(p.2, 128.0, 2.0, fp));
            base = mix(base, base.mul(0.85), line(u, 32.0, 1.0, fp)); // fine ribs: detail to smear
        }
        shade(base, n)
    } else {
        match surf {
            1 => {
                let mut base = hex(0x8d9197);
                if (p.1 - 20.0).abs() < 64.0 {
                    base = hex(0x6d7a8a);
                } // a lane
                base = mix(base, base.mul(0.72), line(p.0, 64.0, 1.5, fp).max(line(p.1, 64.0, 1.5, fp)));
                base = mix(base, base.mul(0.55), line(p.0, 256.0, 3.0, fp).max(line(p.1, 256.0, 3.0, fp)));
                // small marks on the floor, to show smear close by
                let (mx, my) = ((p.0 + 32.0).rem_euclid(128.0), (p.1 + 32.0).rem_euclid(128.0));
                if (mx - 64.0).abs() < 10.0 && (my - 64.0).abs() < 10.0 {
                    base = hex(0xe8e2d0);
                }
                shade(base, V3(0.0, 0.0, 1.0))
            }
            2 => {
                let cell = |u: f32| {
                    let m = u.rem_euclid(256.0);
                    m > 80.0 && m < 176.0
                };
                if cell(p.0) && cell(p.1) {
                    hex(0xfff6e4).mul(2.2)
                } else {
                    hex(0x3b4047)
                }
            }
            _ => {
                let (n, u) = match surf {
                    3 => (V3(-1.0, 0.0, 0.0), p.1),
                    4 => (V3(1.0, 0.0, 0.0), -p.1),
                    5 => (V3(0.0, -1.0, 0.0), -p.0),
                    _ => (V3(0.0, 1.0, 0.0), p.0),
                };
                let accents = [0xe08a3c, 0x4fb3a9, 0x8f6fd1, 0xd65f5f, 0x5f8fd6, 0xd8b23a];
                let panel = ((u + ROOM) / 256.0).floor() as i32 + surf * 7;
                let m = (u + ROOM).rem_euclid(256.0);
                let mut base = hex(0x6b7480);
                if panel % 3 == 0 && p.2 > 140.0 && p.2 < 520.0 && m > 40.0 && m < 216.0 {
                    base = hex(accents[(panel.unsigned_abs() as usize / 3) % accents.len()]);
                }
                if p.2 > 96.0 && p.2 < 112.0 {
                    base = hex(0xc9ccd1);
                }
                base = mix(base, base.mul(0.6), line(u, 128.0, 2.0, fp));
                base = base.mul(0.75 + 0.25 * (p.2 / 200.0).min(1.0));
                shade(base, n)
            }
        }
    };
    mix(c, hex(0x2a2e34), 1.0 - (-t / 9000.0).exp())
}

// Which Source game a render runs: its folders, program, Steam app id and the names its demos use.

use std::path::{Path, PathBuf};

/// One game's facts. Everything else (the layer, the clock, the demo script,
/// the picture settings) is the same for every game.
#[derive(Debug, PartialEq, Eq)]
pub struct Profile {
    /// For messages ("CS:S").
    pub name: &'static str,
    /// The game folder: in the install, ours under `lab_folder`, and a demo's game directory.
    pub folder: &'static str,
    /// This project's folder for the game (`css/`: `css/cstrike`, `css/libs`).
    pub lab_folder: &'static str,
    /// The install's folder under steamapps/common.
    pub install: &'static str,
    /// The variable that points at the install instead.
    pub install_env: &'static str,
    exe_linux: &'static str,
    exe_windows: &'static str,
    /// The program's folder under the install ("" for the install itself).
    exe_dir_linux: &'static str,
    exe_dir_windows: &'static str,
    pub app_id: &'static str,
    /// Linux: the install's start script, or None to start the program
    /// directly (TF2's tf.sh refuses to run outside Steam's sniper container;
    /// the program runs fine without it).
    pub linux_script: Option<&'static str>,
    /// The demo's entity classes for the scoreboard data and a player.
    pub player_resource: &'static str,
    pub player: &'static str,
    /// Where a player's origin and eye angles are, the other players' copy first.
    pub origin: &'static [&'static str],
    pub eye_angles: &'static [&'static str],
    /// Teams 2 and 3.
    pub teams: [&'static str; 2],
    /// srl_tickrate runs in this game (Metamod in our folder). Frame skipping,
    /// the readback skip and threaded drawing need it; without it renders
    /// work, only slower.
    pub srl_tickrate: bool,
    /// Where the app looks for a map the game is missing.
    pub map_site: MapSite,
    /// A Strata Source game (Momentum Mod): D3D11 through DXVK, no rcon, no
    /// Metamod, ignores SIGTERM. Renders replays only
    /// (`momentum/`, docs/runner.md; on Windows from a mirror with DXVK, docs/windows.md).
    pub strata: bool,
}

/// A site missing maps can be downloaded from.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum MapSite {
    /// fastdl.me (CS:S).
    Fastdl,
    /// maps.mevl2.duckdns.org (TF2).
    Tf2Archive,
    /// Momentum's own site (api.momentum-mod.org): the map's current version.
    Momentum,
    /// None known yet: the user puts the map in our folder.
    None,
}

pub const CSS: Profile = Profile {
    name: "CS:S",
    folder: "cstrike",
    lab_folder: "css",
    install: "Counter-Strike Source",
    install_env: "CSS_DIR",
    exe_linux: "cstrike_linux64",
    exe_windows: "cstrike_win64.exe",
    app_id: "240",
    exe_dir_linux: "",
    exe_dir_windows: "",
    linux_script: Some("./cstrike.sh"),
    player_resource: "CCSPlayerResource",
    player: "CCSPlayer",
    origin: &["csnonlocaldata.m_vecOrigin", "cslocaldata.m_vecOrigin"],
    eye_angles: &["m_angEyeAngles"],
    teams: ["T", "CT"],
    srl_tickrate: true,
    map_site: MapSite::Fastdl,
    strata: false,
};

pub const TF2: Profile = Profile {
    name: "TF2",
    folder: "tf",
    lab_folder: "tf2",
    install: "Team Fortress 2",
    install_env: "TF2_DIR",
    exe_linux: "tf_linux64",
    exe_windows: "tf_win64.exe",
    app_id: "440",
    exe_dir_linux: "",
    exe_dir_windows: "",
    linux_script: None,
    player_resource: "CTFPlayerResource",
    player: "CTFPlayer",
    origin: &["tfnonlocaldata.m_vecOrigin", "tflocaldata.m_vecOrigin"],
    eye_angles: &["tfnonlocaldata.m_angEyeAngles", "tflocaldata.m_angEyeAngles"],
    teams: ["RED", "BLU"],
    srl_tickrate: true,
    map_site: MapSite::Tf2Archive,
    strata: false,
};

// DoD:S and HL2DM run on the same 2025 SDK 2013 branch as CS:S and TF2, so the
// layer, the clock and srl_tickrate (the TF2 build) are expected to work as
// they are. Neither has been tried yet: nothing here has
// rendered (docs/demos.md). Started like TF2, without the script.

/// Day of Defeat: Source. Its game code isn't public: the class and property
/// names follow CS:S's and TF2's pattern and need checking on a real demo
/// (`srl-render demo-players`); a wrong name shows as no players found.
pub const DODS: Profile = Profile {
    name: "DoD:S",
    folder: "dod",
    lab_folder: "dods",
    install: "Day of Defeat Source",
    install_env: "DODS_DIR",
    exe_linux: "dod_linux64",
    exe_windows: "dod_win64.exe",
    app_id: "300",
    exe_dir_linux: "",
    exe_dir_windows: "",
    linux_script: None,
    player_resource: "CDODPlayerResource",
    player: "CDODPlayer",
    origin: &["dodnonlocaldata.m_vecOrigin", "dodlocaldata.m_vecOrigin", "m_vecOrigin"],
    eye_angles: &["m_angEyeAngles", "dodnonlocaldata.m_angEyeAngles", "dodlocaldata.m_angEyeAngles"],
    teams: ["Allies", "Axis"],
    srl_tickrate: true,
    map_site: MapSite::None,
    strata: false,
};

/// Half-Life 2: Deathmatch. Names from the SDK's hl2mp_player.cpp and
/// player_resource.cpp (hl2sdk tf2 branch).
pub const HL2DM: Profile = Profile {
    name: "HL2DM",
    folder: "hl2mp",
    lab_folder: "hl2dm",
    install: "Half-Life 2 Deathmatch",
    install_env: "HL2DM_DIR",
    exe_linux: "hl2mp_linux64",
    exe_windows: "hl2mp_win64.exe",
    app_id: "320",
    exe_dir_linux: "",
    exe_dir_windows: "",
    linux_script: None,
    player_resource: "CPlayerResource",
    player: "CHL2MP_Player",
    origin: &["hl2mpnonlocaldata.m_vecOrigin", "hl2mplocaldata.m_vecOrigin"],
    eye_angles: &["hl2mpnonlocaldata.m_angEyeAngles", "hl2mplocaldata.m_angEyeAngles"],
    teams: ["Combine", "Rebels"],
    srl_tickrate: true,
    map_site: MapSite::None,
    strata: false,
};

/// Momentum Mod, the playtest (app 1802710; the public app 669270 is closed
/// during it). Its replays (.mtv) only: no demos, no players, no teams.
pub const MOMENTUM: Profile = Profile {
    name: "Momentum",
    folder: "momentum",
    lab_folder: "momentum",
    install: "Momentum Mod Playtest",
    install_env: "MOMENTUM_DIR",
    exe_linux: "momentum",
    exe_windows: "momentum.exe",
    exe_dir_linux: "bin/linux64",
    exe_dir_windows: "bin/win64",
    app_id: "1802710",
    linux_script: None,
    player_resource: "",
    player: "",
    origin: &[],
    eye_angles: &[],
    teams: ["", ""],
    srl_tickrate: false,
    map_site: MapSite::Momentum,
    strata: true,
};

pub const ALL: [&Profile; 5] = [&CSS, &TF2, &DODS, &HL2DM, &MOMENTUM];

impl Profile {
    pub fn exe(&self) -> &'static str {
        if cfg!(windows) {
            self.exe_windows
        } else {
            self.exe_linux
        }
    }

    /// The program under the install, in its folder there.
    pub fn exe_path(&self) -> PathBuf {
        if cfg!(windows) {
            Path::new(self.exe_dir_windows).join(self.exe_windows)
        } else {
            Path::new(self.exe_dir_linux).join(self.exe_linux)
        }
    }

    /// The short names of the games whose demos render, for messages ("CS:S, TF2, DoD:S, HL2DM and Momentum").
    pub fn demo_names() -> String {
        let n: Vec<&str> = ALL.iter().map(|g| g.name).collect();
        format!("{} and {}", n[..n.len() - 1].join(", "), n[n.len() - 1])
    }

    /// The game a demo was recorded in, by its header's game directory.
    pub fn of_demo(game_dir: &str) -> Option<&'static Profile> {
        ALL.into_iter().find(|p| p.folder.eq_ignore_ascii_case(game_dir))
    }

    /// The files under our game folder that load srl_tickrate on this system:
    /// Metamod's loader (which the engine takes for the game library, from
    /// <gamebin>/x64 or linux64), the Metamod build both games run (hl2dm:
    /// docs/game-folder.md), and the plugin.
    pub fn plugin_files(windows: bool) -> [String; 3] {
        let (bin, ext) = if windows { ("x64", "dll") } else { ("linux64", "so") };
        [
            format!("addons/metamod/bin/{bin}/server.{ext}"),
            format!("addons/metamod/bin/{bin}/metamod.2.hl2dm.{ext}"),
            format!("addons/srl_tickrate/srl_tickrate.{ext}"),
        ]
    }

    pub fn team_name(&self, t: i64) -> String {
        match t {
            0 => "none".into(),
            1 => "spec".into(),
            2 | 3 => self.teams[t as usize - 2].into(),
            t => t.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_of_a_demo() {
        assert_eq!(Profile::of_demo("cstrike"), Some(&CSS));
        assert_eq!(Profile::of_demo("tf"), Some(&TF2));
        assert_eq!(Profile::of_demo("dod"), Some(&DODS));
        assert_eq!(Profile::of_demo("hl2mp"), Some(&HL2DM));
        assert_eq!(Profile::of_demo("garrysmod"), None);
        assert_eq!(Profile::of_demo("momentum"), Some(&MOMENTUM));
        assert_eq!(Profile::demo_names(), "CS:S, TF2, DoD:S, HL2DM and Momentum");
        assert_eq!(HL2DM.team_name(3), "Rebels");
        assert_eq!(TF2.team_name(2), "RED");
        assert_eq!(CSS.team_name(3), "CT");
        assert_eq!(Profile::plugin_files(true)[1], "addons/metamod/bin/x64/metamod.2.hl2dm.dll");
        assert_eq!(Profile::plugin_files(false)[2], "addons/srl_tickrate/srl_tickrate.so");
    }
}

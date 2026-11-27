// What an export makes: the codec, the file type, the quality (or a size it
// stays under), the picture's height, the frame rate, 8 or 10 bits and the
// sound's bitrate.
// The presets (YouTube, Original, Size limit) are filled-in settings; any of
// it can be changed.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Codec {
    /// HEVC (H.265): smaller at the same quality.
    Hevc,
    /// H.264: plays everywhere.
    H264,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quality {
    /// The renders' quality made coarser by this many of the encoder's steps
    /// (0: the renders' own, near lossless and big; 4 steps made a 1080p60
    /// clip 60 % of the size, 8 steps 40 %).
    Steps(u8),
    /// A bitrate that keeps the file under this many MB (Discord: 10).
    Size(f64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub codec: Codec,
    /// .mp4 (starts playing at once on the web), else .mkv.
    pub mp4: bool,
    pub quality: Quality,
    /// Scaled down to this height (the width keeps the shape); None, or one
    /// not below the project's: its own size.
    pub height: Option<u32>,
    /// Frames per second; None: the project's. The timeline is drawn at these
    /// times, so a lower rate leaves frames out and a higher one repeats them.
    pub fps: Option<u32>,
    /// The sound's AAC bitrate.
    pub audio_kbit: u32,
    /// 10 bits per colour (finer steps: no banding in skies and fog), drawn
    /// in 16-bit values all the way; HEVC only, so it makes HEVC.
    pub ten_bit: bool,
}

impl Settings {
    /// For uploading (the default): H.264 .mp4, a step below the renders'
    /// quality, which the eye can't tell apart, at 60 % of the size.
    pub const YOUTUBE: Settings = Settings {
        codec: Codec::H264,
        mp4: true,
        quality: Quality::Steps(4),
        height: None,
        fps: Some(60),
        audio_kbit: 320,
        ten_bit: false,
    };
    /// For keeping or editing elsewhere: the renders' own quality, HEVC .mkv.
    pub const ORIGINAL: Settings =
        Settings { codec: Codec::Hevc, mp4: false, quality: Quality::Steps(0), ..Settings::YOUTUBE };

    /// H.264 .mp4 under `mb`.
    pub fn size(mb: f64) -> Settings {
        Settings { quality: Quality::Size(mb), audio_kbit: 128, ..Settings::YOUTUBE }
    }

    /// "youtube", "original", "size:10"; "10bit" after any of them (or alone,
    /// on YouTube's): 10 bits, HEVC.
    pub fn parse(s: &str) -> Option<Settings> {
        if let Some(preset) = s.strip_suffix("10bit") {
            let preset = preset.trim_end_matches(['+', ' ']);
            let base = if preset.is_empty() { Settings::YOUTUBE } else { Settings::parse(preset)? };
            return Some(Settings { ten_bit: true, codec: Codec::Hevc, ..base });
        }
        match s {
            "original" => Some(Settings::ORIGINAL),
            "youtube" => Some(Settings::YOUTUBE),
            _ => s.strip_prefix("size:")?.parse().ok().filter(|&mb: &f64| mb > 0.0).map(Settings::size),
        }
    }

    pub fn extension(&self) -> &'static str {
        if self.mp4 {
            "mp4"
        } else {
            "mkv"
        }
    }

    /// The renders' encoder choice for the codec (game/encoder.rs); 10 bits are HEVC's.
    pub(super) fn family(&self) -> &'static str {
        match self.codec {
            _ if self.ten_bit => "hevc",
            Codec::Hevc => "hevc",
            Codec::H264 => "h264",
        }
    }

    pub(super) fn bit_depth(&self) -> u32 {
        if self.ten_bit {
            10
        } else {
            8
        }
    }

    /// The height to scale to, when below the project's.
    pub(super) fn scale_to(&self, project_height: u32) -> Option<u32> {
        self.height.filter(|&h| h < project_height).map(|h| h / 2 * 2)
    }
}

/// The encoder's quality options (constant quality or QP, per encoder in game/encoder.rs).
const QUALITY_OPTIONS: &[&str] = &["-cq", "-crf", "-qp", "-qp_i", "-qp_p", "-qp_b", "-global_quality"];

/// The encoder's arguments with every quality number raised by `steps` (coarser, smaller).
pub(super) fn coarser(args: &str, steps: u8) -> String {
    let mut out: Vec<String> = vec![];
    for a in args.split_whitespace() {
        let after_option = out.last().is_some_and(|o| QUALITY_OPTIONS.contains(&o.as_str()));
        match a.parse::<u32>() {
            Ok(n) if after_option => out.push((n + steps as u32).min(51).to_string()),
            _ => out.push(a.to_string()),
        }
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_parse() {
        assert_eq!(Settings::parse("size:10"), Some(Settings::size(10.0)));
        assert_eq!(Settings::parse("size:0"), None);
        assert_eq!(Settings::parse("youtube").unwrap().extension(), "mp4");
        assert_eq!(Settings::parse("original").unwrap().extension(), "mkv");
        let deep = Settings::parse("original+10bit").unwrap();
        assert!(deep.ten_bit && deep.family() == "hevc" && deep.quality == Quality::Steps(0));
        assert_eq!(Settings::parse("10bit").unwrap().family(), "hevc");
        assert_eq!(Settings::parse("size:8+10bit").unwrap().quality, Quality::Size(8.0));
    }

    #[test]
    fn coarser_raises_only_quality_numbers() {
        let a = "-c:v hevc_nvenc -preset p5 -rc vbr -cq 16 -b:v 0 -maxrate 200M -bf 3";
        assert_eq!(coarser(a, 4), "-c:v hevc_nvenc -preset p5 -rc vbr -cq 20 -b:v 0 -maxrate 200M -bf 3");
        assert_eq!(coarser("-rc cqp -qp_i 16 -qp_p 17", 8), "-rc cqp -qp_i 24 -qp_p 25");
        assert_eq!(coarser("-crf 50", 4), "-crf 51");
    }

    #[test]
    fn scales_only_down() {
        let s = Settings { height: Some(720), ..Settings::ORIGINAL };
        assert_eq!(s.scale_to(1080), Some(720));
        assert_eq!(s.scale_to(720), None);
        assert_eq!(Settings { height: Some(721), ..s }.scale_to(1440), Some(720));
    }
}

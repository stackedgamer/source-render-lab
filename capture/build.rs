//! Compiles the WGSL compute shaders to SPIR-V with naga, so no external shader
//! compiler is needed.

fn main() {
    // One SPIR-V module per entry point: the direct conversion, the two
    // motion blur passes, depth of field's two, the light shafts' three and bounced light's three; the depth reads and the
    // effects worked out from it.
    // A module may be several files, joined in order (bounce.wgsl uses nv12.wgsl's bindings, weather.wgsl, settled.wgsl, decor.wgsl, overcast.wgsl and falling.wgsl depth.wgsl's).
    // Path trails are drawn (trail.wgsl: a vertex and two fragment stages).
    let shaders: [(&[&str], &[&str]); 3] = [
        (
            &["shaders/nv12.wgsl", "shaders/bounce.wgsl"],
            &[
                "main",
                "accumulate",
                "resolve",
                "dof_down",
                "dof_gather",
                "shaft_mask",
                "shaft_long",
                "shaft_short",
                "bounce_down",
                "bounce_gather",
                "bounce_smooth",
            ],
        ),
        (
            &[
                "shaders/depth.wgsl",
                "shaders/weather.wgsl",
                "shaders/settled.wgsl",
                "shaders/decor.wgsl",
                "shaders/overcast.wgsl",
                "shaders/falling.wgsl",
            ],
            &["depth_ms", "depth_one", "follow", "look_at", "plain_keep", "snow_pixels"],
        ),
        (&["shaders/trail.wgsl", "shaders/tag.wgsl"], &["vs", "fs_ms", "fs_one", "vs_tag", "fs_tag_ms", "fs_tag_one"]),
    ];
    for (paths, entries) in shaders {
        let mut src = String::new();
        for path in paths {
            println!("cargo:rerun-if-changed={path}");
            src += &std::fs::read_to_string(path).unwrap();
        }
        let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        let info =
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::IMMEDIATES)
                .validate(&module)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        for entry in entries {
            let stage = module.entry_points.iter().find(|e| e.name == *entry).map(|e| e.stage).unwrap();
            let pipeline = naga::back::spv::PipelineOptions { shader_stage: stage, entry_point: (*entry).into() };
            let words =
                naga::back::spv::write_vec(&module, &info, &naga::back::spv::Options::default(), Some(&pipeline))
                    .unwrap();
            let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join(format!("{entry}.spv"));
            std::fs::write(out, words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        }
    }
}

//! Compile with the host Windows SDK compiler. The overlay only embeds DXBC.
use std::{env, fs, path::PathBuf};
use windows::{
    core::{s, Result, PCSTR},
    Win32::Graphics::Direct3D::Fxc::D3DCompile,
};

pub fn build() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (file, entries) in [
        (
            "vision",
            &[
                "redAreas",
                "recheck",
                "selection",
                "crest",
                "refine",
                "modal",
                "locateBar",
                "hudBottom",
                "hudMap",
                "hud",
                "dividers",
                "alignBar",
                "rails",
                "skills",
                // Only test binaries embed instrumented entry points.
                "skillProfile",
                "skillOffsetProfile",
                "skillBaseline",
                "xboxPrompts",
            ][..],
        ),
        ("whispers", &["main"][..]),
        ("slot_probe", &["slotEdges", "slotCorners"][..]),
        ("card_probe", &["cardSamples", "cardRails", "cardPairs"][..]),
        ("panel_probes", &[
            "panelParagon", "panelWarplan", "panelGray", "panelResize", "panelSkills", "panelPeaks",
        ][..]),
    ] {
        let path = format!("src/capture/{file}.hlsl");
        println!("cargo:rerun-if-changed={path}");
        let source = fs::read(&path).unwrap();
        for &entry in entries {
            let bytes = compile(&source, entry).unwrap_or_else(|e| panic!("{path} {entry}: {e}"));
            let name = if entry == "main" { file } else { entry };
            fs::write(out.join(format!("{name}.cso")), bytes).unwrap();
        }
    }
}

fn compile(source: &[u8], entry: &str) -> Result<Vec<u8>> {
    let name = std::ffi::CString::new(entry).unwrap();
    let (mut code, mut error) = (None, None);
    unsafe {
        let status = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            None,
            None,
            None,
            PCSTR(name.as_ptr().cast()),
            s!("cs_5_0"),
            0,
            0,
            &mut code,
            Some(&mut error),
        );
        if let (Err(e), Some(msg)) = (&status, error) {
            let bytes =
                std::slice::from_raw_parts(msg.GetBufferPointer().cast(), msg.GetBufferSize());
            return Err(windows::core::Error::new(
                e.code(),
                String::from_utf8_lossy(bytes).as_ref(),
            ));
        }
        status?;
        let bytes = code.unwrap();
        Ok(
            std::slice::from_raw_parts(bytes.GetBufferPointer().cast(), bytes.GetBufferSize())
                .to_vec(),
        )
    }
}

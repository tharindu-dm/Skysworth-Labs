use std::env;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

fn generate_tray_icon() {
    let icon_path = Path::new("../../packaging/icons/32.png");
    println!("cargo:rerun-if-changed={}", icon_path.display());

    let file = File::open(icon_path).expect("failed to open packaging/icons/32.png");
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().expect("failed to read PNG header");
    let mut buf = vec![0; reader.output_buffer_size().expect("PNG buffer size overflow")];
    let info = reader.next_frame(&mut buf).expect("failed to decode PNG frame");
    let pixels = &buf[..info.buffer_size()];

    let mut argb = Vec::with_capacity((info.width * info.height * 4) as usize);
    match info.color_type {
        png::ColorType::Rgba => {
            for px in pixels.as_chunks::<4>().0 {
                argb.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
            }
        }
        png::ColorType::Rgb => {
            for px in pixels.as_chunks::<3>().0 {
                argb.extend_from_slice(&[255, px[0], px[1], px[2]]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in pixels.as_chunks::<2>().0 {
                argb.extend_from_slice(&[px[1], px[0], px[0], px[0]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in pixels {
                argb.extend_from_slice(&[255, g, g, g]);
            }
        }
        other => panic!("unsupported PNG color type: {other:?}"),
    }

    let out_dir = env::var_os("OUT_DIR").expect("OUT_DIR not set");
    let out_path = Path::new(&out_dir).join("tray_icon.rs");
    let code = format!(
        "pub const ICON_WIDTH: i32 = {};\npub const ICON_HEIGHT: i32 = {};\npub const ICON_ARGB: &[u8] = &{:?};\n",
        info.width, info.height, argb
    );
    fs::write(out_path, code).expect("failed to write tray_icon.rs");
}

fn main() {
    generate_tray_icon();
    tauri_build::build()
}

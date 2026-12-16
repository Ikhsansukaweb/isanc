use std::fs::File;
use std::io::Cursor;

pub fn get_embedded_asset(name: &str) -> Option<&'static [u8]> {
    match name {
        "fonts/Baloo2.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/Baloo2.ttf")),
        "fonts/BubblegumSans.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/BubblegumSans.ttf")),
        "fonts/CascadiaCode.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/CascadiaCode.ttf")),
        "fonts/Fredoka.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/Fredoka.ttf")),
        "fonts/icons-nf.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/icons-nf.ttf")),
        "fonts/Inter-Regular.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/Inter-Regular.ttf")),
        "fonts/Inter-SemiBold.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/Inter-SemiBold.ttf")),
        "fonts/LilitaOne-Regular.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/LilitaOne-Regular.ttf")),
        "fonts/Sniglet-ExtraBold.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/Sniglet-ExtraBold.ttf")),
        "fonts/VarelaRound-Regular.ttf" => Some(include_bytes!("../../../native-ui/assets/fonts/VarelaRound-Regular.ttf")),
        "images/isanc_hero.png" => Some(include_bytes!("../../../native-ui/assets/images/isanc_hero.png")),
        "images/isanc_logo.png" => Some(include_bytes!("../../../native-ui/assets/images/isanc_logo.png")),
        "textures/blocks_atlas.png" => Some(include_bytes!("../../../native-ui/assets/textures/blocks_atlas.png")),
        _ => None,
    }
}

pub fn decode_png_bytes(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let w = info.width;
    let h = info.height;
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for chunk in raw.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((rgba, w, h))
}

pub fn decode_png_file(path: &str) -> Option<(Vec<u8>, u32, u32)> {
    let mut file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes).ok()?;
    decode_png_bytes(&bytes)
}

pub fn decode_embedded_png(name: &str) -> Option<(Vec<u8>, u32, u32)> {
    let bytes = get_embedded_asset(name)?;
    decode_png_bytes(bytes)
}

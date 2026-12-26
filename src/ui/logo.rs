use eframe::egui::{ColorImage, IconData};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Resolvers, Tree};

const LOGO_SVG: &[u8] = include_bytes!("../../others/logo.svg");
const LOGO_BW_SVG: &str = include_str!("../../others/logo-bw.svg");

/// Rasterizes arbitrary SVG bytes into RGBA pixels of `size x size`.
fn render_svg_rgba(svg_bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    let opt = Options::default();
    let resolvers = Resolvers::default();
    let tree = Tree::from_data(svg_bytes, &opt, &resolvers).ok()?;
    let mut pixmap = Pixmap::new(size, size)?;
    let tree_size = tree.size();
    let sx = size as f32 / tree_size.width();
    let sy = size as f32 / tree_size.height();
    let scale = sx.min(sy);
    let tx = (size as f32 - tree_size.width() * scale) * 0.5;
    let ty = (size as f32 - tree_size.height() * scale) * 0.5;
    let transform = Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap.take())
}

pub fn load_window_icon() -> Option<IconData> {
    let size = 64u32;
    let rgba = render_svg_rgba(LOGO_SVG, size)?;
    Some(IconData {
        rgba,
        width: size,
        height: size,
    })
}

/// Rasterizes either the default gradient `logo.svg` (when `tint` is `None`)
/// or `logo-bw.svg` recolored to `#RRGGBB` (when `tint` is `Some([r, g, b])`).
pub fn load_logo_image_tinted(tint: Option<[u8; 3]>) -> Option<ColorImage> {
    let size = 64u32;
    let rgba = match tint {
        Some([r, g, b]) => {
            let hex = format!("#{r:02x}{g:02x}{b:02x}");
            let tinted_svg = LOGO_BW_SVG.replace("#111111", &hex);
            render_svg_rgba(tinted_svg.as_bytes(), size)?
        }
        None => render_svg_rgba(LOGO_SVG, size)?,
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [size as usize, size as usize],
        &rgba,
    ))
}

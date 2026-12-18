//! Agent logos (`public/agents/*.svg`, `AgentLogo`) rasterized with resvg: GPUI's `svg()`
//! draws one colour, and the logos are multi-coloured. Images are cached per agent, theme,
//! device-pixel size and rotation step (the working logo turns).
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use bloom_logic::agent_alerts::Agent;
use gpui::RenderImage;
use resvg::{tiny_skia, usvg};

/// Rotation steps of a full turn (5° each).
pub const ROTATION_STEPS: u32 = 72;

const CLAUDE: &[u8] = include_bytes!("../../../../../../../public/agents/claude.svg");
const CODEX: &[u8] = include_bytes!("../../../../../../../public/agents/codex.svg");
const CODEX_LIGHT: &[u8] = include_bytes!("../../../../../../../public/agents/codex-light.svg");
const OPENCODE: &[u8] = include_bytes!("../../../../../../../public/agents/opencode.svg");
const OPENCODE_LIGHT: &[u8] =
    include_bytes!("../../../../../../../public/agents/opencode-light.svg");

/// The SVG for an agent; light themes use the dark-on-light variants (Claude has one logo).
pub fn source(agent: Agent, light: bool) -> &'static [u8] {
    match (agent, light) {
        (Agent::Claude, _) => CLAUDE,
        (Agent::Codex, false) => CODEX,
        (Agent::Codex, true) => CODEX_LIGHT,
        (Agent::Opencode, false) => OPENCODE,
        (Agent::Opencode, true) => OPENCODE_LIGHT,
    }
}

type Key = (Agent, bool, u32, u32);
type TreeCache = HashMap<(Agent, bool), Option<Arc<usvg::Tree>>>;

thread_local! {
    static TREES: RefCell<TreeCache> = RefCell::new(HashMap::new());
    static IMAGES: RefCell<HashMap<Key, Option<Arc<RenderImage>>>> = RefCell::new(HashMap::new());
}

fn tree(agent: Agent, light: bool) -> Option<Arc<usvg::Tree>> {
    TREES.with(|t| {
        t.borrow_mut()
            .entry((agent, light))
            .or_insert_with(|| {
                usvg::Tree::from_data(source(agent, light), &usvg::Options::default())
                    .map(Arc::new)
                    .map_err(|e| eprintln!("bloom: agent logo: {e}"))
                    .ok()
            })
            .clone()
    })
}

/// Rasterizes `svg` into a `px`×`px` square (contained, centred), turned by `degrees`
/// around the centre. Returns straight-alpha BGRA, as GPUI's `RenderImage` expects.
pub fn rasterize(svg: &usvg::Tree, px: u32, degrees: f32) -> Option<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let size = svg.size();
    let fit = px as f32 / size.width().max(size.height());
    let (w, h) = (size.width() * fit, size.height() * fit);
    let c = px as f32 / 2.;
    let transform = tiny_skia::Transform::from_rotate_at(degrees, c, c)
        .pre_translate((px as f32 - w) / 2., (px as f32 - h) / 2.)
        .pre_scale(fit, fit);
    resvg::render(svg, transform, &mut pixmap.as_mut());
    let mut data = pixmap.take();
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let a = pixel[3];
        if a > 0 && a < 255 {
            let f = 255. / a as f32;
            for c in &mut pixel[..3] {
                *c = (*c as f32 * f).round().min(255.) as u8;
            }
        }
    }
    Some(data)
}

/// The logo at `px` device pixels, turned by `step` of [`ROTATION_STEPS`].
pub fn image(agent: Agent, light: bool, px: u32, step: u32) -> Option<Arc<RenderImage>> {
    let px = px.clamp(8, 256);
    let step = step % ROTATION_STEPS;
    let key = (agent, light, px, step);
    if let Some(hit) = IMAGES.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let made = tree(agent, light).and_then(|t| {
        let degrees = step as f32 * 360. / ROTATION_STEPS as f32;
        let data = rasterize(&t, px, degrees)?;
        let buffer = image::RgbaImage::from_raw(px, px, data)?;
        Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
    });
    IMAGES.with(|c| c.borrow_mut().insert(key, made.clone()));
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_logo_parses_and_draws() {
        for agent in [Agent::Claude, Agent::Codex, Agent::Opencode] {
            for light in [false, true] {
                let t = usvg::Tree::from_data(source(agent, light), &usvg::Options::default())
                    .expect("logo parses");
                let data = rasterize(&t, 32, 0.).expect("rasterizes");
                assert_eq!(data.len(), 32 * 32 * 4);
                assert!(
                    data.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
                    "{agent:?} is blank"
                );
            }
        }
    }

    #[test]
    fn rotation_keeps_the_logo_inside() {
        let t = usvg::Tree::from_data(CLAUDE, &usvg::Options::default()).unwrap();
        let a = rasterize(&t, 24, 0.).unwrap();
        let b = rasterize(&t, 24, 45.).unwrap();
        assert_ne!(a, b);
        assert!(b.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}

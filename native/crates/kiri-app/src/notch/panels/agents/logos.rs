//! Agent logos (`public/agents/*.svg`, `AgentLogo`). The logos are multi-coloured, so they
//! are not icons: Rune's SVG rasterizer (`rune::image::svg_rgba`, full colour) draws them
//! into pixels, cached per agent, theme and device-pixel size. The working logo turns with a
//! Rune loop (`El::looping`), so no rotated copies are kept.
use std::cell::RefCell;
use std::collections::HashMap;

use kiri_logic::agent_alerts::Agent;
use rune::{el, El, LoopSpec, Pixels, SurfaceFit};

const CLAUDE: &[u8] = include_bytes!("../../../../../../../public/agents/claude.svg");
const CODEX: &[u8] = include_bytes!("../../../../../../../public/agents/codex.svg");
const CODEX_LIGHT: &[u8] = include_bytes!("../../../../../../../public/agents/codex-light.svg");
const OPENCODE: &[u8] = include_bytes!("../../../../../../../public/agents/opencode.svg");
const OPENCODE_LIGHT: &[u8] =
    include_bytes!("../../../../../../../public/agents/opencode-light.svg");

/// One turn of the working logo (`agent-logo-spin`, 3.6 s).
const SPIN_PERIOD: f64 = 3.6;
/// OpenCode's rectangular mark pulses instead (3 s, down to 65 %).
const PULSE_PERIOD: f64 = 3.0;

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

type Key = (Agent, bool, u32);

thread_local! {
    static IMAGES: RefCell<HashMap<Key, Option<Pixels>>> = RefCell::new(HashMap::new());
}

/// Rasterizes `svg` to straight-alpha RGBA, its longer side `px` device pixels.
pub fn rasterize(svg: &[u8], px: u32) -> Option<(u32, u32, Vec<u8>)> {
    rune::image::svg_rgba(svg, px)
        .map_err(|e| eprintln!("kiri: agent logo: {e:?}"))
        .ok()
}

/// The logo at `px` device pixels.
pub fn pixels(agent: Agent, light: bool, px: u32) -> Option<Pixels> {
    let px = px.clamp(8, 256);
    let key = (agent, light, px);
    if let Some(hit) = IMAGES.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let made =
        rasterize(source(agent, light), px).map(|(w, h, rgba)| Pixels::from_rgba(w, h, rgba));
    IMAGES.with(|c| c.borrow_mut().insert(key, made.clone()));
    made
}

/// The logo as a `size`-point square drawn at `device` pixels per point; `working` turns it
/// (OpenCode's pulses).
pub fn logo(agent: Agent, light: bool, size: f32, device: f32, working: bool) -> El {
    let px = (size * device).round() as u32;
    let mut e = el().size(size, size);
    if let Some(pixels) = pixels(agent, light, px) {
        e = e.pixels_fit(&pixels, SurfaceFit::Fit);
    }
    if working {
        // A working indicator: it keeps moving under reduced motion, as legacy did.
        e = if agent == Agent::Opencode {
            e.looping(LoopSpec::opacity(PULSE_PERIOD, 0., 0.65, 1.).essential(true))
        } else {
            e.looping(LoopSpec::rotation(SPIN_PERIOD).essential(true))
        };
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_logo_parses_and_draws() {
        for agent in [Agent::Claude, Agent::Codex, Agent::Opencode] {
            for light in [false, true] {
                let (w, h, data) = rasterize(source(agent, light), 32).expect("rasterizes");
                assert_eq!(data.len(), (w * h * 4) as usize);
                assert!(w.max(h) == 32, "{agent:?}: {w}×{h}");
                assert!(
                    data.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
                    "{agent:?} is blank"
                );
            }
        }
    }

    #[test]
    fn logos_keep_their_colours() {
        // Rune's rasterizer is multi-colour: OpenCode's two greys and Claude's orange survive.
        let opaque = |agent, light| {
            let (_, _, data) = rasterize(source(agent, light), 64).unwrap();
            data.as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] == 255)
                .map(|p| (p[0] / 16, p[1] / 16, p[2] / 16))
                .collect::<HashSet<_>>()
        };
        let opencode = opaque(Agent::Opencode, false);
        assert!(opencode.len() >= 2, "{opencode:?}");
        let claude = opaque(Agent::Claude, false);
        assert!(claude.iter().any(|&(r, g, b)| r > g && g > b), "{claude:?}");
    }
}

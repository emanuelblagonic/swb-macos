//! The graphics card of macOS for the picture of the window (ADR 0187): the
//! textures and pictures of `swb_paint::scene` for `swb_macos::Compositor`, which
//! knows nothing of pages.

use swb_layout::Rect;
use swb_macos as card;
use swb_paint::PixelRect;
use swb_paint::scene::{
    Backdrop, ColorStep, FilterStep, Picture, PictureClip, Quad, Step, TextureId, Textures,
};

/// The textures of a compositor.
pub(super) struct Card<'a>(pub(super) &'a mut card::Compositor);

impl Textures for Card<'_> {
    fn create(&mut self, id: TextureId, width: u32, height: u32) -> bool {
        self.0
            .create(id, width, height)
            .inspect_err(|e| log::warn!("no texture: {e}"))
            .is_ok()
    }

    fn write(&mut self, id: TextureId, at: PixelRect, pixels: &[u8], stride: usize) {
        let area = card::PixelArea {
            x: at.x,
            y: at.y,
            width: at.width,
            height: at.height,
        };
        self.0.write(id, area, pixels, stride);
    }

    fn remove(&mut self, id: TextureId) {
        self.0.remove(id);
    }
}

/// `picture` for the compositor, on white.
pub(super) fn frame_of(picture: &Picture) -> card::Picture {
    let mut steps = Vec::with_capacity(picture.steps.len());
    // The open groups: the place of their `Push`, and what they draw on.
    let mut open: Vec<(usize, Option<Rect>)> = Vec::new();
    for step in &picture.steps {
        let drawn = match step {
            Step::Quad(quad) => {
                steps.push(card::Step::Quad(quad_of(quad)));
                let drawn = quad.matrix.map_visible(&quad.source);
                drawn.intersection(&quad.clip.rect)
            }
            Step::Backdrop(backdrop) => {
                steps.push(card::Step::Backdrop(backdrop_of(backdrop)));
                backdrop.rect.intersection(&backdrop.clip.rect)
            }
            Step::Push => {
                open.push((steps.len(), None));
                let bounds = card::TargetArea {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                };
                steps.push(card::Step::Push { bounds });
                continue;
            }
            Step::Pop(opacity) => {
                let Some((push, drawn)) = open.pop() else {
                    continue;
                };
                let area = area_of(drawn.unwrap_or_default());
                if let Some(card::Step::Push { bounds }) = steps.get_mut(push) {
                    *bounds = area;
                }
                let (width, height) = (picture.size.0 as i32, picture.size.1 as i32);
                steps.push(card::Step::Pop {
                    opacity: *opacity,
                    clip: card::Clip {
                        rect: [0, 0, width, height],
                        rounded: Vec::new(),
                    },
                });
                drawn
            }
        };
        if let (Some((_, all)), Some(drawn)) = (open.last_mut(), drawn) {
            *all = Some(all.map_or(drawn, |all| all.union(&drawn)));
        }
    }
    card::Picture {
        size: picture.size,
        background: [1.0; 3],
        steps,
    }
}

/// Left, top, right, bottom in whole px around `r`.
fn edges_of(r: Rect) -> [i32; 4] {
    [
        r.x.floor() as i32,
        r.y.floor() as i32,
        r.right().ceil() as i32,
        r.bottom().ceil() as i32,
    ]
}

fn area_of(r: Rect) -> card::TargetArea {
    let [x, y, right, bottom] = edges_of(r);
    let length = |from: i32, to: i32| to.saturating_sub(from).max(0) as u32;
    card::TargetArea {
        x,
        y,
        width: length(x, right),
        height: length(y, bottom),
    }
}

fn clip_of(clip: &PictureClip) -> card::Clip {
    let rounded = clip.rounded.iter().map(|(rect, radii)| card::RoundedBox {
        rect: [rect.x, rect.y, rect.right(), rect.bottom()],
        radii: *radii,
    });
    card::Clip {
        rect: edges_of(clip.rect),
        rounded: rounded.collect(),
    }
}

fn quad_of(quad: &Quad) -> card::Quad {
    let (s, m) = (quad.source, quad.matrix);
    card::Quad {
        texture: quad.texture,
        source: [s.x, s.y, s.width, s.height],
        matrix: [m.a, m.c, m.e, m.b, m.d, m.f, m.g, m.h, m.i],
        opacity: quad.opacity,
        clip: clip_of(&quad.clip),
        nearest: false,
    }
}

fn backdrop_of(backdrop: &Backdrop) -> card::Backdrop {
    let steps = backdrop.filter.iter().map(|step| match step {
        FilterStep::Blur(deviation) => card::FilterStep::Blur(*deviation),
        FilterStep::Colors(colors) => {
            let colors = colors.iter().map(|color| match *color {
                ColorStep::Linear { slope, intercept } => {
                    card::ColorStep::Linear { slope, intercept }
                }
                ColorStep::Matrix(m) => card::ColorStep::Matrix(m),
                ColorStep::Opacity(o) => card::ColorStep::Opacity(o),
            });
            card::FilterStep::Colors(colors.collect())
        }
    });
    card::Backdrop {
        rect: edges_of(backdrop.rect),
        steps: steps.collect(),
        opacity: backdrop.opacity,
        clip: clip_of(&backdrop.clip),
        below: backdrop.below,
    }
}

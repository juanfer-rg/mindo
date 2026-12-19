//! Small drawings of what each mode does: two monitors by two workspaces.

use gtk::{cairo, prelude::*};
use mindo_core::Mode;

type Colour = (f64, f64, f64);

struct Scene {
    sky: [Colour; 2],
    sun: Colour,
    far: Colour,
    near: Colour,
}

const SUNSET: Scene = Scene {
    sky: [(0.96, 0.64, 0.38), (0.94, 0.45, 0.33)],
    sun: (1.0, 0.90, 0.72),
    far: (0.49, 0.18, 0.30),
    near: (0.31, 0.12, 0.23),
};
const NIGHT: Scene = Scene {
    sky: [(0.25, 0.19, 0.42), (0.48, 0.25, 0.55)],
    sun: (0.93, 0.85, 0.80),
    far: (0.12, 0.11, 0.28),
    near: (0.07, 0.06, 0.17),
};
const FOREST: Scene = Scene {
    sky: [(0.92, 0.90, 0.64), (0.71, 0.88, 0.69)],
    sun: (0.99, 0.96, 0.80),
    far: (0.18, 0.61, 0.38),
    near: (0.09, 0.40, 0.29),
};
const MIST: Scene = Scene {
    sky: [(0.73, 0.78, 0.82), (0.56, 0.66, 0.72)],
    sun: (0.95, 0.95, 0.88),
    far: (0.27, 0.36, 0.44),
    near: (0.16, 0.23, 0.30),
};

pub fn mode(mode: Mode) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder().content_height(76).hexpand(true).build();
    area.set_draw_func(move |_, context, width, height| {
        let scenes = match mode {
            Mode::Workspace => [&SUNSET, &SUNSET, &FOREST, &FOREST],
            Mode::Monitor => [&SUNSET, &NIGHT, &SUNSET, &NIGHT],
            Mode::Combined => [&SUNSET, &NIGHT, &FOREST, &MIST],
        };
        let gap = 4.0;
        let (width, height) = ((f64::from(width) - gap) / 2.0, (f64::from(height) - gap) / 2.0);
        for (i, scene) in scenes.into_iter().enumerate() {
            let (column, row) = ((i % 2) as f64, (i / 2) as f64);
            let _ = context.save();
            context.translate(column * (width + gap), row * (height + gap));
            // Without a drawing the name of the mode is still there.
            let _ = draw(context, scene, width, height);
            let _ = context.restore();
        }
    });
    area
}

fn draw(
    context: &cairo::Context,
    scene: &Scene,
    width: f64,
    height: f64,
) -> Result<(), cairo::Error> {
    use std::f64::consts::PI;
    let radius = 3.0;
    let corners = [(width - radius, radius), (width - radius, height - radius)];
    let corners = [corners[0], corners[1], (radius, height - radius), (radius, radius)];
    for (i, (x, y)) in corners.into_iter().enumerate() {
        let start = PI / 2.0 * (i as f64 - 1.0);
        context.arc(x, y, radius, start, start + PI / 2.0);
    }
    context.clip();

    let sky = cairo::LinearGradient::new(0.0, 0.0, 0.0, height);
    for (at, (r, g, b)) in [0.0, 1.0].into_iter().zip(scene.sky) {
        sky.add_color_stop_rgb(at, r, g, b);
    }
    context.set_source(&sky)?;
    context.paint()?;
    let fill = |(r, g, b): Colour, shape: &[(f64, f64)]| {
        context.set_source_rgb(r, g, b);
        for (x, y) in shape {
            context.line_to(x * width, y * height);
        }
        context.close_path();
        context.fill()
    };
    let (r, g, b) = scene.sun;
    context.set_source_rgb(r, g, b);
    context.arc(width * 0.72, height * 0.2, height * 0.14, 0.0, 2.0 * PI);
    context.fill()?;
    let far = [(0.0, 1.0), (0.0, 0.72), (0.2, 0.42), (0.3, 0.55), (0.46, 0.2)];
    let far = [&far[..], &[(0.65, 0.65), (0.8, 0.45), (1.0, 0.78), (1.0, 1.0)]].concat();
    fill(scene.far, &far)?;
    fill(scene.near, &[(0.0, 1.0), (0.0, 0.9), (0.3, 0.8), (0.6, 0.92), (1.0, 0.84), (1.0, 1.0)])
}

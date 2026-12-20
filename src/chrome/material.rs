//! Analytic material from the supplied Luminary design kit. Only the trusted
//! browser wallpaper is sampled; no web pixels, framebuffer readback or OS capture.
use super::Palette;
use egui::{Color32, Pos2, Rect, Shape, Ui, Vec2, epaint::Mesh};

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

fn bell(v: f32, width: f32) -> f32 { (-0.5 * (v / width).powi(2)).exp() }

// Dew: a near-neutral flat field. A small luminance change is the only
// background variation; no coloured ribbons or full-window glass gradients.
pub(super) fn wallpaper(p: &Palette, x: f32, y: f32) -> Color32 {
    let light = (0.65*x+0.35*y).clamp(0.0,1.0);
    mix(p.background,p.ambient,light*0.65)
}

fn sample(p: &Palette, screen: Rect, pos: Pos2) -> Color32 {
    wallpaper(p, (pos.x-screen.left())/screen.width().max(1.0),
        (pos.y-screen.top())/screen.height().max(1.0))
}

pub(super) fn background(ui: &Ui, p: &Palette) {
    let r = ui.max_rect();
    if !r.is_positive() { return; }
    const X: u32 = 12;
    const Y: u32 = 8;
    let mut mesh = Mesh::default();
    for row in 0..=Y {
        let y = row as f32 / Y as f32;
        for col in 0..=X {
            let x = col as f32 / X as f32;
            mesh.colored_vertex(Pos2::new(r.left()+x*r.width(), r.top()+y*r.height()),wallpaper(p,x,y));
        }
    }
    triangles(&mut mesh, X, Y);
    ui.painter().add(Shape::mesh(mesh));
}

fn triangles(mesh: &mut Mesh, x: u32, y: u32) {
    for row in 0..y {
        for col in 0..x {
            let a = row*(x+1)+col;
            mesh.add_triangle(a,a+1,a+x+2);
            mesh.add_triangle(a,a+x+2,a+x+1);
        }
    }
}

// Dew optics: high-transmission centre and a narrow, directional meniscus.
// The signed distance confines refraction to the edge of the droplet.
fn bend(normal: Vec2, distance: f32) -> Vec2 {
    let edge = (1.0-distance.max(0.0)/8.0).clamp(0.0,1.0);
    normal * (3.0*edge*edge)
}

pub(super) fn surface(p: &Palette, screen: Rect, rect: Rect, radius: f32, active: bool) -> Shape {
    if !rect.is_positive() { return Shape::Noop; }
    let radius = radius.min(rect.width()*0.5).min(rect.height()*0.5);
    let x_count = (rect.width()/10.0).ceil().clamp(8.0,64.0) as u32;
    let middle_rows = ((rect.height()-2.0*radius)/10.0).ceil().clamp(1.0,48.0) as u32;
    let corner_rows = 8;
    let y_count = middle_rows + 2*corner_rows;
    let mut mesh = Mesh::default();
    let dark = p.ink.r() > 200;
    for row in 0..=y_count {
        let offset = if row <= corner_rows {
            let angle = (row as f32/corner_rows as f32)*std::f32::consts::FRAC_PI_2;
            radius*(1.0-angle.cos())
        } else if row >= corner_rows+middle_rows {
            let angle = ((y_count-row) as f32/corner_rows as f32)*std::f32::consts::FRAC_PI_2;
            rect.height()-radius*(1.0-angle.cos())
        } else {
            radius+(rect.height()-2.0*radius)*(row-corner_rows) as f32/middle_rows as f32
        };
        let v = offset/rect.height();
        let y = rect.top()+offset;
        let dy = (radius - (y-rect.top()).min(rect.bottom()-y)).max(0.0);
        let inset = radius - (radius*radius-dy*dy).max(0.0).sqrt();
        for col in 0..=x_count {
            let u = col as f32/x_count as f32;
            let pos = Pos2::new(rect.left()+inset+u*(rect.width()-2.0*inset),y);
            let d = pos-rect.center();
            let inner = rect.size()*0.5-Vec2::splat(radius);
            let q = Vec2::new(d.x.abs()-inner.x,d.y.abs()-inner.y);
            let outside = Vec2::new(q.x.max(0.0),q.y.max(0.0));
            let dist = outside.length()+q.x.max(q.y).min(0.0)-radius;
            let normal = if outside.length_sq()>0.0001 {
                Vec2::new(outside.x*d.x.signum(),outside.y*d.y.signum()).normalized()
            } else if q.x>q.y { Vec2::new(d.x.signum(),0.0) } else { Vec2::new(0.0,d.y.signum()) };
            let edge = (1.0-(-dist).max(0.0)/8.0).clamp(0.0,1.0);
            let source = pos-bend(normal,-dist);
            let mut color = sample(p,screen,source);
            for offset in [Vec2::new(4.0,0.0),Vec2::new(-4.0,0.0),Vec2::new(0.0,4.0),Vec2::new(0.0,-4.0)] {
                color = mix(color,sample(p,screen,source+offset),0.20);
            }
            color = mix(color,p.glass,if active {0.62} else {0.38});
            let light = if dark {Color32::from_rgb(222,232,245)} else {Color32::WHITE};
            let shade = if dark {Color32::from_rgb(15,18,23)} else {Color32::from_rgb(145,158,174)};
            // A directional reflection on the upper-left rim and subtle
            // opposing dark rim, like the meniscus of a water droplet.
            let grazing = (-0.75*normal.y-0.45*normal.x).clamp(0.0,1.0);
            let opposite = (0.75*normal.y+0.45*normal.x).clamp(0.0,1.0);
            color = mix(color,light,edge.powi(3)*(0.12+0.32*grazing));
            color = mix(color,shade,edge.powi(3)*opposite*0.18);
            if active { color = mix(color,p.accent,0.035*edge*bell(u-0.23,0.24)); }
            // Real premultiplied alpha blending over the trusted chrome.
            color = color.gamma_multiply(0.80 + 0.16*edge);
            mesh.colored_vertex(pos,color);
        }
    }
    triangles(&mut mesh,x_count,y_count);
    Shape::mesh(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dew_refraction_is_local_and_bounded() {
        let n = Vec2::new(1.0,0.0);
        assert_eq!(bend(n,0.0),Vec2::new(3.0,0.0));
        assert_eq!(bend(n,8.0),Vec2::ZERO);
        assert!(bend(n,4.0).length() < 3.0);
    }

    #[test]
    fn wallpaper_is_opaque_and_responds_to_position() {
        for dark in [false,true] {
            let p = Palette::new(dark);
            let a = wallpaper(&p,0.2,0.3);
            let b = wallpaper(&p,0.8,0.7);
            assert_eq!(a.a(),255);
            assert_ne!(a,b);
        }
    }
}

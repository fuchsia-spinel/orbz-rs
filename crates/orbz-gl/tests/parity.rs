//! The hardware renderer must draw what the software rasterizer draws (up to texture filtering).
//! Skips quietly where no OpenGL context can be created (CI without a GPU or Mesa).

use orbz_gfx::Image;
use orbz_world::math::*;
use orbz_world::raster::*;
use orbz_world::terrain::*;

fn cam() -> Camera {
    Camera { xf: Xform::from_axis_angle(v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), 0.0), fov: 90f32.to_radians(), near: 0.1, far: 500.0 }
}

fn checker(a: [u8; 4], b: [u8; 4]) -> Texture {
    let mut img = Image::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            img.set(x, y, if (x / 16 + y / 16) % 2 == 0 { a } else { b });
        }
    }
    Texture::new(img)
}

fn quad<'a>(b: &mut Batch<'a>, t: &'a dyn Shader, x0: f32, x1: f32, z0: f32, z1: f32, y: f32, blend: Blend) {
    let l = [1.0; 3];
    b.quad(t, [vert(v3(x0, y, z1), 0.0, 0.0, l), vert(v3(x1, y, z1), 1.0, 0.0, l), vert(v3(x1, y, z0), 1.0, 1.0, l), vert(v3(x0, y, z0), 0.0, 1.0, l)], blend);
}

/// (mean absolute error per channel, share of pixels off by more than 48)
fn compare(a: &[u8], b: &[u8]) -> (f32, f32) {
    let (mut sum, mut bad) = (0u64, 0usize);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let mut worst = 0;
        for i in 0..3 {
            let d = (p[i] as i32 - q[i] as i32).unsigned_abs();
            sum += d as u64;
            worst = worst.max(d);
        }
        if worst > 48 {
            bad += 1;
        }
    }
    let n = a.len() / 4;
    (sum as f32 / (n * 3) as f32, bad as f32 / n as f32)
}

fn render_both<'a, F: Fn(&mut Batch<'a>)>(gl: &mut dyn GpuBackend, build: F, w: usize, h: usize) -> (Vec<u8>, Vec<u8>) {
    let mut sw = Batch::new(w, h, cam());
    sw.clear = [10, 20, 30];
    build(&mut sw);
    let mut r = Renderer::new(w, h);
    r.execute(&sw);
    let mut hw = Batch::new(w, h, cam());
    hw.gpu = true;
    hw.clear = [10, 20, 30];
    build(&mut hw);
    let mut out = Vec::new();
    gl.render(&hw, &mut out).expect("gl render");
    (r.color.clone(), out)
}

#[test]
fn matches_the_software_renderer() {
    let mut gl = match orbz_gl::create() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("SKIPPED: no OpenGL context here ({})", e);
            return;
        }
    };
    eprintln!("renderer: {}", gl.describe());
    let red = checker([220, 30, 30, 255], [250, 240, 60, 255]);
    let blue = Texture::solid([30, 60, 230, 255]);
    let grass = checker([40, 160, 40, 255], [20, 110, 30, 255]);
    let sky = Texture::solid([120, 170, 240, 255]);
    let mut cut = Image::filled(32, 32, [255, 255, 255, 255]);
    for y in 0..32 {
        for x in 0..32 {
            if x < 16 {
                cut.set(x, y, [255, 255, 255, 0]);
            }
        }
    }
    let cut = Texture::new(cut);
    let (sw, hw) = render_both(&mut gl, |b| {
        quad(b, &sky, -80.0, 80.0, -80.0, 80.0, 60.0, Blend::Background);
        quad(b, &grass, -20.0, 20.0, -6.0, -2.0, 12.0, Blend::Opaque);
        quad(b, &red, -6.0, 2.0, -3.0, 4.0, 10.0, Blend::Opaque);
        quad(b, &cut, -2.0, 6.0, 0.0, 6.0, 8.0, Blend::Cutout);
        quad(b, &blue, -1.0, 7.0, -4.0, 2.0, 6.0, Blend::Translucent(128));
        quad(b, &blue, -7.0, -3.0, 2.0, 5.0, 5.0, Blend::Additive);
    }, 160, 120);
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("quads: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 6.0 && bad < 0.04, "mean {mean} bad {bad}");
}

#[test]
fn fog_and_vertex_light_match() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let t = checker([200, 200, 200, 255], [90, 90, 90, 255]);
    let (sw, hw) = render_both(&mut gl, |b| {
        b.fog = Some(Fog { color: [0.5, 0.6, 0.8], near: 5.0, far: 40.0 });
        // a floor receding into the distance, darker at one edge
        let (l0, l1) = ([1.0; 3], [0.3; 3]);
        b.quad(&t, [vert(v3(-6.0, 3.0, -2.0), 0.0, 0.0, l0), vert(v3(6.0, 3.0, -2.0), 4.0, 0.0, l1), vert(v3(6.0, 60.0, -2.0), 4.0, 8.0, l1), vert(v3(-6.0, 60.0, -2.0), 0.0, 8.0, l0)], Blend::Opaque);
    }, 160, 120);
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("fog: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 10.0 && bad < 0.08, "mean {mean} bad {bad}");
}

#[test]
fn terrain_shader_matches() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    // a synthetic block: gentle hills, two materials with a diagonal alpha ramp
    let n = BLOCK * BLOCK;
    let mut d = vec![3u8];
    for i in 0..n {
        let (x, y) = ((i % BLOCK) as f32, (i / BLOCK) as f32);
        let h = ((x * 0.07).sin() * (y * 0.05).cos() * 3.0 + 4.0) * 32.0;
        d.extend_from_slice(&(h as u16).to_le_bytes());
    }
    d.extend(std::iter::repeat(0u8).take(n));
    for k in 0..8 {
        let name = if k < 2 { format!("mat{}", k) } else { String::new() };
        d.push(name.len() as u8);
        d.extend_from_slice(name.as_bytes());
    }
    d.extend((0..n).map(|i| 255 - ((i % BLOCK) as u8)));
    d.extend((0..n).map(|i| (i % BLOCK) as u8));
    let terrain = Terrain::parse(&d, v3(-64.0, 0.0, -6.0), 2.0).expect("terrain");
    let m0 = checker([60, 140, 60, 255], [40, 100, 40, 255]);
    let m1 = checker([150, 120, 80, 255], [110, 90, 60, 255]);
    let shader = TerrainShader { t: &terrain, mats: vec![&m0, &m1] };
    let light = Light { dir: v3(0.3, 0.3, -0.9).norm(), color: [0.8, 0.8, 0.7], ambient: [0.35, 0.35, 0.4] };
    let (sw, hw) = render_both(&mut gl, |b| {
        terrain.draw(b, &shader, &light);
    }, 160, 120);
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("terrain: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 14.0 && bad < 0.15, "mean {mean} bad {bad}");
}

#[test]
fn particle_blends_match() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    // a soft round sprite: opaque in the middle, clear at the rim
    let n = 32;
    let mut img = Image::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            img.set(x, y, [255, 255, 255, ((1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 255.0) as u8]);
        }
    }
    let dot = Texture::new(img);
    let ground = checker([60, 140, 60, 255], [40, 100, 40, 255]);
    let (sw, hw) = render_both(&mut gl, |b| {
        quad(b, &ground, -30.0, 30.0, -8.0, 8.0, 14.0, Blend::Opaque);
        let tint = |c: [f32; 3]| move |p: V3, u: f32, v: f32| vert(p, u, v, c);
        for (i, (blend, c)) in [(Blend::AdditiveK(255), [1.0, 0.8, 0.1]), (Blend::AlphaK(200), [0.4, 0.4, 1.0]), (Blend::AdditiveK(120), [0.2, 1.0, 0.2]), (Blend::AlphaK(90), [1.0, 1.0, 1.0])].into_iter().enumerate() {
            let x = -6.0 + i as f32 * 4.0;
            let f = tint(c);
            b.quad(&dot, [f(v3(x, 8.0, 3.0), 0.0, 0.0), f(v3(x + 5.0, 8.0, 3.0), 1.0, 0.0), f(v3(x + 5.0, 8.0, -2.0), 1.0, 1.0), f(v3(x, 8.0, -2.0), 0.0, 1.0)], blend);
        }
    }, 160, 120);
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("particles: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 6.0 && bad < 0.04, "mean {mean} bad {bad}");
}

#[test]
fn pipelined_readback_delivers_the_previous_frame() {
    let mut gl = match orbz_gl::create() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("SKIPPED: no OpenGL context here ({})", e);
            return;
        }
    };
    let red = Texture::solid([220, 30, 30, 255]);
    let blue = Texture::solid([30, 60, 230, 255]);
    fn frame<'a>(t: &'a Texture, clear: [u8; 3]) -> Batch<'a> {
        let mut b = Batch::new(64, 48, cam());
        b.gpu = true;
        b.clear = clear;
        quad(&mut b, t, -2.0, 2.0, -2.0, 2.0, 4.0, Blend::Opaque);
        b
    }
    let (fa, fb) = (frame(&red, [0, 0, 0]), frame(&blue, [0, 0, 0]));
    let (mut sync_a, mut sync_b) = (Vec::new(), Vec::new());
    gl.render(&fa, &mut sync_a).unwrap();
    gl.render(&fb, &mut sync_b).unwrap();
    assert_ne!(sync_a, sync_b);
    gl.set_async_readback(true);
    let mut out = Vec::new();
    gl.render(&fa, &mut out).unwrap(); // first frame: nothing earlier, so it waits for its own picture
    assert_eq!(out, sync_a);
    gl.render(&fb, &mut out).unwrap(); // now the picture of the frame before
    assert_eq!(out, sync_a);
    gl.render(&fb, &mut out).unwrap();
    assert_eq!(out, sync_b);
    gl.render(&fb, &mut out).unwrap();
    assert_eq!(out, sync_b);
}

#[test]
fn render_to_writes_into_a_wider_canvas() {
    let mut gl = match orbz_gl::create() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("SKIPPED: no OpenGL context here ({})", e);
            return;
        }
    };
    let red = Texture::solid([220, 30, 30, 255]);
    let mut b = Batch::new(32, 24, cam());
    b.gpu = true;
    b.clear = [0, 0, 0];
    quad(&mut b, &red, -2.0, 2.0, -2.0, 2.0, 4.0, Blend::Opaque);
    let mut flat = Vec::new();
    gl.render(&b, &mut flat).unwrap();
    for asynchronous in [false, true] {
        gl.set_async_readback(asynchronous);
        // a 50x40 canvas of 7s with the view at (10, 5)
        let mut canvas = vec![7u8; 50 * 40 * 4];
        let off = (5 * 50 + 10) * 4;
        gl.render_to(&b, &mut canvas[off..], 50).unwrap();
        for y in 0..40 {
            for x in 0..50 {
                let px = &canvas[(y * 50 + x) * 4..(y * 50 + x) * 4 + 4];
                if (10..42).contains(&x) && (5..29).contains(&y) {
                    assert_eq!(px, &flat[((y - 5) * 32 + (x - 10)) * 4..((y - 5) * 32 + (x - 10)) * 4 + 4], "asynchronous={asynchronous} at {x},{y}");
                } else {
                    assert_eq!(px, &[7, 7, 7, 7], "asynchronous={asynchronous} touched {x},{y}");
                }
            }
        }
    }
}

#[test]
fn cloud_layers_over_the_sky_match() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let sky = checker([90, 150, 255, 255], [120, 180, 255, 255]);
    // a soft cloud sprite and a fade that runs left to right through the vertex light
    let n = 32;
    let mut img = Image::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            img.set(x, y, [250, 250, 250, ((1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 255.0) as u8]);
        }
    }
    let cloud = Texture::new(img);
    let ground = checker([60, 140, 60, 255], [40, 100, 40, 255]);
    let (sw, hw) = render_both(&mut gl, |b| {
        // ground in front of part of the picture: the cloud must not paint over it
        quad(b, &ground, -30.0, 30.0, -8.0, -2.0, 14.0, Blend::Opaque);
        quad(b, &sky, -60.0, 60.0, -40.0, 40.0, 40.0, Blend::Background);
        let f = |x: f32, z: f32, u: f32, v: f32, k: f32| vert(v3(x, 30.0, z), u, v, [k, k, k]);
        b.quad(&cloud, [f(-14.0, 12.0, 0.0, 0.0, 1.0), f(14.0, 12.0, 1.0, 0.0, 0.1), f(14.0, -10.0, 1.0, 1.0, 0.1), f(-14.0, -10.0, 0.0, 1.0, 1.0)], Blend::BackgroundAlpha(255));
    }, 160, 120);
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("clouds: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 6.0 && bad < 0.04, "mean {mean} bad {bad}");
}

#[test]
fn water_with_per_vertex_opacity_matches() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let floor = checker([200, 160, 90, 255], [140, 110, 60, 255]);
    let water = checker([30, 90, 200, 255], [40, 120, 220, 255]);
    let (sw, hw) = render_both(&mut gl, |b| {
        quad(b, &floor, -40.0, 40.0, -30.0, 30.0, 30.0, Blend::Opaque);
        // opacity runs from nothing on the left (u2 = 0) to 0.9 on the right; the constant is 255
        let f = |x: f32, z: f32, u: f32, v: f32, a: f32| {
            let mut p = vert(v3(x, 20.0, z), u, v, [1.0; 3]);
            p.u2 = a;
            p
        };
        b.quad(&water, [f(-12.0, 8.0, 0.0, 0.0, 0.0), f(12.0, 8.0, 1.0, 0.0, 0.9), f(12.0, -8.0, 1.0, 1.0, 0.9), f(-12.0, -8.0, 0.0, 1.0, 0.0)], Blend::Water(255));
    }, 160, 120);
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("water: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 6.0 && bad < 0.04, "mean {mean} bad {bad}");
}

/// A floor of squares with a light that varies, as a world-space retained mesh.
fn floor_mesh() -> std::sync::Arc<StaticMesh> {
    let mut v = Vec::new();
    for i in 0..8 {
        for j in 0..8 {
            let (x0, y0) = (-8.0 + i as f32 * 2.0, 4.0 + j as f32 * 6.0);
            let l = |a: f32| [0.3 + 0.7 * ((i + j) as f32 / 14.0 + a).min(1.0); 3];
            let (a, b, c, d) = (
                vert(v3(x0, y0, -2.0), 0.0, 0.0, l(0.0)),
                vert(v3(x0 + 2.0, y0, -2.0), 1.0, 0.0, l(0.1)),
                vert(v3(x0 + 2.0, y0 + 6.0, -2.0), 1.0, 1.0, l(0.2)),
                vert(v3(x0, y0 + 6.0, -2.0), 0.0, 1.0, l(0.1)),
            );
            v.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    StaticMesh::new(v)
}

/// A pyramid in object space (normals in the light slot).
fn pyramid_mesh() -> std::sync::Arc<StaticMesh> {
    let top = v3(0.0, 0.0, 2.0);
    let c = [v3(-1.0, -1.0, 0.0), v3(1.0, -1.0, 0.0), v3(1.0, 1.0, 0.0), v3(-1.0, 1.0, 0.0)];
    let mut v = Vec::new();
    for k in 0..4 {
        let (p, q) = (c[k], c[(k + 1) % 4]);
        let n = (q - p).cross(top - p).norm();
        let nl = [n.x, n.y, n.z];
        // wound the way the game's shapes are: clockwise seen from outside
        v.push(vert(q, 1.0, 0.0, nl));
        v.push(vert(p, 0.0, 0.0, nl));
        v.push(vert(top, 0.5, 1.0, nl));
    }
    StaticMesh::new(v)
}

#[test]
fn retained_meshes_match_the_software_renderer() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let grass = checker([200, 200, 200, 255], [90, 140, 90, 255]);
    let red = checker([220, 30, 30, 255], [250, 240, 60, 255]);
    let floor = floor_mesh();
    let pyr = pyramid_mesh();
    let light = Light { dir: v3(0.4, 0.3, -0.8).norm(), color: [1.0, 0.95, 0.8], ambient: [0.35, 0.35, 0.45] };
    // placed rotated, moved and scaled, twice (different placements share one mesh)
    let xf1 = Xform::from_axis_angle(v3(2.0, 14.0, -1.0), v3(0.0, 0.0, 1.0), 35.0);
    let xf2 = Xform::from_axis_angle(v3(-4.0, 20.0, -1.0), v3(1.0, 0.0, 0.0), 20.0);
    let (sw, hw) = render_both(
        &mut gl,
        |b| {
            b.light = light;
            b.fog = Some(Fog { color: [0.5, 0.6, 0.8], near: 10.0, far: 70.0 });
            b.draw_static(&floor, &grass, false);
            b.draw_object(&pyr, &red, &xf1, v3(1.5, 1.0, 1.2), Blend::Opaque);
            b.draw_object(&pyr, &red, &xf2, v3(1.0, 1.0, 1.0), Blend::AdditiveK(160));
        },
        200,
        150,
    );
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("retained: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 8.0 && bad < 0.06, "mean {mean} bad {bad}");
    // something was drawn at all (not just the clear colour)
    assert!(hw.chunks_exact(4).filter(|p| p[0] != 10 || p[1] != 20 || p[2] != 30).count() > 2000);
}

#[test]
fn dropped_meshes_are_freed_and_new_ones_still_draw() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let grass = checker([200, 200, 200, 255], [90, 140, 90, 255]);
    for round in 0..3 {
        let floor = floor_mesh();
        let (sw, hw) = render_both(&mut gl, |b| b.draw_static(&floor, &grass, false), 120, 90);
        let (mean, bad) = compare(&sw, &hw);
        assert!(mean < 8.0 && bad < 0.06, "round {round}: mean {mean} bad {bad}");
        drop(floor);
    }
}

#[test]
fn an_object_is_lit_after_its_rotation() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let red = Texture::solid([230, 230, 230, 255]);
    let pyr = pyramid_mesh();
    let light = Light { dir: v3(0.6, 0.2, -0.7).norm(), color: [1.0, 0.9, 0.7], ambient: [0.1, 0.1, 0.2] };
    // tipped over, so each face's light differs strongly from the unrotated one; it fills most of the view
    let xf = Xform::from_axis_angle(v3(0.0, 6.0, -1.5), v3(1.0, 0.3, 0.0), 130.0);
    let (sw, hw) = render_both(
        &mut gl,
        |b| {
            b.light = light;
            b.draw_object(&pyr, &red, &xf, v3(2.0, 2.0, 2.0), Blend::Opaque);
        },
        160,
        120,
    );
    let (mean, bad) = compare(&sw, &hw);
    eprintln!("lit object: mean error {:.2}, {:.2}% of pixels off", mean, bad * 100.0);
    assert!(mean < 2.0 && bad < 0.01, "mean {mean} bad {bad}");
    assert!(hw.chunks_exact(4).filter(|p| p[0] != 10 || p[1] != 20 || p[2] != 30).count() > 3000);
}

/// The same triangles wound the other way.
fn flipped(m: &StaticMesh) -> std::sync::Arc<StaticMesh> {
    let mut v = Vec::new();
    for t in m.verts.chunks_exact(3) {
        v.extend_from_slice(&[t[0], t[2], t[1]]);
    }
    StaticMesh::new(v)
}

fn drawn_pixels(img: &[u8]) -> usize {
    img.chunks_exact(4).filter(|p| p[0] != 10 || p[1] != 20 || p[2] != 30).count()
}

#[test]
fn back_faces_are_dropped_by_both_renderers() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let grass = checker([200, 200, 200, 255], [90, 140, 90, 255]);
    let floor = floor_mesh();
    let back = flipped(&floor);
    // world-space geometry (terrain, interiors): counter-clockwise seen from the front is the front
    let (sw, hw) = render_both(&mut gl, |b| b.draw_static(&floor, &grass, false), 160, 120);
    assert!(drawn_pixels(&sw) > 3000 && drawn_pixels(&hw) > 3000, "the front-wound floor is drawn: {} {}", drawn_pixels(&sw), drawn_pixels(&hw));
    let (mean, bad) = compare(&sw, &hw);
    assert!(mean < 8.0 && bad < 0.06, "mean {mean} bad {bad}");
    let (sw, hw) = render_both(&mut gl, |b| b.draw_static(&back, &grass, false), 160, 120);
    assert_eq!(drawn_pixels(&sw), 0, "software drew a back face");
    assert_eq!(drawn_pixels(&hw), 0, "the GPU drew a back face");
    // alpha-tested surfaces are never culled (a fence card is seen from both sides)
    let (sw, hw) = render_both(&mut gl, |b| b.draw_static(&back, &grass, true), 160, 120);
    assert!(drawn_pixels(&sw) > 3000 && drawn_pixels(&hw) > 3000, "cutout geometry is two-sided");
    // and with culling switched off everything is drawn
    let (sw, hw) = render_both(&mut gl, |b| { b.cull = false; b.draw_static(&back, &grass, false) }, 160, 120);
    assert!(drawn_pixels(&sw) > 3000 && drawn_pixels(&hw) > 3000, "culling off draws both windings");
}

/// A square card in the object's x-z plane, facing the camera that looks along +y, wound clockwise as seen from there.
fn card_mesh() -> std::sync::Arc<StaticMesh> {
    let n = [0.0, -1.0, 0.0];
    let (tl, tr, br, bl) = (v3(-1.0, 0.0, 1.0), v3(1.0, 0.0, 1.0), v3(1.0, 0.0, -1.0), v3(-1.0, 0.0, -1.0));
    StaticMesh::new(vec![
        vert(tl, 0.0, 1.0, n), vert(tr, 1.0, 1.0, n), vert(br, 1.0, 0.0, n),
        vert(tl, 0.0, 1.0, n), vert(br, 1.0, 0.0, n), vert(bl, 0.0, 0.0, n),
    ])
}

#[test]
fn objects_cull_the_opposite_winding_and_follow_a_mirrored_scale() {
    let Ok(mut gl) = orbz_gl::create() else { return };
    let red = checker([220, 30, 30, 255], [250, 240, 60, 255]);
    let card = card_mesh();
    let back = flipped(&card);
    let xf = Xform::from_axis_angle(v3(0.0, 9.0, 0.0), v3(0.0, 0.0, 1.0), 0.0);
    let light = Light { dir: v3(0.4, 0.3, -0.8).norm(), color: [1.0, 0.95, 0.8], ambient: [0.35, 0.35, 0.45] };
    let draw = |m: &std::sync::Arc<StaticMesh>, sc: V3, cull: bool| {
        let (m, red, xf) = (m.clone(), &red, xf);
        move |b: &mut Batch<'_>| {
            b.light = light;
            b.cull = cull;
            // SAFETY of lifetimes: the textures outlive the batch inside this test
            let red: &Texture = unsafe { &*(red as *const Texture) };
            b.draw_object(&m, red, &xf, sc, Blend::Opaque);
        }
    };
    // a mirrored placement turns the triangles around on screen, but it turns what counts as the front around with it:
    // a card that faces the camera stays visible however it is scaled, and the card wound the other way never is
    for sc in [v3(1.5, 1.5, 1.5), v3(-1.5, 1.5, 1.5), v3(1.5, 1.5, -1.5), v3(-1.5, 1.5, -1.5)] {
        for (mesh, seen) in [(&card, true), (&back, false)] {
            let (on_sw, on_hw) = render_both(&mut gl, draw(mesh, sc, true), 160, 120);
            let (off_sw, off_hw) = render_both(&mut gl, draw(mesh, sc, false), 160, 120);
            assert!(drawn_pixels(&off_sw) > 200 && drawn_pixels(&off_hw) > 200, "{sc:?}: the card is drawn without culling");
            if seen {
                assert!(drawn_pixels(&on_sw) > 200 && drawn_pixels(&on_hw) > 200, "{sc:?}: a front-facing card is kept");
                let (m, b) = compare(&on_sw, &on_hw);
                assert!(m < 8.0 && b < 0.06, "{sc:?}: renderers differ: {m} {b}");
            } else {
                assert_eq!(drawn_pixels(&on_sw), 0, "{sc:?}: software drew a back-facing card");
                assert_eq!(drawn_pixels(&on_hw), 0, "{sc:?}: the GPU drew a back-facing card");
            }
        }
    }
    // and a solid seen from outside looks the same with culling on or off, in either renderer
    let pyr = pyramid_mesh();
    let xf2 = Xform::from_axis_angle(v3(0.0, 9.0, -1.0), v3(0.0, 0.0, 1.0), 25.0);
    for sc in [v3(1.5, 1.5, 1.5), v3(-1.5, 1.5, 1.5)] {
        let go = |cull: bool| {
            let pyr = pyr.clone();
            let red: &Texture = unsafe { &*(&red as *const Texture) };
            move |b: &mut Batch<'_>| {
                b.light = light;
                b.cull = cull;
                b.draw_object(&pyr, red, &xf2, sc, Blend::Opaque);
            }
        };
        let (on_sw, on_hw) = render_both(&mut gl, go(true), 160, 120);
        let (off_sw, off_hw) = render_both(&mut gl, go(false), 160, 120);
        assert!(drawn_pixels(&on_sw) > 300, "{sc:?}: the pyramid is drawn");
        if sc.x > 0.0 {
            assert!(compare(&on_sw, &off_sw).0 < 0.5, "{sc:?}: software picture changed by culling");
            assert!(compare(&on_hw, &off_hw).0 < 0.5, "{sc:?}: GPU picture changed by culling");
        }
    }
}

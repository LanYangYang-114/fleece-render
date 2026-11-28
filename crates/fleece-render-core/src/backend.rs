use std::str::FromStr;

use image::{Rgba, RgbaImage};

use crate::camera::{Camera, Projected};
use crate::error::{CoreError, Result};
use crate::geometry::{Mesh, Scene, TextureId, Triangle};
use crate::math::{Vec2, Vec3};

#[cfg(feature = "gpu")]
pub(crate) mod gpu;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BackendKind {
    #[default]
    Auto,
    Cpu,
    Gpu,
}

impl std::fmt::Display for BackendKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
        })
    }
}

impl FromStr for BackendKind {
    type Err = CoreError;
    fn from_str(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "cpu" | "software" => Ok(Self::Cpu),
            "gpu" => Ok(Self::Gpu),
            other => Err(CoreError::InvalidRequest(format!(
                "unknown backend {other:?}; expected auto, cpu, or gpu"
            ))),
        }
    }
}

/// Returns the compiled backends, without probing for a GPU device.
pub fn available_backends() -> &'static [&'static str] {
    &[
        "cpu",
        #[cfg(feature = "gpu")]
        "gpu",
    ]
}

pub trait RenderBackend: Send + Sync {
    fn id(&self) -> &'static str;
    fn render(&self, scene: &Scene, camera: &Camera, width: u32, height: u32) -> Result<RgbaImage>;
}

#[derive(Default)]
pub struct CpuBackend;

impl RenderBackend for CpuBackend {
    fn id(&self) -> &'static str {
        "cpu"
    }

    fn render(&self, scene: &Scene, camera: &Camera, width: u32, height: u32) -> Result<RgbaImage> {
        if width == 0 || height == 0 {
            return Err(CoreError::Render("zero-sized framebuffer".to_owned()));
        }
        let mut color = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
        let mut depth = vec![f32::INFINITY; width as usize * height as usize];

        let inv_focal = camera.inverse_focal_lengths();
        for triangle in prepare_triangles(scene, camera, width, height) {
            draw_triangle(&mut color, &mut depth, scene, &triangle, inv_focal);
        }
        draw_sprites(&mut color, camera, scene, width, height);
        Ok(color)
    }
}

// Three.js PerspectiveCamera defaults. Its window depth is affine in 1/z.
const NEAR: f32 = 0.1;
const FAR: f32 = 2000.0;
const DEPTH_A: f32 = FAR / (FAR - NEAR);
const DEPTH_B: f32 = NEAR * DEPTH_A;

fn window_depth(inv_z: f32) -> f32 {
    DEPTH_A - DEPTH_B * inv_z
}

struct ScreenTriangle {
    points: [Projected; 3],
    uvs: [Vec2; 3],
    texture: TextureId,
    alpha_blend: bool,
    area: f32,
    view_normal: Vec3,
    inv_z: [f32; 3],
    depth_bias: f32,
    // Inclusive, clipped pixel bounds: min_x, min_y, max_x, max_y.
    bounds: [u32; 4],
}

fn prepare_triangles(
    scene: &Scene,
    camera: &Camera,
    width: u32,
    height: u32,
) -> Vec<ScreenTriangle> {
    struct Draw {
        triangle: ScreenTriangle,
        mesh_start: usize,
        center_depth: f32,
        polygon_offset: bool,
        front_facing: bool,
    }
    let mut meshes = scene.meshes.iter().peekable();
    let mut ordered = Vec::with_capacity(scene.triangles.len());
    for (index, triangle) in scene.triangles.iter().enumerate() {
        while meshes.peek().is_some_and(|m| m.triangles.end <= index) {
            meshes.next();
        }
        let mesh = meshes
            .peek()
            .copied()
            .filter(|m| m.triangles.contains(&index));
        let Some((triangle, front_facing)) =
            prepare_triangle(camera, triangle, mesh, width, height)
        else {
            continue;
        };
        let center_depth = if let Some(mesh) = mesh {
            (mesh.center - camera.position).dot(camera.forward())
        } else {
            triangle.points.iter().map(|p| p.depth).sum::<f32>() / 3.0
        };
        ordered.push(Draw {
            triangle,
            mesh_start: mesh.map_or(index, |m| m.triangles.start),
            center_depth,
            polygon_offset: mesh.is_some_and(|m| m.polygon_offset),
            front_facing,
        });
    }
    ordered.sort_by(|a, b| {
        a.triangle
            .alpha_blend
            .cmp(&b.triangle.alpha_blend)
            .then_with(|| {
                if a.triangle.alpha_blend {
                    // Three.js sorts transparent meshes far-to-near, then draws
                    // the back and front sides of EACH double-sided mesh in turn.
                    b.center_depth
                        .total_cmp(&a.center_depth)
                        .then(a.mesh_start.cmp(&b.mesh_start))
                        .then(a.front_facing.cmp(&b.front_facing))
                } else {
                    // Opaque meshes group by material (regular, then biased),
                    // then sort front-to-back within each material.
                    a.polygon_offset
                        .cmp(&b.polygon_offset)
                        .then(a.center_depth.total_cmp(&b.center_depth))
                        .then(a.mesh_start.cmp(&b.mesh_start))
                }
            })
    });
    ordered.into_iter().map(|d| d.triangle).collect()
}

fn prepare_triangle(
    camera: &Camera,
    triangle: &Triangle,
    mesh: Option<&Mesh>,
    width: u32,
    height: u32,
) -> Option<(ScreenTriangle, bool)> {
    let projected = [
        camera.project(triangle.positions[0]),
        camera.project(triangle.positions[1]),
        camera.project(triangle.positions[2]),
    ];
    let (Some(p0), Some(p1), Some(p2)) = (projected[0], projected[1], projected[2]) else {
        return None;
    };

    let mut normal = (triangle.positions[1] - triangle.positions[0])
        .cross(triangle.positions[2] - triangle.positions[0])
        .normalized();
    if mesh.is_some_and(|m| m.mirrored) {
        // WebGL flips front-face winding for negatively scaled meshes.
        normal = -normal;
    }
    let front_facing = normal.dot(camera.position - triangle.positions[0]) > 0.0;
    if !front_facing {
        if triangle.double_sided {
            normal = -normal;
        } else {
            return None;
        }
    }

    let area = edge(
        Vec2::new(p0.x, p0.y),
        Vec2::new(p1.x, p1.y),
        Vec2::new(p2.x, p2.y),
    );
    if area.abs() < 1e-5 {
        return None;
    }

    let min_x = p0.x.min(p1.x).min(p2.x).floor().max(0.0) as i32;
    let max_x = p0.x.max(p1.x).max(p2.x).ceil().min(width as f32 - 1.0) as i32;
    let min_y = p0.y.min(p1.y).min(p2.y).floor().max(0.0) as i32;
    let max_y = p0.y.max(p1.y).max(p2.y).ceil().min(height as f32 - 1.0) as i32;
    if min_x > max_x || min_y > max_y {
        return None;
    }

    let points = [p0, p1, p2];
    let inv_z = points.map(|p| 1.0 / p.depth);
    let depth_bias = if mesh.is_some_and(|m| m.polygon_offset) {
        polygon_offset(points, inv_z, area)
    } else {
        0.0
    };
    Some((
        ScreenTriangle {
            points,
            uvs: triangle.uvs,
            texture: triangle.texture,
            alpha_blend: triangle.alpha_blend,
            area,
            view_normal: camera.view_normal(normal),
            inv_z,
            depth_bias,
            bounds: [min_x as u32, min_y as u32, max_x as u32, max_y as u32],
        },
        front_facing,
    ))
}

fn polygon_offset([p0, p1, p2]: [Projected; 3], inv_z: [f32; 3], area: f32) -> f32 {
    // glPolygonOffset(1, 1): maximum window-depth slope per framebuffer
    // pixel plus one resolvable unit of the floating-point depth buffer.
    let d1 = -DEPTH_B * (inv_z[1] - inv_z[0]);
    let d2 = -DEPTH_B * (inv_z[2] - inv_z[0]);
    let dx = (d1 * (p2.y - p0.y) - d2 * (p1.y - p0.y)) / -area;
    let dy = ((p1.x - p0.x) * d2 - (p2.x - p0.x) * d1) / -area;
    let far_depth = window_depth(inv_z[0].min(inv_z[1]).min(inv_z[2])).clamp(0.0, 1.0);
    dx.abs().max(dy.abs()) + (far_depth.next_up() - far_depth)
}

fn draw_triangle(
    color: &mut RgbaImage,
    depth_buffer: &mut [f32],
    scene: &Scene,
    triangle: &ScreenTriangle,
    inv_focal: Vec2,
) {
    let (width, height) = color.dimensions();
    let [p0xy, p1xy, p2xy] = triangle.points.map(|p| Vec2::new(p.x, p.y));
    let [min_x, min_y, max_x, max_y] = triangle.bounds;
    let ScreenTriangle {
        area,
        view_normal,
        inv_z,
        ..
    } = *triangle;
    let texture = scene.texture(triangle.texture);

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let sample = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let mut w0 = edge(p1xy, p2xy, sample) / area;
            let mut w1 = edge(p2xy, p0xy, sample) / area;
            let mut w2 = edge(p0xy, p1xy, sample) / area;
            if w0 < -0.000_01 || w1 < -0.000_01 || w2 < -0.000_01 {
                continue;
            }
            w0 = w0.clamp(0.0, 1.0);
            w1 = w1.clamp(0.0, 1.0);
            w2 = w2.clamp(0.0, 1.0);
            let sum = w0 + w1 + w2;
            if sum <= 0.0 {
                continue;
            }
            w0 /= sum;
            w1 /= sum;
            w2 /= sum;

            let interpolated_inv_z = w0 * inv_z[0] + w1 * inv_z[1] + w2 * inv_z[2];
            if interpolated_inv_z <= 0.0 {
                continue;
            }
            let z = window_depth(interpolated_inv_z) + triangle.depth_bias;
            let index = y as usize * width as usize + x as usize;
            if z > depth_buffer[index] {
                continue;
            }
            let u = (w0 * triangle.uvs[0].x * inv_z[0]
                + w1 * triangle.uvs[1].x * inv_z[1]
                + w2 * triangle.uvs[2].x * inv_z[2])
                / interpolated_inv_z;
            let v = (w0 * triangle.uvs[0].y * inv_z[0]
                + w1 * triangle.uvs[1].y * inv_z[1]
                + w2 * triangle.uvs[2].y * inv_z[2])
                / interpolated_inv_z;
            let mut texel = texture.sample_nearest(u, v);
            if triangle.alpha_blend {
                if texel[3] == 0 {
                    continue;
                }
            } else {
                // Preserve the source RGB even when alpha is zero.
                texel[3] = 255;
            }
            depth_buffer[index] = z;
            let to_camera = Vec3::new(
                (width as f32 * 0.5 - sample.x) * inv_focal.x,
                (sample.y - height as f32 * 0.5) * inv_focal.y,
                1.0,
            );
            let cos_angle = (view_normal.dot(to_camera) / to_camera.length()).clamp(0.0, 1.0);
            let shade = 0.4 + 0.6 * cos_angle;
            // For a fully rough dielectric and a light at the eye, the
            // GGX direct specular contribution reduces to this constant.
            let specular = if cos_angle > 0.0 { 0.006 * 255.0 } else { 0.0 };
            let lit_channel = |c: u8| (c as f32 * shade + specular).round().min(255.0) as u8;
            let lit = [
                lit_channel(texel[0]),
                lit_channel(texel[1]),
                lit_channel(texel[2]),
                texel[3],
            ];
            let dst = color.get_pixel_mut(x, y);
            *dst = blend(*dst, lit);
        }
    }
}

fn draw_sprites(color: &mut RgbaImage, camera: &Camera, scene: &Scene, width: u32, height: u32) {
    for sprite in &scene.sprites {
        let Some(center) = camera.project(sprite.center) else {
            continue;
        };
        let texture = scene.texture(sprite.texture);
        let aspect = texture.width() as f32 / texture.height().max(1) as f32;
        let mut screen_height = camera.projected_size(sprite.world_height, center.depth);
        if screen_height <= 0.0 {
            continue;
        }
        let mut screen_width = screen_height * aspect;
        // This is the viewport width in screen pixels, not a world-space
        // width. The perspective projection already happened above.
        let visible_width = width as f32;
        let max_width = visible_width * sprite.max_width_ratio;
        if screen_width > max_width && screen_width > 0.0 {
            let factor = max_width / screen_width;
            screen_width *= factor;
            screen_height *= factor;
        }
        let left = center.x - screen_width * 0.5;
        let top = center.y - screen_height * 0.5;
        // Only shade pixels whose sample center lies within the sprite quad.
        let x0 = (left - 0.5).ceil().max(0.0) as i32;
        let x1 = (left + screen_width - 0.5).ceil().min(width as f32) as i32;
        let y0 = (top - 0.5).ceil().max(0.0) as i32;
        let y1 = (top + screen_height - 0.5).ceil().min(height as f32) as i32;
        for y in y0..y1 {
            let v = ((y as f32 + 0.5 - top) / screen_height).clamp(0.0, 0.999_999);
            for x in x0..x1 {
                let u = ((x as f32 + 0.5 - left) / screen_width).clamp(0.0, 0.999_999);
                let texel = texture.sample_nearest(u, v);
                if texel[3] == 0 {
                    continue;
                }
                let dst = color.get_pixel_mut(x as u32, y as u32);
                *dst = blend(*dst, texel.0);
            }
        }
    }
}

fn edge(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (c.x - a.x) * (b.y - a.y) - (c.y - a.y) * (b.x - a.x)
}

fn blend(dst: Rgba<u8>, src: [u8; 4]) -> Rgba<u8> {
    let sa = src[3] as f32 / 255.0;
    if sa >= 1.0 {
        return Rgba(src);
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= f32::EPSILON {
        return Rgba([0, 0, 0, 0]);
    }
    let channel = |s: u8, d: u8| -> u8 {
        (((s as f32 * sa + d as f32 * da * (1.0 - sa)) / out_a)
            .round()
            .clamp(0.0, 255.0)) as u8
    };
    Rgba([
        channel(src[0], dst[0]),
        channel(src[1], dst[1]),
        channel(src[2], dst[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::Texture;

    fn assert_skin_layer_alpha(backend: &dyn RenderBackend) {
        let camera = Camera::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 70.0, 32, 32);
        let mut scene = Scene::default();
        let mut solid =
            |rgba| scene.add_texture(Texture::from_rgba(RgbaImage::from_pixel(1, 1, Rgba(rgba))));
        let green = solid([0, 255, 0, 255]);
        let hidden_rgb = solid([255, 0, 255, 0]);
        let translucent = solid([255, 0, 0, 128]);
        let triangle = |z, texture, alpha_blend| Triangle {
            positions: [
                Vec3::new(-2.0, -2.0, z),
                Vec3::new(2.0, -2.0, z),
                Vec3::new(0.0, 2.0, z),
            ],
            uvs: [Vec2::new(0.5, 0.5); 3],
            texture,
            double_sided: false,
            alpha_blend,
        };
        scene.triangles = vec![
            triangle(1.0, hidden_rgb, false),
            triangle(0.0, green, false),
        ];
        let render = |scene: &Scene| {
            backend
                .render(scene, &camera, 32, 32)
                .unwrap()
                .get_pixel(16, 16)
                .0
        };
        let [r, g, b, a] = render(&scene);
        assert!(
            r >= 250 && g <= 2 && b >= 250 && a == 255,
            "{}: {r},{g},{b},{a}",
            backend.id()
        );

        scene.triangles[0].alpha_blend = true;
        let [r, g, b, a] = render(&scene);
        assert!(r <= 2 && g >= 250 && b <= 2 && a == 255);

        scene.triangles[0].texture = translucent;
        let [r, g, b, a] = render(&scene);
        assert!((126..=130).contains(&r) && (125..=129).contains(&g) && b <= 2 && a == 255);
        scene.triangles[0].alpha_blend = false;
        let [r, g, b, a] = render(&scene);
        assert!(r >= 250 && g <= 2 && b <= 2 && a == 255);
    }

    fn assert_polygon_offset(backend: &dyn RenderBackend) {
        let camera = Camera::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 70.0, 32, 32);
        let mut scene = Scene::default();
        for (i, color) in [[0, 255, 0, 255], [255, 0, 0, 255]].into_iter().enumerate() {
            let texture =
                scene.add_texture(Texture::from_rgba(RgbaImage::from_pixel(1, 1, Rgba(color))));
            let z = i as f32 * 0.005;
            scene.triangles.push(Triangle {
                positions: [
                    Vec3::new(-2.0, -2.0, z + 0.4),
                    Vec3::new(2.0, -2.0, z - 0.4),
                    Vec3::new(0.0, 2.0, z),
                ],
                uvs: [Vec2::new(0.5, 0.5); 3],
                texture,
                double_sided: false,
                alpha_blend: false,
            });
            scene.meshes.push(Mesh {
                triangles: i..i + 1,
                center: Vec3::new(0.0, 0.0, z),
                polygon_offset: false,
                mirrored: false,
            });
        }
        let render = |scene: &Scene| {
            backend
                .render(scene, &camera, 32, 32)
                .unwrap()
                .get_pixel(16, 16)
                .0
        };
        let [r, g, _, a] = render(&scene);
        assert!(r > 240 && g <= 2 && a == 255);
        scene.meshes[1].polygon_offset = true;
        let [r, g, _, a] = render(&scene);
        assert!(r <= 2 && g > 240 && a == 255);
    }

    fn assert_reference_hip_seam(backend: &dyn RenderBackend) {
        use crate::model::build_scene;
        use crate::types::{ModelOverride, RenderOptions, SkinAssets, View};

        let mut skin = RgbaImage::from_pixel(64, 64, Rgba([40, 40, 220, 255]));
        for y in 20..32 {
            for x in 32..40 {
                skin.put_pixel(x, y, Rgba([0, 255, 0, 255])); // torso back
            }
            for x in 12..16 {
                skin.put_pixel(x, y, Rgba([255, 0, 0, 255])); // right leg back
            }
        }
        let assets = SkinAssets {
            skin: Texture::from_rgba(skin),
            back: None,
            display_name: None,
        };
        let options = RenderOptions {
            model: ModelOverride::Classic,
            show_outer_layer: false,
            ..Default::default()
        };
        let (mut scene, _) = build_scene(&assets, &options, View::Back).unwrap();
        let camera = Camera::new(Vec3::new(-14.6, 13.9, -29.1), Vec3::ZERO, 70.0, 280, 536);
        // Measured against the original viewer at DPR 0.8 with the same pose.
        let render = |scene: &Scene| {
            backend
                .render(scene, &camera, 280, 536)
                .unwrap()
                .get_pixel(149, 315)
                .0
        };
        let [r, g, _, a] = render(&scene);
        assert!(
            r <= 2 && g > 160 && a == 255,
            "{}: expected torso, got {r},{g},{a}",
            backend.id()
        );
        for mesh in &mut scene.meshes {
            mesh.polygon_offset = false;
        }
        let [r, g, _, a] = render(&scene);
        assert!(
            r > 160 && g <= 2 && a == 255,
            "{}: expected right leg, got {r},{g},{a}",
            backend.id()
        );
    }

    #[test]
    fn cpu_polygon_offset_can_change_which_surface_is_visible() {
        assert_polygon_offset(&CpuBackend);
        assert_reference_hip_seam(&CpuBackend);
    }

    #[test]
    fn transparent_meshes_draw_farthest_first_and_back_side_before_front() {
        let mut scene = Scene::default();
        let triangle = |z, mesh, reverse| {
            let mut positions = [
                Vec3::new(-1.0, -1.0, z),
                Vec3::new(1.0, -1.0, z),
                Vec3::new(0.0, 1.0, z),
            ];
            if reverse {
                positions.swap(1, 2);
            }
            Triangle {
                positions,
                uvs: [Vec2::new(0.5, 0.5); 3],
                texture: TextureId(mesh),
                double_sided: true,
                alpha_blend: true,
            }
        };
        scene.triangles = vec![
            triangle(3.0, 0, false),
            triangle(0.0, 0, true),
            triangle(2.0, 1, true),
            triangle(-1.0, 1, false),
        ];
        scene.meshes = vec![
            Mesh {
                triangles: 0..2,
                center: Vec3::new(0.0, 0.0, 1.5),
                polygon_offset: false,
                mirrored: false,
            },
            Mesh {
                triangles: 2..4,
                center: Vec3::new(0.0, 0.0, 0.5),
                polygon_offset: false,
                mirrored: true,
            },
        ];
        let camera = Camera::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 70.0, 32, 32);
        let ordered: Vec<_> = prepare_triangles(&scene, &camera, 32, 32)
            .into_iter()
            .map(|t| (t.texture.0, t.points[0].depth))
            .collect();
        assert_eq!(ordered, [(1, 6.0), (1, 3.0), (0, 5.0), (0, 2.0)]);
    }

    #[test]
    fn cpu_applies_alpha_according_to_skin_layer_material() {
        assert_skin_layer_alpha(&CpuBackend);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn gpu_applies_alpha_and_depth_bias_according_to_mesh_material() {
        match gpu::GpuBackend::new() {
            Ok(backend) => {
                assert_skin_layer_alpha(&backend);
                assert_polygon_offset(&backend);
                assert_reference_hip_seam(&backend);
            }
            Err(CoreError::BackendUnavailable(message))
                if message.contains("no Vulkan hardware adapter found")
                    && std::env::var_os("FLEECE_RENDER_REQUIRE_GPU").is_none() =>
            {
                eprintln!("Skipping GPU render test: {message}");
            }
            Err(error) => panic!("GPU initialization failed: {error}"),
        }
    }
}

//! Vanilla 26.3's CubeMapTexture and CubeMap, separate from the pixel-filtered GUI atlas.
use crate::{Result, hud::decode_bytes};
use glam::Mat4;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use wgpu::util::DeviceExt;

/// Native cube order: +X, -X, +Y, -Y, +Z, -Z (CubeMapTexture.SUFFIXES).
const FACE_ORDER: [u8; 6] = [1, 3, 5, 4, 0, 2];
/// Where the cube's faces live in a resource root.
const BACKGROUND: &str = "assets/minecraft/textures/gui/title/background";

/// The title screen's six faces. The cube is on the GPU only while the title
/// screen shows, and its texels are decoded from the faces' files each time it
/// is made: kept decoded, they held 24 MiB through the whole game.
#[derive(Debug)]
pub struct Faces {
    pub size: u32,
    /// The faces' PNG files in cube order; none for a one-colour cube.
    files: Vec<Vec<u8>>,
    /// The texel of a one-colour cube.
    colour: [u8; 4],
    /// The texels decoded while loading, which the first cube takes.
    decoded: Mutex<Option<Vec<u8>>>,
}

impl Faces {
    /// The title artwork of `root` (the packs' overlay) over `defaults` (the
    /// game's own resources). `CubeMapTexture` registers each face with the
    /// resource manager, which takes the topmost pack that has it: a pack that
    /// leaves a face alone keeps vanilla's, and only a cube no layer completes
    /// falls back to the grey placeholder that an installation without the
    /// imported panorama shows.
    pub fn load(root: &Path, defaults: &Path) -> Self {
        match Self::try_load(root, defaults) {
            Ok(faces) if faces.size > 1 => faces,
            Ok(faces) => {
                let assets = crate::server_terrain::minecraft_dir().join("assets");
                Self::try_load_from_minecraft_assets(root, defaults, &assets).unwrap_or(faces)
            }
            Err(error) => {
                if has_placeholder_cube(defaults) {
                    let assets = crate::server_terrain::minecraft_dir().join("assets");
                    if let Ok(faces) = Self::try_load_from_minecraft_assets(root, defaults, &assets)
                    {
                        return faces;
                    }
                }
                log::warn!(
                    "Ferrite: no title panorama ({error}); prepare the game again in the launcher \
                     (or run ferrite-prepare panorama)"
                );
                Self::colour([96, 110, 111, 255])
            }
        }
    }

    /// A one-texel cube of one colour.
    pub fn colour(colour: [u8; 4]) -> Self {
        Self {
            size: 1,
            files: Vec::new(),
            colour,
            decoded: Mutex::new(None),
        }
    }

    fn try_load(root: &Path, defaults: &Path) -> Result<Self> {
        let mut size = 0;
        let mut files = Vec::with_capacity(FACE_ORDER.len());
        let mut texels = Vec::new();
        for face in FACE_ORDER {
            let (path, file, (w, h, data)) = load_face(root, defaults, face)?;
            if w != h || (size != 0 && w != size) {
                return Err(format!(
                    "{}: panorama faces must be equally sized squares",
                    path.display()
                )
                .into());
            }
            size = w;
            // CubeMapTexture copies each original image with flipY=true. Keep every texel.
            for row in data.chunks_exact((w * 4) as usize).rev() {
                texels.extend_from_slice(row);
            }
            files.push(file);
        }
        // Decoded once here to check them, and kept for the first cube.
        Ok(Self {
            size,
            files,
            colour: [0; 4],
            decoded: Mutex::new(Some(texels)),
        })
    }

    fn try_load_from_minecraft_assets(
        root: &Path,
        defaults: &Path,
        assets_dir: &Path,
    ) -> Result<Self> {
        let mut indexes = Vec::new();
        for layer in [root, defaults] {
            let cached_index = layer.join("asset-index.json");
            if cached_index.is_file() && !indexes.contains(&cached_index) {
                indexes.push(cached_index);
            }
        }
        let active_version = active_minecraft_version(defaults);
        let version_filter = active_version
            .as_deref()
            .and_then(|v| asset_index_filter(assets_dir, v));
        if let Some(expected_id) = version_filter.as_ref().and_then(IndexFilter::only) {
            let path = assets_dir.join("indexes").join(format!("{expected_id}.json"));
            if path.is_file() {
                indexes.push(path);
            }
        } else if let Ok(entries) = std::fs::read_dir(assets_dir.join("indexes")) {
            let mut found: Vec<_> = entries
                .filter_map(std::result::Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
                .filter(|path| {
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        return false;
                    };
                    version_filter
                        .as_ref()
                        .is_none_or(|filter| filter.allows(stem))
                })
                .map(|path| {
                    let mtime = path
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    (mtime, path)
                })
                .collect();
            found.sort_by(|a, b| b.0.cmp(&a.0));
            indexes.extend(found.into_iter().map(|(_, path)| path));
        }
        for index_path in indexes {
            if let Ok(faces) = Self::try_load_from_index(root, defaults, assets_dir, &index_path) {
                return Ok(faces);
            }
        }
        Err("no matching panorama in launcher assets".into())
    }

    fn try_load_from_index(
        root: &Path,
        defaults: &Path,
        assets_dir: &Path,
        index_path: &Path,
    ) -> Result<Self> {
        let bytes = std::fs::read(index_path)?;
        let parsed: serde_json::Value = serde_json::from_slice(&bytes)?;
        let objects = parsed
            .get("objects")
            .and_then(|v| v.as_object())
            .ok_or("asset index has no objects")?;
        let mut size = 0;
        let mut files = Vec::with_capacity(FACE_ORDER.len());
        let mut texels = Vec::new();
        for face in FACE_ORDER {
            let (file, (w, h, data)) = if root != defaults
                && let Ok((_, f, img)) = load_face(root, root, face)
                && img.0 > 1
            {
                (f, img)
            } else {
                let key = format!("minecraft/textures/gui/title/background/panorama_{face}.png");
                let hash = objects
                    .get(&key)
                    .and_then(|v| v.get("hash"))
                    .and_then(|v| v.as_str())
                    .ok_or("missing panorama object in asset index")?;
                if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("invalid asset hash".into());
                }
                let obj_path = assets_dir.join("objects").join(&hash[..2]).join(hash);
                let file = std::fs::read(obj_path)?;
                let image = decode_bytes(&file)?;
                (file, image)
            };
            if w <= 1 || w != h || (size != 0 && w != size) {
                return Err("panorama faces must be equally sized non-placeholder squares".into());
            }
            size = w;
            for row in data.chunks_exact((w * 4) as usize).rev() {
                texels.extend_from_slice(row);
            }
            files.push(file);
        }
        Ok(Self {
            size,
            files,
            colour: [0; 4],
            decoded: Mutex::new(Some(texels)),
        })
    }

    /// The cube's texels, layer after layer.
    pub fn texels(&self) -> Vec<u8> {
        if self.files.is_empty() {
            return self.colour.repeat(6);
        }
        let loaded = self
            .decoded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        loaded
            .or_else(|| decode_faces(&self.files).ok().map(|(_, texels)| texels))
            .unwrap_or_else(|| vec![0; (self.size * self.size * 4 * 6) as usize])
    }
}

/// The faces' files decoded, side by side, into one array of six layers of
/// equal squares.
fn decode_faces(files: &[Vec<u8>]) -> Result<(u32, Vec<u8>)> {
    let decoded: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = files
            .iter()
            .map(|file| scope.spawn(|| decode_bytes(file).map_err(|e| e.to_string())))
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    let mut size = 0;
    let mut texels = Vec::new();
    for (face, image) in FACE_ORDER.iter().zip(decoded) {
        let (w, h, data) = image?;
        if w != h || (size != 0 && w != size) {
            return Err(format!(
                "panorama_{face}.png: panorama faces must be equally sized squares"
            )
            .into());
        }
        if size == 0 {
            size = w;
            texels.reserve_exact((w * w * 4) as usize * files.len());
        }
        // CubeMapTexture copies each original image with flipY=true. Keep every texel.
        for row in data.chunks_exact((w * 4) as usize).rev() {
            texels.extend_from_slice(row);
        }
    }
    Ok((size, texels))
}

fn active_minecraft_version(defaults: &Path) -> Option<String> {
    let bytes = std::fs::read(defaults.join("ferrite-resources.json")).ok()?;
    let parsed: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    parsed
        .get("minecraft")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

enum IndexFilter {
    Exact(String),
    Exclude(Vec<String>),
}

impl IndexFilter {
    fn only(&self) -> Option<&str> {
        match self {
            Self::Exact(id) => Some(id),
            Self::Exclude(_) => None,
        }
    }

    fn allows(&self, id: &str) -> bool {
        match self {
            Self::Exact(expected) => expected == id,
            Self::Exclude(others) => !others.iter().any(|other| other == id),
        }
    }
}

fn manifest_asset_index_id(manifest_path: &Path) -> Option<String> {
    let bytes = std::fs::read(manifest_path).ok()?;
    let parsed: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    parsed
        .get("assetIndex")
        .and_then(|v| v.get("id"))
        .or_else(|| parsed.get("assets"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

fn asset_index_filter(assets_dir: &Path, active_version: &str) -> Option<IndexFilter> {
    let versions_dir = assets_dir.parent()?.join("versions");
    if !versions_dir.is_dir() {
        return None;
    }
    let active_manifest = versions_dir
        .join(active_version)
        .join(format!("{active_version}.json"));
    if let Some(id) = manifest_asset_index_id(&active_manifest) {
        return Some(IndexFilter::Exact(id));
    }
    let mut excluded = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&versions_dir) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name == active_version {
                continue;
            }
            if let Some(id) = manifest_asset_index_id(&dir.join(format!("{name}.json"))) {
                excluded.push(id);
            }
        }
    }
    (!excluded.is_empty()).then_some(IndexFilter::Exclude(excluded))
}

fn has_placeholder_cube(defaults: &Path) -> bool {
    FACE_ORDER.into_iter().all(|face| {
        load_face(defaults, defaults, face)
            .is_ok_and(|(_, _, (w, h, _))| w == 1 && h == 1)
    })
}

/// `panorama_{face}.png` from the first layer that has one, with the path it
/// came from, its file and its decoded image. Reading a face that no layer
/// provides fails naming every path tried, so a report of a missing panorama
/// says where the game looked.
#[allow(clippy::type_complexity)]
fn load_face(
    root: &Path,
    defaults: &Path,
    face: u8,
) -> Result<(std::path::PathBuf, Vec<u8>, (u32, u32, Vec<u8>))> {
    let name = format!("panorama_{face}.png");
    let mut tried: Vec<(std::path::PathBuf, String)> = Vec::new();
    for layer in [root, defaults] {
        let path = layer.join(BACKGROUND).join(&name);
        // A vanilla-only installation loads one root twice.
        if tried.first().is_some_and(|(seen, _)| *seen == path) {
            continue;
        }
        let read = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|file| {
                let image = decode_bytes(&file).map_err(|e| e.to_string())?;
                Ok((file, image))
            });
        match read {
            Ok((file, image)) => {
                if layer != defaults && (image.0 <= 1 || image.1 <= 1) {
                    tried.push((path, "placeholder face in overlay".to_owned()));
                    continue;
                }
                return Ok((path, file, image));
            }
            Err(error) => tried.push((path, error)),
        }
    }
    let tried: Vec<String> = tried
        .iter()
        .map(|(path, error)| format!("{}: {error}", path.display()))
        .collect();
    Err(tried.join("; ").into())
}

fn projection(width: u32, height: u32, yaw: f32, pitch: f32) -> Mat4 {
    // CubeMap.render: 85-degree FOV, near/far 0.05/10, rotationX(PI), rotateX, rotateY.
    Mat4::perspective_rh(
        85.0f32.to_radians(),
        width as f32 / height.max(1) as f32,
        0.05,
        10.0,
    ) * Mat4::from_rotation_x(std::f32::consts::PI)
        * Mat4::from_rotation_x(pitch.to_radians())
        * Mat4::from_rotation_y(yaw.to_radians())
}

pub(super) struct Panorama {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    faces: Arc<Faces>,
    /// The cube and its bindings, while the title screen shows.
    cube: Option<wgpu::BindGroup>,
}

impl Panorama {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        faces: Arc<Faces>,
    ) -> Self {
        // CubeMapTexture's blur=true metadata: linear minification and magnification, no mips.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Title panorama linear filtering"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Title panorama projection"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Title panorama bindings"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Title panorama shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("panorama.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Title panorama layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Title panorama"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_panorama"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_panorama"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[(
                        "HDR_WRITE_LIGHT",
                        f64::from(u8::from(format == super::LINEAR_FRAME)),
                    )],
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            sampler,
            uniform,
            faces,
            cube: None,
        }
    }

    /// Ready a title screen frame: the cube, made if it is not on the GPU.
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        yaw: f32,
        pitch: f32,
    ) {
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&projection(width, height, yaw, pitch).to_cols_array()),
        );
        if self.cube.is_none() {
            self.cube = Some(self.cube(device, queue));
        }
    }

    /// Give the cube's video memory back: no frame draws it until the title
    /// screen shows again.
    pub(super) fn release(&mut self) {
        self.cube = None;
    }

    fn cube(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::BindGroup {
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Title panorama cube"),
                size: wgpu::Extent3d {
                    width: self.faces.size,
                    height: self.faces.size,
                    depth_or_array_layers: 6,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &self.faces.texels(),
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Title panorama resources"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Draw the cube `prepare` made for this frame.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(cube) = &self.cube else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, cube, &[]);
        pass.draw(0..36, 0..1);
    }
}

/// `PanoramaRenderer`: accumulate rotation so changing speed does not jump
/// back to a different point on the cube. `now` is monotonic seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rotation {
    last: f32,
    yaw: f32,
}
impl Rotation {
    pub fn update(&mut self, now: f32, speed: f32) -> f32 {
        self.yaw = (self.yaw - (now - self.last).max(0.0) * 2.0 * speed) % 360.0;
        self.last = now;
        self.yaw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicU32, Ordering},
    };

    /// One resource root: a pack overlay, or the game's own resources.
    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new(size: u32) -> Self {
            let fixture = Self::bare();
            for face in 0..6 {
                fixture.write(face, size, size);
            }
            fixture
        }
        /// A root with the faces' folder and none of the faces.
        fn bare() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "ferrite-panorama-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            let fixture = Self(root);
            fs::create_dir_all(fixture.background()).unwrap();
            fixture
        }
        fn background(&self) -> std::path::PathBuf {
            self.0
                .join("assets/minecraft/textures/gui/title/background")
        }
        fn write(&self, face: u8, w: u32, h: u32) {
            let file =
                fs::File::create(self.background().join(format!("panorama_{face}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, w, h);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let pixels: Vec<u8> = (0..h)
                .flat_map(|y| {
                    (0..w).flat_map(move |x| [face, (x % 251) as u8, (y % 253) as u8, 255])
                })
                .collect();
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pixels)
                .unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rotation_speed_changes_preserve_position() {
        let mut rotation = Rotation::default();
        assert_eq!(rotation.update(5.0, 1.0), -10.0);
        assert_eq!(rotation.update(10.0, 0.0), -10.0);
        assert_eq!(rotation.update(12.0, 0.5), -12.0);
        assert_eq!(rotation.update(13.0, 1.0), -14.0);
    }

    #[test]
    fn original_resolution_texels_and_vanilla_cube_orientation_are_preserved() {
        let f = Fixture::new(1024);
        let faces = Faces::try_load(&f.0, &f.0).unwrap();
        assert_eq!(faces.size, 1024);
        // The texels decoded while loading, then decoded again for the next cube.
        let (loaded, again) = (faces.texels(), faces.texels());
        assert_eq!(loaded, again);
        assert_eq!(again.len(), 6 * 1024 * 1024 * 4);
        // CubeMapTexture's actual layer suffixes, with each source row flipped vertically.
        for (layer, source_face) in [1, 3, 5, 4, 0, 2].into_iter().enumerate() {
            for y in 0..1024 {
                for x in 0..1024 {
                    let at = ((layer * 1024 + y) * 1024 + x) * 4;
                    assert_eq!(
                        again[at..at + 4],
                        [source_face, (x % 251) as u8, ((1023 - y) % 253) as u8, 255]
                    );
                }
            }
        }
    }

    #[test]
    fn placeholders_load_and_incomplete_or_mismatched_cubes_fall_back() {
        let f = Fixture::new(1);
        assert_eq!(Faces::try_load(&f.0, &f.0).unwrap().size, 1);
        f.write(5, 2, 1);
        assert!(
            Faces::try_load(&f.0, &f.0)
                .unwrap_err()
                .to_string()
                .contains("equally sized squares")
        );
        let fallback = Faces::load(&f.0, &f.0);
        assert_eq!(fallback.texels(), [96, 110, 111, 255].repeat(6));
        f.write(5, 2, 2);
        assert!(Faces::try_load(&f.0, &f.0).is_err());
        fs::remove_file(f.background().join("panorama_5.png")).unwrap();
        assert!(Faces::try_load(&f.0, &f.0).is_err());
        assert_eq!(Faces::load(&f.0, &f.0).size, 1);
    }

    #[test]
    fn a_pack_without_a_face_keeps_vanillas_and_its_own_face_wins() {
        let vanilla = Fixture::new(4);
        // A pack that replaces one face of the cube: the other five are
        // still the game's, as the bottom of the pack stack provides them.
        let pack = Fixture::bare();
        pack.write(2, 4, 4);
        let faces = Faces::try_load(&pack.0, &vanilla.0).unwrap();
        assert_eq!(faces.size, 4);
        let texels = faces.texels();
        assert_eq!(texels.len(), 6 * 4 * 4 * 4);
        // Each face's red channel is its index (`face` above), and the cube
        // holds them in FACE_ORDER: layer 5 is face 2, the pack's, and layer 4
        // is face 0, which only the game's resources have.
        let red = |layer: usize, texel: usize| texels[(layer * 16 + texel) * 4];
        assert_eq!(red(5, 0), 2);
        assert_eq!(red(4, 0), 0);
    }

    #[test]
    fn a_missing_cube_names_every_path_it_tried() {
        let vanilla = Fixture::bare();
        let pack = Fixture::bare();
        let error = Faces::try_load(&pack.0, &vanilla.0)
            .unwrap_err()
            .to_string();
        for root in [&pack, &vanilla] {
            let path = root.background().join("panorama_1.png");
            assert!(error.contains(&path.display().to_string()), "{error}");
        }
        // No layer completes the cube: the one-pixel grey placeholder, and the
        // window still has a title.
        let fallback = Faces::load(&pack.0, &vanilla.0);
        assert_eq!((fallback.size, fallback.texels().len()), (1, 24));
    }

    #[test]
    fn cube_shader_validates() {
        let module = naga::front::wgsl::parse_str(include_str!("panorama.wgsl")).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }

    #[test]
    fn vanilla_camera_centres_the_positive_z_face_and_pitches_ten_degrees() {
        let straight = projection(1920, 1080, 0.0, 0.0) * glam::Vec4::new(0.0, 0.0, 1.0, 1.0);
        assert!((straight.x / straight.w).abs() < 1e-6);
        assert!((straight.y / straight.w).abs() < 1e-6);
        assert!(straight.w > 0.0);
        let pitched = projection(1920, 1080, 0.0, 10.0) * glam::Vec4::new(0.0, 0.0, 1.0, 1.0);
        let expected_y = 10.0f32.to_radians().tan() / 42.5f32.to_radians().tan();
        assert!((pitched.y / pitched.w - expected_y).abs() < 1e-6);
    }

    #[test]
    fn resources_panorama_beats_launcher_indexes_and_rejects_other_version_index() {
        let res = Fixture::new(4);
        let mc = Fixture::bare();
        let indexes = mc.0.join("assets/indexes");
        let objects = mc.0.join("assets/objects/aa");
        let versions = mc.0.join("versions/26.2");
        fs::create_dir_all(&indexes).unwrap();
        fs::create_dir_all(&objects).unwrap();
        fs::create_dir_all(&versions).unwrap();

        let fake_hash = "aa".repeat(20);
        let other = Fixture::new(8);
        let png_bytes = fs::read(other.background().join("panorama_0.png")).unwrap();
        fs::write(objects.join(&fake_hash), &png_bytes).unwrap();
        let mut index_obj = serde_json::Map::new();
        for face in 0..6 {
            index_obj.insert(
                format!("minecraft/textures/gui/title/background/panorama_{face}.png"),
                serde_json::json!({ "hash": fake_hash }),
            );
        }
        fs::write(
            indexes.join("32.json"),
            serde_json::to_vec(&serde_json::json!({ "objects": index_obj })).unwrap(),
        )
        .unwrap();
        fs::write(
            versions.join("26.2.json"),
            br#"{"id":"26.2","assets":"32"}"#,
        )
        .unwrap();
        fs::write(
            res.0.join("ferrite-resources.json"),
            br#"{"minecraft":"26.4"}"#,
        )
        .unwrap();

        // Active --resources panorama (4x4) takes precedence over .minecraft/assets/indexes (8x8).
        let loaded = Faces::try_load(&res.0, &res.0).unwrap();
        assert_eq!(loaded.size, 4);

        // When --resources only has 1x1 placeholders and no asset-index.json, 26.2's 32.json is not used for 26.4.
        let placeholder = Fixture::new(1);
        fs::write(
            placeholder.0.join("ferrite-resources.json"),
            br#"{"minecraft":"26.4"}"#,
        )
        .unwrap();
        assert!(
            Faces::try_load_from_minecraft_assets(
                &placeholder.0,
                &placeholder.0,
                &mc.0.join("assets")
            )
            .is_err()
        );
    }
}

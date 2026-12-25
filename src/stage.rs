//! The app as an object on a stage: one block with its icon, which comes apart into code,
//! resources and settings as it is decompiled. Drawn by the graphics card into a picture that is
//! kept, so that a stage where nothing moves costs no more than any other picture.

use crate::art::{Art, SIZE};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use egui::{Pos2, Rect, Ui, pos2, vec2};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How much the graphics card is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Level {
    /// Only the icon, flat
    Flat,
    /// A picture that never moves
    Still,
    /// Moves, with coarser pictures while it does
    Light,
    Full,
}

pub struct Stage {
    pub level: Level,
    format: Option<wgpu::TextureFormat>,
    /// What the parts are moving to and since when: apart (code, resources), at work
    moves: [Move; 3],
    /// The app and folder shown
    app: String,
    /// How long the latest moving frames took
    slow: Vec<f32>,
    last: Option<f64>,
    /// The size of its place, and when it last changed
    size: (egui::Vec2, f64),
    /// The icon in full size, for the flat view
    icon: Option<(Weak<Art>, egui::TextureHandle)>,
}

#[derive(Clone, Copy, Default)]
struct Move {
    from: f32,
    to: f32,
    start: f64,
}

impl Move {
    fn at(&self, now: f64, secs: f64) -> f32 {
        let x = ((now - self.start) / secs).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * (1.0 - (1.0 - x).powi(4))
    }
}

/// How long coming apart takes: code, resources, and the light of a task turning on.
const SECS: [f64; 3] = [1.0, 1.2, 0.4];
/// While a task runs: enough for a light that wanders, and leaves the PC to the task
const FRAME: f64 = 1.0 / 30.0;
/// While the window is being resized every picture has another size; the fine one comes after that
const SETTLE: f64 = 0.15;
/// Pixels drawn at most, whatever the screen: about a stage on a full HD one
const PIXELS: f32 = 800_000.0;
/// How many times that for a picture at rest, which is drawn once. A Mac's screen has four pixels
/// where others have one, and the block would look blurred beside the text.
const REST: f32 = if cfg!(target_os = "macos") { 4.0 } else { 1.0 };

/// What the picture shows.
#[derive(Clone, Copy, PartialEq)]
pub struct Pose {
    /// Taken apart: code, and the rest
    pub open: [bool; 2],
    pub busy: bool,
}

impl Default for Stage {
    fn default() -> Self {
        Stage { level: Level::Full, format: None, moves: Default::default(), app: String::new(), slow: Vec::new(), last: None, size: (egui::Vec2::ZERO, f64::MIN), icon: None }
    }
}

const YAW: f32 = -0.70;
const PITCH: f32 = 0.24;
/// Half of a layer's thickness, and how far apart they go; as in stage.wgsl
const HALF: f32 = 0.085;
const APART: f32 = 0.84;

impl Stage {
    /// To be called with the window's renderer before drawing.
    pub fn set_renderer(&mut self, r: Option<&egui_wgpu::RenderState>) {
        if let (Some(r), None) = (r, self.format) {
            self.format = Some(r.target_format);
            // Windows draws with the processor when there is no graphics driver
            if r.adapter.get_info().device_type == wgpu::DeviceType::Cpu {
                self.level = Level::Flat;
            }
        }
    }

    /// Draws the stage over `rect`, the object around `center` with `unit` points for half its
    /// width, or only the icon without `depth`. Returns where the names of the layers belong, and how visible they are.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, (center, unit): (Pos2, f32), depth: bool, app: &str, art: &Arc<Art>, canvas: egui::Color32, pose: Pose) -> [(Pos2, f32); 3] {
        let now = ui.input(|i| i.time);
        let depth = depth && self.level > Level::Flat;
        let moving = depth && self.level > Level::Still;
        if self.app != app {
            // Another app starts as one block
            self.app = app.to_string();
            self.size = (rect.size(), f64::MIN);
            self.moves = [Move { start: now, ..Default::default() }; 3];
        }
        for (m, (to, secs)) in self.moves.iter_mut().zip([(pose.open[0], SECS[0]), (pose.open[1], SECS[1]), (pose.busy, SECS[2])]) {
            let to = to as u8 as f32;
            if m.to != to {
                *m = Move { from: m.at(now, secs), to, start: now };
            }
            if !moving {
                *m = Move { from: to, to, start: now };
            }
        }
        let [code, rest, mut light] = std::array::from_fn(|i| self.moves[i].at(now, SECS[i]));
        let changing = moving && self.moves.iter().zip(SECS).any(|(m, s)| m.from != m.to && now - m.start < s);
        let mut time = 0.0;
        if !moving {
            light = 0.0;
        } else if light > 0.0 {
            time = (now / FRAME).floor() * FRAME % 1000.0;
        }
        self.pace(now, changing);
        if changing {
            ui.ctx().request_repaint();
        } else if light > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(FRAME));
        }

        let (Some(format), true) = (self.format, depth) else {
            self.flat(ui, center, unit, art);
            return [(center, 0.0); 3];
        };
        let ppp = ui.ctx().pixels_per_point();
        let full = rect.size() * ppp;
        if self.size.0 != rect.size() {
            self.size = (rect.size(), now);
        }
        let settled = now - self.size.1 >= SETTLE;
        if !settled {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(SETTLE));
        }
        let fine = settled && !changing && light == 0.0;
        let scale = scale(self.level, fine, full);
        let size = [(full.x * scale).round().max(1.0), (full.y * scale).round().max(1.0)];
        let c = canvas.to_array().map(|v| v as f32 / 255.0);
        let k = ppp * scale;
        let data = [
            0.0, 0.0, size[0], size[1],
            (center.x - rect.left()) * k, (center.y - rect.top()) * k, unit * k, time as f32,
            c[0], c[1], c[2], (c[1] > 0.5) as u8 as f32,
            art.tint[0], art.tint[1], art.tint[2], light,
            code, rest, YAW, PITCH,
            if fine { 4.0 } else if self.level == Level::Full { 2.0 } else { 1.0 }, 0.0, 0.0, 0.0,
        ];
        let place = [rect.left() * ppp, rect.top() * ppp, full.x, full.y, format.is_srgb() as u8 as f32, 0.0, 0.0, 0.0];
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, Scene { art: art.clone(), format, size: size.map(|v| v as u32), data, place }));

        let (a, b) = (2.0 * HALF + 0.012 + code * APART, 2.0 * HALF + 0.012 + rest * APART);
        let front = (a + 2.0 * b) * 0.5;
        [0, 1, 2].map(|i| (center + project([0.55, 1.0, front - a - i as f32 * b]) * unit, if i == 0 { code } else { code.min(rest) }))
    }

    /// Does less when the graphics card cannot keep up.
    fn pace(&mut self, now: f64, changing: bool) {
        let gap = self.last.replace(now).map(|t| (now - t) as f32);
        if !changing {
            self.slow.clear();
            self.last = None;
            return;
        }
        // Longer ones are not from drawing: the window was hidden or the PC asleep
        self.slow.extend(gap.filter(|g| *g < 1.0));
        // The first frames prepare the card
        if self.slow.len() >= 10 {
            self.slow.drain(..3);
            self.slow.sort_by(f32::total_cmp);
            if self.slow[self.slow.len() / 2] > 0.042 {
                self.level = if self.level == Level::Full { Level::Light } else { Level::Still };
            }
            self.slow.clear();
        }
    }

    fn flat(&mut self, ui: &Ui, center: Pos2, unit: f32, art: &Arc<Art>) {
        if self.icon.as_ref().is_none_or(|(a, _)| !std::ptr::eq(a.as_ptr(), Arc::as_ptr(art))) {
            let image = egui::ColorImage::from_rgba_unmultiplied([SIZE as usize; 2], &art.pixels);
            self.icon = Some((Arc::downgrade(art), ui.ctx().load_texture("icon", image, egui::TextureOptions::LINEAR)));
        }
        if let Some((_, t)) = &self.icon {
            let r = Rect::from_center_size(center, vec2(unit, unit) * 1.3);
            egui::Image::new((t.id(), r.size())).corner_radius((unit * 0.29) as u8).paint_at(ui, r);
        }
    }
}

/// How much smaller than its place on the screen, `full` pixels, the picture is drawn.
fn scale(level: Level, fine: bool, full: egui::Vec2) -> f32 {
    let most = match level {
        Level::Full if fine => REST,
        Level::Light if !fine => 0.4,
        _ => 1.0,
    };
    (PIXELS * most / (full.x * full.y).max(1.0)).sqrt().min(1.0)
}

/// Where a point of the block is seen, as in stage.wgsl; y down.
fn project(q: [f32; 3]) -> egui::Vec2 {
    let (s, c) = YAW.sin_cos();
    let p = [c * q[0] + s * q[2], q[1], c * q[2] - s * q[0]];
    let (s, c) = PITCH.sin_cos();
    let (y, z) = (c * p[1] - s * p[2], s * p[1] + c * p[2]);
    pos2(p[0], -y).to_vec2() * (7.0 / (7.0 - z))
}

struct Scene {
    art: Arc<Art>,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    data: [f32; 24],
    place: [f32; 8],
}

/// What is kept on the graphics card.
struct Gpu {
    stage: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    data: wgpu::Buffer,
    place: wgpu::Buffer,
    icon: Option<(Weak<Art>, wgpu::BindGroup)>,
    /// Its size, what is on it, and how to show it
    picture: Option<([u32; 2], [f32; 24], wgpu::TextureView, wgpu::BindGroup)>,
}

const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl Gpu {
    fn new(dev: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stage"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let pipes = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("stage"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipe = |name, source: &str, format: wgpu::TextureFormat| {
            let module = dev.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(source.into()) });
            dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipes),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), targets: &[Some(format.into())], compilation_options: Default::default() }),
                multiview_mask: None,
                cache: None,
            })
        };
        let buffer = |size| dev.create_buffer(&wgpu::BufferDescriptor { label: Some("stage"), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Gpu {
            stage: pipe("stage", include_str!("stage.wgsl"), PICTURE),
            blit: pipe("stage picture", include_str!("blit.wgsl"), format),
            sampler: dev.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }),
            data: buffer(24 * 4),
            place: buffer(8 * 4),
            layout,
            icon: None,
            picture: None,
        }
    }

    fn texture(&self, dev: &wgpu::Device, [width, height]: [u32; 2], buffer: &wgpu::Buffer) -> (wgpu::Texture, wgpu::TextureView, wgpu::BindGroup) {
        let t = dev.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PICTURE,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let v = t.create_view(&Default::default());
        let b = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stage"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&v) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        (t, v, b)
    }
}

impl CallbackTrait for Scene {
    fn prepare(&self, dev: &wgpu::Device, queue: &wgpu::Queue, _: &ScreenDescriptor, encoder: &mut wgpu::CommandEncoder, kept: &mut CallbackResources) -> Vec<wgpu::CommandBuffer> {
        if !kept.contains::<Gpu>() {
            kept.insert(Gpu::new(dev, self.format));
        }
        let Some(g) = kept.get_mut::<Gpu>() else { return Vec::new() };
        queue.write_buffer(&g.place, 0, &bytes(&self.place));
        let same_icon = g.icon.as_ref().is_some_and(|(a, _)| std::ptr::eq(a.as_ptr(), Arc::as_ptr(&self.art)));
        if same_icon && g.picture.as_ref().is_some_and(|p| p.0 == self.size && p.1 == self.data) {
            return Vec::new();
        }
        if !same_icon {
            let (t, _, b) = g.texture(dev, [SIZE; 2], &g.data);
            let size = wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
            queue.write_texture(t.as_image_copy(), &self.art.pixels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: None }, size);
            g.icon = Some((Arc::downgrade(&self.art), b));
        }
        queue.write_buffer(&g.data, 0, &bytes(&self.data));
        match &mut g.picture {
            Some(p) if p.0 == self.size => p.1 = self.data,
            _ => {
                let (_, v, b) = g.texture(dev, self.size, &g.place);
                g.picture = Some((self.size, self.data, v, b));
            }
        }
        if let (Some(p), Some((_, icon))) = (&g.picture, &g.icon) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stage"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &p.2, depth_slice: None, resolve_target: None, ops: Default::default() })],
                ..Default::default()
            });
            pass.set_pipeline(&g.stage);
            pass.set_bind_group(0, icon, &[]);
            pass.draw(0..3, 0..1);
        }
        Vec::new()
    }

    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, kept: &CallbackResources) {
        if let Some((g, p)) = kept.get::<Gpu>().and_then(|g| Some((g, g.picture.as_ref()?))) {
            pass.set_pipeline(&g.blit);
            pass.set_bind_group(0, &p.3, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows the stage for a while, `gap` seconds between frames; returns when the last redraw was asked for.
    fn play(s: &mut Stage, ctx: &egui::Context, time: &mut f64, secs: f64, gap: f64, pose: Pose) -> f64 {
        let art = Arc::new(crate::art::plain(ctx));
        let (end, mut last) = (*time + secs, *time);
        while *time < end {
            *time += gap;
            let input = egui::RawInput { time: Some(*time), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                s.show(ui, Rect::from_min_size(Pos2::ZERO, vec2(900.0, 370.0)), (pos2(600.0, 180.0), 100.0), true, "a", &art, egui::Color32::BLACK, pose);
            });
            out.textures_delta.clear();
            if out.viewport_output[&egui::ViewportId::ROOT].repaint_delay < Duration::from_millis(100) {
                last = *time;
            }
        }
        last
    }

    #[test]
    fn rests_when_nothing_moves() {
        let (mut s, ctx, mut t) = (Stage::default(), egui::Context::default(), 0.0);
        let still = Pose { open: [false; 2], busy: false };
        assert!(play(&mut s, &ctx, &mut t, 3.0, 0.016, still) < 0.5, "one block: nothing to draw again");
        let from = t;
        let last = play(&mut s, &ctx, &mut t, 4.0, 0.016, Pose { open: [true; 2], busy: false });
        assert!((1.0..1.6).contains(&(last - from)), "comes apart once: {}", last - from);
        let last = play(&mut s, &ctx, &mut t, 3.0, 0.016, Pose { open: [true; 2], busy: true });
        assert!(t - last < 0.1, "a light wanders while a task runs");
        assert_eq!(s.level, Level::Full);
    }

    #[test]
    fn the_fine_picture_waits_for_the_window() {
        let (mut s, ctx) = (Stage { format: Some(wgpu::TextureFormat::Bgra8Unorm), ..Default::default() }, egui::Context::default());
        let art = Arc::new(crate::art::plain(&ctx));
        let mut show = |time: f64, width: f32| {
            let input = egui::RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 700.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                s.show(ui, Rect::from_min_size(Pos2::ZERO, vec2(width, 370.0)), (pos2(600.0, 180.0), 100.0), true, "a", &art, egui::Color32::BLACK, Pose { open: [false; 2], busy: false });
            });
            out.textures_delta.clear();
            (time - s.size.1 >= SETTLE, out.viewport_output[&egui::ViewportId::ROOT].repaint_delay)
        };
        assert!(show(1.0, 900.0).0, "at once when an app is opened");
        for i in 1..20 {
            let (fine, again) = show(1.0 + i as f64 * 0.05, 900.0 + i as f32);
            assert!(!fine && again <= Duration::from_millis(150), "drawn again soon: {fine} {again:?}");
        }
        assert!(show(2.2, 919.0).0);
    }

    #[test]
    fn a_slow_card_gets_less_to_do() {
        let (mut s, ctx, mut t) = (Stage::default(), egui::Context::default(), 0.0);
        for i in 0..8 {
            play(&mut s, &ctx, &mut t, 2.0, 0.07, Pose { open: [i % 2 == 0; 2], busy: false });
        }
        assert_eq!(s.level, Level::Still);
        let from = t;
        assert!(play(&mut s, &ctx, &mut t, 2.0, 0.07, Pose { open: [true; 2], busy: true }) - from < 0.2, "never moves again");
    }

    #[test]
    fn a_resting_picture_is_sharp_on_a_mac() {
        // The stage of a window that fills the screen of a MacBook
        let full = vec2(3176.0, 744.0);
        let moving = scale(Level::Full, false, full);
        assert!(moving < 0.6, "no more than on other screens while it moves: {moving}");
        assert_eq!(scale(Level::Full, true, full), if cfg!(target_os = "macos") { 1.0 } else { moving });
        assert_eq!(scale(Level::Still, true, full), moving, "a slow card is spared");
        assert!(scale(Level::Light, false, full) < moving);
    }

    #[test]
    fn the_shaders_are_valid() {
        for s in [include_str!("stage.wgsl"), include_str!("blit.wgsl")] {
            let m = wgpu::naga::front::wgsl::parse_str(s).unwrap();
            wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty()).validate(&m).unwrap();
        }
    }
}

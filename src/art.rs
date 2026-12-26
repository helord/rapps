//! The name and icon of the apps on the phone, as its home screen shows them. They are read out of
//! the APK where it is, a few pieces at a time, and kept in `data/icons`.

use crate::adb::{self, App};
use crate::res::{self, File, Node, Table, Value};
use crate::work;
use resvg::tiny_skia::{self, Color, FilterQuality, Pixmap, PixmapPaint, PixmapRef, Transform};
use resvg::usvg;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use zip::ZipArchive;

/// Width and height of an icon.
pub const SIZE: u32 = 256;
/// For a table that is compressed and has to be read as a whole; Android 11 and newer want it
/// uncompressed.
const MAX_TABLE: u64 = 48 << 20;
const MAX_FILE: u64 = 16 << 20;

pub struct Art {
    /// `None` when the app does not say
    pub label: Option<String>,
    /// RGBA, opaque; empty for an app in the list, see [`Gallery::full`]
    pub pixels: Vec<u8>,
    /// The colour the icon has most of, linear
    pub tint: [f32; 3],
    /// For the list
    pub small: Option<egui::TextureHandle>,
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// A file on the phone, of which only the parts that are read are copied.
struct Remote {
    serial: String,
    path: String,
    size: u64,
    at: u64,
    blocks: HashMap<u64, Vec<u8>>,
    /// How many blocks the next copy brings: more and more while reading on
    ahead: u64,
    next: u64,
    /// Set when the phone did not answer: what was found is then not all there is
    failed: Arc<AtomicBool>,
}

const BLOCK: u64 = 64 * 1024;
/// Asking takes as long as copying this many blocks more
const NEAR: u64 = 6;
/// The most blocks one copy brings, and those kept
const AHEAD: u64 = 16;
const KEPT: usize = 256;

impl Remote {
    fn open(serial: &str, path: &str, failed: &Arc<AtomicBool>) -> io::Result<Self> {
        if !work::valid_path(path) {
            return Err(work::bad_name());
        }
        // The size, and the end with the list of what is in the APK: every reader starts there.
        // The phone's shell cannot count beyond 2 GB, so it is not asked where that is
        let out = adb::exec(serial, &format!("stat -c %s '{path}' && tail -c {} '{path}' 2>/dev/null", BLOCK * 4))?;
        let line = out.iter().position(|&b| b == b'\n').unwrap_or(out.len());
        let size = String::from_utf8_lossy(&out[..line]).trim().parse().map_err(|_| other("폰에서 파일을 읽을 수 없습니다."))?;
        let blocks = ending(size, out.get(line + 1..).unwrap_or_default());
        Ok(Remote { serial: serial.to_string(), path: path.to_string(), size, at: 0, blocks, ahead: 1, next: 0, failed: failed.clone() })
    }

    fn copy(&mut self, n: u64) -> io::Result<()> {
        self.ahead = if (self.next..self.next + NEAR).contains(&n) { (self.ahead * 2).min(AHEAD) } else { 1 };
        let data = adb::exec(&self.serial, &format!("dd if='{}' bs={BLOCK} skip={n} count={} 2>/dev/null", self.path, self.ahead))?;
        if self.blocks.len() >= KEPT {
            self.blocks.clear();
        }
        self.blocks.extend((n..).zip(data.chunks(BLOCK as usize).map(<[u8]>::to_vec)));
        self.next = n + self.ahead;
        Ok(())
    }
}

/// The whole blocks in `data`, the end of a file of `size` bytes; none when it is something else.
fn ending(size: u64, data: &[u8]) -> HashMap<u64, Vec<u8>> {
    if data.len() as u64 != size.min(BLOCK * 4) {
        return HashMap::new();
    }
    let first = (size - data.len() as u64).div_ceil(BLOCK);
    let skip = (first * BLOCK + data.len() as u64 - size) as usize;
    (first..).zip(data[skip..].chunks(BLOCK as usize).map(<[u8]>::to_vec)).collect()
}

impl Read for Remote {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.size || out.is_empty() {
            return Ok(0);
        }
        let n = self.at / BLOCK;
        if !self.blocks.contains_key(&n) {
            self.copy(n).inspect_err(|_| self.failed.store(true, Ordering::Relaxed))?;
        }
        let from = (self.at % BLOCK) as usize;
        let b = self.blocks.get(&n).and_then(|b| b.get(from..)).filter(|b| !b.is_empty()).ok_or_else(|| {
            self.failed.store(true, Ordering::Relaxed);
            io::Error::from(io::ErrorKind::UnexpectedEof)
        })?;
        let len = b.len().min(out.len());
        out[..len].copy_from_slice(&b[..len]);
        self.at += len as u64;
        Ok(len)
    }
}

impl Seek for Remote {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// One file read by two: each has its own place in it.
#[derive(Clone)]
struct Both {
    file: Arc<Mutex<Box<dyn File>>>,
    at: u64,
}

impl Both {
    fn file(&self) -> MutexGuard<'_, Box<dyn File>> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Read for Both {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut f = self.file();
        f.seek(SeekFrom::Start(self.at))?;
        let n = f.read(out)?;
        drop(f);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Both {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::End(_) => self.file().seek(to)?,
            SeekFrom::Current(n) => self.at.checked_add_signed(n).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?,
        };
        Ok(self.at)
    }
}

/// One APK of an app.
struct Part {
    zip: ZipArchive<Both>,
    table: Option<Table>,
}

impl Part {
    fn new(f: Box<dyn File>) -> io::Result<Self> {
        let file = Both { file: Arc::new(Mutex::new(f)), at: 0 };
        let mut zip = ZipArchive::new(file.clone()).map_err(other)?;
        let plain = zip.by_name("resources.arsc").ok().filter(|f| f.compression() == zip::CompressionMethod::Stored).and_then(|f| Some((f.data_start()?, f.size())));
        if let Some((start, size)) = plain {
            return Ok(Part { zip, table: Some(Table::within(Box::new(file), start, size)) });
        }
        let table = match read(&mut zip, "resources.arsc", MAX_TABLE) {
            Ok(t) => Some(Table::new(t)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(Part { zip, table })
    }
}

fn read(zip: &mut ZipArchive<impl File>, name: &str, max: u64) -> io::Result<Vec<u8>> {
    let f = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Err(io::ErrorKind::NotFound.into()),
        Err(e) => return Err(other(e)),
    };
    if f.size() > max {
        return Err(io::ErrorKind::NotFound.into());
    }
    let mut out = Vec::new();
    f.take(max).read_to_end(&mut out)?;
    Ok(out)
}

/// The APKs of one app.
struct Apk {
    parts: Vec<Part>,
}

/// A colour, or a gradient for the drawing it is used in.
enum Paint {
    Solid(u32),
    Gradient(Node),
}

impl Apk {
    /// The value of a resource that suits best, and the APK it is in.
    fn best(&self, id: u32, text: bool) -> Option<(usize, Value)> {
        let all = self.parts.iter().enumerate().filter_map(|(i, p)| Some((i, p.table.as_ref()?.best(id, text)?)));
        all.max_by_key(|(_, (rank, _))| *rank).map(|(i, (_, v))| (i, v))
    }

    fn follow(&self, v: &Value, text: bool) -> Option<(usize, Value)> {
        let (mut part, mut v) = (0, v.clone());
        for _ in 0..12 {
            let Value::Ref(id) = v else { return Some((part, v)) };
            // The few of the system's own that icons use
            let own = match id {
                0x0106_000B => Some(0xFFFF_FFFF),
                0x0106_000C => Some(0xFF00_0000),
                0x0106_000D => Some(0),
                _ => None,
            };
            (part, v) = match own {
                Some(c) => (0, Value::Color(c)),
                None => self.best(id, text)?,
            };
        }
        None
    }

    fn file(&mut self, part: usize, name: &str) -> io::Result<Vec<u8>> {
        read(&mut self.parts[part].zip, name, MAX_FILE)
    }

    fn paint(&mut self, v: &Value) -> Option<Paint> {
        if let (part, Value::Text(name)) = self.follow(v, false)?
            && !name.starts_with('#')
        {
            let mut n = res::xml(&self.file(part, &name).ok()?)?;
            if n.name == "gradient" {
                // Its colours may be references, also to a choice by state
                n.resolve(|v| match v {
                    Value::Ref(_) => match self.follow(v, false)?.1 {
                        Value::Text(_) => self.solid(v).map(Value::Color),
                        v => Some(v),
                    },
                    _ => None,
                });
                return Some(Paint::Gradient(n));
            }
        }
        self.solid(v).map(Paint::Solid)
    }

    /// One colour, never a gradient.
    fn solid(&mut self, v: &Value) -> Option<u32> {
        let mut v = v.clone();
        for _ in 0..4 {
            v = match self.follow(&v, false)? {
                (_, Value::Color(c)) => return Some(c),
                (_, Value::Text(name)) if name.starts_with('#') => {
                    let c = u32::from_str_radix(&name[1..], 16).ok()?;
                    return Some(if name.len() <= 7 { c | 0xFF00_0000 } else { c });
                }
                // A choice by state: the last one is for all others
                (part, Value::Text(name)) => res::xml(&self.file(part, &name).ok()?)?.children.iter().rev().find_map(|i| i.get("color"))?.clone(),
                _ => return None,
            };
        }
        None
    }

    /// Draws `v` over `r` (left, top, width, height). False when nothing of it could be drawn.
    fn draw(&mut self, v: &Value, to: &mut Pixmap, r: [f32; 4], depth: u32) -> bool {
        let Some((part, v)) = self.follow(v, false).filter(|_| depth < 8) else { return false };
        match v {
            Value::Color(c) => {
                fill(to, r, c);
                true
            }
            Value::Text(name) => {
                let Ok(data) = self.file(part, &name) else { return false };
                match res::xml(&data) {
                    Some(n) => self.draw_node(&n, to, r, depth + 1),
                    None => picture(&data).is_some_and(|p| {
                        let (w, h) = (r[2] / p.width() as f32, r[3] / p.height() as f32);
                        to.draw_pixmap(0, 0, p.as_ref(), &smooth(), Transform::from_row(w, 0.0, 0.0, h, r[0], r[1]), None);
                        true
                    }),
                }
            }
            _ => false,
        }
    }

    fn draw_node(&mut self, n: &Node, to: &mut Pixmap, r: [f32; 4], depth: u32) -> bool {
        if depth >= 8 {
            return false;
        }
        match n.name.as_str() {
            "vector" => self.vector(n, to, r),
            "shape" => self.shape(n, to, r),
            "adaptive-icon" => {
                // Two layers of 108 dp, of which the middle 72 are seen
                let big = [r[0] - r[2] * 0.25, r[1] - r[3] * 0.25, r[2] * 1.5, r[3] * 1.5];
                let mut any = false;
                for layer in ["background", "foreground"] {
                    any |= n.child(layer).is_some_and(|l| self.inner(l, "drawable", to, big, depth));
                }
                any
            }
            "inset" => {
                let edge = |name: &str| match n.get(name).or(n.get("inset")) {
                    Some(Value::Part(p)) => *p,
                    Some(Value::Size(dp)) => dp / 108.0,
                    _ => 0.0,
                };
                let (l, t, rt, b) = (edge("insetLeft"), edge("insetTop"), edge("insetRight"), edge("insetBottom"));
                self.inner(n, "drawable", to, [r[0] + l * r[2], r[1] + t * r[3], r[2] * (1.0 - l - rt).max(0.0), r[3] * (1.0 - t - b).max(0.0)], depth)
            }
            "bitmap" | "nine-patch" => self.inner(n, "src", to, r, depth),
            "color" => self.inner(n, "color", to, r, depth),
            "layer-list" => {
                let mut any = false;
                for i in n.children.iter().filter(|c| c.name == "item") {
                    any |= self.inner(i, "drawable", to, r, depth);
                }
                any
            }
            "animated-vector" | "rotate" | "scale" | "clip" => self.inner(n, "drawable", to, r, depth),
            "selector" | "level-list" | "animation-list" => n.children.last().is_some_and(|i| self.inner(i, "drawable", to, r, depth)),
            _ => false,
        }
    }

    /// What an element refers to, or has written inside.
    fn inner(&mut self, n: &Node, name: &str, to: &mut Pixmap, r: [f32; 4], depth: u32) -> bool {
        match n.get(name) {
            Some(v) => self.draw(v, to, r, depth + 1),
            None => n.children.first().is_some_and(|c| self.draw_node(c, to, r, depth + 1)),
        }
    }

    fn vector(&mut self, n: &Node, to: &mut Pixmap, r: [f32; 4]) -> bool {
        let (Some(w), Some(h)) = (n.number("viewportWidth"), n.number("viewportHeight")) else { return false };
        let mut svg = Svg::default();
        self.group(n, &mut svg);
        svg.draw(to, r, w, h, n.number("alpha").unwrap_or(1.0))
    }

    fn group(&mut self, n: &Node, svg: &mut Svg) {
        let mut clips = 0;
        for c in &n.children {
            match c.name.as_str() {
                "group" => {
                    let get = |k: &str, or| c.number(k).unwrap_or(or);
                    let (px, py) = (get("pivotX", 0.0), get("pivotY", 0.0));
                    let _ = write!(svg.body, "<g transform=\"translate({} {}) rotate({}) scale({} {}) translate({} {})\">", get("translateX", 0.0) + px, get("translateY", 0.0) + py, get("rotation", 0.0), get("scaleX", 1.0), get("scaleY", 1.0), -px, -py);
                    self.group(c, svg);
                    svg.body.push_str("</g>");
                }
                // Holds for everything after it in the group
                "clip-path" => {
                    if let Some(d) = self.path_data(c) {
                        svg.count += 1;
                        let _ = write!(svg.defs, "<clipPath id=\"p{0}\"><path d=\"{d}\"/></clipPath>", svg.count);
                        let _ = write!(svg.body, "<g clip-path=\"url(#p{})\">", svg.count);
                        clips += 1;
                    }
                }
                "path" => {
                    let Some(d) = self.path_data(c) else { continue };
                    let _ = write!(svg.body, "<path d=\"{d}\"");
                    let fill = c.get("fillColor").and_then(|v| self.paint(v));
                    svg.paint("fill", fill, c.number("fillAlpha").unwrap_or(1.0));
                    if let Some(p) = c.get("strokeColor").and_then(|v| self.paint(v)) {
                        svg.paint("stroke", Some(p), c.number("strokeAlpha").unwrap_or(1.0));
                        let _ = write!(svg.body, " stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"{}\"", c.number("strokeWidth").unwrap_or(0.0), pick(c, "strokeLineCap", ["butt", "round", "square"]), pick(c, "strokeLineJoin", ["miter", "round", "bevel"]));
                    }
                    let _ = write!(svg.body, " fill-rule=\"{}\"/>", pick(c, "fillType", ["nonzero", "evenodd", "nonzero"]));
                }
                _ => {}
            }
        }
        for _ in 0..clips {
            svg.body.push_str("</g>");
        }
    }

    fn path_data(&self, n: &Node) -> Option<String> {
        match self.follow(n.get("pathData")?, true)?.1 {
            // Nothing else belongs in one, and it ends up in an XML attribute
            Value::Text(s) if s.chars().all(|c| c.is_ascii_alphanumeric() || " ,.+-\n\r\t".contains(c)) => Some(s),
            _ => None,
        }
    }

    fn shape(&mut self, n: &Node, to: &mut Pixmap, r: [f32; 4]) -> bool {
        let fill = match n.child("gradient") {
            // The colours may be references: written out here
            Some(g) => {
                let mut stops = Vec::new();
                for k in ["startColor", "centerColor", "endColor"] {
                    if let Some(Paint::Solid(c)) = g.get(k).cloned().and_then(|v| self.paint(&v)) {
                        stops.push(c);
                    }
                }
                let a = g.number("angle").unwrap_or(0.0).to_radians();
                let (x, y) = (a.cos() * 54.0, -a.sin() * 54.0);
                (stops.len() > 1).then_some((stops, [54.0 - x, 54.0 - y, 54.0 + x, 54.0 + y]))
            }
            None => None,
        };
        let mut svg = Svg::default();
        svg.body.push_str(if n.number("shape") == Some(1.0) { "<circle cx=\"54\" cy=\"54\" r=\"54\"" } else { "<rect width=\"108\" height=\"108\"" });
        match (fill, n.child("solid").and_then(|s| s.get("color")).cloned()) {
            (Some((stops, line)), _) => {
                let _ = write!(svg.defs, "<linearGradient id=\"s\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">", line[0], line[1], line[2], line[3]);
                let last = stops.len() - 1;
                for (i, c) in stops.into_iter().enumerate() {
                    svg.stop(i as f32 / last as f32, c);
                }
                svg.defs.push_str("</linearGradient>");
                svg.body.push_str(" fill=\"url(#s)\"");
            }
            (None, Some(c)) => {
                let p = self.paint(&c);
                svg.paint("fill", p, 1.0);
            }
            (None, None) => return false,
        }
        svg.body.push_str("/>");
        svg.draw(to, r, 108.0, 108.0, 1.0)
    }

    /// The name and the finished icon.
    fn look(&mut self) -> io::Result<(Option<String>, Option<Pixmap>)> {
        let manifest = self.file(0, "AndroidManifest.xml")?;
        let Some(manifest) = res::xml(&manifest) else { return Ok((None, None)) };
        let Some(app) = manifest.child("application") else { return Ok((None, None)) };
        let label = app.get("label").and_then(|v| self.follow(v, true)).and_then(|(_, v)| match v {
            Value::Text(s) => Some(s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()),
            _ => None,
        });
        let mut to = Pixmap::new(SIZE, SIZE).ok_or_else(|| other("그림을 만들 수 없습니다."))?;
        let icon = app.get("icon").cloned().is_some_and(|v| self.draw(&v, &mut to, [0.0, 0.0, SIZE as f32, SIZE as f32], 0));
        Ok((label, icon.then_some(to)))
    }
}

fn pick<'a>(n: &Node, name: &str, all: [&'a str; 3]) -> &'a str {
    all.get(n.number(name).unwrap_or(0.0) as usize).unwrap_or(&all[0])
}

fn smooth() -> PixmapPaint {
    PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }
}

fn color(c: u32) -> Color {
    let [a, r, g, b] = c.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

fn fill(to: &mut Pixmap, r: [f32; 4], c: u32) {
    let mut p = tiny_skia::Paint::default();
    p.set_color(color(c));
    if let Some(r) = tiny_skia::Rect::from_xywh(r[0], r[1], r[2], r[3]) {
        to.fill_rect(r, &p, Transform::identity(), None);
    }
}

/// A drawing on its way to the SVG renderer.
#[derive(Default)]
struct Svg {
    defs: String,
    body: String,
    count: u32,
}

impl Svg {
    fn stop(&mut self, at: f32, c: u32) {
        let [a, r, g, b] = c.to_be_bytes();
        let _ = write!(self.defs, "<stop offset=\"{at}\" stop-color=\"rgb({r},{g},{b})\" stop-opacity=\"{}\"/>", a as f32 / 255.0);
    }

    fn paint(&mut self, what: &str, p: Option<Paint>, alpha: f32) {
        let _ = match p {
            None => write!(self.body, " {what}=\"none\""),
            Some(Paint::Solid(c)) => {
                let [a, r, g, b] = c.to_be_bytes();
                write!(self.body, " {what}=\"rgb({r},{g},{b})\" {what}-opacity=\"{}\"", a as f32 / 255.0 * alpha)
            }
            Some(Paint::Gradient(n)) => {
                self.count += 1;
                let id = self.count;
                let get = |k: &str| n.number(k).unwrap_or(0.0);
                let kind = if n.number("type") == Some(1.0) { "radialGradient" } else { "linearGradient" };
                let _ = write!(self.defs, "<{kind} id=\"g{id}\" gradientUnits=\"userSpaceOnUse\" ");
                let _ = match kind {
                    "radialGradient" => write!(self.defs, "cx=\"{}\" cy=\"{}\" r=\"{}\">", get("centerX"), get("centerY"), get("gradientRadius")),
                    _ => write!(self.defs, "x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">", get("startX"), get("startY"), get("endX"), get("endY")),
                };
                let solid = |v: Option<&Value>| match v {
                    Some(Value::Color(c)) => Some(*c),
                    _ => None,
                };
                let mut stops: Vec<(f32, u32)> = n.children.iter().filter_map(|i| Some((i.number("offset")?, solid(i.get("color"))?))).collect();
                if stops.is_empty() {
                    stops = [("startColor", 0.0), ("centerColor", 0.5), ("endColor", 1.0)].into_iter().filter_map(|(k, at)| Some((at, solid(n.get(k))?))).collect();
                }
                for (at, c) in stops {
                    self.stop(at, c);
                }
                let _ = write!(self.defs, "</{kind}>");
                write!(self.body, " {what}=\"url(#g{id})\" {what}-opacity=\"{alpha}\"")
            }
        };
    }

    fn draw(&self, to: &mut Pixmap, r: [f32; 4], w: f32, h: f32, alpha: f32) -> bool {
        let text = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><defs>{}</defs><g opacity=\"{alpha}\">{}</g></svg>", self.defs, self.body);
        let Ok(tree) = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()) else { return false };
        resvg::render(&tree, Transform::from_row(r[2] / w, 0.0, 0.0, r[3] / h, r[0], r[1]), &mut to.as_mut());
        true
    }
}

/// A PNG or WebP file, not much larger than it will be shown.
fn picture(data: &[u8]) -> Option<Pixmap> {
    let (w, h, rgba) = if data.starts_with(b"RIFF") {
        let mut d = image_webp::WebPDecoder::new(io::Cursor::new(data)).ok()?;
        let (w, h) = d.dimensions();
        if w > 4096 || h > 4096 {
            return None;
        }
        let mut b = vec![0; d.output_buffer_size()?];
        d.read_image(&mut b).ok()?;
        (w, h, if d.has_alpha() { b } else { b.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() })
    } else {
        decode_png(data)?
    };
    let mut p = Pixmap::new(w, h)?;
    for (to, from) in p.pixels_mut().iter_mut().zip(rgba.chunks_exact(4)) {
        *to = tiny_skia::ColorU8::from_rgba(from[0], from[1], from[2], from[3]).premultiply();
    }
    // Halved until bilinear filtering is enough
    while p.width() > SIZE * 3 && p.height() > SIZE * 3 {
        let mut half = Pixmap::new(p.width() / 2, p.height() / 2)?;
        half.draw_pixmap(0, 0, p.as_ref(), &smooth(), Transform::from_scale(0.5, 0.5), None);
        p = half;
    }
    Some(p)
}

fn decode_png(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut d = png::Decoder::new_with_limits(io::Cursor::new(data), png::Limits { bytes: 128 << 20 });
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().ok()?;
    let mut b = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut b).ok()?;
    b.truncate(i.buffer_size());
    let rgba = match i.color_type {
        png::ColorType::Rgba => b,
        png::ColorType::GrayscaleAlpha => b.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some((i.width, i.height, rgba))
}

/// Older icons have a shape of their own: they go on a tile, a little smaller.
fn on_tile(p: Pixmap) -> Option<Pixmap> {
    if p.pixels().iter().filter(|c| c.alpha() < 250).count() < p.pixels().len() / 200 {
        return opaque(p.as_ref(), 0xFF20_2227, 1.0);
    }
    // A white drawing needs a dark one
    let (light, all) = p.pixels().iter().fold((0u64, 1u64), |(l, n), c| (l + c.red().min(c.green()).min(c.blue()) as u64, n + c.alpha() as u64));
    opaque(p.as_ref(), if light * 10 > all * 8 { 0xFF3A_4350 } else { 0xFFF1_F2F4 }, 0.76)
}

fn opaque(p: PixmapRef, back: u32, scale: f32) -> Option<Pixmap> {
    let mut to = Pixmap::new(SIZE, SIZE)?;
    to.fill(color(back));
    let edge = SIZE as f32 * (1.0 - scale) / 2.0;
    to.draw_pixmap(0, 0, p, &smooth(), Transform::from_row(scale, 0.0, 0.0, scale, edge, edge), None);
    Some(to)
}

/// For apps without an icon of their own, and while one is on its way.
pub fn plain(ctx: &egui::Context) -> Art {
    let mut a = blank();
    a.shrink(ctx, "no icon");
    a
}

fn blank() -> Art {
    let mut p = Pixmap::new(SIZE, SIZE).expect("a small picture");
    let svg = Svg { defs: "<linearGradient id=\"a\" x2=\"0\" y2=\"1\"><stop stop-color=\"#4a505c\"/><stop offset=\"1\" stop-color=\"#2b2f37\"/></linearGradient>".into(), body: "<rect width=\"24\" height=\"24\" fill=\"url(#a)\"/><path d=\"M12 6.2l5.2 2.9v5.8L12 17.8l-5.2-2.9V9.100zM6.800 9.100l5.200 3 5.200-3M12 12.100v5.700\" fill=\"none\" stroke=\"#c3c9d4\" stroke-width=\"0.900\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>".into(), count: 0 };
    svg.draw(&mut p, [0.0, 0.0, SIZE as f32, SIZE as f32], 24.0, 24.0, 1.0);
    let pixels = p.take();
    Art { label: None, tint: GREY, pixels, small: None }
}

/// The light for an app without a colour of its own.
const GREY: [f32; 3] = [0.42, 0.52, 0.72];

/// The hue an icon has most of, as light.
fn tint(pixels: &[u8]) -> [f32; 3] {
    let mut bins = [[0f32; 4]; 18];
    let mut all = 0.0;
    for p in pixels.chunks_exact(4).step_by(3) {
        let h = egui::ecolor::Hsva::from_srgb([p[0], p[1], p[2]]);
        let w = h.s * h.s * h.v;
        let b = &mut bins[((h.h * 18.0) as usize).min(17)];
        for i in 0..3 {
            b[i] += (p[i] as f32 / 255.0).powf(2.2) * w;
        }
        b[3] += w;
        all += 1.0;
    }
    let b = bins.into_iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap_or_default();
    // Hardly any colour: a cool grey
    if b[3] < all * 0.01 {
        return GREY;
    }
    let c = [b[0], b[1], b[2]].map(|v| v / b[3]);
    let high = c.into_iter().fold(0.05, f32::max);
    c.map(|v| v / high * 0.8)
}

impl Art {
    fn new(label: Option<String>, icon: Option<Vec<u8>>) -> Self {
        match icon.filter(|p| p.len() == (SIZE * SIZE * 4) as usize) {
            Some(pixels) => Art { label, tint: tint(&pixels), pixels, small: None },
            None => Art { label, ..blank() },
        }
    }

    /// Averaged down, so that it stays smooth in the list.
    fn shrink(&mut self, ctx: &egui::Context, name: &str) {
        const K: usize = 4;
        let n = SIZE as usize / K;
        let mut small = Vec::with_capacity(n * n * 4);
        for at in 0..n * n {
            for c in 0..4 {
                let sum: usize = (0..K * K).map(|i| self.pixels[(((at / n) * K + i / K) * SIZE as usize + (at % n) * K + i % K) * 4 + c] as usize).sum();
                small.push((sum / (K * K)) as u8);
            }
        }
        self.small = Some(ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied([n; 2], &small), egui::TextureOptions::LINEAR));
    }
}

/// Whether a split APK may have the icon or the Korean name.
fn helps(file: &str) -> bool {
    file.starts_with("split_") && (file.ends_with("dpi.apk") || file.ends_with(".ko.apk"))
}

/// Reads an app's name and icon from the phone.
fn fetch(serial: &str, path: &str) -> io::Result<(Option<String>, Option<Vec<u8>>)> {
    let failed = Arc::new(AtomicBool::new(false));
    let mut parts = vec![Part::new(Box::new(Remote::open(serial, path, &failed)?))?];
    // One name a line: some phones put several on it otherwise.
    // The pictures may be in the APK for the phone's screen, and the name in the one for its language
    if path.ends_with("/base.apk") {
        let list = adb::exec(serial, &format!("ls -1 '{}'", work::app_dir(path)))?;
        for f in String::from_utf8_lossy(&list).lines().map(str::trim).filter(|f| helps(f)) {
            if let Ok(p) = Remote::open(serial, &format!("{}/{f}", work::app_dir(path)), &failed).and_then(|r| Part::new(Box::new(r))) {
                parts.push(p);
            }
        }
    }
    let found = drawn(parts)?;
    if failed.load(Ordering::Relaxed) {
        // Not to be kept as if the app had none
        return Err(other("폰에서 파일을 읽을 수 없습니다."));
    }
    Ok(found)
}

fn drawn(parts: Vec<Part>) -> io::Result<(Option<String>, Option<Vec<u8>>)> {
    let (label, icon) = Apk { parts }.look()?;
    // One plain colour says nothing: part of it could not be drawn
    let seen = |p: &Vec<u8>| p.chunks_exact(4).any(|c| c.iter().zip(p).any(|(a, b)| a.abs_diff(*b) > 24));
    Ok((label, icon.and_then(on_tile).map(Pixmap::take).filter(seen)))
}

/// Name and icon of an app given as files, each with the name it has on a phone, the base first.
pub fn of_files<'a>(ctx: &egui::Context, package: &str, files: impl Iterator<Item = (&'a Path, &'a str)>) -> Art {
    let open = |p: &Path| Part::new(Box::new(io::BufReader::new(std::fs::File::open(p)?)));
    let parts: Vec<Part> = files.enumerate().filter(|(i, (_, name))| *i == 0 || helps(name)).filter_map(|(_, (p, _))| open(p).ok()).collect();
    // A damaged APK can still be decompiled
    let look = std::panic::AssertUnwindSafe(|| if parts.is_empty() { None } else { drawn(parts).ok() });
    let (label, icon) = std::panic::catch_unwind(look).ok().flatten().unwrap_or_default();
    let mut art = Art::new(label, icon);
    art.shrink(ctx, package);
    art
}

/// Whether the app on the phone was signed by rapps; only the end of its APK is read.
pub fn signed_by_rapps(serial: &str, path: &str) -> io::Result<bool> {
    crate::sign::by_rapps(&mut Remote::open(serial, path, &Arc::default())?)
}

/// Kept as the name on one line and the icon as PNG.
fn keep(file: &Path, label: Option<&str>, icon: Option<&[u8]>) -> io::Result<()> {
    let mut out = format!("{}\n", label.unwrap_or_default()).into_bytes();
    if let Some(p) = icon {
        let mut e = png::Encoder::new(&mut out, SIZE, SIZE);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().and_then(|mut w| w.write_image_data(p)).map_err(other)?;
    }
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Never half a file under the final name
    let mut new = file.as_os_str().to_owned();
    new.push(".new");
    std::fs::write(&new, out)?;
    std::fs::rename(new, file)
}

fn kept(file: &Path) -> Option<(Option<String>, Option<Vec<u8>>)> {
    let b = std::fs::read(file).ok()?;
    let end = b.iter().position(|&c| c == b'\n')?;
    let label = String::from_utf8(b[..end].to_vec()).ok()?;
    let icon = match &b[end + 1..] {
        [] => None,
        p => Some(decode_png(p).filter(|p| (p.0, p.1) == (SIZE, SIZE))?.2),
    };
    Some((Some(label).filter(|l| !l.is_empty()), icon))
}

struct Wanted {
    key: u64,
    serial: String,
    app: App,
    /// The latest frame that showed the app; 0 = none yet
    seen: u64,
}

#[derive(Default)]
struct Queue {
    /// Of those seen in the same frame, the last one is next
    wanted: Vec<Wanted>,
    /// `None` = on its way, or it could not be read
    done: HashMap<u64, Option<Arc<Art>>>,
    /// Something else needs the phone
    paused: bool,
    closed: bool,
}

impl Queue {
    /// The next one to read: what is on the screen goes before all others.
    fn next(&mut self) -> Option<Wanted> {
        let i = self.wanted.iter().enumerate().max_by_key(|(_, w)| w.seen)?.0;
        Some(self.wanted.remove(i))
    }

    /// What is known of an app shown in `frame`; asks for it if that is nothing.
    fn get(&mut self, key: u64, serial: &str, app: &App, frame: u64) -> Option<Arc<Art>> {
        match self.done.get(&key) {
            Some(Some(d)) => return Some(d.clone()),
            Some(None) => {
                if let Some(w) = self.wanted.iter_mut().find(|w| w.key == key) {
                    w.seen = frame;
                }
            }
            None => {
                self.done.insert(key, None);
                // Before those already there: rows are drawn from the top, and read in that order
                self.wanted.insert(0, Wanted { key, serial: serial.to_string(), app: app.clone(), seen: frame });
            }
        }
        None
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How many apps are read at once. Most of the time goes into waiting for the phone's answers; more
/// than these gain little (measured on a Galaxy with 164 apps).
const READERS: usize = 8;

/// Reads names and icons away from the window, those on the screen first.
pub struct Gallery {
    shared: Arc<Shared>,
    dir: PathBuf,
    /// The app that was last asked for in full
    full: Mutex<Option<(u64, Arc<Art>)>>,
}

/// An app that was replaced is installed in another place or has another version.
fn key(serial: &str, a: &App) -> u64 {
    // Not random: it is also the name of the file
    let mut h = std::hash::DefaultHasher::new();
    // The number goes up when more is read than before, so that nobody keeps the old ones
    (4, serial, &a.package, &a.path, &a.version_code).hash(&mut h);
    h.finish()
}

impl Gallery {
    pub fn new(ctx: &egui::Context, dir: PathBuf) -> Self {
        let shared = Arc::new(Shared { queue: Mutex::default(), wake: Condvar::new() });
        for _ in 0..READERS {
            let (s, ctx, dir) = (shared.clone(), ctx.clone(), dir.clone());
            std::thread::spawn(move || loop {
                let mut q = s.lock();
                let Wanted { key, serial, app, .. } = loop {
                    if q.closed {
                        return;
                    }
                    match if q.paused { None } else { q.next() } {
                        Some(w) => break w,
                        None => q = s.wake.wait(q).unwrap_or_else(PoisonError::into_inner),
                    }
                };
                drop(q);
                let file = dir.join(format!("{key:016x}"));
                let found = kept(&file).map(|k| (k, true)).or_else(|| {
                    // A damaged APK must not end the reading of all others
                    let new = std::panic::catch_unwind(|| fetch(&serial, &app.path)).ok()?.ok()?;
                    let safe = keep(&file, new.0.as_deref(), new.1.as_deref()).is_ok();
                    Some((new, safe))
                });
                if let Some(((label, icon), safe)) = found {
                    let mut art = Art::new(label, icon);
                    art.shrink(&ctx, &app.package);
                    if safe {
                        // A quarter of a megabyte for each app; the file has them for the one that is opened
                        art.pixels = Vec::new();
                    }
                    s.lock().done.insert(key, Some(Arc::new(art)));
                    ctx.request_repaint();
                }
            });
        }
        Gallery { shared, dir, full: Mutex::default() }
    }

    /// The name and icon of an app shown in `frame`, once they are there.
    pub fn get(&self, serial: &str, a: &App, frame: u64) -> Option<Arc<Art>> {
        let mut q = self.shared.lock();
        let before = q.wanted.len();
        let found = q.get(key(serial, a), serial, a, frame);
        if q.wanted.len() > before {
            self.shared.wake.notify_one();
        }
        found
    }

    /// The same with the icon in full size, for the one app whose workspace is open.
    pub fn full(&self, serial: &str, a: &App, frame: u64) -> Option<Arc<Art>> {
        let known = self.get(serial, a, frame)?;
        if !known.pixels.is_empty() {
            return Some(known);
        }
        let key = key(serial, a);
        let mut full = self.full.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, art)) = full.as_ref().filter(|f| f.0 == key) {
            return Some(art.clone());
        }
        let icon = kept(&self.dir.join(format!("{key:016x}"))).and_then(|k| k.1);
        let art = Arc::new(Art::new(known.label.clone(), icon));
        *full = Some((key, art.clone()));
        Some(art)
    }

    /// The app's name if it is known already.
    pub fn label(&self, serial: &str, a: &App) -> Option<String> {
        self.shared.lock().done.get(&key(serial, a))?.as_ref()?.label.clone()
    }

    /// Those of a new list, the first ones first; what failed before gets another chance.
    pub fn expect<'a>(&self, serial: &str, apps: impl DoubleEndedIterator<Item = &'a App>) {
        let mut q = self.shared.lock();
        q.done.retain(|_, d| d.is_some());
        q.wanted.clear();
        for a in apps.rev() {
            let key = key(serial, a);
            if !q.done.contains_key(&key) {
                q.done.insert(key, None);
                q.wanted.push(Wanted { key, serial: serial.to_string(), app: a.clone(), seen: 0 });
            }
        }
        self.shared.wake.notify_all();
    }

    pub fn pause(&self, on: bool) {
        let mut q = self.shared.lock();
        if q.paused != on {
            q.paused = on;
            self.shared.wake.notify_all();
        }
    }
}

impl Drop for Gallery {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn at(p: &[u8], x: u32, y: u32) -> [u8; 3] {
        let i = ((y * SIZE + x) * 4) as usize;
        [p[i], p[i + 1], p[i + 2]]
    }

    #[test]
    fn reads_the_name_and_draws_the_icon() {
        let part = Part::new(Box::new(io::Cursor::new(include_bytes!("../testdata/icon.apk")))).unwrap();
        let (label, icon) = Apk { parts: vec![part] }.look().unwrap();
        assert_eq!(label.as_deref(), Some("아이콘 시험"), "Korean where there is any");
        let p = on_tile(icon.unwrap()).unwrap().take();
        // The drawn icon, not one of the older pictures; its middle 72 of 108 dp
        assert_eq!(at(&p, 128, 10), [0, 0xC0, 0x40], "a colour that refers to another");
        assert_eq!(at(&p, 20, 20), [255; 3], "a colour of the system");
        let (l, r) = (at(&p, 70, 128), at(&p, 186, 128));
        assert!(l[0] > 220 && l[2] < 40 && r[2] > 220 && r[0] < 40, "a gradient in a moved group: {l:?} {r:?}");
        assert_eq!(at(&p, 128, 200), [0, 0xC0, 0x40]);

        // As kept on the disk
        let w = crate::export::work_folder().unwrap();
        let file = w.path().join("icons").join("a");
        keep(&file, Some("이름"), Some(&p)).unwrap();
        assert_eq!(kept(&file).unwrap(), (Some("이름".into()), Some(p)));
        keep(&file, None, None).unwrap();
        assert_eq!(kept(&file).unwrap(), (None, None));
        std::fs::write(&file, b"x\nnot a picture").unwrap();
        assert!(kept(&file).is_none());
    }

    #[test]
    fn gradients_may_refer_to_their_colours() {
        let part = Part::new(Box::new(io::Cursor::new(include_bytes!("../testdata/gradient.apk")))).unwrap();
        let p = Apk { parts: vec![part] }.look().unwrap().1.unwrap().take();
        // Written as a list on the left, as start and end on the right
        let (red, blue) = (|c: [u8; 3]| c[0] > 190 && c[2] < 70, |c: [u8; 3]| c[2] > 190 && c[0] < 70);
        assert!(red(at(&p, 80, 50)) && blue(at(&p, 80, 206)), "{:?} {:?}", at(&p, 80, 50), at(&p, 80, 206));
        assert!(blue(at(&p, 176, 50)) && red(at(&p, 176, 206)), "{:?} {:?}", at(&p, 176, 50), at(&p, 176, 206));
        assert_eq!(at(&p, 128, 128), [255; 3]);
    }

    #[test]
    fn the_end_of_a_file_is_put_in_its_place() {
        for size in [0, 10, BLOCK, BLOCK * 4, BLOCK * 4 + 1, BLOCK * 9 - 1, BLOCK * 9, BLOCK * 9 + 7, 3_206_290_595] {
            let from = size.saturating_sub(BLOCK * 4);
            let byte = |i: u64| (i % 251) as u8;
            let data: Vec<u8> = (from..size).map(byte).collect();
            let blocks = ending(size, &data);
            assert_eq!(blocks.len() as u64, size.div_ceil(BLOCK) - from.div_ceil(BLOCK), "{size}");
            for (n, b) in blocks {
                assert_eq!(b.len() as u64, BLOCK.min(size - n * BLOCK), "{size} {n}");
                assert!(b.iter().zip(n * BLOCK..).all(|(b, i)| *b == byte(i)), "{size} {n}");
            }
            assert!(ending(size + 1, &data).is_empty() || size >= BLOCK * 4);
        }
    }

    #[test]
    fn gradients_may_refer_to_a_choice() {
        let part = Part::new(Box::new(io::Cursor::new(include_bytes!("../testdata/state.apk")))).unwrap();
        let p = Apk { parts: vec![part] }.look().unwrap().1.unwrap().take();
        let (top, bottom) = (at(&p, 128, 4), at(&p, 128, 251));
        assert!(top[0] > 190 && top[1] < 60 && top[2] < 70 && bottom[2] > 190 && bottom[0] < 70, "{top:?} {bottom:?}");
    }

    #[test]
    fn what_is_on_the_screen_is_read_first() {
        let app = |i: u64| App { package: format!("app{i}"), system: false, disabled: false, version_code: None, installer: None, path: String::new() };
        let mut q = Queue::default();
        // A list of 1 to 6, as `expect` leaves it
        for i in (1..=6).rev() {
            q.done.insert(i, None);
            q.wanted.push(Wanted { key: i, serial: String::new(), app: app(i), seen: 0 });
        }
        assert_eq!(q.next().unwrap().key, 1, "nothing shown yet: from the top");
        // Scrolled to 4 and 5, with 9 between them that nobody asked for before
        for i in [4, 9, 5] {
            assert!(q.get(i, "", &app(i), 7).is_none());
        }
        assert_eq!(q.next().unwrap().key, 4);
        // Then 6 was opened
        q.get(6, "", &app(6), 8);
        let rest: Vec<u64> = std::iter::from_fn(|| q.next()).map(|w| w.key).collect();
        assert_eq!(rest, [6, 5, 9, 2, 3]);
        q.done.insert(6, Some(Arc::new(blank())));
        assert!(q.get(6, "", &app(6), 9).is_some() && q.wanted.is_empty(), "read once");
    }

    #[test]
    fn only_the_opened_app_keeps_its_large_icon() {
        let w = crate::export::work_folder().unwrap();
        let app = |n: &str| App { package: n.into(), system: false, disabled: false, version_code: None, installer: None, path: String::new() };
        let (a, b) = (app("a"), app("b"));
        let file = |a: &App| w.path().join(format!("{:016x}", key("S", a)));
        let red: Vec<u8> = [200, 30, 40, 255].repeat((SIZE * SIZE) as usize);
        keep(&file(&a), Some("이름"), Some(&red)).unwrap();
        keep(&file(&b), None, None).unwrap();
        let ctx = egui::Context::default();
        let g = Gallery::new(&ctx, w.path().to_path_buf());
        let wait = |a: &App| {
            for _ in 0..500 {
                if let Some(x) = g.get("S", a, 1) {
                    return x;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("not read");
        };
        let (x, y) = (wait(&a), wait(&b));
        assert!(x.pixels.is_empty() && x.small.is_some() && y.pixels.is_empty());
        let full = g.full("S", &a, 1).unwrap();
        assert_eq!((&full.pixels, full.label.as_deref(), full.tint), (&red, Some("이름"), x.tint));
        assert!(Arc::ptr_eq(&full, &g.full("S", &a, 2).unwrap()), "read once");
        assert_eq!(g.full("S", &b, 3).unwrap().pixels, blank().pixels, "one without an icon");
        assert_eq!(g.full("S", &a, 4).unwrap().pixels, red);
    }

    #[test]
    fn reads_only_the_splits_that_help() {
        for f in ["split_config.xhdpi.apk", "split_config.ko.apk", "split_maps.config.ko.apk"] {
            assert!(helps(f), "{f}");
        }
        for f in ["base.apk", "split_config.arm64_v8a.apk", "split_config.en.apk", "split_maps.apk", "lib"] {
            assert!(!helps(f), "{f}");
        }
    }

    #[test]
    fn damaged_files_do_no_harm() {
        let whole = include_bytes!("../testdata/icon.apk");
        let mut zip = ZipArchive::new(io::Cursor::new(whole)).unwrap();
        let table = read(&mut zip, "resources.arsc", MAX_TABLE).unwrap();
        let xml = read(&mut zip, "AndroidManifest.xml", MAX_FILE).unwrap();
        let ids = [0x7f01_0000, 0x7f02_0000, 0x7f03_0000, 0x7f04_0000, 0x7f04_ffff, 0, u32::MAX];
        let look = |t: &[u8], x: &[u8]| {
            let t = Table::new(t.to_vec());
            ids.iter().for_each(|&i| drop((t.best(i, true), t.best(i, false))));
            drop(res::xml(x));
        };
        for n in (0..table.len()).step_by(3) {
            for v in [0, 0x7F, 0xFF] {
                let (mut t, mut x) = (table.clone(), xml.clone());
                t[n] = v;
                let i = n % x.len();
                x[i] = v;
                look(&t, &x);
            }
            look(&table[..n], &xml[..n.min(xml.len())]);
        }
    }

    /// An installed app whose Korean name and best icon are only in its splits:
    /// RAPPS_SERIAL, RAPPS_PATH (its base.apk), RAPPS_NAME and RAPPS_COLOR (of the icon's edge, as rrggbb)
    #[test]
    #[ignore = "needs a phone"]
    fn split_app() {
        let v = |k: &str| std::env::var(k).expect(k);
        let (label, icon) = fetch(&v("RAPPS_SERIAL"), &v("RAPPS_PATH")).unwrap();
        assert_eq!(label, Some(v("RAPPS_NAME")));
        let c = at(&icon.unwrap(), 128, 8);
        assert_eq!(format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]), v("RAPPS_COLOR"));
    }

    /// Every app of the first phone: `RAPPS_ICONS=folder cargo test every_icon -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a phone"]
    fn every_icon() {
        let serial = std::env::var("RAPPS_SERIAL").unwrap();
        let dir = PathBuf::from(std::env::var("RAPPS_ICONS").unwrap());
        let list = String::from_utf8(adb::exec(&serial, "pm list packages -f; pm list packages -f --user 0").unwrap()).unwrap();
        let mut all: Vec<_> = list.lines().filter_map(|l| l.trim().strip_prefix("package:")?.rsplit_once('=')).collect();
        all.sort_by_key(|a| a.1);
        all.dedup();
        let (start, icons, names, next) = (std::time::Instant::now(), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        let work = || while let Some((path, package)) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
            let t = std::time::Instant::now();
            match fetch(&serial, path) {
                Ok((label, icon)) => {
                    icons.fetch_add(icon.is_some() as usize, Ordering::Relaxed);
                    names.fetch_add(label.is_some() as usize, Ordering::Relaxed);
                    println!("{package}\t{label:?}\t{}\t{} ms", if icon.is_some() { "icon" } else { "-" }, t.elapsed().as_millis());
                    keep(&dir.join(package), label.as_deref(), icon.as_deref()).unwrap();
                }
                Err(e) => println!("{package}\tFAILED {e}"),
            }
        };
        std::thread::scope(|s| (0..READERS).for_each(|_| drop(s.spawn(work))));
        let (names, icons) = (names.into_inner(), icons.into_inner());
        println!("{} apps, {names} names, {icons} icons, {:?}", all.len(), start.elapsed());
    }
}

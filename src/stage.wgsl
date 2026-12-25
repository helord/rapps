// The stage: an app as a block of layers, lit like in a studio. Rays are followed from the eye
// through a field of distances to the layers.
struct U {
  rect: vec4f,    // left, top, width, height in pixels
  center: vec4f,  // object centre in pixels, pixels per unit, time
  canvas: vec4f,  // background, and whether that is light
  tint: vec4f,    // light taken from the icon (linear), busy 0..1
  open: vec4f,    // code, rest, yaw, pitch
  more: vec4f,    // samples per pixel
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}
const D = 7.0;
const HZ = 0.085;
const FLOOR = -1.04;

fn lin(c: vec3f) -> vec3f { return pow(max(c, vec3f(0.0)), vec3f(2.2)); }
fn hash(p: vec2f) -> f32 { var q = fract(p * vec2f(0.1031, 0.1030)); q += dot(q, q.yx + 33.33); return fract((q.x + q.y) * q.x); }
fn ry(p: vec3f, a: f32) -> vec3f { let c = cos(a); let s = sin(a); return vec3f(c * p.x + s * p.z, p.y, -s * p.x + c * p.z); }
fn rx(p: vec3f, a: f32) -> vec3f { let c = cos(a); let s = sin(a); return vec3f(p.x, c * p.y - s * p.z, s * p.y + c * p.z); }

// Where each layer stands along the stack: icon, code, resources, manifest
fn layer_z(i: i32) -> f32 {
  let shut = 2.0 * HZ + 0.012;
  let a = shut + u.open.x * 0.84;
  let b = shut + u.open.y * 0.84;
  let mid = (a + 2.0 * b) * 0.5;
  if (i == 0) { return mid; }
  return mid - a - f32(i - 1) * b;
}
fn slab(q: vec3f) -> f32 {
  let r = 0.44; let b = 0.03;
  let k = abs(q.xy) - vec2f(1.0 - r);
  let d2 = length(max(k, vec2f(0.0))) + min(max(k.x, k.y), 0.0) - r;
  let w = vec2f(d2, abs(q.z) - HZ) + b;
  return min(max(w.x, w.y), 0.0) + length(max(w, vec2f(0.0))) - b;
}
fn map(p: vec3f) -> vec2f {
  let q = ry(p, -u.open.z);
  var best = vec2f(1e3, 0.0);
  for (var i = 0; i < 4; i++) {
    let d = slab(q - vec3f(0.0, 0.0, layer_z(i)));
    if (d < best.x) { best = vec2f(d, f32(i)); }
  }
  return best;
}
fn normal(p: vec3f) -> vec3f {
  let e = vec2f(0.0012, -0.0012);
  return normalize(e.xyy * map(p + e.xyy).x + e.yyx * map(p + e.yyx).x + e.yxy * map(p + e.yxy).x + e.xxx * map(p + e.xxx).x);
}
fn hit_ball(ro: vec3f, rd: vec3f) -> vec2f {
  let b = dot(ro, rd); let h = b * b - dot(ro, ro) + 5.4;
  if (h < 0.0) { return vec2f(-1.0); }
  return vec2f(max(-b - sqrt(h), 0.0), -b + sqrt(h));
}
// distance, layer, nearest miss
fn march(ro: vec3f, rd: vec3f) -> vec3f {
  let s = hit_ball(ro, rd);
  if (s.y <= 0.0) { return vec3f(-1.0, 0.0, 9.0); }
  var t = s.x; var near = 9.0;
  for (var i = 0; i < 80; i++) {
    let m = map(ro + rd * t);
    near = min(near, m.x);
    if (m.x < 0.0008) { return vec3f(t, m.y, 0.0); }
    t += m.x * 0.95;
    if (t > s.y) { break; }
  }
  return vec3f(-1.0, 0.0, near);
}
fn shadow(p: vec3f, l: vec3f, k: f32) -> f32 {
  var t = 0.03; var r = 1.0;
  for (var i = 0; i < 26; i++) {
    let d = map(p + l * t).x;
    r = min(r, k * d / t);
    t += clamp(d, 0.03, 0.25);
    if (r < 0.003 || t > 4.5) { break; }
  }
  r = clamp(r, 0.0, 1.0);
  return r * r * (3.0 - 2.0 * r);
}
fn layer_color(i: i32) -> vec3f {
  if (i == 1) { return vec3f(0.10, 0.36, 1.0); }
  if (i == 2) { return vec3f(0.06, 0.72, 0.36); }
  return vec3f(1.0, 0.42, 0.07);
}
// A studio: a large softbox above left, a strip on the right, light from the icon below
fn studio(d: vec3f) -> vec3f {
  let a = normalize(vec3f(-0.45, 0.62, 0.65));
  let f = d / max(dot(d, a), 0.001);
  let x = normalize(cross(vec3f(0.0, 1.0, 0.0), a)); let y = cross(a, x);
  let box = step(0.0, dot(d, a)) * smoothstep(0.62, 0.42, abs(dot(f, x))) * smoothstep(0.42, 0.26, abs(dot(f, y)));
  let strip = smoothstep(0.10, 0.02, abs(d.x - 0.86)) * smoothstep(0.8, 0.3, abs(d.y));
  return vec3f(1.0, 0.98, 0.95) * box * 3.2 + vec3f(0.75, 0.85, 1.0) * strip * 1.6 + mix(u.tint.rgb * 0.10, vec3f(0.05, 0.055, 0.065), smoothstep(-0.4, 0.8, d.y));
}
// What is printed on a layer
fn print_on(i: i32, q: vec2f) -> f32 {
  if (i == 1) { // lines of code
    let row = floor((q.y + 1.0) / 0.125); let v = fract((q.y + 1.0) / 0.125);
    let indent = floor(hash(vec2f(row, 3.0)) * 3.0) * 0.13;
    let x = q.x + 0.80 - indent;
    let a = 0.5 + 0.45 * hash(vec2f(row, 7.0)); let b = 0.15 + 0.6 * hash(vec2f(row, 11.0));
    let on = step(0.0, x) * step(x, a) * 1.0 + step(a + 0.06, x) * step(x, a + 0.06 + b) * 0.45;
    return on * smoothstep(0.22, 0.32, v) * smoothstep(0.78, 0.68, v) * step(abs(q.y), 0.80) * step(q.x, 0.82);
  }
  if (i == 2) { // pictures in a grid
    let g = (q + 0.84) / 0.42; let c = floor(g); let f = abs(fract(g) - 0.5);
    let k = max(f - vec2f(0.26), vec2f(0.0));
    let d = length(k) - 0.10;
    return smoothstep(0.02, -0.01, d) * (0.25 + 0.75 * hash(c + 2.0)) * step(max(abs(q.x), abs(q.y)), 0.84);
  }
  // a seal
  let r = length(q); let ring = smoothstep(0.018, 0.006, abs(r - 0.62)) + smoothstep(0.018, 0.006, abs(r - 0.50));
  let a = atan2(q.y, q.x); let teeth = step(0.5, fract(a * 9.549)) * smoothstep(0.02, 0.0, abs(r - 0.56) - 0.025);
  let bars = step(abs(q.x), 0.26) * smoothstep(0.03, 0.02, abs(fract(q.y / 0.16 + 0.5) - 0.5) * 0.16) * step(abs(q.y), 0.24);
  return clamp(ring + teeth * 0.6 + bars, 0.0, 1.0);
}
fn scan(q: vec3f) -> f32 {
  let y = 1.25 - fract(u.center.w * 0.42) * 2.5;
  return u.tint.w * exp(-abs(q.y - y) * 13.0);
}
fn shade(p: vec3f, rd: vec3f, id: i32, full: bool) -> vec3f {
  let n = normal(p); let l = normalize(vec3f(-0.5, 0.85, 0.75));
  var q = ry(p, -u.open.z); q.z -= layer_z(id);
  let ln = ry(n, -u.open.z);
  var sh = 1.0; var ao = 1.0;
  if (full) { sh = shadow(p + n * 0.004, l, 9.0); ao = clamp(0.35 + map(p + n * 0.22).x / 0.22 * 0.65, 0.0, 1.0); }
  let dif = max(dot(n, l), 0.0) * sh;
  let fres = pow(1.0 - max(dot(n, -rd), 0.0), 5.0);
  let refl = studio(reflect(rd, n));
  let face = smoothstep(0.85, 0.98, ln.z);
  if (id == 0) {
    let art = lin(textureSampleLevel(tex, smp, vec2f(q.x, -q.y) * 0.5 + 0.5, 0.0).rgb);
    // Where the front bends away from the eye, less than a pixel of its edge is seen: in the colour
    // of the side it would be a dotted line around a light icon
    let bend = smoothstep(0.45, 0.15, dot(n, -rd)) * smoothstep(0.42, 0.58, ln.z);
    let body = mix(u.tint.rgb * 0.10 + 0.045, art, max(face, bend));
    let lit = body * (0.42 * ao + 1.05 * dif);
    return lit + refl * (0.035 + 0.75 * fres) * mix(1.0, 0.75, face) + vec3f(0.8, 0.9, 1.0) * scan(q) * 1.4;
  }
  let c = layer_color(id);
  let on = print_on(id, q.xy) * face;
  let rim = (1.0 - face) * smoothstep(0.9, 0.2, abs(ln.z));
  let base = mix(vec3f(0.016, 0.018, 0.022), c * 0.03, 0.5);
  var o = base * (0.6 * ao + 1.6 * dif) + refl * (0.05 + 0.8 * fres) * 0.8;
  o += c * on * (0.55 + 0.25 * dif) + c * rim * 0.10;
  o += c * exp(-abs(length(max(abs(q.xy) - 0.56, vec2f(0.0))) - 0.40) * 95.0) * face * 1.5;
  return o + (c + 0.25) * scan(q) * 2.2;
}
fn trace(px: vec2f, seed: f32) -> vec3f {
  let uv = vec2f(px.x - u.center.x, u.center.y - px.y) / u.center.z;
  let back = lin(u.canvas.rgb);
  // Light behind, from the icon
  let g = exp(-dot(uv * vec2f(0.40, 0.55), uv * vec2f(0.40, 0.55)));
  var col = back + u.tint.rgb * g * 0.05;
  let ro = rx(vec3f(0.0, 0.0, D), -u.open.w); let rd = rx(normalize(vec3f(uv, -D)), -u.open.w);
  let m = march(ro, rd);
  if (m.x > 0.0) { return shade(ro + rd * m.x, rd, i32(m.y), true); }
  if (rd.y < -0.001) {
    let t = (FLOOR - ro.y) / rd.y; let p = ro + rd * t;
    let r = length(p.xz * vec2f(0.8, 1.0));
    let fade = smoothstep(4.6, 0.6, r);
    if (fade > 0.0) {
      let l = normalize(vec3f(-0.5, 0.85, 0.75));
      let sh = shadow(p, l, 5.0);
      let ao = clamp(map(p).x / 0.5, 0.0, 1.0);
      var f = col * mix(0.25, 1.0, mix(1.0, sh * (0.4 + 0.6 * ao), fade));
      f += (u.tint.rgb * 0.028 + 0.006) * sh * fade * fade;
      let j = vec3f(hash(px + seed * 17.1), hash(px.yx + seed * 31.7), hash(px + seed * 5.3)) - 0.5;
      let rr = normalize(reflect(rd, vec3f(0.0, 1.0, 0.0)) + vec3f(j.x, 0.0, j.z) * 0.05);
      let h = march(p + vec3f(0.0, 0.002, 0.0), rr);
      if (h.x > 0.0) {
        let hp = p + rr * h.x;
        f += shade(hp, rr, i32(h.y), false) * 0.42 * exp(-(hp.y - FLOOR) * 1.6) * fade;
      }
      col = mix(col, f, fade);
    }
  }
  return col + u.tint.rgb * exp(-m.z * 9.0) * 0.05;
}
@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  var c = vec3f(0.0);
  let n = i32(u.more.x);
  for (var i = 0; i < n; i++) {
    // The corners of a tilted square; two across, or the middle
    var o = vec2f(f32(i & 1), f32(i >> 1)) * 0.5 - 0.25;
    if (n == 2) { o = vec2f(f32(i), f32(i)) * 0.5 - 0.25; }
    if (n == 1) { o = vec2f(0.0); }
    let s = trace(pos.xy + o + vec2f(0.24, -0.12) * o.yx, f32(i));
    // Weighed so that one bright sample does not leave a jagged edge
    c += s / (1.0 + max(max(s.r, s.g), s.b) * 0.18);
  }
  c = c / f32(n);
  c = c / (1.0 - min(max(max(c.r, c.g), c.b), 4.0) * 0.063);
  // to the page at the edges
  let e = (pos.xy - u.rect.xy) / u.rect.zw;
  let k = smoothstep(0.0, 0.22, e.x) * smoothstep(1.0, 0.72, e.y) * smoothstep(0.0, 0.06, e.y);
  c = mix(lin(u.canvas.rgb), c, k);
  var enc = pow(clamp(c, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.2));
  enc += (hash(pos.xy) - 0.5) / 255.0;
  return vec4f(enc, 1.0);
}
